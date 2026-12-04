//! What a playerbot does with its bag (`Documents/Flyff/notes/playerbots.md`, session 33): it eats when hurt (food and potions that
//! restore HP), and it wears the better gear it picked up (its job's weapon, armour) when its level, sex and job allow it. The server
//! decides as for a player: an item it refuses is remembered and not tried again.

use crate::bot::Bot;
use crate::bot::actions::combat::AttackOpts;
use crate::bot::items::MirrorItem;
use flyff_common::defs::itemkind::{
    IK2_ARMOR, IK2_ARMORETC, IK2_FOOD, IK2_POTION, IK3_AXE, IK3_BOOTS, IK3_CHEERSTICK,
    IK3_GAUNTLET, IK3_HELMET, IK3_KNUCKLEHAMMER, IK3_SUIT, IK3_SWD, IK3_WAND, IK3_YOYO,
};
use flyff_common::defs::job::{JOB_ACROBAT, JOB_ASSIST, JOB_MAGICIAN};

/// `PARTS_RWEAPON`.
const PARTS_RWEAPON: u32 = 10;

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

/// The weapons a bot of `job` fights with: a vagrant or mercenary a sword or an axe, an assist a stick or knuckles, a magician a
/// wand, an acrobat a yoyo (bows need arrows: they come with the shops).
fn weapon_of(job: u32, kind3: u32) -> bool {
    match job {
        JOB_ASSIST => matches!(kind3, IK3_CHEERSTICK | IK3_KNUCKLEHAMMER),
        JOB_MAGICIAN => kind3 == IK3_WAND,
        JOB_ACROBAT => kind3 == IK3_YOYO,
        _ => matches!(kind3, IK3_SWD | IK3_AXE),
    }
}

/// The gear a bot of `job` wears: its weapons, and armour (helmet, suit, gauntlets, boots).
fn is_gear(job: u32, kind2: u32, kind3: u32, part: u32) -> bool {
    (part == PARTS_RWEAPON && weapon_of(job, kind3))
        || (matches!(kind2, IK2_ARMOR | IK2_ARMORETC)
            && matches!(kind3, IK3_HELMET | IK3_SUIT | IK3_GAUNTLET | IK3_BOOTS))
}

/// How the bot attacks with what it holds: a wand shoots from 8 m, a yoyo swings from 5 m, anything else in melee.
pub fn attack_opts(b: &Bot) -> AttackOpts {
    let kind3 = b
        .items
        .equipped_at(PARTS_RWEAPON)
        .and_then(|w| b.shared.item(w.item_id()))
        .map(|r| r.kind3);
    match kind3 {
        Some(IK3_WAND) => AttackOpts::wand(0),
        Some(IK3_YOYO) => AttackOpts::yoyo(),
        _ => AttackOpts::melee(),
    }
}

/// `dwItemSex` / `dwItemJob` as the bundle carries "none".
const NONE: u32 = u32::MAX;

/// The bag items worth wearing now, at most one per part: gear the bot may wear (`level`, `sex`, `job`: the item's job is none, the
/// vagrant's (0, worn by all) or the bot's own) whose attack or defence minimum beats what it wears in that part (or the part is
/// empty). `refused` are item ids the server did not put on.
pub fn upgrades(b: &Bot, level: u32, sex: u32, job: u32, refused: &[u32]) -> Vec<u32> {
    let mut best: std::collections::BTreeMap<u32, (u32, u32)> = Default::default();
    for (_, it) in b.items.bag() {
        let Some(row) = b.shared.item(it.item_id()) else {
            continue;
        };
        let Some(part) = row.parts else {
            continue;
        };
        if !is_gear(job, row.kind2, row.kind3, part)
            || refused.contains(&row.id)
            || row.limit_level.is_some_and(|l| l > level)
            || row.job.is_some_and(|j| j != 0 && j != job)
            || (row.sex != NONE && row.sex != sex)
        {
            continue;
        }
        let worn = b
            .items
            .equipped_at(part)
            .and_then(|w: &MirrorItem| b.shared.item(w.item_id()))
            // a weapon of another job (the vagrant's sword in a magician's hand) counts as nothing
            .filter(|w| part != PARTS_RWEAPON || weapon_of(job, w.kind3))
            .map(|w| w.ability_min);
        if worn.is_some_and(|w| w >= row.ability_min) {
            continue;
        }
        if best.get(&part).is_none_or(|(a, _)| row.ability_min > *a) {
            best.insert(part, (row.ability_min, it.obj_id()));
        }
    }
    best.into_values().map(|(_, o)| o).collect()
}
