//! The karma trial ("시련", `RECOVERCHAO_MODE`) of the pre-v8 PK system (`gameplay.game_version < 8`; the rules are
//! [`flyff_rules::karma`]'s `trial_*`). Research: `Documents\Flyff\v6-research\karma-catalog.md` section 3.
//!
//! * **Offer** (client): after a revival, a player in a chaotic grade (-2000 and below) not in the trial is asked
//!   "You died as a criminal ... suffer the trial?"; yes sends [`pb::RecoverChaoModeReq`].
//! * **Begin** ([`on_recover_chao_mode`], v5 `OnRecoverChaoMode` + `SetRecoverMode`): the karma is noted (saved, unlike
//!   v5), `RECOVERCHAO_MODE` set, and `nStatLimitNum` of the four `SM_x_DOWN` timers (drawn without repeats) run for
//!   `dwStatLimitTime` hours of play (a developer decision, [`flyff_rules::karma::TRIAL_SECONDS_PER_UNIT`]).
//! * **While it runs**: each running timer cuts its stat by the current grade's `nStatLimitRate` % (the stat getters,
//!   `stats::env::trial_stat_cut`), and the player attacks as a semi-chaotic (`GetPKCase`).
//! * **End** ([`on_down_expired`], v5 `SubSMMode`): when the last timer runs out, the mode is cleared and the karma
//!   rises by the starting grade's `nKarmaRecoverNum` (+2000 / +4000 / +6000), with `TID_PK_PUNISH_END1`.
//!
//! FIXes against v5: the request is refused for a semi-chaotic (v5 set the mode, gave no timer, so it never ended) and
//! while a trial runs (v5 re-rolled it); the starting karma survives a relog (v5 lost it: +0 at the end).
//! `gameplay.karma_trial = false` switches it off: no offer, the request is refused, and a trial that still runs ends
//! silently at the next login, without the karma ([`drop_at_join`]).
//! Not ported: the item effect of the first debuff (`DoUseItemVirtual(.., TRUE)`).

use crate::combat::state::is_die;
use crate::ctx::{GameCtx, PlayerRef, Services};
use crate::mover::Mover;
use crate::stats::env::{StatsCore, refresh_sim_params, sm_active};
use crate::stats::modes::{clear_mode_bits, set_mode_bits};
use crate::stats::out::Out;
use crate::stats::pool::{send_pools_absolute, set_fp_silent, set_hp_silent, set_mp_silent};
use flyff_common::defs::text::TID_PK_PUNISH_END1;
use flyff_db::audit::ev;
use flyff_rules::combat::x_random;
use flyff_rules::consts::{RECOVERCHAO_MODE, SM_DEX_DOWN, SM_INT_DOWN, SM_STA_DOWN, SM_STR_DOWN};
use flyff_rules::karma::{trial_end_karma, trial_may_begin, trial_terms};
use serde_json::json;

/// The trial's timers, in the order of v5's item list (`II_SYS_SYS_VIR_PENALTYSTR / STA / DEX / INT`).
pub const DOWN: [usize; 4] = [SM_STR_DOWN, SM_STA_DOWN, SM_DEX_DOWN, SM_INT_DOWN];

/// `IsMode(RECOVERCHAO_MODE)`.
pub fn in_trial(m: &Mover) -> bool {
    m.mv.mode & RECOVERCHAO_MODE != 0
}

/// The stats changed by a cut that began or ended: the sim parameters, the pools clamped to the new maxima, and the
/// three pools sent (PL-083). The client works the stats out itself from the mode, the timers and the karma.
fn stats_after_cut(m: &mut Mover, c: &StatsCore, out: &mut Out) {
    refresh_sim_params(m, c);
    let (hp, mp, fp) = (m.mv.hp, m.mv.mp, m.mv.fp);
    set_hp_silent(m, c, hp);
    set_mp_silent(m, c, mp);
    set_fp_silent(m, c, fp);
    send_pools_absolute(m, c, out);
}

/// `gameplay.karma_trial` is off: a loaded player leaves a trial it was in (mode, timers, noted karma), before the spawn
/// and without a message. The karma stays.
pub fn drop_at_join(m: &mut Mover) {
    if !in_trial(m) {
        return;
    }
    m.mv.mode &= !RECOVERCHAO_MODE;
    if let Some(p) = m.player_mut() {
        p.pk.trial_karma = 0;
        for sm in DOWN {
            if let Some(t) = p.sm.timers.get_mut(sm) {
                *t = 0;
            }
        }
    }
}

/// `RecoverChaoModeReq`: the player accepts the trial (see the module notes). Anything not allowed is ignored.
pub fn on_recover_chao_mode(svc: &mut Services, ctx: &mut GameCtx<'_>, who: PlayerRef) {
    let core = svc.stats.handle();
    if !flyff_rules::early::before_v8(core.cfg.game_version) || !ctx.cfg.rules.gameplay.karma_trial
    {
        return;
    }
    let now = ctx.clock.unix_ms.to_unix_time().0;
    let Some(m) = ctx.worlds.player(who.0) else {
        return;
    };
    let world = m.core.world;
    let karma = m.player().map_or(0, |p| p.pk.karma);
    if is_die(m) || !trial_may_begin(&core.data.karma, karma, in_trial(m)) {
        return;
    }
    let Some((n, rate, secs)) = trial_terms(&core.data.karma, karma) else {
        return;
    };
    // `xRandom(0, size)` and `RemoveAt`: n of the four, no repeats
    let mut pool: Vec<usize> = DOWN.to_vec();
    let mut picked = Vec::with_capacity(n);
    for _ in 0..n.min(pool.len()) {
        let i = (x_random(ctx.rng.world(world), pool.len() as u32) as usize).min(pool.len() - 1);
        picked.push(pool.remove(i));
    }
    let mut out = Out::new();
    if let Some(m) = ctx.worlds.player_mut(who.0) {
        if let Some(p) = m.player_mut() {
            p.pk.trial_karma = karma;
        }
        set_mode_bits(m, &core, RECOVERCHAO_MODE, &mut out);
        for sm in &picked {
            crate::stats::sm::set(m, *sm, secs, now, &mut out);
        }
        stats_after_cut(m, &core, &mut out);
    }
    out.flush(ctx, who.0);
    crate::audit::emit_for(
        ctx,
        who,
        ev::CHAR_PK,
        json!({ "kind": "trial_begin", "karma": karma, "stats": picked, "rate": rate, "seconds": secs }),
    );
}

/// A `SM_x_DOWN` timer ran out (`SubSMMode`): the stats follow, and when none of the four runs any more the trial ends
/// (mode cleared, the starting grade's karma given, `TID_PK_PUNISH_END1`). Called from the SM expiry, whatever the
/// version (a timer only runs in a trial).
pub fn on_down_expired(m: &mut Mover, c: &StatsCore, out: &mut Out) {
    stats_after_cut(m, c, out);
    if !in_trial(m) || DOWN.iter().any(|sm| sm_active(m, *sm)) {
        return;
    }
    let Some(p) = m.player_mut() else { return };
    let started = std::mem::take(&mut p.pk.trial_karma);
    let karma = p.pk.karma;
    clear_mode_bits(m, c, RECOVERCHAO_MODE, out);
    let end = trial_end_karma(&c.data.karma, karma, started);
    super::karma::set_karma(m, end, out);
    out.to_self(crate::chat::ingress::notice::defined_text(
        TID_PK_PUNISH_END1,
        Vec::new(),
    ));
    // the karma changed the grade: the cut (now none) and the recovery follow
    stats_after_cut(m, c, out);
}
