//! ours: `CMover::ArrowDown` (B182), one arrow for a player's bow shot or bullet skill. The combat hook
//! [`crate::combat::CombatHooks::arrow_down`] queues it, only without `features.no_arrows_poster`.
//!
//! Retail V15 (`_Common/Mover.cpp:8504-8549`): the worn stack loses the arrow (`UpdateItem(UI_NUM)`, 0 removes it).
//! When that was its last one, the first stack of the same item (`GetAtItemId`) is put on (`DoEquip`, `AddDoEquip`).
//! Another kind of arrow is never taken; without one the slot stays empty.
//!
//! The used-up stack first comes off into the first free bag slot and is removed there, as in retail's `RemoveItemId`
//! (`Mover.cpp:4764-4769`, `UnEquip` in `Item.h:571-597`). The client does the same when it is told, so both sides keep the
//! same bag; [`ops::update_item`] alone would remove it from the equipment slot. With a full bag it does that on both sides.
//!
//! A stack that is offered in a trade is passed over (retail would put it on).
//!
//! The new stack goes on in the middle of the shot. `equip::plan_equip` refuses everything during an attack, which
//! retail's `CMover::DoEquip` (`_Common/MoverEquip.cpp:1732-1753`) does not: it asks `IsDie` and `IsEquipAble` only. So
//! the plan is made here.

use super::container::StorageId;
use super::env::ItemEnv;
use super::fx::Fx;
use super::handlers::equip_facts;
use super::ops::UiParam;
use super::ops::core as ops;
use crate::ctx::{GameCtx, PlayerRef, Services};
use crate::mover::Mover;
use crate::stats::equip::{self, EquipFacts, EquipPlan};
use flyff_common::ObjId;
use flyff_common::defs::neuz::PARTS_BULLET;

/// `ArrowDown(1)` of `player`.
pub fn arrow_down(svc: &mut Services, ctx: &mut GameCtx<'_>, player: ObjId) {
    let who = PlayerRef(player);
    let facts = equip_facts(ctx, who);
    let core = svc.items.handle();
    let env = core.env(ctx.clock.unix_ms.to_unix_time());
    let mut fx = Fx::new();
    if let Some(m) = ctx.worlds.player_mut(player) {
        let worn = m.player().and_then(|p| {
            let inv = &p.items.inventory;
            let arrow = inv.get_equip(PARTS_BULLET)?;
            Some((inv.equip_id(PARTS_BULLET)?, arrow.item_id, arrow.count))
        });
        if let Some((id, item_id, count)) = worn {
            let left = u32::from(count.saturating_sub(1));
            if left == 0 {
                take_off(m, &env, id, &mut fx);
            }
            ops::update_item(m, &env, id, UiParam::Num, left, 0, &mut fx);
            if left == 0 {
                put_on_next(m, &env, item_id, &facts, &mut fx);
            }
        }
    }
    fx.flush(svc, ctx, who);
}

/// Takes the worn stack `id` off into the bag; without a free slot it stays where it is.
fn take_off(m: &mut Mover, env: &ItemEnv<'_>, id: StorageId, fx: &mut Fx) {
    equip::commit(m, env, &bullet_plan(id, false), &mut fx.out);
}

fn bullet_plan(item: StorageId, equip: bool) -> EquipPlan {
    EquipPlan {
        item,
        equip,
        target: PARTS_BULLET,
        displaced: smallvec::SmallVec::new(),
        swap_left_to_right: false,
    }
}

/// Puts on the first usable stack of `item_id` in the bag, if there is one (`DoEquip(pItemElem, TRUE, PARTS_BULLET)`).
fn put_on_next(m: &mut Mover, env: &ItemEnv<'_>, item_id: u32, facts: &EquipFacts, fx: &mut Fx) {
    let Some(prop) = env.data().item(item_id) else {
        return;
    };
    let next = m.player().and_then(|p| {
        let mut all = p.items.inventory.iter();
        all.find(|(_, it)| it.item_id == item_id && it.is_usable())
    });
    let Some((id, item)) = next else { return };
    if m.sim.act.state.is_die() || equip::is_equip_able(m, env, item, prop, false, facts).is_err() {
        return;
    }
    equip::commit(m, env, &bullet_plan(id, true), &mut fx.out);
}
