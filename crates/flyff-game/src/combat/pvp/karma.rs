//! The karma PK system before v8 ("new PK policy", `__NPP_050308`; `gameplay.game_version < 8`, [`PvpEnv::karma`]).
//! The rules are [`flyff_rules::karma`]'s; this module applies them to movers. Research notes:
//! `Documents\Flyff\v6-research\karma-catalog.md` (v5 source references there).
//!
//! * **Who may hit a player** ([`hit_type_pvp`], `GetHitType`, v5 src:_Common/MoverAttack.cpp:2019-2084): the
//!   18+ server flag; nobody flying; duel, war and school targets as before; then both in the same kind of PK zone
//!   and not a safety zone, not the same party or guild, no vagrant, not at war; then a chaotic defender always, a
//!   *targeted* attack (`bTarget`: not the splash of an area skill) always, else only inside a PK session (either
//!   side hit the other within 60 s). The client asks for Ctrl in a penalty-PK zone; the server does not.
//! * **PK sessions** ([`on_pk_hit`], `OnAttacked`): the hate lists hold the last hit of each side; the first PK hit
//!   of a session (none before, or more than 60 s ago) costs the attacker karma ([`flyff_rules::karma::attack_karma`]).
//!   Every PK hit tells both players (`UpdatePlayerEnemy`): their clients then let them hit back without Ctrl and
//!   show the PK flag; a death or logout ends the session for both ([`end_session`]).
//! * **No first strike** ([`set_strike_limit`], `SetPKTargetLimit`): for 10 s after a duel or a guild war a player may
//!   only hit chaotics and the opponents of a running session.
//! * **A PK kill** ([`sub_pk`], `SubPK`, Mover.cpp:4802-4866): the killer's kill count, the chaotic victim's penya
//!   and item drops (`events.pk_cost`, not for staff), the killer's karma ([`flyff_rules::karma::kill_karma`]), a
//!   semi-chaotic victim one grade up; a kill 80 or more levels apart changes the fame of both like a duel. Only
//!   kills by players outside duels and wars (`PVP_MODE_PK`); a chaotic killed by a monster drops nothing.
//! * **Recovery** ([`recover_tick`], `ProcessRecovery`): +1 per `dwKarmaRecoverPoint` seconds while alive.
//!
//! The bounty board is [`super::bounty`], the trial [`super::trial`].

use super::PvpEnv;
use super::drop::drop_random_item;
use super::hit::{is_pvp_target, is_school_target, is_vagrant, is_war_target, party_id};
use crate::chat::ingress::notice::defined_text;
use crate::combat::env::ArbiterCx;
use crate::combat::hooks::KillCtx;
use crate::ctx::{GameCtx, PlayerRef, Services};
use crate::mover::Mover;
use crate::stats::out::Out;
use crate::world::region::region_attr_of;
use flyff_common::defs::define::RA_SAFETY;
use flyff_common::defs::text::{TID_GAME_DECPKPOINT, TID_GAME_GETPKPOINT, TID_GAME_PKDEAD};
use flyff_common::gm::Authority;
use flyff_common::{GameMs, ObjId};
use flyff_db::audit::ev;
use flyff_proto::pb;
use flyff_rules::combat::{HitType, x_random};
use flyff_rules::data::RulesData;
use flyff_rules::karma::{self as rk, KarmaProp, PkZone, SlaughterKind};
use serde_json::json;

/// `RA_PENALTY_PK`.
const RA_PENALTY_PK: u32 = 0x0040_0000;
/// `RA_PK`.
const RA_PK: u32 = 0x0000_1000;

/// A PK session lasts 60 s after the last hit of either side (`MIN(1)`).
pub const PK_SESSION_MS: u64 = 60_000;

/// `SetPKTargetLimit(10)`: no first strike for 10 s after a duel or a war.
pub const STRIKE_LIMIT_MS: u64 = 10_000;

/// The level gap from which a PK kill changes the fame of both players (`SubPK`).
pub const FAME_LEVEL_GAP: i32 = 80;

