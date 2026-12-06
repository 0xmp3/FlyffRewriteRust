//! What a playerbot does with its bag (`Documents/Flyff/notes/playerbots.md`, session 33): it eats when hurt (food and potions that
//! restore HP), and it wears the better gear it picked up (its job's weapon, armour) when its level, sex and job allow it. The server
//! decides as for a player: an item it refuses is remembered and not tried again.

use super::names::Archetype;
use crate::bot::Bot;
use crate::bot::actions::combat::AttackOpts;
use crate::bot::items::MirrorItem;
use flyff_common::defs::itemkind::{
    IK2_ARMOR, IK2_ARMORETC, IK2_FOOD, IK2_POTION, IK2_REFRESHER, IK3_ARROW, IK3_AXE, IK3_BOOTS,
    IK3_BOW, IK3_CHEERSTICK, IK3_GAUNTLET, IK3_HELMET, IK3_KNUCKLEHAMMER, IK3_SHIELD, IK3_STAFF,
    IK3_SUIT, IK3_SWD, IK3_WAND, IK3_YOYO,
};
use flyff_common::defs::job::JOB_VAGRANT;

/// `PARTS_RWEAPON`.
pub const PARTS_RWEAPON: u32 = 10;
/// `PARTS_SHIELD`.
const PARTS_SHIELD: u32 = 11;
/// `PARTS_BULLET`: the arrows of a bow.
pub const PARTS_BULLET: u32 = 25;

/// The bag items that restore HP (food, potions): `(obj_id, hp, count)`, the smallest heal first.
pub fn heals(b: &Bot) -> Vec<(u32, i32, i64)> {
    let mut v: Vec<(u32, i32, i64)> = b
        .items
        .bag()
        .into_iter()
        .filter_map(|(_, it)| {
            let row = b.shared.item(it.item_id())?;
            (matches!(row.kind2, IK2_FOOD | IK2_POTION) && row.hp_recovery > 0)
                .then(|| (it.obj_id(), row.hp_recovery, i64::from(it.num())))
        })
        .collect();
    v.sort_by_key(|(_, hp, _)| *hp);
    v
}

/// How many heals the bag holds.
pub fn heal_count(b: &Bot) -> i64 {
    heals(b).iter().map(|(_, _, n)| n).sum()
}

/// The heal for `missing` HP: the smallest that restores all of it, else the biggest.
pub fn heal_for(b: &Bot, missing: i32) -> Option<u32> {
    let h = heals(b);
    h.iter()
        .find(|(_, hp, _)| *hp >= missing)
        .or_else(|| h.last())
        .map(|(o, _, _)| *o)
}

/// MP or FP: what a drink restores (the user, 2026-12-06: "bots need refreshers (mp and fp consumables) otherwise they will just
/// use their default attack").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pool {
    /// Refreshers (`DST_MP`).
    Mp,
    /// Vital drinks (`DST_FP`).
    Fp,
}

impl Pool {
    /// What `row` restores of this pool.
    pub fn of(self, row: &crate::bot::assets::ItemRow) -> i32 {
        match self {
            Pool::Mp => row.mp_recovery,
            Pool::Fp => row.fp_recovery,
        }
    }
}

/// The bag items that restore `pool`: `(obj_id, points, count)`, the smallest first.
pub fn drinks(b: &Bot, pool: Pool) -> Vec<(u32, i32, i64)> {
    let mut v: Vec<(u32, i32, i64)> = b
        .items
        .bag()
        .into_iter()
        .filter_map(|(_, it)| {
            let row = b.shared.item(it.item_id())?;
            (matches!(row.kind2, IK2_REFRESHER | IK2_POTION | IK2_FOOD) && pool.of(row) > 0)
                .then(|| (it.obj_id(), pool.of(row), i64::from(it.num())))
        })
        .collect();
    v.sort_by_key(|(_, n, _)| *n);
    v
}

/// How many drinks of `pool` the bag holds.
pub fn drink_count(b: &Bot, pool: Pool) -> i64 {
    drinks(b, pool).iter().map(|(_, _, n)| n).sum()
}

/// The drink for `missing` points of `pool`: the smallest that restores all of it, else the biggest.
pub fn drink_for(b: &Bot, pool: Pool, missing: i32) -> Option<u32> {
    let d = drinks(b, pool);
    d.iter()
        .find(|(_, n, _)| *n >= missing)
        .or_else(|| d.last())
        .map(|(o, _, _)| *o)
}

/// The weapons a bot fights with: a vagrant a sword or an axe; after the job change its archetype's (Blade and Knight a sword or
/// an axe; Ranger a bow (the Wooden Bow from 15, Flaris's weapon shop; the arrows from a general store, the user 2026-12-06), the
/// yoyo of its job change until it has one; Jester a yoyo; Psykeeper a wand, Elementor a staff; Billposter knuckles, Ringmaster and
/// Full Assist a stick).
fn weapon_of(job: u32, a: Archetype, kind3: u32) -> bool {
    if job == JOB_VAGRANT {
        return matches!(kind3, IK3_SWD | IK3_AXE);
    }
    match a {
        Archetype::Blade | Archetype::Knight => matches!(kind3, IK3_SWD | IK3_AXE),
        Archetype::Ranger => matches!(kind3, IK3_BOW | IK3_YOYO),
        Archetype::Jester => kind3 == IK3_YOYO,
        Archetype::Psykeeper => kind3 == IK3_WAND,
        Archetype::Elementor => kind3 == IK3_STAFF,
        Archetype::Billposter => kind3 == IK3_KNUCKLEHAMMER,
        Archetype::Ringmaster | Archetype::FullAssist => kind3 == IK3_CHEERSTICK,
    }
}

