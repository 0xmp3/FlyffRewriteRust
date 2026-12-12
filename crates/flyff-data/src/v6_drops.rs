//! The Power Dice and element cards of the 2006 drop tables, for data that has none (`gameplay.v6_dice` on V15's data;
//! the plan of 2026-12-12, `Documents/Flyff/notes/v6-systems.md`, "Part 1 built").
//!
//! The January 2006 `propMoverEx.inc` gives every field monster with an element one of two sets, by rank alone (not
//! by level): ranks 1-3 (small, normal, captain) the ordinary set, rank 4 (giant) the richer one, each with the
//! five-tier element cards of the monster's element. Monsters without an element (event monsters, catchers, guards)
//! drop none. V15's data dropped all of it (no Power Dice line anywhere; moonstones and one card per element instead),
//! so with the v6 dice switch every monster gets its 2006 set appended, **only when the whole data has no Power Dice
//! line**: data written for dice (the v6 profile's) is left alone, so nothing drops twice and v6 does not change.
//! The rates are the data's own, as constants; the 2006 data is not copied (game data stays out of the repository).
//!
//! Checked against the January 2006 data (2026-12-12): the dice lines are exactly the rule's for 246 field monsters;
//! the cards' element is the monster's own for 258 of 282 (24 monsters of 2006 drop another element's cards, e.g.
//! Pukepuke2, earth, drops fire cards). Not reproduced: the dungeons' richer rates (35 monsters) and the special sets
//! of the Veduques, Serus Uriel, Mothbee and Rockepeller, which follow the rank rule here.

use crate::mover_ex::{DropItem, DropType};
use crate::props::mover::MoverProp;
use crate::types::IdTable;
use flyff_common::defs::attribute::{RANK_BOSS, RANK_CAPTAIN, RANK_LOW, RANK_NORMAL};
use flyff_common::defs::neuz::AII_MONSTER;

/// `II_GEN_MAT_DIE_FOUR` .. `II_GEN_MAT_DIE_TWELVE` (the ids are the same in the 2006 and the V15 data).
const DIE_FOUR: u32 = 3229;
const DIE_SIX: u32 = 3230;
const DIE_EIGHT: u32 = 3231;
const DIE_TEN: u32 = 3232;
const DIE_TWELVE: u32 = 3233;

/// The first (lowest) element card of each element, by `eElementType` 1..=5 (fire, water, electricity, wind, earth);
/// the card of tier `t` (0..5) is `first + t`: Candle .. Volcano, Rain .. Ocean, Spark .. Lighting, Breeze .. Vaccum,
/// Sand .. Earthquake.
const FIRST_CARD: [u32; 5] = [3204, 3209, 3214, 3224, 3219];
/// `eElementType` of fire (`SAI79::FIRE`).
const FIRE: u32 = 1;

/// The ordinary set (ranks 1-3), in the file's order: `(die, its probability, card tier, the card's probability)`.
/// Probabilities on the scale of `xRandom(3000000000)`: 5 000 000 is 1 in 600.
const ORDINARY: [(u32, u32, u32, u32); 4] = [
    (DIE_TEN, 300_000, 3, 1_875_000),
    (DIE_EIGHT, 1_000_000, 2, 2_812_500),
    (DIE_SIX, 1_000_000, 1, 3_750_000),
    (DIE_FOUR, 5_000_000, 0, 5_000_000),
];
/// KEEP-QUIRK: the fire monsters' Candle card drops ten times as often as the other elements' first card
/// (50 000 000, every ordinary fire monster of the 2006 data); likely a typo the players lived with.
const ORDINARY_FIRE_FIRST_CARD: u32 = 50_000_000;

/// The giants' set (rank 4), in the file's order.
const GIANT: [(u32, u32, u32, u32); 5] = [
    (DIE_TWELVE, 12_500, 4, 75_000),
    (DIE_TEN, 75_000, 3, 150_000),
    (DIE_EIGHT, 1_875_000, 2, 3_750_000),
    (DIE_SIX, 1_000_000, 1, 7_500_000),
    (DIE_FOUR, 5_000_000, 0, 15_000_000),
];

fn row(item: u32, probability: u32) -> DropItem {
    DropItem {
        dtype: DropType::Normal,
        item,
        probability,
        level: 0,
        number: 1,
        number2: 0,
    }
}

/// The 2006 dice and card rows of `m`, empty when it gets none (not a monster, no element, another rank).
pub fn rows_for(m: &MoverProp) -> Vec<DropItem> {
    if m.ai != AII_MONSTER || !(1..=5).contains(&m.element_type) {
        return Vec::new();
    }
    let first = FIRST_CARD[(m.element_type - 1) as usize];
    let set: &[(u32, u32, u32, u32)] = match m.class {
        c if c == RANK_LOW || c == RANK_NORMAL || c == RANK_CAPTAIN => &ORDINARY,
        c if c == RANK_BOSS => &GIANT,
        _ => return Vec::new(),
    };
    let ordinary = set.len() == ORDINARY.len();
    set.iter()
        .flat_map(|&(die, p, tier, card_p)| {
            let card_p = if ordinary && tier == 0 && m.element_type == FIRE {
                ORDINARY_FIRE_FIRST_CARD
            } else {
                card_p
            };
            [row(die, p), row(first + tier, card_p)]
        })
        .collect()
}

