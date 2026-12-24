//! Behaviour: spend stat points (#163).

use super::{Behaviour, Mind, SECOND};
use crate::roster::classes::{self, FIRST_JOB_LEVEL};
use crate::types::{Action, Actions, Class, End, Me, Personality, Stats, View};
use flyff_common::defs::job::JOB_VAGRANT;

/// The most points it clicks away at once.
const BURST: u32 = 10;
/// From one burst to the next, at least and at most.
const CLICK: (u64, u64) = (10, 40);
/// After points that were not taken.
const AGAIN: u64 = 5 * SECOND;
/// With so many points or more, stat or skill points, it starts no fight before they are spent: a bot that has just had its start,
/// or its job change, would fight like a beginner (#185). A new level brings fewer.
const MANY: u32 = 10;
/// But it waits no longer than this for that, whatever comes of it.
const PATIENCE: u64 = 10 * SECOND;
/// What every character starts with in each stat.
const START: u32 = 15;

/// See the module.
pub struct Points {
    personality: Personality,
    /// It spends some at this tick.
    at: Option<u64>,
    first: First,
}

/// Many points come before the first fight.
#[derive(Default)]
pub(super) struct First {
    /// It waits until this tick at the latest.
    until: Option<u64>,
}

impl First {
    /// Whether everything else waits now, with so many `points` unspent.
    pub fn waits(&mut self, points: u32, now: u64) -> bool {
        if points < MANY {
            self.until = None;
            return false;
        }
        now < *self.until.get_or_insert(now + PATIENCE)
    }
}

/// The share of each stat (STR, STA, DEX, INT) in all points.
type Build = [u32; 4];

/// What a bot spends its points on now. A Vagrant fights with a sword or an axe, whatever it is to become, so strength it
/// is; the job change gives the points back. From then on it is the build of its class. A noob spreads its points a
/// little. (The old bots' builds.)
fn build(personality: Personality, class: Class, me: &Me) -> Build {
    let noob = personality == Personality::Noob;
    // nobody is a Vagrant above the level of the job change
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
            first: First::default(),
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
        let first = self.first.waits(view.me.stat_points, now);
        if view.me.stat_points == 0 {
            return None;
        }
        let wait = || first.then(Actions::none);
        if view.pending.iter().any(pending) {
            return wait();
        }
        let at = *self.at.get_or_insert_with(|| now + mind.dice.ticks(CLICK));
        // clicking needs no hands: it walks on meanwhile
        if now < at {
            return wait();
        }
        self.at = None;
        // those of a start all at once: it is not to stand there for long
        let most = if first { u32::MAX } else { BURST };
        let n = view.me.stat_points.min(most);
        Some(Actions::one(Action::SpendPoints(share(
            build(self.personality, mind.class, &view.me),
            view.me.stats,
            n,
        ))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn stats(str: u32, sta: u32, dex: u32, int: u32) -> Stats {
        Stats { str, sta, dex, int }
    }

    /// What `n` points become for a bot whose level, job and stats these are.
    fn spend(p: Personality, class: Class, level: u32, job: u32, now: Stats, n: u32) -> Stats {
        let mut me = crate::brain::tests::view(0, &[]).me;
        (me.level, me.job) = (level, job);
        share(build(p, class, &me), now, n)
    }

    /// It does not go hunting with the points of a whole start in its hand, but for those of one level it does not stop. And it does
    /// not stand there for ever when nothing comes of them.
    #[test]
    fn many_points_are_spent_before_the_first_fight() {
        let shared = Arc::new(crate::brain::tests::shared());
        let mut bot = crate::brain::tests::hunter(&shared, 1);
        let mut v = crate::brain::tests::view(100, &[]);
        let wait = Some(Actions::none());
        let mut points = Points::new(Personality::Casual);
        v.me.stat_points = MANY - 1;
        assert_eq!(points.step(&v, &mut bot.mind), None);
        v.me.stat_points = 82;
        let mut points = Points::new(Personality::Casual);
        assert_eq!(points.step(&v, &mut bot.mind), wait);
        v.tick += CLICK.1;
        let spend = points.step(&v, &mut bot.mind).expect("it spends some");
        let [action] = spend.as_slice() else {
            panic!("{spend:?}")
        };
        let Action::SpendPoints(s) = action else {
            panic!("{action:?}")
        };
        assert_eq!(s.str + s.sta + s.dex + s.int, 82, "not all at once");
        v.pending = vec![*action];
        assert_eq!(points.step(&v, &mut bot.mind), wait);
        v.pending.clear();
        v.tick = 100 + PATIENCE - 1;
        assert!(points.step(&v, &mut bot.mind).is_some(), "too soon");
        // (now and then it tries again meanwhile)
        let goes_on = |_| {
            v.tick += 1;
            points.step(&v, &mut bot.mind).is_none()
        };
        assert!((0..CLICK.0).all(goes_on), "for ever");

        let mut skills = super::super::skills::Skills::default();
        v.me.skill_points = MANY - 1;
        assert_eq!(skills.step(&v, &mut bot.mind), None);
        v.me.skill_points = MANY;
        let mut skills = super::super::skills::Skills::default();
        assert_eq!(skills.step(&v, &mut bot.mind), wait);
        // there is nothing it could raise
        v.tick += 100 * CLICK.1;
        assert_eq!(skills.step(&v, &mut bot.mind), None, "for ever");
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
