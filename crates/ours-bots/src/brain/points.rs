//! Behaviour: spend stat points; and the last level's limit (#163).

use super::{Behaviour, Mind, SECOND};
use crate::roster::classes::{self, FIRST_JOB_LEVEL};
use crate::roster::levels::TOP_LEVEL;
use crate::types::{Action, Actions, Class, End, Me, Personality, Stats, View};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_data::GameData;

/// The most points it clicks away at once.
const BURST: u32 = 10;
/// From one burst to the next, at least and at most.
const CLICK: (u64, u64) = (10, 40);
/// After points that were not taken.
const AGAIN: u64 = 5 * SECOND;
/// What every character starts with in each stat.
const START: u32 = 15;

/// See the module.
pub struct Points {
    personality: Personality,
    /// It spends some at this tick.
    at: Option<u64>,
}

/// The share of each stat (STR, STA, DEX, INT) in all points.
type Build = [u32; 4];

/// What a bot spends its points on now. A Vagrant fights with a sword or an axe, whatever it is to become, so strength it
/// is; the job change gives the points back. From then on it is the build of its class. A noob spreads its points a
/// little. (The old bots' builds.)
fn build(personality: Personality, class: Class, me: &Me) -> Build {
    let noob = personality == Personality::Noob;
    // nobody is a Vagrant above the level of the job change. (The view does not show the job yet: #178)
    if me.job == JOB_VAGRANT && me.level <= FIRST_JOB_LEVEL {
        return if noob {
            [55, 20, 20, 5]
        } else {
            [100, 0, 0, 0]
        };
    }
    let build = classes::build(class);
    if noob {
        build.map(|share| share * 4 / 5 + 5)
    } else {
        build
    }
}

impl Points {
    /// For a bot that plays like this.
    pub fn new(personality: Personality) -> Self {
        Self {
            personality,
            at: None,
        }
    }
}

/// Where the next `n` points go: one by one to the stat that is furthest below its share.
fn share(build: Build, now: Stats, n: u32) -> Stats {
    let spent = |v: u32| v.saturating_sub(START);
    let mut spent = [now.str, now.sta, now.dex, now.int].map(spent);
    let before = spent;
    let whole = build.iter().sum::<u32>().max(1);
    for _ in 0..n {
        let total = spent.iter().sum::<u32>() + 1;
        let gap = |(s, share): (&u32, &u32)| {
            i64::from(*share) * i64::from(total) - i64::from(*s) * i64::from(whole)
        };
        // of equal ones the first
        let next = spent
            .iter()
            .zip(&build)
            .map(gap)
            .enumerate()
            .max_by_key(|(i, gap)| (*gap, std::cmp::Reverse(*i)))
            .map_or(0, |(i, _)| i);
        if let Some(s) = spent.get_mut(next) {
            *s += 1;
        }
    }
    let [str, sta, dex, int] = spent;
    let [a, b, c, d] = before;
    Stats {
        str: str - a,
        sta: sta - b,
        dex: dex - c,
        int: int - d,
    }
}

impl Behaviour for Points {
    fn name(&self) -> &'static str {
        "points"
    }

    fn step(&mut self, view: &View, mind: &mut Mind) -> Option<Actions> {
        let now = view.tick;
        for e in &view.ended {
            if let Action::SpendPoints(s) = e.action {
                if e.end == End::Done {
                    mind.tally.points += s.str + s.sta + s.dex + s.int;
                } else {
                    self.at = Some(now + AGAIN);
                }
            }
        }
        let pending = |a: &Action| matches!(a, Action::SpendPoints(_));
        if view.me.stat_points == 0 || view.pending.iter().any(pending) {
            return None;
        }
        let at = *self.at.get_or_insert_with(|| now + mind.dice.ticks(CLICK));
        // clicking needs no hands: it walks on meanwhile
        if now < at {
            return None;
        }
        self.at = None;
        let n = view.me.stat_points.min(BURST);
        Some(Actions::one(Action::SpendPoints(share(
            build(self.personality, mind.class, &view.me),
            view.me.stats,
            n,
        ))))
    }
}

/// The share of the last level's EXP at which monsters stop giving any. What is left has to be more than one kill gives.
const FULL: f32 = 0.9;