/// `SetPKTargetLimit`: `m` cannot strike an innocent player first for `ms` (read by the rules before v8 only).
pub fn set_strike_limit(m: &mut Mover, now: GameMs, ms: u64) {
    if let Some(p) = m.player_mut() {
        p.pk.strike_limit = GameMs(now.0.saturating_add(ms));
    }
}

/// `GetTickCount() >= m_dwPKTargetLimit`: `m` may strike first again.
pub fn may_strike_first(m: &Mover, now: GameMs) -> bool {
    m.player().is_none_or(|p| now >= p.pk.strike_limit)
}

/// `UpdatePlayerEnemy(DEL_PLAYER_ENEMY)` to both players of a PK session that ends early.
pub fn end_session(fx: &mut crate::combat::effects::Effects, a: ObjId, b: ObjId) {
    for (to, target) in [(a, b), (b, a)] {
        fx.to_self(
            to,
            pb::UpdatePlayerEnemy {
                target: target.0,
                active: false,
            },
        );
    }
}

/// `GetPKPVPRegionAttr()` of the stored region attribute: safety first, then penalty PK, then free PK. An attribute
/// with none of the three (v6: only the Saint Morning arena, `RA_DANGER | RA_FIGHT`) counts as a penalty zone, the
/// default of Madrigal, because the pre-v8 `UpdateRegionAttr` replaces such an attribute by the world's `pkmode`.
pub fn zone(m: &Mover) -> PkZone {
    let attr = region_attr_of(m);
    if attr & RA_SAFETY != 0 {
        PkZone::Safety
    } else if attr & RA_PENALTY_PK != 0 {
        PkZone::Penalty
    } else if attr & RA_PK != 0 {
        PkZone::Free
    } else if attr == 0 {
        PkZone::Safety
    } else {
        PkZone::Penalty
    }
}

/// The karma of a player (0 for anything else).
pub fn karma_of(m: &Mover) -> i32 {
    m.player().map_or(0, |p| p.pk.karma)
}

/// The slaughter kind of a mover's karma.
pub fn kind_of(rows: &[KarmaProp], m: &Mover) -> SlaughterKind {
    rk::slaughter_kind(rows, karma_of(m))
}

/// Whether `att` has hit `def` (or been hit by it) within the last 60 s: `GetEnemyHit(def, &dwLast)` and
/// `now - dwLast <= MIN(1)`.
pub fn in_session(att: &Mover, def: &Mover, now: GameMs) -> bool {
    att.combat
        .hate
        .get(def.id())
        .is_some_and(|e| e.last_hit.0 != 0 && now.0.saturating_sub(e.last_hit.0) <= PK_SESSION_MS)
}

/// The player part of the pre-v8 `GetHitType(def, bTarget)` (this = `att`; both live players, different, not
/// invulnerable):
///
/// ```text
/// !EVE_18                                                -> Fail
/// either flying                                          -> Fail
/// duel partner / duel party, war target, school battle   -> Pvp / War / School
/// attacker in a safety zone, or zones of another kind    -> Fail
/// the same party or the same guild                       -> Fail
/// either a vagrant                                       -> Fail
/// EVE_GUILDWAR and either at war                         -> Fail
/// defender chaotic (karma -1 and below)                  -> Pk
/// the attacker's target (not a splash), no strike limit  -> Pk
/// a PK session with the defender (60 s)                  -> Pk
/// otherwise                                              -> Fail
/// ```
pub fn hit_type_pvp(
    att: &Mover,
    def: &Mover,
    env: &PvpEnv,
    jobs: &RulesData,
    karma: &[KarmaProp],
    is_target: bool,
) -> HitType {
    if !env.eve_18 {
        return HitType::Fail;
    }
    if att.sim.act.flags.fly() || def.sim.act.flags.fly() {
        return HitType::Fail;
    }
    if is_pvp_target(att, def) {
        return HitType::Pvp;
    }
    if is_war_target(env, att, def) {
        return HitType::War;
    }
    if is_school_target(env) {
        return HitType::School;
    }
    // `EVE_PK` off (`events.pk`): no player kills, only duels, wars and school targets (V15's pre-v8
    // `GetHitType`, MoverAttack.cpp:1787; the v5 client refused the attack the same way, `IsPKAttackAble`)
    if !env.pk {
        return HitType::Fail;
    }
    let za = zone(att);
    if za == PkZone::Safety || za != zone(def) {
        return HitType::Fail;
    }
    let party = party_id(att);
    if party > 0 && party == party_id(def) {
        return HitType::Fail;
    }
    let guild = |m: &Mover| m.player().and_then(|p| p.social.guild);
    if guild(att).is_some() && guild(att) == guild(def) {
        return HitType::Fail;
    }
    if is_vagrant(att, jobs) || is_vagrant(def, jobs) {
        return HitType::Fail;
    }
    if env.guild_war {
        let at_war = |m: &Mover| m.player().is_some_and(|p| p.social.war > 0);
        if at_war(att) || at_war(def) {
            return HitType::Fail;
        }
    }
    if kind_of(karma, def) != SlaughterKind::Normal
        || (is_target && may_strike_first(att, env.now))
        || in_session(att, def, env.now)
    {
        return HitType::Pk;
    }
    HitType::Fail
}

