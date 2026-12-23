//! ours: the EXP ceiling (#176), a level at which a character stops gaining EXP.
//!
//! What a ceiling of level `L` means:
//! * at level `L` or above the character gains nothing ([`gain`]);
//! * a gain that reaches `L` ends there with exactly 0 EXP inside `L`, whatever the EXP rate and however many levels
//!   it spans ([`land`]). The levels beyond `L` never happened: no points, no skill points, no hooks;
//! * so to let a character fill the bar of a level, the ceiling is the next one: 121 lets a master reach 99.99 % at
//!   level 120, [`MAX_CEILING`] (130) lets a hero fill level 129. The job's own cap stops it there.
//!
//! It cuts only the character's own bar. What the grant did on the way in counts the whole gain: rest points spent, an
//! angel's half, the PK propensity.
//!
//! Unlike the original's EXP stop (`/ExpUpStop`) it never touches anybody else's EXP: with that flag on the killer,
//! everyone who hit the monster gets nothing (`exp_share.rs`, `kill_members`).
//!
//! The level is `Progression::ours_exp_ceiling`: `None` unless `/expceiling` set it, never saved, so a login starts
//! without one. Without a ceiling both functions return their input unchanged.

use crate::mover::Mover;
use flyff_rules::consts::MAX_LEGEND_LEVEL;
use flyff_rules::progression::{LevelUpOutcome, ProgressState};

/// The highest ceiling: one above the last level of the game, so that the last one can still be filled.
pub const MAX_CEILING: i32 = MAX_LEGEND_LEVEL + 1;

/// The ceiling of `m`.
fn ceiling(m: &Mover) -> Option<i32> {
    m.player().and_then(|p| p.progression.ours_exp_ceiling)
}

/// What is left of a gain of `n` before anything is computed: 0 at or above the ceiling, else `n`.
pub fn gain(m: &Mover, n: i64) -> i64 {
    gain_at(ceiling(m), m.mv.level, n)
}

/// Takes back what the gain `o` did past the ceiling of `m` (`st`: the state after it).
pub fn land(m: &Mover, st: &mut ProgressState, o: LevelUpOutcome) -> LevelUpOutcome {
    land_at(ceiling(m), st, o)
}

fn gain_at(ceiling: Option<i32>, level: i32, n: i64) -> i64 {
    if ceiling.is_some_and(|top| level >= top) {
        0
    } else {
        n
    }
}

