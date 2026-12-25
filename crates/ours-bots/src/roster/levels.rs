//! Start levels, and what a bot starts with: job, gear and penya for its class and level (#162, #179).

use super::classes::{self, Beside, FIRST_JOB_LEVEL, SECOND_JOB_LEVEL};
use crate::brain::kit;
use crate::types::{BotIndex, Class};
use flyff_common::defs::attribute::HD_TWO;
use flyff_common::defs::itemkind::{
    IK3_ARROW, IK3_AXE, IK3_BOOTS, IK3_BOW, IK3_GAUNTLET, IK3_HELMET, IK3_SHIELD, IK3_SUIT, IK3_SWD,
};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_rules::consts::NULL_ID;
use std::cmp::Reverse;

/// The highest level of the first version's bots, and of the start levels unless the settings say otherwise. How far a bot
/// grows from its start: [`super::bands::ceiling`].
pub const TOP_LEVEL: u32 = 14;

/// Arrows a bow user starts with.
const ARROWS: u32 = 1000;

/// The kinds of gear a bot starts with, one item of each line.
const SLOTS: [&[u32]; 5] = [
    // what a Vagrant fights with
    &[IK3_SWD, IK3_AXE],
    &[IK3_HELMET],
    &[IK3_SUIT],
    &[IK3_GAUNTLET],
    &[IK3_BOOTS],
];

/// What a new bot is given at its first login.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Start {
    /// Its level.
    pub level: u32,
    /// Its job (`JOB_*`): the Vagrant below [`FIRST_JOB_LEVEL`], from there on the first job of its class, and the second one
    /// from [`SECOND_JOB_LEVEL`] on.
    pub job: u32,
    /// Penya, once: a bot earns the rest by itself.
    pub penya: u32,
    /// Its gear in the order it is given: what stays in the bag, then the weapon (arrows need a bow in hand), then the
    /// rest. At most one piece per part of the body; a Blade's two weapons are two equal pieces.
    pub gear: Vec<Piece>,
    /// Its finished set, in the order it is given and put on ([`kit::kit`]). Empty: it has none, and wears [`Start::gear`].
    pub kit: Vec<kit::Piece>,
}

/// One item of a [`Start`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Piece {
    /// What (`ItemProp` id).
    pub item: u32,
    /// How many.
    pub count: u32,
    /// It is put on. Else it stays in the bag.
    pub worn: bool,
}

impl Start {
    /// The start at `level` of bot `index`, which is of `class` and `sex` (0 male, 1 female).
    pub fn of(data: &GameData, index: BotIndex, class: Class, sex: u8, level: u32) -> Self {
        Self {
            level,
            job: classes::grown_job(class, level),
            penya: penya(level),
            gear: class_gear(data, index, class, sex, level),
            kit: Vec::new(),
        }
    }

    /// The same with the finished set `kit` in the place of the gear. An empty one changes nothing.
    #[must_use]
    pub fn finished(mut self, kit: Vec<kit::Piece>) -> Self {
        if !kit.is_empty() {
            self.gear.clear();
            self.kit = kit;
        }
        self
    }
}

/// The penya a bot starts with at `level`.
pub fn penya(level: u32) -> u32 {
    level * level * 100
}

/// The level bot `index` starts at with the default settings, 1 to [`TOP_LEVEL`].
pub fn start_level(index: BotIndex) -> u32 {
    level_within(index, TOP_LEVEL)
}

/// The level bot `index` starts at when the levels are spread from 1 to `spread`: any `spread` bots in a row have all of
/// them, and a handful of bots is spread out too (of 14: 1, 6, 11, 2, 7 ...).
pub fn level_within(index: BotIndex, spread: u32) -> u32 {
    let spread = spread.max(1);
    let step = u64::from(step(spread));
    let at = u64::from(index.0 % spread) * step % u64::from(spread);
    1 + u32::try_from(at).unwrap_or(0)
}

/// [`level_within`], for levels from `lowest` to `highest`.
pub fn level_between(index: BotIndex, lowest: u32, highest: u32) -> u32 {
    let lowest = lowest.max(1);
    lowest - 1 + level_within(index, highest.saturating_sub(lowest) + 1)
}

/// How far the levels of two bots in a row are apart: near the golden section of `spread`, and without a common factor, so
/// that no level is left out.
fn step(spread: u32) -> u32 {
    let ideal = f64::from(spread) * 0.382;
    let off = |s: &u32| (f64::from(*s) - ideal).abs();
    (1..=spread)
        .filter(|s| gcd(*s, spread) == 1)
        .min_by(|a, b| off(a).total_cmp(&off(b)))
        .unwrap_or(1)
}

fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 { a } else { gcd(b, a % b) }
}