/// The player part of the pre-v8 `GetHitType2` (MoverAttack.cpp:1952-2017; the zone, party, guild, vagrant and
/// chaotic steps are commented out there): duel, war and school targets, else a PK target only inside a PK session.
/// The area skills use it to pick enemies: a splash never starts PK on an innocent.
pub fn hit_type2_pvp(att: &Mover, def: &Mover, env: &PvpEnv) -> HitType {
    if !env.eve_18 {
        return HitType::Fail;
    }
    if is_pvp_target(att, def) {
        return HitType::Pvp;
    }
    if is_war_target(env, att, def) {
        return HitType::War;
    }
    if is_school_target(env) {
        return HitType::School;
    }
    if env.pk && in_session(att, def, env.now) {
        return HitType::Pk;
    }
    HitType::Fail
}

/// Sets a player's karma (`ChangeSlaughter`, Mover.cpp:4749-4790): the player reads `TID_GAME_GETPKPOINT` /
/// `TID_GAME_DECPKPOINT` with the change, the viewers get [`pb::SetKarma`]. Returns the change.
pub fn set_karma(m: &mut Mover, karma: i32, out: &mut Out) -> i32 {
    let Some(p) = m.player_mut() else {
        return 0;
    };
    let delta = karma.wrapping_sub(p.pk.karma);
    p.pk.karma = karma;
    if delta == 0 {
        return 0;
    }
    if delta > 0 {
        out.to_self(defined_text(TID_GAME_GETPKPOINT, vec![delta.to_string()]));
    } else {
        out.to_self(defined_text(
            TID_GAME_DECPKPOINT,
            vec![delta.unsigned_abs().to_string()],
        ));
    }
    out.near(pb::SetKarma {
        karma,
        num_kill: p.pk.value,
    });
    delta
}

/// The pre-v8 PK part of `OnAttacked` (`MoverAttack.cpp:1887-1948`) for a `HITTYPE_PK` hit; `last` is what the
/// defender's hate list held for the attacker before this hit (`dwLast`). A new session (no hit before, or the last
/// more than 60 s ago) costs the attacker karma in a penalty zone (`ChangeSlaughter(CHANGE_SLAUGHTER_ATTACK)`). Every
/// hit starts or renews the session on both clients (`UpdatePlayerEnemy(ADD_PLAYER_ENEMY)`).
pub fn on_pk_hit(cx: &mut ArbiterCx<'_>, a_id: ObjId, d_id: ObjId, last: GameMs) {
    let now = cx.w.now;
    let player = |id: ObjId| cx.w.store.mover(id).is_some_and(Mover::is_player);
    if !(player(a_id) && player(d_id)) {
        return;
    }
    for (id, target) in [(a_id, d_id), (d_id, a_id)] {
        if let Some(m) = cx.w.store.mover_mut(id) {
            m.combat.hate.mark_pk(target);
        }
        cx.fx.to_self(
            id,
            pb::UpdatePlayerEnemy {
                target: target.0,
                active: true,
            },
        );
    }
    if last.0 != 0 && now.0.saturating_sub(last.0) <= PK_SESSION_MS {
        return;
    }
    let rows = &cx.env.core.data.karma;
    let (Some(att), Some(def)) = (cx.w.store.mover(a_id), cx.w.store.mover(d_id)) else {
        return;
    };
    let case = rk::pk_case(
        kind_of(rows, att),
        super::trial::in_trial(att),
        kind_of(rows, def),
    );
    let delta = rk::attack_karma(case, zone(att));
    if delta == 0 {
        return;
    }
    let new = karma_of(att).saturating_add(delta);
    let mut out = Out::new();
    if let Some(att) = cx.w.store.mover_mut(a_id) {
        set_karma(att, new, &mut out);
    }
    cx.fx.extend_out(a_id, out);
}

