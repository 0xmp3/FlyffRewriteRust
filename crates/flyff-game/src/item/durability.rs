//! Durability ([`flyff_rules::durability`], the v6 system `gameplay.v6_durability`, always before v7): the wear of a hit and the
//! smith's repair. Nothing here runs without it.
//!
//! * [`on_hit`] (`CMover::Abrade`, v5 src:_Common/MoverParam.cpp:3553-3660): queued by the damage pipeline for every hand of every hit
//!   that was not a miss (`SkillJob::Abrade`: the item change needs the services), so a hit wears the items for the next one. The
//!   owner hears of it (`UpdateItem` `UI_HP`) when the whole percent changes, as in the original. The attacker reads "There is no
//!   durability about an item" with every hit of a weapon at 0 % (the original's client said it per swing).
//! * [`on_repair`] (`OnRepairItem`, v5 src:WORLDSERVER/DPSrvr.cpp:7498-7556). FIX against v5: a smith (`MMI_REPAIR`) must be near, worn
//!   items are refused by the server too (the original left that to the client), no id counts twice, and not while trading or with
//!   an open private shop.

use super::fx::Fx;
use super::ops::UiParam;
use crate::ctx::{GameCtx, PlayerRef, Services};
use crate::mover::Mover;
use flyff_common::ObjId;
use flyff_common::defs::neuz::{MMI_REPAIR, PARTS_LWEAPON, PARTS_RWEAPON};
use flyff_common::defs::text::{TID_GAME_REPAIRITEM, TID_GAME_WASTEENDURANCE};
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_proto::pb;
use flyff_rules::durability as rules;
use std::collections::BTreeSet;

/// Items wear on this server (`V6Systems::durability`).
pub fn active(svc: &Services) -> bool {
    svc.stats.core().cfg.v6.durability
}

/// Takes `loss` from the item worn in `part` and reports a changed percent. `(prop, percent before)` go to `loss`.
fn wear(
    svc: &mut Services,
    ctx: &mut GameCtx<'_>,
    who: ObjId,
    part: u32,
    loss: impl FnOnce(&ItemProp, i32) -> i32,
) {
    let core = svc.items.handle();
    let env = core.env(ctx.clock.unix_ms.to_unix_time());
    let mut fx = Fx::new();
    if let Some(m) = ctx.worlds.player_mut(who) {
        let Some(p) = m.player_mut() else { return };
        let Some(id) = p.items.inventory.equip_id(part) else {
            return;
        };
        let Some(it) = p.items.inventory.get_at_id_mut(id) else {
            return;
        };
        let Some(prop) = env.data().item(it.item_id).filter(|p| rules::wears(p)) else {
            return;
        };
        let full = i32::try_from(prop.endurance).unwrap_or(i32::MAX);
        let have = if it.endurance < 0 {
            full
        } else {
            it.endurance.min(full)
        };
        let before = rules::percent(have, prop);
        let now = have.saturating_sub(loss(prop, before)).max(0);
        it.endurance = now;
        if rules::percent(now, prop) != before {
            super::ops::core::update_item(m, &env, id, UiParam::Hp, now as u32, 0, &mut fx);
        }
    }
    fx.flush(svc, ctx, PlayerRef(who));
}

fn worn_prop<'a>(m: &Mover, data: &'a GameData, part: u32) -> Option<&'a ItemProp> {
    data.item(m.player()?.items.inventory.get_equip(part)?.item_id)
}

