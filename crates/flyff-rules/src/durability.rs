//! Item durability (`gameplay.game_version < 7`, the v6 profile): weapons and armour wear with every hit, work worse the more they
//! are worn, and smiths repair them. Ported from v5 (src:_Common/MoverParam.cpp:3553-3712, src:WORLDSERVER/DPSrvr.cpp:7498-7556);
//! the January 2006 `propItem.txt` has v5's columns (`nAbrasion`, `nHardness`). V15's `#if __VER < 11` branches are a later
//! variant (a repair limit `nMaxRepair` in the place of `nHardness`, flat wear, "x% / y%" in the tooltip): not ported. v11
//! removed durability.
//!
//! - **Wear** ([`weapon_wear`], [`armour_wear`]): a hit costs the weapon `nAbrasion / 10` plus what the target's `nAbrasion`
//!   exceeds its `nHardness` by, and a hit on a player one worn armour part ([`abraded_part`]) what the weapon's `nAbrasion`
//!   exceeds the armour's hardness by; all of it x2 at 75 % and below, x3 at 50 % and below ([`wear_weight`]).
//! - **Effect** ([`influence`]): full above 75 %, x0.8 above 50 %, x0.6 above 0 %, nothing at 0 %.
//! - **Repair** ([`repair_cost`]): back to 100 % for `missing percent * (dwCost / 1000 + 1)` penya. The repaired percents add up
//!   (`m_nRepairNumber`, at most 100); at 100 the item is worth one more upgrade level for good.

use flyff_common::defs::itemkind::{IK2_ARMOR, IK2_ARMORETC, IK2_WEAPON_HAND};
use flyff_common::defs::neuz::{PARTS_CAP, PARTS_FOOT, PARTS_HAND, PARTS_SHIELD, PARTS_UPPER_BODY};
use flyff_common::rng::GameRng;
use flyff_data::props::item::ItemProp;

/// The repair number at which an item gets its bonus (`m_nRepairNumber == 100`).
pub const REPAIR_BONUS_AT: u8 = 100;
/// `MAX_REPAIRINGITEM`.
pub const MAX_REPAIRING_ITEM: usize = 25;

/// Items wear in this version.
pub fn has_durability(game_version: u32) -> bool {
    game_version < crate::skill_exp::V7
}

/// The prop has a durability (`dwEndurance` is set).
pub fn wears(prop: &ItemProp) -> bool {
    prop.endurance != 0 && prop.endurance != u32::MAX
}

/// `m_nHitPoint * 100 / dwEndurance`, 0..=100. An unset value (-1) and an item without durability count as new.
pub fn percent(hit_point: i32, prop: &ItemProp) -> i32 {
    if !wears(prop) || hit_point < 0 {
        return 100;
    }
    (i64::from(hit_point) * 100 / i64::from(prop.endurance)).min(100) as i32
}

/// `GetItemEnduranceInfluence`.
pub fn influence(percent: i32) -> f32 {
    match percent {
        0 => 0.0,
        ..=50 => 0.6,
        ..=75 => 0.8,
        _ => 1.0,
    }
}

/// `GetItemEnduranceWeight`.
pub fn wear_weight(percent: i32) -> i32 {
    match percent {
        ..=50 => 3,
        ..=75 => 2,
        _ => 1,
    }
}

/// What one hit takes from a weapon at `percent`. `target_abrasion`: `nAbrasion` of the monster or of the player's armour part,
/// `None` when a player wears nothing that wears there.
pub fn weapon_wear(weapon: &ItemProp, target_abrasion: Option<i32>, percent: i32) -> i32 {
    let own = weapon.abrasion.max(0) / 10;
    let by_target = target_abrasion.map_or(0, |a| a.saturating_sub(weapon.max_repair).max(0));
    own.saturating_add(by_target)
        .saturating_mul(wear_weight(percent))
}

/// What one hit takes from an armour part at `percent` (the attacker's weapon prop).
pub fn armour_wear(armour: &ItemProp, weapon: &ItemProp, percent: i32) -> i32 {
    weapon
        .abrasion
        .saturating_sub(armour.max_repair)
        .max(0)
        .saturating_mul(wear_weight(percent))
}

/// `__BUGFIX_ABRADE0309`: only these kinds wear on the body.
pub fn armour_wears(prop: &ItemProp) -> bool {
    matches!(prop.item_kind2, IK2_ARMOR | IK2_ARMORETC) && wears(prop)
}

/// `GetRandomPartsAbraded`: the shield 50 %, else helmet 20 %, suit 40 %, gauntlet 25 %, boots 15 %.
pub fn abraded_part(rng: &mut dyn GameRng) -> u32 {
    if rng.random_below(2) == 1 {
        return PARTS_SHIELD;
    }
    match rng.random_below(100) {
        ..20 => PARTS_CAP,
        ..60 => PARTS_UPPER_BODY,
        ..85 => PARTS_HAND,
        _ => PARTS_FOOT,
    }
}

/// A smith takes it: `IK2_WEAPON_HAND ..= IK2_ARMORETC`.
pub fn repairable(prop: &ItemProp) -> bool {
    (IK2_WEAPON_HAND..=IK2_ARMORETC).contains(&prop.item_kind2) && wears(prop)
}

/// The penya to repair an item at `percent`.
pub fn repair_cost(prop: &ItemProp, percent: i32) -> i64 {
    i64::from(100 - percent) * (i64::from(prop.cost) / 1000 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prop(abrasion: i32, hardness: i32) -> ItemProp {
        ItemProp {
            endurance: 7_200_000,
            abrasion,
            max_repair: hardness,
            cost: 12_500,
            item_kind2: IK2_ARMOR,
            ..ItemProp::default()
        }
    }

    #[test]
    fn effect_and_weight() {
        for (p, f, w) in [
            (100, 1.0, 1),
            (76, 1.0, 1),
            (75, 0.8, 2),
            (51, 0.8, 2),
            (50, 0.6, 3),
            (1, 0.6, 3),
            (0, 0.0, 3),
        ] {
            assert_eq!((influence(p), wear_weight(p)), (f, w), "{p} %");
        }
    }

    #[test]
    fn percents() {
        let p = prop(130, 0);
        assert_eq!(percent(7_200_000, &p), 100);
        assert_eq!(percent(7_199_999, &p), 99);
        assert_eq!(percent(71_999, &p), 0);
        assert_eq!(percent(-1, &p), 100);
        let none = ItemProp {
            endurance: u32::MAX,
            ..prop(130, 0)
        };
        assert_eq!(percent(0, &none), 100);
    }

    #[test]
    fn wear() {
        // a sword (130 / 0) on a monster (130): 13 + 130
        assert_eq!(weapon_wear(&prop(130, 0), Some(130), 100), 143);
        assert_eq!(weapon_wear(&prop(130, 0), Some(130), 50), 429);
        assert_eq!(weapon_wear(&prop(180, 30), Some(10), 100), 18);
        assert_eq!(weapon_wear(&prop(130, 0), None, 100), 13);
        // a suit (100 / 10) hit by a monster's weapon (130)
        assert_eq!(armour_wear(&prop(100, 10), &prop(130, 0), 60), 240);
        assert_eq!(armour_wear(&prop(100, 200), &prop(130, 0), 60), 0);
    }

    #[test]
    fn cost() {
        assert_eq!(repair_cost(&prop(1, 1), 40), 60 * 13);
        assert_eq!(repair_cost(&prop(1, 1), 100), 0);
    }
}
