//! `CMover::ArrowDown` (V15 `_Common/Mover.cpp`): a player's bow shot or bow skill uses arrows from the bullet part. The combat hook
//! [`crate::combat::CombatHooks::arrow_down`] queues it (only without `features.no_arrows_poster`: v6 uses arrows up, the V15 repack
//! does not); it was an empty seam until 2026-12-06 (found by the Ranger playerbots: 1,000 arrows never went down).
//!
//! As the original: the worn stack loses `count` (`UpdateItem(UI_NUM)`; at 0 the item is gone), and when it ran out another stack of
//! the same arrow from the bag is put on (`DoEquip` + `AddDoEquip`).

use super::container::StorageId;
use super::fx::Fx;
use super::handlers::{equip_facts, toggle_equip};
use super::ops::{UiParam, core as ops};
use crate::ctx::{GameCtx, PlayerRef, Services};
use flyff_common::ObjId;
use flyff_common::defs::neuz::PARTS_BULLET;

/// `ArrowDown(count)` of the player `player`.
pub fn arrow_down(svc: &mut Services, ctx: &mut GameCtx<'_>, player: ObjId, count: u32) {
    let who = PlayerRef(player);
    let facts = equip_facts(ctx, who);
    let core = svc.items.handle();
    let env = core.env(ctx.clock.unix_ms.to_unix_time());
    let now = ctx.clock.game_ms;
    let mut fx = Fx::new();
    if let Some(m) = ctx.worlds.player_mut(player) {
        let worn = m.player().and_then(|p| {
            let inv = &p.items.inventory;
            Some((inv.equip_id(PARTS_BULLET)?, inv.get_equip(PARTS_BULLET)?))
        });
        if let Some((id, item)) = worn {
            let (item_id, left) = (item.item_id, u32::from(item.count).saturating_sub(count));
            ops::update_item(m, &env, id, UiParam::Num, left, 0, &mut fx);
            if left == 0 {
                // the same arrow from the bag (`GetAtItemId`), put on
                let next: Option<StorageId> = m.player().and_then(|p| {
                    p.items
                        .inventory
                        .iter()
                        .find(|(_, it)| it.item_id == item_id)
                        .map(|(sid, _)| sid)
                });
                if let Some(next) = next {
                    toggle_equip(m, &env, next, 0, &facts, now, &mut fx);
                }
            }
        }
    }
    fx.flush(svc, ctx, who);
}