/// `pDefender->Abrade( pAttacker, nParts )`.
pub fn on_hit(
    svc: &mut Services,
    ctx: &mut GameCtx<'_>,
    attacker: ObjId,
    victim: ObjId,
    left: bool,
) {
    if !active(svc) {
        return;
    }
    let stats = svc.stats.handle();
    let data = &*stats.data;
    let part = if left { PARTS_LWEAPON } else { PARTS_RWEAPON };
    let (Some(a), Some(v)) = (ctx.worlds.mover(attacker), ctx.worlds.mover(victim)) else {
        return;
    };
    let (by_player, on_player, world) = (a.is_player(), v.is_player(), v.core.world);
    let monster_abrasion = data.mover(v.prop_id()).map_or(0, |p| p.abrasion);
    let weapon = if by_player {
        // bare hands wear nothing, neither themselves nor the armour (`if( pWeapon )`)
        let Some(prop) = worn_prop(a, data, part) else {
            return;
        };
        if let Some(it) = a.player().and_then(|p| p.items.inventory.get_equip(part))
            && rules::percent(it.endurance, prop) == 0
        {
            let mut fx = Fx::new();
            fx.defined(TID_GAME_WASTEENDURANCE, vec![]);
            fx.flush(svc, ctx, PlayerRef(attacker));
        }
        prop
    } else {
        if !on_player {
            return;
        }
        // `GetActiveHandItemProp` of a monster: its attack item
        let id = data.mover(a.prop_id()).map(|p| p.atk1);
        let Some(prop) = data
            .item(a.mv.virt_item)
            .or_else(|| id.and_then(|i| data.item(i)))
        else {
            return;
        };
        prop
    };
    let armour = if on_player {
        let part = rules::abraded_part(ctx.rng.world(world));
        ctx.worlds
            .mover(victim)
            .and_then(|v| worn_prop(v, data, part))
            .filter(|p| rules::armour_wears(p))
            .map(|p| (part, p))
    } else {
        None
    };
    if by_player {
        let target = if on_player {
            armour.map(|(_, p)| p.abrasion)
        } else {
            Some(monster_abrasion)
        };
        wear(svc, ctx, attacker, part, |p, pct| {
            rules::weapon_wear(p, target, pct)
        });
    }
    if let Some((part, _)) = armour {
        wear(svc, ctx, victim, part, |p, pct| {
            rules::armour_wear(p, weapon, pct)
        });
    }
}

/// `RepairItemReq`: repairs the named bag items that need it, all or (short of penya) none.
pub fn on_repair(
    svc: &mut Services,
    ctx: &mut GameCtx<'_>,
    who: PlayerRef,
    msg: &pb::RepairItemReq,
) {
    if !active(svc) || msg.obj_ids.len() > rules::MAX_REPAIRING_ITEM {
        return;
    }
    let near = ctx.worlds.core(who.0).is_some_and(|c| {
        ctx.worlds
            .close_npc(MMI_REPAIR, c.world, c.layer, c.pos)
            .is_some()
    });
    let core = svc.items.handle();
    let env = core.env(ctx.clock.unix_ms.to_unix_time());
    let mut cost = 0_i64;
    let mut jobs = Vec::new();
    {
        let Some(m) = ctx.worlds.player_mut(who.0) else {
            return;
        };
        let facts = super::usage::UseFacts::of(m);
        if !near || facts.trading || facts.vending {
            return;
        }
        let ids: BTreeSet<u32> = msg.obj_ids.iter().copied().collect();
        for id in ids {
            let Some((id, it)) = super::piercing::usable(m, id) else {
                continue;
            };
            if super::piercing::equipped(m, id) {
                continue;
            }
            let Some(prop) = env.data().item(it.item_id).filter(|p| rules::repairable(p)) else {
                continue;
            };
            let percent = rules::percent(it.endurance, prop);
            if percent < 100 {
                cost += rules::repair_cost(prop, percent);
                let number = u32::from(it.repair_number) + (100 - percent) as u32;
                jobs.push((id, prop.endurance, number));
            }
        }
        if jobs.is_empty() || super::gold::core::gold(m) < cost {
            return;
        }
    }
    let mut fx = Fx::new();
    if let Some(m) = ctx.worlds.player_mut(who.0) {
        for (id, full, number) in jobs {
            super::ops::core::update_item(m, &env, id, UiParam::Hp, full, 0, &mut fx);
            super::ops::core::update_item(m, &env, id, UiParam::Rn, number, 0, &mut fx);
        }
    }
    fx.defined(TID_GAME_REPAIRITEM, vec![]);
    fx.flush(svc, ctx, who);
    super::gold::add_gold(svc, ctx, who, -cost, true);
}
