//! The high-level kit of a playerbot (`Documents/Flyff/notes/high-level-gear.md`, session 44; a custom addition, the user's
//! "gear by grant", 2026-12-08): from `bots.kit_level` (70) a bot is granted the gear a 2006 player of its level wore, the drop-only
//! armour of its job, a weapon of its level, jewellery, all upgraded, the suit pierced, weapon and suit with an element. The user:
//! "at 70 ... +6 rare sets (for the magic defence bonus), rare weapons, jewellery, pierced gear, element upgrades and plenty of
//! penya"; "from about 100 up, +7 to +10". A better drop is still worn ([`super::gear::upgrades`] scores the upgrade).
//!
//! The kit is what the January 2006 data has: the second-job sets 62-116 (only 62 sold), the weapons to 120 (sold to ~65), the
//! "+N" and unique jewels, Power Dice to +10, element cards to 10, four sockets in a suit. Guardian, Historic, Angel and
//! Legendary Golden weapons are not in it (V15 only).
//!
//! [`kit`] picks it (pure, from the item table); [`missing`] is what of it the bot has not got; [`grant`] hands that out.

use super::gear::{self, PARTS_EARRING1, PARTS_LWEAPON, PARTS_RING1, PARTS_RWEAPON};
use super::names::{Archetype, Kind, Personality};
use crate::bot::Bot;
use crate::bot::assets::ItemRow;
use flyff_common::defs::attribute::{
    DST_ADJDEF, DST_CHR_DMG, DST_DEX, DST_HP_MAX, DST_INT, DST_STA, DST_STR, HD_ONE,
};
use flyff_common::defs::itemkind::{
    IK1_WEAPON, IK3_EARRING, IK3_NECKLACE, IK3_RING, IK3_SHIELD, IK3_SOCKETCARD, IK3_SUIT,
};

/// The heals a kit tops the bag up to ([`kit_heal`]; session 45, the user: "they'd have to spawn with it at 70+").
pub const KIT_HEALS: i64 = 20;

/// The pill of a bot with `hp_max` HP (session 45): of the pills the 2006 shops sell (`IK3_PILL` with a price: Yellow 1,200,
/// Blue 2,000, Red 3,600, Gold 6,000 HP; Tandy and Ciel in Darkon sell Gold), the smallest that restores a third of its HP, else
/// the biggest.
pub fn kit_heal(items: &[&ItemRow], hp_max: i32) -> Option<u32> {
    let mut pills: Vec<&ItemRow> = items
        .iter()
        .copied()
        .filter(|r| {
            r.kind2 == flyff_common::defs::itemkind::IK2_FOOD
                && r.kind3 == flyff_common::defs::itemkind::IK3_PILL
                && r.hp_recovery > 0
                && r.cost > 1
                && r.cost != u32::MAX
        })
        .collect();
    pills.sort_by_key(|r| (r.hp_recovery, r.id));
    pills
        .iter()
        .find(|r| r.hp_recovery >= hp_max / 3)
        .or_else(|| pills.last())
        .map(|r| r.id)
}

/// The level the kit starts at by default (`bots.kit_level`).
pub const KIT_LEVEL: u32 = 70;

/// The five elements as the admin grant names them (`Element`, snake case).
pub const ELEMENTS: [&str; 5] = ["fire", "water", "electricity", "wind", "earth"];

/// One piece of the kit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Piece {
    /// The item.
    pub item: u32,
    /// The part it is worn in (`PARTS_*`; a second ring or earring, a Blade's second weapon: the first part again).
    pub part: u32,
    /// `+N`.
    pub upgrade: u8,
    /// The element (one of [`ELEMENTS`]) and its level.
    pub element: Option<(&'static str, u8)>,
    /// Socket cards (a suit only).
    pub piercing: Vec<u32>,
}

