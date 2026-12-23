//! Behaviour: spend stat points; and the last level's limit (#163).

use super::{Behaviour, Mind, SECOND};
use crate::roster::levels::TOP_LEVEL;
use crate::types::{Action, Actions, End, Personality, Stats, View};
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
    /// The share of each stat (STR, STA, DEX, INT).
    build: [u32; 4],
    /// It spends some at this tick.
    at: Option<u64>,
}

impl Points {
    /// A Vagrant fights with a sword or an axe, so strength it is; a noob spreads its points. (The old bots' builds.)
    pub fn new(p: Personality) -> Self {
        let build = match p {
            Personality::Noob => [55, 20, 20, 5],
            Personality::Casual | Personality::Pro => [100, 0, 0, 0],
        };
        Self { build, at: None }
    }

    /// Where the next `n` points go: one by one to the stat that is furthest below its share.
    fn share(&self, now: Stats, n: u32) -> Stats {
        let spent = |v: u32| v.saturating_sub(START);
        let mut spent = [now.str, now.sta, now.dex, now.int].map(spent);
        let before = spent;
        let whole = self.build.iter().sum::<u32>().max(1);
        for _ in 0..n {
            let total = spent.iter().sum::<u32>() + 1;
            let gap = |(s, share): (&u32, &u32)| {
                i64::from(*share) * i64::from(total) - i64::from(*s) * i64::from(whole)
            };
            // of equal ones the first
            let next = spent
                .iter()
                .zip(&self.build)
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
        Some(Actions::one(Action::SpendPoints(
            self.share(view.me.stats, n),
        )))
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

    #[test]
    fn a_build_gets_its_shares() {
        let fresh = stats(15, 15, 15, 15);
        let casual = Points::new(Personality::Casual);
        assert_eq!(casual.share(fresh, 10), stats(10, 0, 0, 0));
        let noob = Points::new(Personality::Noob);
        assert_eq!(noob.share(fresh, 100), stats(55, 20, 20, 5));
        // what is there already counts, and all points go somewhere
        let more = noob.share(stats(70, 15, 15, 15), 20);
        assert_eq!(more.str, 0, "{more:?}");
        assert_eq!(more.sta + more.dex + more.int, 20);
    }
}
