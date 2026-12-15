//! ours (B87, VS19 port): retail V15's end of a solo duel. A blow that would kill a solo duelist, struck by its duel
//! partner, ends the duel instead of killing: VS19 `CAttackArbiter::OnDied` calls `OnDiedPVP()` and returns
//! (`WorldServer/AttackArbiter.cpp`), whose `DoPVPEnd` sets `m_bPVPEnd` so that `EndPVP(nHP)` does not write the
//! HP: the loser keeps the HP it had before the blow. VS22 removed the call (`OnDiedPVP` is never used there) and
//! upstream ported VS22's real death. No switch: retail is the base (DECISIONS 2026-12-16).
//!
//! Party duels are not covered: retail's condition needs `m_idDuelOther == attacker`, a solo duel's field.

use super::{character_of, clear_duel, send_set_duel, sub_duel, tell, valid_player};
use crate::combat::context::with_action_at;
use crate::combat::effects::SimFx;
use crate::combat::hooks::KillCtx;
use crate::ctx::{GameCtx, Services};
use crate::item::usage::cast::STATEMODE_OFF;
use crate::stats::fashion;
use crate::stats::out::{Aud, Out};
use flyff_common::{ObjId, SimFrame};
use flyff_proto::pb;
use flyff_rules::consts::STATE_BASEMOTION_MODE;

/// `AddDuelStart(id, 3)`: the winner's result window.
const DUEL_WON: i32 = 3;
/// `AddDuelStart(id, 4)`: the loser's result window.
const DUEL_LOST: i32 = 4;

/// `PROCESS_COUNT * 3`: both duelists are invulnerable for 3 s after the end (`DoPVPEnd`).
pub const PVP_END_INVULNERABLE_TICKS: i32 = 45;

/// `true` when `attacker`'s blow on `victim` ends a solo duel instead of killing (`OnDied`'s test: both in a duel,
/// the victim's opponent is the attacker), for a solo duel.
pub fn ends_duel(
    ctx_victim: Option<&crate::mover::Mover>,
    ctx_attacker: Option<&crate::mover::Mover>,
    attacker: ObjId,
) -> bool {
    match (ctx_victim, ctx_attacker) {
        (Some(v), Some(a)) => {
            v.is_player()
                && a.is_player()
                && v.combat.duel.duel == 1
                && a.combat.duel.duel != 0
                && v.combat.duel.other == Some(attacker)
        }
        _ => false,
    }
}

/// `CAttackArbiter::OnDiedPVP()` with `DoPVPEnd(attacker, false, msg)`: the result (fame, `SubDuel`), both duels
/// cleared and told (`SetDuel`), kill recovery for both, both stopped and invulnerable for 3 s, the result window
/// (`DuelStart` 3 won / 4 lost). Nobody dies.
pub fn on_died_pvp(s: &mut Services, ctx: &mut GameCtx<'_>, k: &KillCtx, frame: SimFrame) {
    let (v, a) = (k.victim, k.attacker);
    let (Some(victim), Some(attacker)) = (valid_player(ctx, v), valid_player(ctx, a)) else {
        return;
    };
    let (victim_char, attacker_char) = (character_of(victim), character_of(attacker));
    let now = ctx.clock.game_ms;
    // `SubDuel(attacker)`: the fame and the result's invulnerability (`duel_result`)
    sub_duel(s, ctx, a, v);
    for id in [a, v] {
        if let Some(m) = ctx.worlds.mover_mut(id) {
            clear_duel(m, now);
        }
        send_set_duel(ctx, id, id);
    }
    // `AddKillRecovery` of both
    let core = s.stats.handle();
    for id in [v, a] {
        let mut out = Out::new();
        if let Some(m) = ctx.worlds.mover_mut(id) {
            m.sim.atk_cnt = 0;
            crate::stats::tick::add_kill_recovery(m, &core, &mut out);
        }
        out.flush(ctx, id);
    }
    // `DoPVPEnd`: a pending item cast of the loser ends
    let mut out = Out::new();
    if let Some(m) = ctx.worlds.mover_mut(v)
        && m.mv.state_mode & STATE_BASEMOTION_MODE != 0
    {
        if let Some(p) = m.player_mut() {
            p.items.cast = None;
        }
        fashion::set_state_not_mode(m, STATE_BASEMOTION_MODE, STATEMODE_OFF, &mut out);
    }
    out.flush(ctx, v);
    // both stop, 3 s of invulnerability, the loser's last-hit monster forgets it, the winner's hit target clears
    with_action_at(s, ctx, v, frame, |cx| {
        for id in [v, a] {
            cx.arb.fx.sim.push((id, SimFx::Stop));
            if let Some(m) = cx.mover_mut(id) {
                m.combat.dead_ticks = PVP_END_INVULNERABLE_TICKS;
                m.combat.duel.finishing = false;
            }
        }
        if let Some(last) = cx.mover(v).and_then(|m| m.combat.id_last_hit)
            && let Some(mob) = cx.mover_mut(last)
        {
            if mob.combat.id_attacker == Some(v) {
                mob.combat.id_attacker = None;
            }
            if mob.combat.id_targeter == Some(v) {
                mob.combat.id_targeter = None;
            }
        }
        if let Some(m) = cx.mover_mut(a) {
            m.sim.act.objid_hit = ObjId::NONE;
        }
    });
    tell(
        ctx,
        a,
        Aud::SelfSubject,
        pb::DuelStart {
            id_target: victim_char.0,
            flag: DUEL_WON,
        },
    );
    tell(
        ctx,
        v,
        Aud::SelfSubject,
        pb::DuelStart {
            id_target: attacker_char.0,
            flag: DUEL_LOST,
        },
    );
    for id in [a, v] {
        if let Some(m) = ctx.worlds.mover_mut(id) {
            m.sim.clear_dest_obj();
        }
    }
    s.combat.duel.untrack(v);
    s.combat.duel.untrack(a);
}