fn land_at(ceiling: Option<i32>, st: &mut ProgressState, mut o: LevelUpOutcome) -> LevelUpOutcome {
    let Some(top) = ceiling.filter(|&top| o.steps.iter().any(|s| s.level >= top)) else {
        return o;
    };
    // a regained level gave no points
    for step in o.steps.iter().filter(|s| s.level > top && !s.regained) {
        st.stat_points = st.stat_points.wrapping_sub(step.gp);
    }
    o.steps.retain(|s| s.level <= top);
    st.level = top;
    st.exp = 0;
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    use flyff_data::exp_table::ExpCharacterRow;
    use flyff_rules::data::RulesData;
    use flyff_rules::progression::{ExpInput, Tier, level_up_math};

    const PRO: Tier = Tier {
        base: false,
        expert: false,
        pro: true,
        master: false,
        hero: false,
    };
    const MASTER: Tier = Tier {
        pro: false,
        master: true,
        ..PRO
    };
    const HERO: Tier = Tier {
        pro: false,
        hero: true,
        ..PRO
    };

    /// Reaching level `l` costs `l * 100` and gives 2 points.
    fn table() -> RulesData {
        RulesData {
            exp_character: (0..=130)
                .map(|l| ExpCharacterRow {
                    exp1: l * 100,
                    lp_point: 2,
                    ..Default::default()
                })
                .collect(),
            ..RulesData::default()
        }
    }

    fn at(level: i32, exp: i64) -> ProgressState {
        ProgressState {
            level,
            exp,
            stat_points: 10,
            ..Default::default()
        }
    }

    /// One gain as `add_experience` runs it, at EXP rate `rate`.
    fn add(
        ceiling: Option<i32>,
        tier: Tier,
        mut st: ProgressState,
        n: i64,
        rate: f32,
    ) -> (ProgressState, LevelUpOutcome) {
        let n = gain_at(ceiling, st.level, n);
        let o = level_up_math(
            &table(),
            tier,
            &mut st,
            ExpInput {
                n,
                first_call: true,
                multiply: true,
                factor: rate,
                rest_bonus: &mut |_| 0,
                angel: None,
            },
        );
        let o = land_at(ceiling, &mut st, o);
        (st, o)
    }

    fn levels(o: &LevelUpOutcome) -> Vec<i32> {
        o.steps.iter().map(|s| s.level).collect()
    }

    #[test]
    fn no_ceiling_changes_nothing() {
        for n in [0, 1, 250, 100_000] {
            for rate in [1.0, 10.0, 1000.0] {
                let mut want = at(20, 50);
                let table = table();
                let input = ExpInput {
                    n,
                    first_call: true,
                    multiply: true,
                    factor: rate,
                    rest_bonus: &mut |_| 0,
                    angel: None,
                };
                let o = level_up_math(&table, PRO, &mut want, input);
                assert_eq!(add(None, PRO, at(20, 50), n, rate), (want, o));
            }
        }
    }

    #[test]
    fn below_the_ceiling_a_gain_is_whole() {
        for (n, rate) in [(2000, 1.0), (200, 10.0), (2, 1000.0)] {
            // 50 + 2000 is short of the 2100 that level 21 costs
            let (st, o) = add(Some(21), PRO, at(20, 50), n, rate);
            assert_eq!(st, at(20, 2050), "rate {rate}");
            assert!(!o.changed && o.steps.is_empty());
        }
        // and one that levels up, short of the ceiling
        let got = add(Some(22), PRO, at(20, 0), 2107, 1.0);
        assert_eq!(got, add(None, PRO, at(20, 0), 2107, 1.0));
        assert_eq!((got.0.level, got.0.exp), (21, 7));
    }

    #[test]
    fn a_gain_lands_on_the_ceiling() {
        // exactly, just past, and far past it
        for n in [2100 + 2200, 2100 + 2201, 1_000_000] {
            for rate in [1.0, 10.0, 1000.0] {
                let (st, o) = add(Some(22), PRO, at(20, 0), n, rate);
                assert_eq!((st.level, st.exp), (22, 0), "{n} at rate {rate}");
                assert_eq!(st.stat_points, 10 + 2 * 2, "{n} at rate {rate}");
                assert_eq!(levels(&o), [21, 22]);
                assert!(o.changed);
            }
        }
    }

    #[test]
    fn at_or_above_the_ceiling_nothing_is_gained() {
        for rate in [1.0, 10.0, 1000.0] {
            for level in [22, 25] {
                let (st, o) = add(Some(22), PRO, at(level, 30), 1_000_000, rate);
                assert_eq!(st, at(level, 30));
                assert!(!o.changed && o.steps.is_empty() && o.added == 0);
            }
        }
    }

    #[test]
    fn regained_levels_past_the_ceiling_cost_no_points() {
        let mut st = at(20, 0);
        st.death_level = 23;
        let (st, o) = add(Some(21), PRO, st, 1_000_000, 1.0);
        assert_eq!((st.level, st.exp, st.stat_points), (21, 0, 10));
        assert_eq!(levels(&o), [21]);
    }

    #[test]
    fn the_last_level_can_be_filled_with_the_ceiling_above_it() {
        for (tier, last) in [(PRO, 120), (MASTER, 120), (HERO, MAX_LEGEND_LEVEL)] {
            let full = i64::from(last + 1) * 100 - 1;
            let (st, _) = add(Some(last + 1), tier, at(last - 1, 0), 1_000_000, 1.0);
            assert_eq!((st.level, st.exp), (last, full));
            // the ceiling at that level leaves its bar empty
            let (st, _) = add(Some(last), tier, at(last - 1, 0), 1_000_000, 1.0);
            assert_eq!((st.level, st.exp), (last, 0));
        }
        assert_eq!(MAX_CEILING, MAX_LEGEND_LEVEL + 1);
    }

    #[test]
    fn a_master_gives_back_its_extra_point_too() {
        // 3 points a level: 2 and the master's own
        let (st, o) = add(Some(72), MASTER, at(70, 0), 1_000_000, 1.0);
        assert_eq!((st.level, st.exp, st.stat_points), (72, 0, 10 + 2 * 3));
        assert_eq!(levels(&o), [71, 72]);
    }
}
