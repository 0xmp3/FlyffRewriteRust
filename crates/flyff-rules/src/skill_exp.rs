//! Skill EXP: the skills that level up with use, before the skill points of v7 (`gameplay.game_version < 7`, the
//! v6 profile). Ported from the v5 source (2004-2005, the code of the January 2006 client's era); V15 has none of it.
//!
//! - **PXP** (`m_nExp2`): every EXP gain fills the PXP pool of the current level first, up to `expCharacter[level]`'s
//!   second column, and only the rest becomes EXP ([`fill_pxp`], v5 `CMover::AddExperience`,
//!   src:_Common/MoverParam.cpp:1306-1312). The pool is not emptied by a level-up. A Vagrant at 15 and a first job
//!   at 60 earn nothing, PXP included, until the job change (v5). A second job at 120 earns no EXP but its PXP still
//!   fills, so its skills keep levelling to their own maximum: a **developer decision** (the project owner,
//!   2026-12-02); v5 stopped the PXP at 120 too (`crate::progression::level_up_math`).
//! - **A use** (`CMover::IncSkillExp`, src:_Common/MoverParam.cpp:1141-1260; [`inc_skill_exp`]): nothing when the
//!   skill's EXP switch is off (`bStop == FALSE`), when PXP is below the level row's cost (`dwExp`; the skill still
//!   works) or when the skill is at its `dwExpertMax`. Otherwise the cost is taken from PXP and the row's
//!   `dwSkillExp` added to the skill (`__CONSTANT0401`, the `skillExpRate` factor, was off); at
//!   `expSkill[level + 1]` the skill goes up one level and its EXP restarts at 0. The cost is taken at this point
//!   because `__XPXP0303` (take it before the cast) was on the internal test server only.
//! - **No job-level cap.** The "two levels per job level" block of `IncSkillExp` is compiled out by
//!   `__11_MONTH_JOB_PRO`, which every build of this source defines (src:WORLDSERVER/versioncommon.h:153).
//! - **When.** A melee skill (`KT_SKILL`) gains at the start of its motion (src:_Common/MoverSkill.cpp:593), a magic
//!   skill at its first shot (src:_Common/MoverActEvent.cpp:1147, 1260); Resurrection never gains (`__NPP_050308`).
//! - **Levels.** A skill of the job is level 1 from the start; it can be used once the character level reaches
//!   its `dwReqDisLV` and the prerequisite skills their levels (the existing cast checks). There are no skill points.

/// The first version with skill points instead of skill EXP.
pub const V7: u32 = 7;

/// Skills level up with use (and PXP exists) in this version.
pub fn uses_skill_exp(game_version: u32) -> bool {
    game_version < V7
}

/// `m_nExp2 += n`, capped at `cap` (`expCharacter[level].nExp2`), the excess going to EXP: returns `(pxp, exp_gain)`.
pub fn fill_pxp(pxp: i64, cap: i64, n: i64) -> (i64, i64) {
    let pxp = pxp.saturating_add(n.max(0));
    if pxp >= cap {
        (cap.max(0), pxp - cap.max(0))
    } else {
        (pxp, 0)
    }
}

/// A skill slot as `IncSkillExp` sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillExpInput<'a> {
    /// `dwLevel`.
    pub level: u32,
    /// `dwExp` of the skill.
    pub exp: u32,
    /// `bStop`: the skill's EXP switch (TRUE = gaining, the original's inverted name).
    pub enabled: bool,
    /// `m_nExp2`.
    pub pxp: i64,
    /// `AddSkillProp.dwSkillExp` of the current level's row.
    pub gain: u32,
    /// `AddSkillProp.dwExp` of the current level's row: the PXP a gain costs.
    pub cost: u32,
    /// `ItemProp.dwExpertMax`.
    pub expert_max: u32,
    /// `expSkill`: the EXP that completes level `i - 1` (index 0 and 1 unused).
    pub table: &'a [u32],
}

/// What a use did to the skill.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkillExpOutcome {
    /// Nothing changed (switch off, not enough PXP, at the maximum).
    Unchanged,
    /// The level was above the maximum and is put back to it with 0 EXP (sent, no PXP taken).
    Clamped {
        /// The maximum.
        level: u32,
    },
    /// The skill gained.
    Gained {
        /// The level after the gain.
        level: u32,
        /// The skill's EXP after the gain (0 after a level-up).
        exp: u32,
        /// PXP after the cost.
        pxp: i64,
        /// The gain completed the level.
        level_up: bool,
    },
}