/// The gear of a [`Start`]. A kind that has nothing for the job and level is left out.
fn class_gear(data: &GameData, index: BotIndex, class: Class, sex: u8, level: u32) -> Vec<Piece> {
    let worn = |item| Piece {
        item,
        count: 1,
        worn: true,
    };
    if level < FIRST_JOB_LEVEL {
        return gear(data, level, sex).into_iter().map(worn).collect();
    }
    // a second job wears what its first one could, too
    let mut jobs = vec![JOB_VAGRANT, classes::first_job(class)];
    let arms = (level >= SECOND_JOB_LEVEL).then(|| classes::second_arms(class, index));
    if arms.is_some() {
        jobs.push(classes::second_job(class));
    }
    let best_held = |kind, two_handed| best(data, &[kind], &jobs, level, sex, two_handed);
    let best = |kind| best_held(kind, None);
    let kind = classes::weapon(class, index);
    let spare = classes::spare_weapon(class).and_then(best);
    let mut all: Vec<Piece> = spare
        .map(|p| Piece {
            worn: false,
            ..worn(p.id)
        })
        .into_iter()
        .collect();
    let weapon = best_held(kind, arms.map(|a| a.two_handed));
    all.extend(weapon.map(|p| worn(p.id)));
    if arms.is_some_and(|a| a.beside == Beside::Weapon) {
        all.extend(weapon.map(|p| worn(p.id)));
    }
    if kind == IK3_BOW {
        all.extend(best(IK3_ARROW).map(|p| Piece {
            count: ARROWS.min(p.pack_max),
            ..worn(p.id)
        }));
    }
    let shield = match arms {
        Some(a) => a.beside == Beside::Shield,
        None => classes::has_shield(class) && weapon.is_none_or(|w| w.handed != HD_TWO),
    };
    if shield {
        all.extend(best(IK3_SHIELD).map(|p| worn(p.id)));
    }
    let armour = [IK3_HELMET, IK3_SUIT, IK3_GAUNTLET, IK3_BOOTS];
    all.extend(armour.into_iter().filter_map(best).map(|p| worn(p.id)));
    all
}

/// The best Vagrant gear of `level` that the data marks for the shops: what a player of that level could have bought.
/// Quest rewards, event items and rare drops are not in it. A part that has nothing for the level is left out.
pub fn gear(data: &GameData, level: u32, sex: u8) -> Vec<u32> {
    SLOTS
        .iter()
        .filter_map(|kinds| best(data, kinds, &[JOB_VAGRANT], level, sex, None))
        .map(|p| p.id)
        .collect()
}

/// The best item of these kinds (`IK3_*`) for one of these `jobs` that somebody of `level` and `sex` can use and that the data
/// marks for the shops. A Vagrant's items are for every job (all shields are). `two_handed`: only what takes both hands
/// (`HD_TWO`), or only what does not; `None`: either.
fn best<'a>(
    data: &'a GameData,
    kinds: &[u32],
    jobs: &[u32],
    level: u32,
    sex: u8,
    two_handed: Option<bool>,
) -> Option<&'a ItemProp> {
    let fits = |p: &&ItemProp| {
        kinds.contains(&p.item_kind3)
            && jobs.contains(&p.item_job)
            && two_handed.is_none_or(|two| two == (p.handed == HD_TWO))
            && (p.item_sex == NULL_ID || p.item_sex == u32::from(sex))
            // an item without a level is a toy (a parasol, a bamboo stick)
            && p.limit_level1 != NULL_ID
            && p.limit_level1 <= level
            && p.shop_able == 1
    };
    // of two equally good ones the more common, then the first in the data
    data.items.values().filter(fits).max_by_key(|p| {
        (
            u64::from(p.ability_min) + u64::from(p.ability_max),
            Reverse(p.item_rare),
            Reverse(p.id),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_number_of_bots_is_spread_evenly_over_the_levels() {
        for spread in 1..=60 {
            let mut seen = vec![0u32; spread as usize + 1];
            for i in 0..300 {
                seen[level_within(BotIndex(i), spread) as usize] += 1;
                let (min, max) = (seen[1..].iter().min(), seen[1..].iter().max());
                // never two more on one level than on another
                assert!(max.unwrap() - min.unwrap() <= 1, "{} bots: {seen:?}", i + 1);
            }
            assert_eq!(seen[0], 0);
            // the last index does not overflow
            assert!((1..=spread).contains(&level_within(BotIndex(u32::MAX), spread)));
        }
    }

    #[test]
    fn a_handful_of_bots_is_spread_out_too() {
        let first = |spread| [0, 1, 2, 3, 4].map(|i| level_within(BotIndex(i), spread));
        // as the first version's bots
        assert_eq!(first(14), [1, 6, 11, 2, 7]);
        assert_eq!([0, 1, 2, 3, 4].map(|i| start_level(BotIndex(i))), first(14));
        assert_eq!(first(60), [1, 24, 47, 10, 33]);
        assert_eq!(first(1), [1; 5]);
        let between = |a, b| [0, 1, 2, 3, 4].map(|i| level_between(BotIndex(i), a, b));
        assert_eq!(between(1, 60), first(60));
        assert_eq!(between(21, 34), first(14).map(|l| l + 20));
        assert_eq!(between(60, 60), [60; 5]);
    }

    #[test]
    fn a_finished_set_takes_the_place_of_the_gear() {
        let sword = Piece {
            item: 1,
            count: 1,
            worn: true,
        };
        let start = Start {
            level: 70,
            job: 7,
            penya: 5,
            gear: vec![sword],
            kit: Vec::new(),
        };
        assert_eq!(start.clone().finished(Vec::new()), start);
        let ring = kit::Piece {
            item: 2,
            count: 1,
            finish: crate::types::Finish::plus(3),
            card: 0,
            part: Some(20),
        };
        let set = start.clone().finished(vec![ring]);
        assert_eq!((set.gear, set.kit), (Vec::new(), vec![ring]));
        assert_eq!((set.level, set.job, set.penya), (70, 7, 5));
    }

    #[test]
    fn the_penya_fits_the_level() {
        assert_eq!([1, 20, 40, 60].map(penya), [100, 40_000, 160_000, 360_000]);
    }
}
