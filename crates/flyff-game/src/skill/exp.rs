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
use flyff_rules::skill_exp::{SkillExpInput, SkillExpOutcome, inc_skill_exp};

/// The skill EXP rules apply: the v6 switch `gameplay.v6_skill_exp`, or a version before 7 (`flyff_rules::v6`).
pub fn enabled(c: &StatsCore) -> bool {
    c.cfg.v6.skill_exp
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

/// Raises `skill` of player `m` to at least `level` (the playerbots' practised support skills, a fork addition, session 48): within
/// the skill's `dwExpertMax`, only for a skill the character has and whose `dwReqDisLV` its level reaches; EXP 0, no level-up text
/// (`SetSkillExp`). A 2006 Assist levelled Heal and its buffs by casting them on itself; a bot casts them only when needed and
/// does not play at all out of every player's sight, so its Heal stayed at the level the prerequisites asked (3 in every
/// Ringmaster of the user's world, 61-70). `true` when it rose.
pub fn raise_to_floor(m: &mut Mover, c: &StatsCore, skill: u32, level: u32, out: &mut Out) -> bool {
    use flyff_rules::consts::NULL_ID;
    let char_level = u32::try_from(m.mv.level).unwrap_or(0);
    let Some(prop) = c.data.skill(skill) else {
        return false;
    };
    if prop.req_dis_lv != NULL_ID && prop.req_dis_lv > char_level {
        return false;
    }
    let to = level.min(prop.expert_max.max(1));
    let Some(slot) = super::use_skill::slot_of(m, skill) else {
        return false;
    };
    let Some(p) = m.player_mut() else {
        return false;
    };
    let pxp = p.progression.pxp;
    let Some(s) = p.progression.job_skills.get_mut(slot) else {
        return false;
    };
    if s.level >= to {
        return false;
    }
    s.level = to;
    s.exp = 0;
    out.to_self(pb::SetSkillExp {
        skill_id: skill,
        level: to,
        exp: 0,
        pxp,
        level_up: false,
    });
    true
}

/// The playerbots' skills (a fork addition; the user, 2026-12-06: "they should unlock skills automatically ... we just grant them
/// the skills on level"): every skill of the character's jobs that its level allows (`req_dis_lv`) gets its prerequisites
/// (`re_skill1/2` at `re_skill_level1/2`, capped at their `expert_max`) raised to the level they need, so nothing is locked behind a
/// skill a bot would have to level by hand. Nothing else rises; use still levels them from there. Each change answers
/// `SetSkillExp` (EXP 0, no level-up text). Returns how many skills rose. Only the admin edit `unlock_skills` calls it.
pub fn unlock_for_level(m: &mut Mover, c: &StatsCore, out: &mut Out) -> u32 {
    use flyff_rules::consts::NULL_ID;
    let char_level = u32::try_from(m.mv.level).unwrap_or(0);
    let Some(p) = m.player() else { return 0 };
    let mut need: Vec<(u32, u32)> = Vec::new();
    for s in p.progression.job_skills.iter().filter(|s| !s.is_empty()) {
        let Some(prop) = c.data.skill(s.skill_id) else {
            continue;
        };
        if prop.req_dis_lv != NULL_ID && prop.req_dis_lv > char_level {
            continue;
        }
        for (pre, lv) in [
            (prop.re_skill1, prop.re_skill_level1),
            (prop.re_skill2, prop.re_skill_level2),
        ] {
            if pre != NULL_ID && lv != NULL_ID && lv > 0 {
                need.push((pre, lv));
            }
        }
    }
    let pxp = p.progression.pxp;
    let mut rose = 0;
    for (pre, lv) in need {
        let max = c.data.skill(pre).map_or(lv, |pp| pp.expert_max.max(1));
        let Some(slot) = super::use_skill::slot_of(m, pre) else {
            continue;
        };
        let Some(s) = m
            .player_mut()
            .and_then(|p| p.progression.job_skills.get_mut(slot))
        else {
            continue;
        };
        let to = lv.min(max);
        if s.level >= to {
            continue;
        }
        s.level = to;
        s.exp = 0;
        rose += 1;
        out.to_self(pb::SetSkillExp {
            skill_id: pre,
            level: to,
            exp: 0,
            pxp,
            level_up: false,
        });
    }
    rose
}
