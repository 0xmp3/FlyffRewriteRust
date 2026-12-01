//! The power-dice upgrades of the early versions (`gameplay.game_version` below 8: the v6 profile), before the
//! v8 sunstone (`__Y_NEW_ENCHANT`) and the v13 `CItemUpgrade` path. Ported from the `__VER < 8` branches of
//! `CDPSrvr::OnEnchant` (src:WORLDSERVER/DPSrvr.cpp:5643-5960), `GetEnchantPercent` (:5429-5446) and the pre-v12
//! `WhatEleCard( dwLV, dwItemType )` (:5015-5030). Pure and shared by the server and the browser.
//!
//! - **Material**: a power die (`IK3_DICE`) for the general refine, an element card (`IK3_ELECARD`) for the element.
//! - **Which die**: Die 12 at any level; otherwise Die 4 for an item at `+0..+4` and Die 6 from `+5`. Max `+10`.
//! - **Which card**: the low card of the element (Touch, Lake, Voltage, Stone, Gale) for an element level
//!   `0..4`, the high card (Flame, River, Generator, Desert, Cyclon) from 5. Max 10.
//! - **Odds** per 1000 by the current level ([`dice_odds`]): Die 4/6 and the cards share one table, Die 12 has
//!   its own; non-Korean servers lose 10 % from `+3` (the USA client was one). The roll fails when
//!   `xRandom(1000) > p` ([`crate::item::refine::fails_over`] with [`DICE_SPACE`]).
//! - **Failure** from `+3` destroys the item unless a `SMELPROT` scroll buff protects it; a `SMELPROT2` buff (the
//!   second protection, `__SM_ITEM_2ND_EX`) lowers it by one instead. `SMELTING` adds `+100` and `SUPERSMELTING`
//!   `+1000` below `+7`. The material is used up either way.
//!
//! Evidence for v6 (the January 2006 USA client): its data has Power Dice 4/6/8/10/12, the two-tier element
//! cards, the Scroll of SProtect and SProtect2, and the smelting scroll; the v5 source (2005) has the dice
//! upgrade only on its internal test server, without Die 12 and without destruction (it lowered the level), so
//! the v7 rules of the V15 source are the closer match.

use flyff_common::defs::item::{
    II_GEN_MAT_DIE_FOUR, II_GEN_MAT_DIE_SIX, II_GEN_MAT_DIE_TWELVE, II_GEN_MAT_ELE_CYCLON,
    II_GEN_MAT_ELE_DESERT, II_GEN_MAT_ELE_FLAME, II_GEN_MAT_ELE_GALE, II_GEN_MAT_ELE_GENERATOR,
    II_GEN_MAT_ELE_LAKE, II_GEN_MAT_ELE_RIVER, II_GEN_MAT_ELE_STONE, II_GEN_MAT_ELE_TOUCH,
    II_GEN_MAT_ELE_VOLTAGE,
};

use super::smelt::{ELEMENT_EARTH, ELEMENT_ELECTRICITY, ELEMENT_FIRE, ELEMENT_WATER, ELEMENT_WIND};

/// The first game version with the sunstone refine (`__Y_NEW_ENCHANT`, v8): below it the dice rules apply.
pub const SUNSTONE_VERSION: u32 = 8;
/// The roll space of the dice paths (`xRandom( 1000 )`).
pub const DICE_SPACE: u32 = 1_000;
/// The highest general refine and element level of the dice paths.
pub const DICE_MAX_LEVEL: i32 = 10;
/// Die 4 covers an item up to this `+N`; Die 6 the levels above.
pub const DIE_FOUR_UP_TO: i32 = 4;
/// The element level up to which the low card of an element is the one.
pub const LOW_CARD_UP_TO: i32 = 4;
/// `nPersent1` before v8: Die 4, Die 6 and the element cards, per 1000, by the current level.
pub const ODDS_DIE: [i32; 10] = [900, 850, 800, 600, 450, 300, 200, 100, 50, 20];
/// `nPersent2`: Die 12, per 1000, by the current level.
pub const ODDS_DIE_TWELVE: [i32; 10] = [1000, 1000, 900, 750, 550, 400, 250, 150, 80, 40];
/// From this level (the fourth refine) a non-Korean server multiplies the odds by 0.9.
pub const PENALTY_FROM_LEVEL: i32 = 3;
/// `SMELTING`: `+100` per 1000 below `+7` (the same 10 % as the later `+1000` per 10 000).
pub const DICE_SMELTING_BONUS: i32 = 100;
/// `SUPERSMELTING`: `+1000` per 1000 below `+7`.
pub const DICE_SUPER_SMELTING_BONUS: i32 = 1_000;