/// The gear a bot wears: its weapon, a shield for the shield builds, and armour (helmet, suit, gauntlets, boots).
fn is_gear(job: u32, a: Archetype, kind2: u32, kind3: u32, part: u32) -> bool {
    (part == PARTS_RWEAPON && weapon_of(job, a, kind3))
        || (part == PARTS_SHIELD && kind3 == IK3_SHIELD && a.shield())
        || (part == PARTS_BULLET && kind3 == IK3_ARROW && a == Archetype::Ranger)
        || (matches!(kind2, IK2_ARMOR | IK2_ARMORETC)
            && matches!(kind3, IK3_HELMET | IK3_SUIT | IK3_GAUNTLET | IK3_BOOTS))
}

/// The `dwItemKind3` of the weapon the bot holds.
pub fn held_kind3(b: &Bot) -> Option<u32> {
    b.items
        .equipped_at(PARTS_RWEAPON)
        .and_then(|w| b.shared.item(w.item_id()))
        .map(|r| r.kind3)
}

/// A weapon of kind `kind3` in the bag (`obj_id`): the Billposter's cheer stick, put on for its cheers.
pub fn bag_weapon(b: &Bot, kind3: u32) -> Option<u32> {
    b.items
        .bag()
        .into_iter()
        .find(|(_, it)| {
            b.shared.item(it.item_id()).is_some_and(|r| {
                r.kind3 == kind3 && r.kind1 == flyff_common::defs::itemkind::IK1_WEAPON
            })
        })
        .map(|(_, it)| it.obj_id())
}

/// Arrows the bot has: worn and in the bag.
pub fn arrows(b: &Bot) -> i64 {
    let worn = b
        .items
        .equipped_at(PARTS_BULLET)
        .filter(|it| {
            b.shared
                .item(it.item_id())
                .is_some_and(|r| r.kind3 == IK3_ARROW)
        })
        .map_or(0, |it| i64::from(it.num()));
    let bag: i64 = b
        .items
        .bag()
        .into_iter()
        .filter(|(_, it)| {
            b.shared
                .item(it.item_id())
                .is_some_and(|r| r.kind3 == IK3_ARROW)
        })
        .map(|(_, it)| i64::from(it.num()))
        .sum();
    worn + bag
}

/// How the bot attacks with what it holds: a wand shoots from 8 m, a bow from 7 m, a yoyo swings from 5 m, anything else in melee.
pub fn attack_opts(b: &Bot) -> AttackOpts {
    match held_kind3(b) {
        Some(IK3_WAND) => AttackOpts::wand(0),
        Some(IK3_BOW) => AttackOpts::bow(0),
        Some(IK3_YOYO) => AttackOpts::yoyo(),
        _ => AttackOpts::melee(),
    }
}

/// How good gear is, to compare: its attack or defence minimum, with a Ranger's bow above any yoyo (the yoyo is only the stand-in
/// until the bow).
pub fn score(row: &crate::bot::assets::ItemRow, archetype: Archetype) -> u64 {
    let rank = u64::from(archetype == Archetype::Ranger && row.kind3 == IK3_BOW);
    (rank << 32) | u64::from(row.ability_min)
}

/// `dwItemSex` / `dwItemJob` as the bundle carries "none".
const NONE: u32 = u32::MAX;

/// The part `row` goes in when the bot may wear it now (`level`, `sex`, `job`: the item's job is none, the vagrant's (0, worn by all)
/// or the bot's own) and it is gear of its build.
pub fn wearable(
    row: &crate::bot::assets::ItemRow,
    level: u32,
    sex: u32,
    job: u32,
    archetype: Archetype,
) -> Option<u32> {
    let part = row.parts?;
    (is_gear(job, archetype, row.kind2, row.kind3, part)
        && !row.limit_level.is_some_and(|l| l > level)
        && !row.job.is_some_and(|j| j != 0 && j != job)
        && (row.sex == NONE || row.sex == sex))
        .then_some(part)
}

/// The [`score`] of what the bot wears in `part` (a weapon of another job counts as nothing).
pub fn worn_ability(b: &Bot, part: u32, job: u32, archetype: Archetype) -> Option<u64> {
    b.items
        .equipped_at(part)
        .and_then(|w: &MirrorItem| b.shared.item(w.item_id()))
        // a weapon of another job (the vagrant's sword in a magician's hand) counts as nothing
        .filter(|w| part != PARTS_RWEAPON || weapon_of(job, archetype, w.kind3))
        .map(|w| score(w, archetype))
}

/// The bag items worth wearing now, at most one per part: gear the bot may wear ([`wearable`]) whose attack or defence minimum
/// beats what it wears in that part (or the part is empty). `refused` are item ids the server did not put on.
pub fn upgrades(
    b: &Bot,
    level: u32,
    sex: u32,
    job: u32,
    archetype: Archetype,
    refused: &[u32],
) -> Vec<u32> {
    let mut best: std::collections::BTreeMap<u32, (u64, u32)> = Default::default();
    for (_, it) in b.items.bag() {
        let Some(row) = b.shared.item(it.item_id()) else {
            continue;
        };
        if refused.contains(&row.id) {
            continue;
        }
        let Some(part) = wearable(row, level, sex, job, archetype) else {
            continue;
        };
        let s = score(row, archetype);
        if worn_ability(b, part, job, archetype).is_some_and(|w| w >= s) {
            continue;
        }
        // a bow is put on only with arrows to shoot
        if row.kind3 == IK3_BOW && arrows(b) == 0 {
            continue;
        }
        if best.get(&part).is_none_or(|(a, _)| s > *a) {
            best.insert(part, (s, it.obj_id()));
        }
    }
    best.into_values().map(|(_, o)| o).collect()
}