/// What a bot of a level is granted: the pieces and the penya it has at least.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Kit {
    /// The pieces, weapon first.
    pub pieces: Vec<Piece>,
    /// The bot's purse is topped up to this.
    pub gold: u64,
}

/// A number of the bot that stays the same across its levels (its character id, mixed): the element, the upgrade above 100.
fn roll(seed: u64, salt: u64, n: u64) -> u64 {
    super::names::mix(seed ^ salt.wrapping_mul(0x9E37_79B9_7F4A_7C15)) % n.max(1)
}

/// The upgrade of the kit at `level` (the user: "+6 at 70", "+7 to +10 from about 100"): +6 below 100; from 100 a number of the
/// bot's own in 7..=10, one higher for a Pro, one lower for a Noob. The same at every level from 100 on, so a new kit never
/// breaks the set bonus of the last.
pub fn upgrade_at(level: u32, kind: Kind, seed: u64) -> u8 {
    if level < 100 {
        return 6;
    }
    let base = 7 + roll(seed, 1, 4) as i32;
    let adj = match kind {
        Kind::Pro => 1,
        Kind::Casual => 0,
        Kind::Noob => -1,
    };
    (base + adj).clamp(7, 10) as u8
}

/// The element level at `level`: 4..=6 below 100, 6..=10 from 100 (v6 element cards go to 10).
pub fn element_level_at(level: u32, seed: u64, salt: u64) -> u8 {
    if level < 100 {
        4 + roll(seed, salt, 3) as u8
    } else {
        6 + roll(seed, salt, 5) as u8
    }
}

/// The stat a build lives on (the largest of its weights STR, STA, DEX, INT) as the jewel's `DST_*`.
fn main_stat(p: &Personality) -> u32 {
    let dsts = [DST_STR, DST_STA, DST_DEX, DST_INT];
    let i = (0..4).max_by_key(|i| (p.build[*i], 3 - *i)).unwrap_or(0);
    dsts[i]
}

/// The socket card line of a build: HP for the tanks, the healers and the casters (they die most: the baseline of session 44),
/// attack for the rest. `(4 %, 7 %)` cards by name (`propItemEtc.inc` `Piercing`).
fn card_names(a: Archetype) -> (&'static str, &'static str) {
    match a {
        Archetype::Knight
        | Archetype::Ringmaster
        | Archetype::FullAssist
        | Archetype::Psykeeper
        | Archetype::Elementor => ("Magma Card", "Volcano Card"),
        Archetype::Blade | Archetype::Jester | Archetype::Ranger | Archetype::Billposter => {
            ("Thunder Card", "Lighting Card")
        }
    }
}