/// The dice rules apply at this game version.
pub fn dice_upgrades(game_version: u32) -> bool {
    game_version < SUNSTONE_VERSION
}

/// The die an item at `+level` needs, besides Die 12 which always fits: Die 4 up to `+4`, Die 6 above.
pub fn required_die(level: i32) -> u32 {
    if level <= DIE_FOUR_UP_TO {
        II_GEN_MAT_DIE_FOUR
    } else {
        II_GEN_MAT_DIE_SIX
    }
}

/// `die` may refine an item at `+level` (the level check of `OnEnchant`; the `+10` cap is checked apart).
pub fn die_fits(die: u32, level: i32) -> bool {
    die == II_GEN_MAT_DIE_TWELVE || die == required_die(level)
}

/// A die of the general refine (4, 6 or 12; 8 and 10 are the piercing dice).
pub fn is_refine_die(item_id: u32) -> bool {
    matches!(
        item_id,
        II_GEN_MAT_DIE_FOUR | II_GEN_MAT_DIE_SIX | II_GEN_MAT_DIE_TWELVE
    )
}

/// `GetEnchantPercent( dwID, n )`: the odds per 1000 to raise an item at `level` with `material` (a die or an
/// element card); `korean` drops the 10 % penalty of the other servers. `None` outside `0..10`.
pub fn dice_odds(material: u32, level: i32, korean: bool) -> Option<i32> {
    let table = if material == II_GEN_MAT_DIE_TWELVE {
        &ODDS_DIE_TWELVE
    } else {
        &ODDS_DIE
    };
    let p = *table.get(usize::try_from(level).ok()?)?;
    Some(if !korean && level >= PENALTY_FROM_LEVEL {
        (p as f32 * 0.9_f32) as i32
    } else {
        p
    })
}

/// The pre-v12 `WhatEleCard( dwLV, dwItemType )`: the card an element at `level` takes; `None` for no element.
pub fn element_card_at(element: u32, level: i32) -> Option<u32> {
    let low = level <= LOW_CARD_UP_TO;
    Some(match element {
        ELEMENT_FIRE => {
            if low {
                II_GEN_MAT_ELE_TOUCH
            } else {
                II_GEN_MAT_ELE_FLAME
            }
        }
        ELEMENT_WATER => {
            if low {
                II_GEN_MAT_ELE_LAKE
            } else {
                II_GEN_MAT_ELE_RIVER
            }
        }
        ELEMENT_ELECTRICITY => {
            if low {
                II_GEN_MAT_ELE_VOLTAGE
            } else {
                II_GEN_MAT_ELE_GENERATOR
            }
        }
        ELEMENT_EARTH => {
            if low {
                II_GEN_MAT_ELE_STONE
            } else {
                II_GEN_MAT_ELE_DESERT
            }
        }
        ELEMENT_WIND => {
            if low {
                II_GEN_MAT_ELE_GALE
            } else {
                II_GEN_MAT_ELE_CYCLON
            }
        }
        _ => return None,
    })
}

/// The smelting bonus of the dice paths at `+level`: `+100` / `+1000` per 1000, only below `+7`.
pub fn dice_bonus(level: i32, smelting: bool, super_smelting: bool) -> i32 {
    let mut bonus = 0;
    if level < super::refine::GENERAL_BONUS_BELOW {
        if smelting {
            bonus += DICE_SMELTING_BONUS;
        }
        if super_smelting {
            bonus += DICE_SUPER_SMELTING_BONUS;
        }
    }
    bonus
}

/// What a failed dice or card upgrade does to the item at `+level`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiceFailure {
    /// Below `+3`, or protected by `SMELPROT`: the item stays as it is.
    Keep,
    /// `SMELPROT2` (without `SMELPROT`): one level lower.
    LevelDown,
    /// Unprotected from `+3`: the item is destroyed.
    Destroy,
}

