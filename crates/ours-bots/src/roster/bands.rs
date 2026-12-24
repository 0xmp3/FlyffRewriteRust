//! Home grounds, level bands and the time away (#181).
//!
//! **Why.** A fixed number of bots only grows older: after a day nobody would be left at the low levels. So a bot has a
//! home level, the one it started at, and gains no EXP from [`ceiling`] on. It lives on a hunting ground that fits its
//! level, and while nobody is near it, it is logged out there. So a player meets every level, each where it belongs.
//!
//! The rules are those of our own old bots. No retail rule.

use crate::brain::Habits;
use crate::types::{BotIndex, Ground, Personality, Place};
use crate::world::grounds::Grounds;
use flyff_common::defs::world::WI_WORLD_MADRIGAL;
use flyff_data::GameData;
use flyff_game::stats::ours_ceiling::MAX_CEILING;
use serde::{Deserialize, Serialize};
use std::cmp::Reverse;

/// A home ground is at most this many levels away from its bot's.
pub const HOME_LEVELS: u32 = 3;
/// No bot lives with monsters above this level. Madrigal has some of 121 to 126, for masters and heroes: nobody has tried whether
/// a bot finds its way there.
pub const HOME_TOP: u32 = 119;
/// The longest time away that gives EXP, in ticks: two hours.
pub const AWAY_MOST: u64 = 2 * HOUR;

const HOUR: u64 = 3600 * flyff_common::Tick::PER_SECOND;
/// Kills in an hour away: one every 10 seconds (measured with the old bots) for 60 % of the time. The rest is resting,
/// walking and dying.
const KILLS_AN_HOUR: f64 = 360.0 * 0.6;
/// A ground's entry is found again within this many metres: it went through a file.
const SAME_M: f32 = 1.0;

/// Where a bot lives. Remembered in the bots' file.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Home {
    /// Its home level: for good.
    pub level: u32,
    /// Its home ground; `None`: none had room for it.
    pub ground: Option<Spot>,
}

/// A ground as it is remembered: its number is only good until the server stops.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    /// [`Ground::monster`].
    pub monster: u32,
    /// [`Ground::entry`].
    pub entry: Place,
}

impl Spot {
    /// Ground `g`.
    pub fn of(g: &Ground) -> Self {
        Self {
            monster: g.monster,
            entry: g.entry,
        }
    }

    fn is(&self, g: &Ground) -> bool {
        self.monster == g.monster && near(self.entry, g.entry)
    }
}

fn near(a: Place, b: Place) -> bool {
    a.distance(b).is_some_and(|d| d < SAME_M)
}

/// The ground with this entry; of several that of the monster nearest to `level`.
pub fn ground_at(grounds: &Grounds, entry: Place, level: u32) -> Option<usize> {
    let all = grounds.list().iter().enumerate();
    all.filter(|(_, g)| near(g.entry, entry))
        .min_by_key(|(_, g)| g.level.abs_diff(level))
        .map(|(i, _)| i)
}

// ---- the band ----

/// The home level of a bot that has none yet. A bot that has not begun: where it starts. One of an older version may have
/// grown since its start: as long as that is within the band, the start is its home.
pub fn home_level(new: bool, start: u32, level: u32, band: u32) -> u32 {
    if new || (start..=start + band).contains(&level) {
        start
    } else {
        level
    }
}

/// The level at whose start a bot of this home level stops; `None`: never, the band is 0.
pub fn ceiling(home: u32, band: u32) -> Option<u32> {
    let most = MAX_CEILING.unsigned_abs();
    (band > 0).then(|| (home + band).clamp(1, most))
}

// ---- the homes ----

/// Which bot lives on which ground. A bot goes by its place in the host's list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Homes {
    of: Vec<Option<usize>>,
}

impl Homes {
    /// For this many bots, all without a home.
    pub fn new(bots: usize) -> Self {
        Self {
            of: vec![None; bots],
        }
    }

    /// The home ground of `bot`.
    pub fn ground(&self, bot: usize) -> Option<usize> {
        self.of.get(bot).copied().flatten()
    }

    /// The bots that live on ground `i`, without `bot`.
    fn others(&self, i: usize, bot: usize) -> u32 {
        let there = |(b, at): (usize, &Option<usize>)| b != bot && *at == Some(i);
        let n = self.of.iter().enumerate().filter(|b| there(*b)).count();
        u32::try_from(n).unwrap_or(u32::MAX)
    }

