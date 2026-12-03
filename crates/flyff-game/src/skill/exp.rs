//! Skill EXP: the skills that level up with use, before v7 (`gameplay.game_version < 7`, the v6 profile). The rule
//! is [`flyff_rules::skill_exp`]; this module applies it to a player and tells the client.
//!
//! * [`on_use`] is `CMover::IncSkillExp` (v5 `MoverParam.cpp:1141-1260`): a melee skill calls it when its motion
//!   starts ([`super::use_skill`]), a magic skill at its first shot ([`super::cast`]). A gain answers
//!   `SetSkillExp` (the client shows the level-up text when `level_up` is set); nothing is sent when nothing
//!   changed.
//! * [`unlock_levels`]: a skill of the job is level 1 from the start (v5 `CMover::InitProp`, `Mover.cpp:1064`, and
//!   `SetExpert` keep `dwLevel = 1`); called after a load and a job change, so the V15 fill (level 0 until points
//!   are spent) and characters made before the switch both end at level 1.

use crate::mover::Mover;
use crate::stats::StatsCore;
use crate::stats::out::Out;
use flyff_common::defs::skill::SI_ASS_HEAL_RESURRECTION;
use flyff_proto::pb;
use flyff_rules::skill_exp::{SkillExpInput, SkillExpOutcome, inc_skill_exp, uses_skill_exp};

/// The skill EXP rules apply in the configured version.
pub fn enabled(c: &StatsCore) -> bool {
    uses_skill_exp(c.cfg.game_version)
}

/// Every learned skill at level 0 becomes level 1 (skill EXP versions only); `true` when one changed.
pub fn unlock_levels(m: &mut Mover, c: &StatsCore) -> bool {
    enabled(c) && unlock(m)
}

/// [`unlock_levels`] without the version check (the load, which has no [`StatsCore`]).
pub fn unlock(m: &mut Mover) -> bool {
    let Some(p) = m.player_mut() else {
        return false;
    };
    let mut changed = false;
    for s in p.progression.job_skills.iter_mut() {
        if !s.is_empty() && s.level == 0 {
            s.level = 1;
            changed = true;
        }
    }
    changed
}

/// `IncSkillExp` for `skill` of the player `m` at its use (see the module docs). Resurrection gains only when the
/// dead player accepts: [`on_resurrection_accepted`].
pub fn on_use(m: &mut Mover, c: &StatsCore, skill: u32, out: &mut Out) {
    if skill == SI_ASS_HEAL_RESURRECTION {
        return;
    }
    gain(m, c, skill, out);
}

/// The caster's `IncSkillExp` for Resurrection when the dead player accepts it (v5 `DPSrvr.cpp:9374-9381`,
/// `OnResurrectionOK`; review part 3, P1). Without it Resurrection stays at level 1, and Circle Healing and
/// Prevention, which need it, can never be learned.
pub fn on_resurrection_accepted(m: &mut Mover, c: &StatsCore, out: &mut Out) {
    gain(m, c, SI_ASS_HEAL_RESURRECTION, out);
}

fn gain(m: &mut Mover, c: &StatsCore, skill: u32, out: &mut Out) {
    if !enabled(c) {
        return;
    }
    let Some(slot) = super::use_skill::slot_of(m, skill) else {
        return;
    };
    let Some(p) = m.player() else { return };
    let Some(js) = p.progression.job_skills.get(slot).copied() else {
        return;
    };
    let Some((prop, add)) = super::use_skill::props(c, skill, js.level) else {
        return;
    };
    let outcome = inc_skill_exp(SkillExpInput {
        level: js.level,
        exp: js.exp,
        enabled: true,
        pxp: p.progression.pxp,
        gain: add.skill_exp,
        cost: add.exp,
        expert_max: prop.expert_max,
        table: &c.data.exp.skill,
    });
    let Some(p) = m.player_mut() else { return };
    let pxp = p.progression.pxp;
    let Some(s) = p.progression.job_skills.get_mut(slot) else {
        return;
    };
    let (level_up, pxp) = match outcome {
        SkillExpOutcome::Unchanged => return,
        SkillExpOutcome::Clamped { level } => {
            s.level = level;
            s.exp = 0;
            (false, pxp)
        }
        SkillExpOutcome::Gained {
            level,
            exp,
            pxp,
            level_up,
        } => {
            s.level = level;
            s.exp = exp;
            (level_up, pxp)
        }
    };
    let (level, exp) = (s.level, s.exp);
    p.progression.pxp = pxp;
    out.to_self(pb::SetSkillExp {
        skill_id: skill,
        level,
        exp,
        pxp,
        level_up,
    });
}