/// `CMover::IncSkillExp` without the mover (see the module docs).
pub fn inc_skill_exp(s: SkillExpInput<'_>) -> SkillExpOutcome {
    if !s.enabled || s.pxp < i64::from(s.cost) || s.level == s.expert_max {
        return SkillExpOutcome::Unchanged;
    }
    if s.level > s.expert_max {
        return SkillExpOutcome::Clamped {
            level: s.expert_max,
        };
    }
    let pxp = s.pxp - i64::from(s.cost);
    let exp = s.exp.saturating_add(s.gain);
    let next = usize::try_from(s.level.saturating_add(1))
        .ok()
        .and_then(|i| s.table.get(i).copied());
    match next {
        Some(need) if exp >= need => SkillExpOutcome::Gained {
            level: s.level + 1,
            exp: 0,
            pxp,
            level_up: true,
        },
        _ => SkillExpOutcome::Gained {
            level: s.level,
            exp,
            pxp,
            level_up: false,
        },
    }
}

/// The skill's EXP as a share of its level, in hundredths of a percent (the old skill window's gauge); 0 at the
/// maximum or without a table row.
pub fn exp_percent_x100(level: u32, exp: u32, table: &[u32]) -> u32 {
    let need = usize::try_from(level.saturating_add(1))
        .ok()
        .and_then(|i| table.get(i).copied())
        .unwrap_or(0);
    if need == 0 {
        return 0;
    }
    u32::try_from((u64::from(exp) * 10_000 / u64::from(need)).min(9_999)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The v6 `expSkill` block.
    const TABLE: [u32; 21] = [
        0, 0, 40, 100, 138, 194, 266, 346, 430, 856, 1016, 2064, 2272, 3210, 3470, 4690, 5010,
        6576, 6990, 9602, 12000,
    ];

    fn input(level: u32, exp: u32, pxp: i64) -> SkillExpInput<'static> {
        SkillExpInput {
            level,
            exp,
            enabled: true,
            pxp,
            gain: 4,
            cost: 1,
            expert_max: 10,
            table: &TABLE,
        }
    }

    #[test]
    fn pxp_fills_before_exp() {
        assert_eq!(fill_pxp(0, 12, 5), (5, 0));
        assert_eq!(fill_pxp(10, 12, 5), (12, 3));
        assert_eq!(fill_pxp(12, 12, 7), (12, 7));
    }

    #[test]
    fn a_use_costs_pxp_and_levels_up() {
        assert_eq!(
            inc_skill_exp(input(1, 0, 3)),
            SkillExpOutcome::Gained {
                level: 1,
                exp: 4,
                pxp: 2,
                level_up: false
            }
        );
        assert_eq!(
            inc_skill_exp(input(1, 36, 3)),
            SkillExpOutcome::Gained {
                level: 2,
                exp: 0,
                pxp: 2,
                level_up: true
            }
        );
    }

    #[test]
    fn no_gain_without_pxp_switch_or_room() {
        assert_eq!(inc_skill_exp(input(1, 0, 0)), SkillExpOutcome::Unchanged);
        assert_eq!(
            inc_skill_exp(SkillExpInput {
                enabled: false,
                ..input(1, 0, 9)
            }),
            SkillExpOutcome::Unchanged
        );
        assert_eq!(inc_skill_exp(input(10, 0, 9)), SkillExpOutcome::Unchanged);
        assert_eq!(
            inc_skill_exp(input(12, 0, 9)),
            SkillExpOutcome::Clamped { level: 10 }
        );
        // a free row (cost 0) gains with an empty pool
        assert!(matches!(
            inc_skill_exp(SkillExpInput {
                cost: 0,
                ..input(1, 0, 0)
            }),
            SkillExpOutcome::Gained { .. }
        ));
    }

    #[test]
    fn gauge() {
        assert_eq!(exp_percent_x100(1, 20, &TABLE), 5000);
        assert_eq!(exp_percent_x100(20, 5, &TABLE), 0);
    }
}