/// Keeps a bot at the last level: near the end of it, monsters give no EXP any more.
///
/// It works only on a server with `features.exp_stop` ([`crate::types::Me::exp_stopped`]).
#[derive(Default)]
pub struct Limit {
    /// The EXP and level at the last look, and the most that came at once.
    last: Option<(u32, i64)>,
    most: i64,
    /// It asks at this tick at the earliest.
    not_before: u64,
}

impl Limit {
    /// Whether the EXP has to be stopped for a bot at `level` with `exp` in it.
    fn is_full(&self, data: &GameData, level: u32, exp: i64) -> bool {
        if level != TOP_LEVEL {
            return level > TOP_LEVEL;
        }
        let row = usize::try_from(level + 1).ok();
        let Some(need) = row.and_then(|r| data.exp.character.get(r)).map(|r| r.exp1) else {
            return true;
        };
        // room for two more of the biggest kills: on a server with raised rates one can be a big part of a level. Before the
        // first one it does not know how big they are
        let room = if self.most == 0 {
            need / 2
        } else {
            2 * self.most
        };
        exp as f32 >= need as f32 * FULL || exp + room >= need
    }

    pub(super) fn step(&mut self, view: &View, data: &GameData) -> Option<Action> {
        let me = &view.me;
        if let Some((level, exp)) = self.last
            && level == me.level
        {
            self.most = self.most.max(me.exp - exp);
        }
        self.last = Some((me.level, me.exp));
        let stop = self.is_full(data, me.level, me.exp);
        // on: it stays on for the level, also when a death takes some EXP. Below the last level it has no business
        let wrong = if me.exp_stopped {
            me.level < TOP_LEVEL
        } else {
            stop
        };
        let pending = |a: &Action| matches!(a, Action::StopExp(_));
        if !wrong || view.tick < self.not_before || view.pending.iter().any(pending) {
            return None;
        }
        self.not_before = view.tick + SECOND;
        Some(Action::StopExp(stop))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(str: u32, sta: u32, dex: u32, int: u32) -> Stats {
        Stats { str, sta, dex, int }
    }

    /// What `n` points become for a bot whose level, job and stats these are.
    fn spend(p: Personality, class: Class, level: u32, job: u32, now: Stats, n: u32) -> Stats {
        let mut me = crate::brain::tests::view(0, &[]).me;
        (me.level, me.job) = (level, job);
        share(build(p, class, &me), now, n)
    }

    const FRESH: Stats = Stats {
        str: 15,
        sta: 15,
        dex: 15,
        int: 15,
    };

    #[test]
    fn a_vagrant_is_strong_whatever_it_is_to_become() {
        for class in Class::ALL {
            for level in [1, 14, 15] {
                let casual = spend(Personality::Casual, class, level, JOB_VAGRANT, FRESH, 10);
                assert_eq!(casual, stats(10, 0, 0, 0), "{class:?}");
                let noob = spend(Personality::Noob, class, level, JOB_VAGRANT, FRESH, 100);
                assert_eq!(noob, stats(55, 20, 20, 5), "{class:?}");
            }
        }
        // what is there already counts, and all points go somewhere
        let now = stats(70, 15, 15, 15);
        let more = spend(Personality::Noob, Class::Blade, 14, JOB_VAGRANT, now, 20);
        assert_eq!(more.str, 0, "{more:?}");
        assert_eq!(more.sta + more.dex + more.int, 20);
    }

    #[test]
    fn with_its_job_a_bot_follows_its_class() {
        let spent = |p, class| spend(p, class, 15, classes::first_job(class), FRESH, 100);
        assert_eq!(
            Class::ALL.map(|c| spent(Personality::Pro, c)),
            [
                stats(60, 20, 20, 0),
                stats(30, 60, 10, 0),
                stats(0, 20, 80, 0),
                stats(40, 20, 40, 0),
                stats(0, 20, 0, 80),
                stats(0, 40, 0, 60),
                stats(50, 30, 20, 0),
                stats(0, 30, 0, 70),
                stats(0, 0, 0, 100),
            ]
        );
        assert_eq!(
            spent(Personality::Noob, Class::Ringmaster),
            stats(5, 29, 5, 61)
        );
        // no Vagrant is above level 15, whatever the view says
        let high = |level| {
            spend(
                Personality::Pro,
                Class::Elementor,
                level,
                JOB_VAGRANT,
                FRESH,
                10,
            )
        };
        assert_eq!(high(16), stats(0, 4, 0, 6));
    }
}
