//! The 2006 wear values and smiths, for data that has none (`gameplay.v6_durability` on V15's data; the plan of
//! 2026-12-12, `Documents/Flyff/notes/v6-systems.md`, A4).
//!
//! V15's `propItem.txt` keeps the 2006 `dwEndurance` (1 141 of the 1 146 weapons and armour both data sets share; the
//! five others are cloaks, which never wear) but writes `nAbrasion` 100 and, where v5 had `nHardness`, `nMaxRepair` 180
//! on every row; its `propMover.txt` uses the monsters' two columns for other numbers, and no NPC has `MMI_REPAIR`. With
//! those values a sword wore by 10 a hit instead of 143 and armour never wore. So when the whole data is flat (every
//! weapon and armour row has one and the same pair) the 2006 values come back, and the five 2006 smiths repair again.
//! Data written for durability (the v6 profile's) is left alone, so v6 does not change.
//!
//! The values are rules, not copied data (game data stays out of the repository). Checked against the January 2006
//! data (2026-12-12): the kind rule ([`wear_of`]) gives every weapon and armour row its 2006 pair except the four in
//! [`ODD_ITEMS`]; every monster and every monster attack item (`IK2_MOB`) is 130 / 0. V15 adds no new weapon or armour
//! kind, so its own items (bows, suits... of levels and sets the 2006 data lacks) get the pair of their kind.

use crate::character::NpcTable;
use crate::game_data::GameData;
use crate::props::item::ItemProp;
use crate::props::mover::MoverProp;
use crate::types::IdTable;
use flyff_common::defs::item::{
    II_WEA_KNU_ISHOFIST, II_WEA_SWO_CRIMSON2, II_WEA_SWO_HARTBONG, II_WEA_SWO_PENEL2,
};
use flyff_common::defs::itemkind::{
    IK2_ARMOR, IK2_ARMORETC, IK2_MOB, IK2_WEAPON_DIRECT, IK2_WEAPON_MAGIC, IK3_AXE, IK3_BOOTS,
    IK3_BOW, IK3_CHEERSTICK, IK3_GAUNTLET, IK3_HELMET, IK3_KNUCKLEHAMMER, IK3_SHIELD, IK3_STAFF,
    IK3_SUIT, IK3_SWD, IK3_WAND, IK3_YOYO,
};
use flyff_common::defs::neuz::MMI_REPAIR;

/// `nAbrasion` and `nHardness` of every monster and monster attack item of the 2006 data.
pub const MONSTER: (i32, i32) = (130, 0);

/// The 2006 rows that do not follow their kind: the two event copies of the Penel and Crimson swords (5 / 5, with a
/// durability of 30 000), and two Vagrant weapons of an event (100 / 0).
const ODD_ITEMS: [(u32, (i32, i32)); 4] = [
    (II_WEA_SWO_PENEL2, (5, 5)),
    (II_WEA_SWO_CRIMSON2, (5, 5)),
    (II_WEA_SWO_HARTBONG, (100, 0)),
    (II_WEA_KNU_ISHOFIST, (100, 0)),
];

/// The 2006 smiths (`AddMenu( MMI_REPAIR )` in the January 2006 `character.inc`): Flaris, Saint Morning, Darkon (two),
/// the Kebaras island.
pub const SMITHS: [&str; 5] = [
    "MaFl_Boboko",
    "MaSa_Bozman",
    "MaDa_Roocky",
    "MaDa_Chenbing",
    "KePe_Rocbin",
];

/// A weapon or armour row: the ones that wear (`flyff_rules::durability`).
fn wearable(p: &ItemProp) -> bool {
    matches!(
        p.item_kind2,
        IK2_WEAPON_DIRECT | IK2_WEAPON_MAGIC | IK2_ARMOR | IK2_ARMORETC
    )
}

/// `(nAbrasion, nHardness)` of an item in the 2006 data, by its kind; `(0, 0)` for everything else (the 2006 data left
/// the columns empty there: fashion, jewellery, goods).
pub fn wear_of(p: &ItemProp) -> (i32, i32) {
    if let Some((_, w)) = ODD_ITEMS.iter().find(|(id, _)| *id == p.id) {
        return *w;
    }
    if p.item_kind2 == IK2_MOB {
        return MONSTER;
    }
    if !wearable(p) {
        return (0, 0);
    }
    match p.item_kind3 {
        IK3_SWD | IK3_AXE => (130, 0),
        IK3_CHEERSTICK => (130, 10),
        IK3_KNUCKLEHAMMER | IK3_BOW | IK3_YOYO => (180, 30),
        IK3_STAFF | IK3_WAND => (100, 0),
        IK3_SHIELD => (130, 30),
        IK3_SUIT => (100, 10),
        IK3_HELMET | IK3_GAUNTLET | IK3_BOOTS => (100, 0),
        _ => (0, 0),
    }
}

/// Every weapon and armour row that sets the columns has one and the same `(nAbrasion, column 15)` pair: data not
/// written for durability. Unset columns (`=` at the top, -1: seven rows of V15) do not count.
fn flat(items: &IdTable<ItemProp>) -> bool {
    let mut pairs = items
        .values()
        .filter(|p| wearable(p) && p.abrasion >= 0 && p.max_repair >= 0)
        .map(|p| (p.abrasion, p.max_repair));
    match pairs.next() {
        Some(first) => pairs.all(|p| p == first),
        None => false,
    }
}