/// The drop table has a Power Dice line.
fn has_dice(m: &MoverProp) -> bool {
    m.ex.drops
        .items
        .iter()
        .any(|d| (DIE_FOUR..=DIE_TWELVE).contains(&u32::from(d.item)))
}

/// Appends the 2006 set to every monster, unless some table has a Power Dice line (data written for dice); the number
/// of monsters changed.
pub fn append(movers: &mut IdTable<MoverProp>) -> usize {
    if movers.values().any(has_dice) {
        return 0;
    }
    let mut changed = 0;
    for id in movers.ids().to_vec() {
        let Some(m) = movers.get_mut(id) else {
            continue;
        };
        let rows = rows_for(m);
        if rows.is_empty() {
            continue;
        }
        m.ex.drops.items.extend(rows);
        changed += 1;
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monster(class: u32, element_type: u32) -> MoverProp {
        MoverProp {
            ai: AII_MONSTER,
            class,
            element_type,
            ..MoverProp::default()
        }
    }

    #[test]
    fn an_ordinary_wind_monster_gets_dice_and_wind_cards() {
        let r = rows_for(&monster(RANK_NORMAL, 4));
        let got: Vec<(u32, u32)> = r
            .iter()
            .map(|d| (u32::from(d.item), d.probability))
            .collect();
        // as Aibatt's lines of the 2006 data: Die 10, Storm, Die 8, Cyclon, Die 6, Gale, Die 4, Breeze
        assert_eq!(
            got,
            [
                (3232, 300_000),
                (3227, 1_875_000),
                (3231, 1_000_000),
                (3226, 2_812_500),
                (3230, 1_000_000),
                (3225, 3_750_000),
                (3229, 5_000_000),
                (3224, 5_000_000),
            ]
        );
    }

    #[test]
    fn a_giant_gets_die_twelve_and_the_fifth_card() {
        let r = rows_for(&monster(RANK_BOSS, 5));
        assert_eq!(r.len(), 10);
        assert_eq!(
            (u32::from(r[0].item), r[0].probability),
            (DIE_TWELVE, 12_500)
        );
        assert_eq!((u32::from(r[1].item), r[1].probability), (3223, 75_000)); // Earthquake
    }

    #[test]
    fn fire_keeps_its_candle_quirk_only_in_the_ordinary_set() {
        let candle = |r: Vec<DropItem>| {
            r.iter()
                .find(|d| u32::from(d.item) == 3204)
                .unwrap()
                .probability
        };
        assert_eq!(candle(rows_for(&monster(RANK_LOW, FIRE))), 50_000_000);
        assert_eq!(candle(rows_for(&monster(RANK_BOSS, FIRE))), 15_000_000);
    }

    #[test]
    fn no_element_or_another_rank_gets_nothing() {
        assert!(rows_for(&monster(RANK_NORMAL, 0)).is_empty());
        assert!(rows_for(&monster(6, 4)).is_empty()); // RANK_MATERIAL: the catchers
        let mut npc = monster(RANK_NORMAL, 4);
        npc.ai = 0;
        assert!(rows_for(&npc).is_empty());
    }

    #[test]
    fn data_written_for_dice_is_left_alone() {
        // one table with a die: the whole data is the 2006 kind, nobody gets more (the v6 profile)
        let mut t = IdTable::new();
        let mut m = monster(RANK_NORMAL, 4);
        m.ex.drops.items.push(row(DIE_FOUR, 5_000_000));
        assert!(t.insert(1, m).is_ok());
        assert!(t.insert(2, monster(RANK_NORMAL, 4)).is_ok());
        assert_eq!(append(&mut t), 0);
        assert_eq!(t.get(2).unwrap().ex.drops.items.len(), 0);
        // data without any die (V15's): every elemental monster gets its set
        let mut t = IdTable::new();
        assert!(t.insert(1, monster(RANK_NORMAL, 4)).is_ok());
        assert!(t.insert(2, monster(RANK_BOSS, 1)).is_ok());
        assert!(t.insert(3, monster(RANK_NORMAL, 0)).is_ok());
        assert_eq!(append(&mut t), 2);
        assert_eq!(t.get(1).unwrap().ex.drops.items.len(), 8);
        assert_eq!(t.get(2).unwrap().ex.drops.items.len(), 10);
        assert!(t.get(3).unwrap().ex.drops.items.is_empty());
    }
}