    fn put(&mut self, bot: usize, ground: Option<usize>) {
        if let Some(at) = self.of.get_mut(bot) {
            *at = ground;
        }
    }

    /// Gives `bot` the ground it is remembered on, if the data still has it and it has room.
    pub fn restore(&mut self, grounds: &Grounds, bot: usize, spot: Spot) {
        let i = grounds.list().iter().position(|g| spot.is(g));
        let room = i.filter(|i| {
            let g = grounds.get(*i);
            g.is_some_and(|g| self.others(*i, bot) < g.room)
        });
        self.put(bot, room);
    }

    /// Sees to it that `bot`, now of `level`, has a ground that fits, and returns it. It keeps the one it has while that
    /// [`suits`] it. Else it moves to the best one with room, at most [`HOME_LEVELS`] levels away; `None`: there is none.
    pub fn settle(
        &mut self,
        grounds: &Grounds,
        bot: usize,
        (index, how): (BotIndex, Personality),
        level: u32,
    ) -> Option<usize> {
        let habits = Habits::of(how);
        let now = self.ground(bot);
        let stays = now.and_then(|i| grounds.get(i));
        if stays.is_some_and(|g| suits(g, level, &habits)) {
            return now;
        }
        let mut lives = vec![0u32; grounds.list().len()];
        for (_, i) in self.of.iter().enumerate().filter(|(b, _)| *b != bot) {
            if let Some(n) = i.and_then(|i| lives.get_mut(i)) {
                *n += 1;
            }
        }
        let likes = level.saturating_add_signed(habits.likes).max(1);
        let best = grounds
            .list()
            .iter()
            .zip(lives)
            .enumerate()
            // Madrigal only: a bot knows no way back to another world after it died
            .filter(|(_, (g, n))| {
                g.area.world.0 == WI_WORLD_MADRIGAL
                    && g.level <= HOME_TOP
                    && g.level.abs_diff(level) <= HOME_LEVELS
                    && *n < g.room
            })
            .min_by_key(|(i, (g, n))| {
                (
                    !suits(g, level, &habits),
                    g.level.abs_diff(likes),
                    // the emptiest: so they spread over the world
                    Reverse(g.room - n),
                    mix(index, *i),
                )
            })
            .map(|(i, _)| i);
        self.put(bot, best);
        best
    }
}

/// A bot of `level` hunts on this ground by itself: it does not walk off to a better one at once. What it takes is cut at [`HOME_TOP`] at
/// both ends: a Pro of 120, who takes 120 and more, would have no ground else, and get another home at every login.
fn suits(g: &Ground, level: u32, habits: &Habits) -> bool {
    let (from, to) = habits.takes(level).into_inner();
    (from.min(HOME_TOP)..=to.min(HOME_TOP)).contains(&g.level)
        && g.level.abs_diff(level) <= HOME_LEVELS
        && (habits.bold || !g.aggressive || g.level <= level)
}

/// Another order of the grounds for each bot, always the same.
fn mix(index: BotIndex, ground: usize) -> u64 {
    let z = u64::from(index.0) << 32 ^ ground as u64;
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

// ---- the time away ----

/// What a bot gains while it is logged out: as if it had hunted, without the server's EXP rates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Away {
    /// EXP an hour, by level.
    an_hour: Vec<f64>,
    /// EXP from a level to the next, by level.
    need: Vec<i64>,
}

/// How far a bot is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    /// Its level.
    pub level: u32,
    /// The EXP inside it.
    pub exp: i64,
}

impl Away {
    /// By the monsters of `grounds` within a level of the bot's.
    pub fn new(data: &GameData, grounds: &Grounds) -> Self {
        let need: Vec<i64> = data.exp.character.iter().skip(1).map(|r| r.exp1).collect();
        let mut last = 0.0;
        let an_hour = (0..need.len())
            .map(|level| {
                let near = grounds
                    .list()
                    .iter()
                    .filter(|g| (g.level as usize).abs_diff(level) <= 1)
                    .filter_map(|g| data.mover(g.monster))
                    .map(|m| m.exp_value.max(0) as f64);
                let (n, sum) = near.fold((0.0, 0.0), |(n, sum), e| (n + 1.0, sum + e));
                if n > 0.0 {
                    last = sum / n;
                }
                last * KILLS_AN_HOUR
            })
            .collect();
        Self { an_hour, need }
    }