/// The failure rule of `OnEnchant` (`nLevDown = 3`): `smelprot` and `smelprot2` are the buffs that were active.
pub fn dice_failure(level: i32, smelprot: bool, smelprot2: bool) -> DiceFailure {
    if level < super::refine::DESTROY_FROM_LEVEL || smelprot {
        DiceFailure::Keep
    } else if smelprot2 {
        DiceFailure::LevelDown
    } else {
        DiceFailure::Destroy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(dice_upgrades(6));
        assert!(dice_upgrades(7));
        assert!(!dice_upgrades(8));
        assert!(!dice_upgrades(15));
    }

    #[test]
    fn die_per_level() {
        for lv in 0..=4 {
            assert!(die_fits(II_GEN_MAT_DIE_FOUR, lv));
            assert!(!die_fits(II_GEN_MAT_DIE_SIX, lv));
        }
        for lv in 5..=9 {
            assert!(!die_fits(II_GEN_MAT_DIE_FOUR, lv));
            assert!(die_fits(II_GEN_MAT_DIE_SIX, lv));
        }
        for lv in 0..=9 {
            assert!(die_fits(II_GEN_MAT_DIE_TWELVE, lv));
        }
    }

    #[test]
    fn odds() {
        // the first three levels have no penalty, then x0.9 truncated
        assert_eq!(dice_odds(II_GEN_MAT_DIE_FOUR, 0, false), Some(900));
        assert_eq!(dice_odds(II_GEN_MAT_DIE_FOUR, 2, false), Some(800));
        assert_eq!(dice_odds(II_GEN_MAT_DIE_FOUR, 3, false), Some(540));
        assert_eq!(dice_odds(II_GEN_MAT_DIE_SIX, 9, false), Some(18));
        assert_eq!(dice_odds(II_GEN_MAT_DIE_TWELVE, 1, false), Some(1000));
        assert_eq!(dice_odds(II_GEN_MAT_DIE_TWELVE, 4, false), Some(495));
        assert_eq!(dice_odds(II_GEN_MAT_DIE_TWELVE, 4, true), Some(550));
        assert_eq!(dice_odds(II_GEN_MAT_ELE_TOUCH, 0, false), Some(900));
        assert_eq!(dice_odds(II_GEN_MAT_DIE_FOUR, 10, false), None);
        assert_eq!(dice_odds(II_GEN_MAT_DIE_FOUR, -1, false), None);
    }

    #[test]
    fn element_cards() {
        assert_eq!(element_card_at(ELEMENT_FIRE, 0), Some(II_GEN_MAT_ELE_TOUCH));
        assert_eq!(element_card_at(ELEMENT_FIRE, 4), Some(II_GEN_MAT_ELE_TOUCH));
        assert_eq!(element_card_at(ELEMENT_FIRE, 5), Some(II_GEN_MAT_ELE_FLAME));
        assert_eq!(
            element_card_at(ELEMENT_WATER, 9),
            Some(II_GEN_MAT_ELE_RIVER)
        );
        assert_eq!(
            element_card_at(ELEMENT_ELECTRICITY, 0),
            Some(II_GEN_MAT_ELE_VOLTAGE)
        );
        assert_eq!(
            element_card_at(ELEMENT_EARTH, 7),
            Some(II_GEN_MAT_ELE_DESERT)
        );
        assert_eq!(element_card_at(ELEMENT_WIND, 2), Some(II_GEN_MAT_ELE_GALE));
        assert_eq!(element_card_at(0, 0), None);
    }

    #[test]
    fn failures() {
        assert_eq!(dice_failure(2, false, false), DiceFailure::Keep);
        assert_eq!(dice_failure(3, false, false), DiceFailure::Destroy);
        assert_eq!(dice_failure(3, true, false), DiceFailure::Keep);
        assert_eq!(dice_failure(3, true, true), DiceFailure::Keep);
        assert_eq!(dice_failure(6, false, true), DiceFailure::LevelDown);
    }

    #[test]
    fn bonus() {
        assert_eq!(dice_bonus(6, true, false), 100);
        assert_eq!(dice_bonus(6, true, true), 1_100);
        assert_eq!(dice_bonus(7, true, true), 0);
    }
}