/// The kit of a bot (`p`, `job`, `seed`) at `level`, from the item table `items`; empty below `from` (`bots.kit_level`, 0: never).
pub fn kit<'a>(
    items: &[&'a ItemRow],
    p: &Personality,
    job: u32,
    level: u32,
    seed: u64,
    from: u32,
) -> Kit {
    if from == 0 || level < from {
        return Kit::default();
    }
    let a = p.archetype;
    let up = upgrade_at(level, p.kind, seed);
    let wearable = |r: &ItemRow| gear::wearable(r, level, p.sex, job, a);
    let best = |pick: &dyn Fn(&ItemRow) -> bool| -> Option<&'a ItemRow> {
        items
            .iter()
            .copied()
            .filter(|r| pick(r) && wearable(r).is_some())
            // no cost: an event or quest item (the Qurion and "Pre" weapons of January 2006), not a drop
            .filter(|r| r.cost != 0 && r.cost != u32::MAX)
            .max_by_key(|r| (gear::score(r, a), r.limit_level, std::cmp::Reverse(r.id)))
    };
    let mut pieces = Vec::new();
    // the weapon (a Blade one in each hand)
    if let Some(w) = best(&|r| r.kind1 == IK1_WEAPON && r.parts == Some(PARTS_RWEAPON)) {
        let element = Some((
            ELEMENTS[roll(seed, 2, 5) as usize],
            element_level_at(level, seed, 3),
        ));
        let hands = if gear::blade_hands(job, a) && w.handed == Some(HD_ONE) {
            2
        } else {
            1
        };
        for h in 0..hands {
            pieces.push(Piece {
                item: w.id,
                part: if h == 0 { PARTS_RWEAPON } else { PARTS_LWEAPON },
                upgrade: up,
                element,
                piercing: Vec::new(),
            });
        }
    }
    // a shield for the shield builds
    if let Some(s) = best(&|r| r.kind3 == IK3_SHIELD) {
        pieces.push(Piece {
            item: s.id,
            part: s.parts.unwrap_or(0),
            upgrade: up,
            element: None,
            piercing: Vec::new(),
        });
    }
    // the armour: helmet, suit, gauntlets, boots of its job (the suit pierced, with an element)
    let (card4, card7) = card_names(a);
    let card = items
        .iter()
        .copied()
        .find(|r| r.kind3 == IK3_SOCKETCARD && r.name == if level < 100 { card4 } else { card7 })
        .map(|r| r.id);
    for kind3 in [
        flyff_common::defs::itemkind::IK3_HELMET,
        IK3_SUIT,
        flyff_common::defs::itemkind::IK3_GAUNTLET,
        flyff_common::defs::itemkind::IK3_BOOTS,
    ] {
        // its own job's armour (a vagrant's or a first job's is a stand-in)
        if let Some(r) = best(&|r| r.kind3 == kind3 && r.job == Some(job)) {
            let suit = kind3 == IK3_SUIT;
            pieces.push(Piece {
                item: r.id,
                part: r.parts.unwrap_or(0),
                upgrade: up,
                element: suit.then(|| {
                    (
                        ELEMENTS[roll(seed, 4, 5) as usize],
                        element_level_at(level, seed, 5),
                    )
                }),
                piercing: if suit {
                    card.map_or_else(Vec::new, |c| vec![c; if level < 100 { 3 } else { 4 }])
                } else {
                    Vec::new()
                },
            });
        }
    }
    // the jewels: two rings of its stat, two earrings (damage for those who hit, defence for casters, healers and tanks),
    // a necklace of HP
    let stat = main_stat(p);
    let ear = if matches!(
        a,
        Archetype::Blade | Archetype::Jester | Archetype::Ranger | Archetype::Billposter
    ) {
        DST_CHR_DMG
    } else {
        DST_ADJDEF
    };
    let jewel = |kind3: u32, dst: u32| {
        items
            .iter()
            .copied()
            .filter(|r| r.kind3 == kind3 && r.dst1.0 == dst && wearable(r).is_some())
            // a jewel without a level (Meteor) is not in a level's kit
            .filter(|r| r.limit_level.is_some())
            .max_by_key(|r| (r.dst1.1, r.limit_level, std::cmp::Reverse(r.id)))
    };
    for (kind3, dst, n, part) in [
        (IK3_RING, stat, 2, PARTS_RING1),
        (IK3_EARRING, ear, 2, PARTS_EARRING1),
        (IK3_NECKLACE, DST_HP_MAX, 1, gear::PARTS_NECKLACE1),
    ] {
        if let Some(r) = jewel(kind3, dst) {
            for _ in 0..n {
                pieces.push(Piece {
                    item: r.id,
                    part,
                    upgrade: 0,
                    element: None,
                    piercing: Vec::new(),
                });
            }
        }
    }
    Kit {
        pieces,
        // "a lot of penya" (the user): the level squared, times a thousand (4.9 million at 70, 14.4 at 120)
        gold: u64::from(level) * u64::from(level) * 1_000,
    }
}