    /// Where a bot gets to in `ticks` (at most [`AWAY_MOST`]), and the EXP for `/giveexp`. It stops at the start of level
    /// `stop`, as the server does.
    pub fn gain(&self, from: Progress, ticks: u64, stop: Option<u32>) -> (Progress, i64) {
        let mut at = from;
        let mut gain = 0;
        let mut hours = ticks.min(AWAY_MOST) as f64 / HOUR as f64;
        while stop.is_none_or(|s| at.level < s) {
            let row = at.level as usize;
            let (Some(an_hour), Some(need)) = (self.an_hour.get(row), self.need.get(row)) else {
                break;
            };
            let left = (need - at.exp).max(0);
            let all = an_hour * hours;
            if all < left as f64 || *an_hour <= 0.0 {
                let more = all as i64;
                at.exp += more;
                gain += more;
                break;
            }
            hours -= left as f64 / an_hour;
            gain += left;
            at = Progress {
                level: at.level + 1,
                exp: 0,
            };
        }
        (at, gain)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// The same EXP an hour and for each level, up to level 60.
    pub fn flat(an_hour: f64, need: i64) -> Away {
        Away {
            an_hour: vec![an_hour; 61],
            need: vec![need; 61],
        }
    }

    #[test]
    fn a_home_level_is_where_the_bot_started() {
        // a new one, whatever its character is now
        assert_eq!(home_level(true, 6, 1, 3), 6);
        // one of an older version: grown within the band, or beyond it
        assert_eq!([6, 7, 9].map(|now| home_level(false, 6, now, 3)), [6; 3]);
        assert_eq!(
            [5, 10, 40].map(|now| home_level(false, 6, now, 3)),
            [5, 10, 40]
        );
    }

    #[test]
    fn the_ceiling_is_the_band_above_the_home_level() {
        assert_eq!(ceiling(6, 3), Some(9));
        assert_eq!(ceiling(6, 0), None);
        // the server takes no higher one
        assert_eq!(ceiling(60, 120), Some(130));
    }

    /// 3,600 EXP an hour at level 1, twice that at 2 and 3; 1,000 EXP to level 2, 10,000 to each next one.
    fn away() -> Away {
        Away {
            an_hour: vec![0.0, 3600.0, 7200.0, 7200.0],
            need: vec![0, 1000, 10_000, 10_000],
        }
    }

    fn at(level: u32, exp: i64) -> Progress {
        Progress { level, exp }
    }

    #[test]
    fn the_time_away_climbs_the_levels() {
        let gain = |from, ticks| away().gain(from, ticks, None);
        assert_eq!(gain(at(1, 0), 0), (at(1, 0), 0));
        assert_eq!(gain(at(1, 0), HOUR / 6), (at(1, 600), 600));
        // what is in the level already counts for the next one, and is not given again
        assert_eq!(gain(at(1, 900), HOUR / 36), (at(2, 0), 100));
        // the rest of the hour is worth level 2's EXP: 2,600 s of 3,600
        assert_eq!(gain(at(1, 0), HOUR), (at(2, 5200), 6200));
        // where the data ends
        assert_eq!(gain(at(4, 5), HOUR), (at(4, 5), 0));
    }

    #[test]
    fn it_counts_for_two_hours_at_most() {
        let two = away().gain(at(2, 0), 2 * HOUR, None);
        assert_eq!(two.0.level, 3);
        assert_eq!(away().gain(at(2, 0), 50 * HOUR, None), two);
        assert_ne!(away().gain(at(2, 0), 2 * HOUR - 100, None), two);
    }

    #[test]
    fn it_stops_at_the_ceiling() {
        let gain = |from| away().gain(from, 2 * HOUR, Some(2));
        assert_eq!(gain(at(1, 300)), (at(2, 0), 700));
        assert_eq!(gain(at(2, 0)), (at(2, 0), 0));
        // above it: a bot whose band was made narrower
        assert_eq!(gain(at(3, 50)), (at(3, 50), 0));
    }
}
