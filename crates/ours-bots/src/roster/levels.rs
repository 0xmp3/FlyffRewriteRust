//! Start levels, and the starting gear of a level (#162).

use crate::types::BotIndex;
use flyff_common::defs::itemkind::{
    IK3_AXE, IK3_BOOTS, IK3_GAUNTLET, IK3_HELMET, IK3_SUIT, IK3_SWD,
};
use flyff_common::defs::job::JOB_VAGRANT;
use flyff_data::GameData;
use flyff_data::props::item::ItemProp;
use flyff_rules::consts::NULL_ID;
use std::cmp::Reverse;

/// The highest level of the first version's bots; the lowest is 1.
pub const TOP_LEVEL: u32 = 14;

/// Walks through the levels in steps that share no factor with [`TOP_LEVEL`]: any 14 bots in a row have all 14 levels,
/// and a handful of bots is spread out too (1, 6, 11, 2, 7 ...).
const STEP: u32 = 5;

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
    /// What it wears (`ItemProp` ids), at most one item per part, the weapon first.
    pub gear: Vec<u32>,
}

impl Start {
    /// The start of bot `index`, a Vagrant of `sex` (0 male, 1 female).
    pub fn of(data: &GameData, index: BotIndex, sex: u8) -> Self {
        let level = start_level(index);
        Self {
            level,
            gear: gear(data, level, sex),
        }
    }
}

/// The level bot `index` starts at, 1 to [`TOP_LEVEL`].
pub fn start_level(index: BotIndex) -> u32 {
    1 + (index.0 % TOP_LEVEL) * STEP % TOP_LEVEL
}

/// The best Vagrant gear of `level` that the data marks for the shops: what a player of that level could have bought.
/// Quest rewards, event items and rare drops are not in it. A part that has nothing for the level is left out.
pub fn gear(data: &GameData, level: u32, sex: u8) -> Vec<u32> {
    let fits = |p: &ItemProp| {
        p.item_job == JOB_VAGRANT
            && (p.item_sex == NULL_ID || p.item_sex == u32::from(sex))
            // an item without a level is a toy (a parasol, a bamboo stick)
            && p.limit_level1 != NULL_ID
            && p.limit_level1 <= level
            && p.shop_able == 1
    };
    SLOTS
        .iter()
        .filter_map(|kinds| {
            data.items
                .values()
                .filter(|p| kinds.contains(&p.item_kind3) && fits(p))
                // of two equally good ones the more common, then the first in the data
                .max_by_key(|p| {
                    (
                        u64::from(p.ability_min) + u64::from(p.ability_max),
                        Reverse(p.item_rare),
                        Reverse(p.id),
                    )
                })
                .map(|p| p.id)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_number_of_bots_is_spread_evenly_over_1_to_14() {
        let mut seen = [0u32; 15];
        for i in 0..300 {
            seen[start_level(BotIndex(i)) as usize] += 1;
            let (min, max) = (seen[1..].iter().min(), seen[1..].iter().max());
            // never two more on one level than on another
            assert!(max.unwrap() - min.unwrap() <= 1, "{} bots: {seen:?}", i + 1);
        }
        assert_eq!(seen[0], 0);
        // the last index does not overflow
        assert!((1..=TOP_LEVEL).contains(&start_level(BotIndex(u32::MAX))));
    }
}