/// What [`apply`] changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WearReport {
    /// The item rows given their 2006 pair.
    pub items: usize,
    /// The mover rows given 130 / 0.
    pub movers: usize,
    /// The smiths given `MMI_REPAIR`.
    pub smiths: usize,
}

/// The 2006 wear values for items and movers when the item data is flat, and the smiths' repair menu when no NPC has
/// one.
pub fn apply(gd: &mut GameData) -> WearReport {
    let mut r = WearReport::default();
    if flat(&gd.items) {
        r.items = set_items(&mut gd.items);
        r.movers = set_movers(&mut gd.movers);
    }
    r.smiths = add_smiths(&mut gd.npcs);
    r
}

fn set_items(items: &mut IdTable<ItemProp>) -> usize {
    let mut n = 0;
    for id in items.ids().to_vec() {
        if let Some(p) = items.get_mut(id) {
            (p.abrasion, p.max_repair) = wear_of(p);
            n += 1;
        }
    }
    n
}

fn set_movers(movers: &mut IdTable<MoverProp>) -> usize {
    let mut n = 0;
    for id in movers.ids().to_vec() {
        if let Some(m) = movers.get_mut(id) {
            (m.abrasion, m.hardness) = MONSTER;
            n += 1;
        }
    }
    n
}

fn add_smiths(npcs: &mut NpcTable) -> usize {
    let repair = MMI_REPAIR;
    if npcs.iter().any(|n| n.has_menu(repair)) {
        return 0;
    }
    let mut n = 0;
    for key in SMITHS {
        if let Some(npc) = npcs.by_key.get_mut(&key.to_ascii_lowercase())
            && let Err(pos) = npc.menus.binary_search(&repair)
        {
            npc.menus.insert(pos, repair);
            n += 1;
        }
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::character::NpcDef;
    use flyff_common::defs::itemkind::IK2_CLOTH;
    use flyff_common::defs::neuz::MMI_TRADE;

    fn item(id: u32, k2: u32, k3: u32, abrasion: i32, max_repair: i32) -> ItemProp {
        ItemProp {
            id,
            item_kind2: k2,
            item_kind3: k3,
            endurance: 7_200_000,
            abrasion,
            max_repair,
            ..ItemProp::default()
        }
    }

    fn table(rows: Vec<ItemProp>) -> IdTable<ItemProp> {
        let mut t = IdTable::new();
        for r in rows {
            let _ = t.insert(r.id, r);
        }
        t
    }

    #[test]
    fn the_kinds_get_their_2006_pairs() {
        let w = |k2, k3| wear_of(&item(1, k2, k3, 100, 180));
        assert_eq!(w(IK2_WEAPON_DIRECT, IK3_SWD), (130, 0));
        assert_eq!(w(IK2_WEAPON_DIRECT, IK3_CHEERSTICK), (130, 10));
        assert_eq!(w(IK2_WEAPON_DIRECT, IK3_YOYO), (180, 30));
        assert_eq!(w(IK2_WEAPON_MAGIC, IK3_WAND), (100, 0));
        assert_eq!(w(IK2_ARMOR, IK3_SHIELD), (130, 30));
        assert_eq!(w(IK2_ARMOR, IK3_SUIT), (100, 10));
        assert_eq!(w(IK2_ARMORETC, IK3_BOOTS), (100, 0));
        assert_eq!(w(IK2_MOB, 0), MONSTER);
        assert_eq!(w(IK2_CLOTH, IK3_SUIT), (0, 0));
        assert_eq!(
            wear_of(&item(
                II_WEA_SWO_PENEL2,
                IK2_WEAPON_DIRECT,
                IK3_SWD,
                100,
                180
            )),
            (5, 5)
        );
    }

    #[test]
    fn only_flat_data_is_changed() {
        let mut v15 = table(vec![
            item(21, IK2_WEAPON_DIRECT, IK3_SWD, 100, 180),
            item(502, IK2_ARMOR, IK3_SUIT, 100, 180),
            item(503, IK2_ARMOR, IK3_SUIT, -1, -1),
        ]);
        assert!(flat(&v15));
        assert_eq!(set_items(&mut v15), 3);
        assert_eq!(
            v15.get(21).map(|p| (p.abrasion, p.max_repair)),
            Some((130, 0))
        );
        assert_eq!(
            v15.get(502).map(|p| (p.abrasion, p.max_repair)),
            Some((100, 10))
        );
        // the 2006 data (and the table just set) is not flat
        assert!(!flat(&v15));
    }

    #[test]
    fn the_smiths_repair_once() {
        let mut npcs = NpcTable::default();
        for key in ["MaFl_Boboko", "MaFl_Other"] {
            let mut n = NpcDef::new(key, 0);
            n.menus = vec![MMI_TRADE];
            npcs.by_key.insert(key.to_ascii_lowercase(), n);
        }
        assert_eq!(add_smiths(&mut npcs), 1);
        assert!(
            npcs.get("mafl_boboko")
                .is_some_and(|n| n.has_menu(MMI_REPAIR))
        );
        assert!(
            npcs.get("mafl_other")
                .is_some_and(|n| !n.has_menu(MMI_REPAIR))
        );
        // data that has a repair menu already is left alone
        assert_eq!(add_smiths(&mut npcs), 0);
    }
}