/// `SubPK(attacker)` before v8 (`Mover.cpp:4802-4866`): the kill of `k.victim` by the player `k.attacker` outside a
/// duel or war. `EVE_PK` off does nothing.
pub fn sub_pk(s: &mut Services, ctx: &mut GameCtx<'_>, env: &PvpEnv, k: &KillCtx) {
    if !env.pk {
        return;
    }
    let (v, a) = (k.victim, k.attacker);
    let rows = s.stats.core().data.karma.clone();
    let (Some(victim), Some(attacker)) = (ctx.worlds.mover(v), ctx.worlds.mover(a)) else {
        return;
    };
    if !(victim.is_player() && attacker.is_player()) || a == v {
        return;
    }
    let (v_karma, a_karma) = (karma_of(victim), karma_of(attacker));
    let v_kind = rk::slaughter_kind(&rows, v_karma);
    let a_kind = rk::slaughter_kind(&rows, a_karma);
    let a_trial = super::trial::in_trial(attacker);
    let v_after_death = crate::stats::death_penalty::is_after_death(victim);
    let a_zone = zone(attacker);
    let staff = victim
        .player()
        .is_some_and(|p| p.ident.authority >= Authority::HELPER);
    let attacker_name = attacker
        .player()
        .map(|p| p.ident.name.clone())
        .unwrap_or_default();
    let attacker_id = attacker.player().map(|p| p.ident.character_id);
    let victim_id = victim.player().map(|p| p.ident.character_id);
    let (v_pos, v_world, v_layer) = (victim.core.pos, victim.core.world, victim.core.layer);
    let level_gap = (victim.mv.level - attacker.mv.level).abs();
    // `m_idMurderer`: the victim may now put a bounty on the killer
    if let Some(id) = attacker_id {
        super::bounty::note_murderer(ctx, v, id);
    }
    // the kill count, and the victim's notice "killed by ..."
    if let Some(p) = ctx.worlds.mover_mut(a).and_then(|m| m.player_mut()) {
        p.pk.value = p.pk.value.wrapping_add(1);
    }
    let mut vout = Out::new();
    vout.to_self(defined_text(
        TID_GAME_PKDEAD,
        vec![format!("\"{attacker_name}\"")],
    ));
    vout.flush(ctx, v);
    // FIX: the sources (v5 Mover.cpp:4817, V15 Mover.cpp:5651) call `ChangeFame( this )` on the victim itself, which
    // gives the victim 5 fame and takes 5 % of it again; the comment ("the fame changes by exception") and the
    // function mean the killer as the winner
    if level_gap >= FAME_LEVEL_GAP {
        crate::combat::duel::solo::change_fame(s, ctx, a, v);
    }
    // the cost of dying chaotic (semi-chaotic included): penya and items fall, free for all
    if env.pk_cost && v_kind != SlaughterKind::Normal && !staff {
        drop_for_chaotic(s, ctx, v, &rows, v_karma);
    }
    // the killer's karma
    let case = rk::pk_case(a_kind, a_trial, v_kind);
    let new = rk::kill_karma(&rows, a_karma, v_karma, case, a_zone, v_after_death);
    let mut aout = Out::new();
    // an unchanged karma still announces the new kill count (the PvP window reads it)
    if let Some(att) = ctx.worlds.mover_mut(a)
        && set_karma(att, new, &mut aout) == 0
    {
        let num_kill = att.player().map_or(0, |p| p.pk.value);
        aout.near(pb::SetKarma {
            karma: new,
            num_kill,
        });
    }
    aout.flush(ctx, a);
    // a semi-chaotic victim moves one grade up (`UpgradeKarma`)
    if v_kind == SlaughterKind::Semi
        && let Some(up) = rk::upgrade_karma(&rows, v_karma)
    {
        let mut out = Out::new();
        if let Some(m) = ctx.worlds.mover_mut(v) {
            set_karma(m, up, &mut out);
        }
        out.flush(ctx, v);
    }
    crate::audit::emit_for(
        ctx,
        PlayerRef(a),
        ev::CHAR_PK,
        json!({ "kind": "karma_kill", "victim": v.0, "karma": new, "victim_karma": v_karma }),
    );
    // a wanted victim: the bounty falls where it died
    if let Some(id) = victim_id {
        super::bounty::pay_out(s, ctx, id, &attacker_name, v_pos, v_world, v_layer);
    }
}