/// The pieces of `kit` the bot does not have: neither the same item (as often as the kit holds it) nor something worn in its part
/// that scores as well ([`gear::worn_ability`]: a better drop it wears stands for the piece).
pub fn missing(b: &Bot, kit: &Kit, job: u32, a: Archetype) -> Vec<Piece> {
    let mut have: std::collections::BTreeMap<u32, i64> =
        b.items.all().fold(Default::default(), |mut m, it| {
            *m.entry(it.item_id()).or_default() += i64::from(it.num().max(1));
            m
        });
    let mut out = Vec::new();
    for p in &kit.pieces {
        if let Some(n) = have.get_mut(&p.item)
            && *n > 0
        {
            *n -= 1;
            continue;
        }
        let Some(row) = b.shared.item(p.item) else {
            continue;
        };
        let part = if p.part == PARTS_LWEAPON {
            PARTS_RWEAPON
        } else {
            p.part
        };
        let want = gear::score_up(row, i32::from(p.upgrade), a);
        if gear::worn_ability(b, part, job, a).is_some_and(|w| w >= want) {
            continue;
        }
        out.push(p.clone());
    }
    out
}

/// The admin grant of `pieces`, the stacks `stacks` (`(item, count)`: the kit's pills) and the penya up to `gold` for
/// `character` (named `name`).
pub async fn grant(
    addr: std::net::SocketAddr,
    token: &str,
    character: u32,
    name: &str,
    pieces: &[Piece],
    stacks: &[(u32, u32)],
    gold: u64,
) -> anyhow::Result<()> {
    grant_as(
        addr,
        token,
        character,
        name,
        pieces,
        stacks,
        gold,
        "kit",
        "playerbot: the kit of its level",
    )
    .await
}

#[allow(clippy::too_many_arguments)]
/// [`grant`] with its own idempotency prefix `what` and audit `reason` (the fashion, [`super::fashion`]).
pub async fn grant_as(
    addr: std::net::SocketAddr,
    token: &str,
    character: u32,
    name: &str,
    pieces: &[Piece],
    stacks: &[(u32, u32)],
    gold: u64,
    what: &str,
    reason: &str,
) -> anyhow::Result<()> {
    let mut items: Vec<serde_json::Value> = pieces
        .iter()
        .map(|p| {
            let mut v = serde_json::json!({
                "item_id": p.item, "count": 1, "upgrade": p.upgrade, "element_level": 0, "keep_until": "item",
                "piercing": p.piercing,
            });
            if let Some((e, l)) = p.element {
                v["element"] = serde_json::json!(e);
                v["element_level"] = serde_json::json!(l);
            }
            v
        })
        .collect();
    items.extend(stacks.iter().map(|(item, count)| {
        serde_json::json!({ "item_id": item, "count": count, "upgrade": 0, "element_level": 0, "keep_until": "item" })
    }));
    let body = serde_json::json!({
        "body": {
            "recipients": { "characters": [character] },
            "items": items,
            "gold": gold,
            "mode": "auto",
        },
        "reason": { "text": reason },
        "confirm": name,
    });
    super::jobs::admin_post(
        addr,
        token,
        "/admin/api/grants/v2",
        &body,
        &super::jobs::idem(what, character),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_is_six_below_100_and_steady_from_100() {
        assert_eq!(upgrade_at(70, Kind::Pro, 1), 6);
        assert_eq!(upgrade_at(99, Kind::Noob, 9), 6);
        for seed in 0..50 {
            for kind in [Kind::Noob, Kind::Casual, Kind::Pro] {
                let u = upgrade_at(100, kind, seed);
                assert!((7..=10).contains(&u));
                // the same at every level from 100: a new kit keeps the set bonus of the last
                assert_eq!(u, upgrade_at(120, kind, seed));
            }
        }
    }

    #[test]
    fn element_levels_stay_in_v6_range() {
        for seed in 0..50 {
            assert!((4..=6).contains(&element_level_at(70, seed, 3)));
            assert!((6..=10).contains(&element_level_at(110, seed, 3)));
        }
    }
}