/// The penya and item drop of a chaotic PK victim (`SubPK` with `EVE_PKCOST`): `nDropGoldPercent` % of the purse
/// as one gold seed, then `nDropItem` attempts of `nDropPercent` % each (the first never takes a worn item); the
/// first attempt that finds nothing to drop ends them.
fn drop_for_chaotic(
    s: &mut Services,
    ctx: &mut GameCtx<'_>,
    victim: ObjId,
    rows: &[KarmaProp],
    karma: i32,
) {
    let Some(row) = rk::karma_prop(rows, karma).cloned() else {
        return;
    };
    let Some((gold, pos, world, layer)) = ctx.worlds.mover(victim).map(|m| {
        // `DropGold` asks `IsDropableState`: no penya falls while trading or with a private shop
        let busy = m
            .player()
            .is_some_and(|p| p.econ.vending || p.econ.has_partner());
        (
            if busy {
                0
            } else {
                crate::item::gold::core::gold(m)
            },
            m.core.pos,
            m.core.world,
            m.core.layer,
        )
    }) else {
        return;
    };
    // `int nGold = GetGold() * fRate`
    let amount = (gold as f64 * f64::from(row.drop_gold_percent) / 100.0) as i64;
    if amount > 0 && amount <= gold {
        let mut fx = crate::item::fx::Fx::new();
        let who = PlayerRef(victim);
        if crate::item::handlers::spawn_gold_seed(s, ctx, who, amount, pos, world, layer, &mut fx)
            .is_some()
        {
            fx.audit(ev::ITEM_DROP, json!({ "gold": amount, "pk": true }));
        }
        fx.flush(s, ctx, who);
    }
    for i in 0..row.drop_item.max(0) {
        let roll = x_random(ctx.rng.world(world), 100) as i32;
        if roll < row.drop_percent && !drop_random_item(s, ctx, victim, i == 0, false) {
            break;
        }
    }
}

/// The karma part of `ProcessRecovery` (`Mover.cpp:7796-7818`): a live player whose grade recovers gets +1 karma
/// every `dwKarmaRecoverPoint` seconds (the timer starts on the first tick in such a grade and is not saved).
pub fn recover_tick(m: &mut Mover, rows: &[KarmaProp], now: GameMs, out: &mut Out) {
    if !crate::combat::is_live(m) {
        return;
    }
    let Some(p) = m.player_mut() else {
        return;
    };
    let Some(secs) = rk::recover_secs(rows, p.pk.karma) else {
        p.pk.karma_tick = None;
        return;
    };
    match p.pk.karma_tick {
        None => p.pk.karma_tick = Some(GameMs(now.0 + u64::from(secs) * 1000)),
        Some(t) if now >= t => {
            p.pk.karma_tick = None;
            let karma = p.pk.karma.saturating_add(1);
            set_karma(m, karma, out);
        }
        Some(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_window() {
        // the window is inclusive of 60 s
        assert_eq!(PK_SESSION_MS, 60_000);
    }

    #[test]
    fn an_early_end_tells_both_players() {
        let mut fx = crate::combat::effects::Effects::default();
        end_session(&mut fx, ObjId(7), ObjId(9));
        assert_eq!(fx.emits.len(), 2);
    }
}
