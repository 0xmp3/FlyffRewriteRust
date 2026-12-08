//! What a playerbot does with its bag (`Documents/Flyff/notes/playerbots.md`, session 33): it eats when hurt (food and potions that
//! restore HP), and it wears the better gear it picked up (its job's weapon, armour) when its level, sex and job allow it. The server
//! decides as for a player: an item it refuses is remembered and not tried again.

use super::names::Archetype;
use crate::bot::Bot;
use crate::bot::actions::combat::AttackOpts;
use crate::bot::items::MirrorItem;
use flyff_common::defs::attribute::{HD_ONE, HD_TWO};
use flyff_common::defs::itemkind::{
    IK1_WEAPON, IK2_ARMOR, IK2_ARMORETC, IK2_FOOD, IK2_JEWELRY, IK2_POTION, IK2_REFRESHER,
    IK3_ARROW, IK3_AXE, IK3_BCHARM, IK3_BOOTS, IK3_BOW, IK3_CHEERSTICK, IK3_EARRING, IK3_GAUNTLET,
    IK3_HELMET, IK3_KNUCKLEHAMMER, IK3_NECKLACE, IK3_RCHARM, IK3_RING, IK3_SHIELD, IK3_STAFF,
    IK3_SUIT, IK3_SWD, IK3_WAND, IK3_YOYO,
};
use flyff_common::defs::job::JOB_VAGRANT;

/// `PARTS_LWEAPON`: a Blade's second weapon.
pub const PARTS_LWEAPON: u32 = 9;
/// `PARTS_RWEAPON`.
pub const PARTS_RWEAPON: u32 = 10;
/// `PARTS_SHIELD`.
pub const PARTS_SHIELD: u32 = 11;
/// `PARTS_BULLET`: the arrows of a bow.
pub const PARTS_BULLET: u32 = 25;
/// `PARTS_RING1` (the second ring is `+ 1`).
pub const PARTS_RING1: u32 = 20;
/// `PARTS_EARRING1` (the second earring is `+ 1`).
pub const PARTS_EARRING1: u32 = 22;
/// `PARTS_NECKLACE1`.
pub const PARTS_NECKLACE1: u32 = 19;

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

/// A heal smaller than this share of the bot's HP does not count as food worth carrying ([`useful_heal_count`]; session 45: bots
/// of 70+ kept Lollipops of 70 HP, 1-3 % of their HP, and so never went for more).
pub const USEFUL_HEAL_SHARE: f32 = 0.1;

/// The heals in the bag that restore at least [`USEFUL_HEAL_SHARE`] of `hp_max`.
pub fn useful_heal_count(b: &Bot, hp_max: i32) -> i64 {
    let least = (hp_max as f32 * USEFUL_HEAL_SHARE) as i32;
    heals(b)
        .iter()
        .filter(|(_, hp, _)| *hp >= least)
        .map(|(_, _, n)| n)
        .sum()
}

/// The heal for `missing` HP of those whose cooldown is ready (food and pills have their own, 2.5 and 10 s): the smallest that
/// restores all of it, else the biggest.
pub fn heal_for(b: &Bot, missing: i32) -> Option<u32> {
    let h: Vec<(u32, i32, i64)> = heals(b)
        .into_iter()
        .filter(|(o, _, _)| b.items.get(*o).is_some_and(|it| b.item_ready(it.item_id())))
        .collect();
    h.iter()
        .find(|(_, hp, _)| *hp >= missing)
        .or_else(|| h.last())
        .map(|(o, _, _)| *o)
}

/// Frames until some heal in the bag is ready (`None`: no heal).
pub fn heal_wait(b: &Bot) -> Option<u64> {
    heals(b)
        .iter()
        .filter_map(|(o, _, _)| b.items.get(*o).map(|it| b.item_wait(it.item_id())))
        .min()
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
/// Full Assist a stick). After the second job (the user, 2026-12-07) a Knight's sword or axe is two-handed (every Knight skill
/// needs two hands) and a Blade's one-handed, one in each hand (every Blade skill needs both: [`blade_hands`]).
fn weapon_of(job: u32, a: Archetype, kind3: u32, handed: Option<u32>) -> bool {
    if job == JOB_VAGRANT {
        return matches!(kind3, IK3_SWD | IK3_AXE);
    }
    let pro = super::jobs::is_pro(job);
    match a {
        Archetype::Knight if pro => matches!(kind3, IK3_SWD | IK3_AXE) && handed == Some(HD_TWO),
        Archetype::Blade if pro => matches!(kind3, IK3_SWD | IK3_AXE) && handed == Some(HD_ONE),
        Archetype::Blade | Archetype::Knight => matches!(kind3, IK3_SWD | IK3_AXE),
        Archetype::Ranger => matches!(kind3, IK3_BOW | IK3_YOYO),
        Archetype::Jester => kind3 == IK3_YOYO,
        Archetype::Psykeeper => kind3 == IK3_WAND,
        Archetype::Elementor => kind3 == IK3_STAFF,
        Archetype::Billposter => kind3 == IK3_KNUCKLEHAMMER,
        Archetype::Ringmaster | Archetype::FullAssist => kind3 == IK3_CHEERSTICK,
    }
}

/// `kind3` is a kind of weapon the bot fights with (in either hand count): a buff for another one (the Billposter's cheers, a
/// stick) is cast with it swapped in for a moment, a buff for one of these only with it in hand.
pub fn fights_with(job: u32, a: Archetype, kind3: u32) -> bool {
    weapon_of(job, a, kind3, Some(HD_ONE)) || weapon_of(job, a, kind3, Some(HD_TWO))
}

/// A shield beside the weapon: the shield builds ([`Archetype::shield`]), a Knight only until its second job (two hands then).
fn wears_shield(job: u32, a: Archetype) -> bool {
    a.shield() && !(a == Archetype::Knight && super::jobs::is_pro(job))
}

/// The gear a bot wears: its weapon, a shield for the shield builds, and armour (helmet, suit, gauntlets, boots).
fn is_gear(job: u32, a: Archetype, row: &crate::bot::assets::ItemRow, part: u32) -> bool {
    let (kind2, kind3) = (row.kind2, row.kind3);
    (part == PARTS_RWEAPON && weapon_of(job, a, kind3, row.handed))
        || (part == PARTS_SHIELD && kind3 == IK3_SHIELD && wears_shield(job, a))
        || (part == PARTS_BULLET && ammo_kind(job, a) == Some(kind3))
        || (matches!(kind2, IK2_ARMOR | IK2_ARMORETC)
            && matches!(kind3, IK3_HELMET | IK3_SUIT | IK3_GAUNTLET | IK3_BOOTS))
        || is_jewel(row)
}

/// A ring, earring or necklace (the playerbots' kit, session 44: worn like armour).
pub fn is_jewel(row: &crate::bot::assets::ItemRow) -> bool {
    row.kind2 == IK2_JEWELRY && matches!(row.kind3, IK3_RING | IK3_EARRING | IK3_NECKLACE)
}

/// An armour piece of the `+N` set bonus (`IsSetItemPart`: helmet, suit, gauntlets, boots).
pub fn is_set_part(row: &crate::bot::assets::ItemRow) -> bool {
    matches!(row.kind3, IK3_HELMET | IK3_SUIT | IK3_GAUNTLET | IK3_BOOTS)
}

/// The `+N` set bonus level of what the bot wears (`GetSetItem`): the lowest upgrade of the four set parts when all four are
/// worn, else 0 (`expTable.inc` `Setitem`: +3 and up give hit rate, block, HP and magic).
pub fn armor_set_level(b: &Bot) -> i32 {
    let ups: Vec<i32> = b
        .items
        .equipped()
        .into_iter()
        .filter(|(_, it)| b.shared.item(it.item_id()).is_some_and(is_set_part))
        .map(|(_, it)| it.elem.ability_option)
        .collect();
    if ups.len() < 4 {
        return 0;
    }
    ups.into_iter().min().unwrap_or(0)
}

/// The `dwItemKind3` of the weapon the bot holds.
pub fn held_kind3(b: &Bot) -> Option<u32> {
    b.items
        .equipped_at(PARTS_RWEAPON)
        .and_then(|w| b.shared.item(w.item_id()))
        .map(|r| r.kind3)
}

/// The weapon the bot fights with (`obj_id`): the one in its right hand when it is of a kind it fights with, else the best such one
/// in its bag (highest level). A swap for a buff (the Billposter's cheer stick) that was not undone left the stick in hand, and
/// the swap after the next buffs then went "back" to the stick: Billposters fought with it for good (session 43: the stick in hand
/// at every look, 411 damage a second against a Knight's 1,035).
pub fn fight_weapon(b: &Bot, a: Archetype) -> Option<u32> {
    let job = u32::try_from(b.skills().job).unwrap_or(0);
    if let Some(k) = held_kind3(b)
        && fights_with(job, a, k)
    {
        return b.items.equip_id(PARTS_RWEAPON);
    }
    b.items
        .bag()
        .into_iter()
        .filter_map(|(_, it)| {
            let r = b.shared.item(it.item_id())?;
            (r.kind1 == IK1_WEAPON
                && fights_with(job, a, r.kind3)
                && r.limit_level.is_none_or(|l| l <= b.fight().vitals.level))
            .then_some((r.limit_level.unwrap_or(0), it.obj_id()))
        })
        .max()
        .map(|(_, obj)| obj)
}

/// The shield in the bag of a shield build (the best one by level), to put back on after a two-handed cheer stick took it off.
pub fn bag_shield(b: &Bot, a: Archetype) -> Option<u32> {
    let job = u32::try_from(b.skills().job).unwrap_or(0);
    if !wears_shield(job, a) {
        return None;
    }
    b.items
        .bag()
        .into_iter()
        .filter_map(|(_, it)| {
            let r = b.shared.item(it.item_id())?;
            (r.kind3 == IK3_SHIELD && r.limit_level.is_none_or(|l| l <= b.fight().vitals.level))
                .then_some((r.limit_level.unwrap_or(0), it.obj_id()))
        })
        .max()
        .map(|(_, obj)| obj)
}

/// A weapon of kind `kind3` in the bag (`obj_id`): the Billposter's cheer stick, put on for its cheers.
pub fn bag_weapon(b: &Bot, kind3: u32) -> Option<u32> {
    b.items
        .bag()
        .into_iter()
        .find(|(_, it)| {
            b.shared
                .item(it.item_id())
                .is_some_and(|r| r.kind3 == kind3 && r.kind1 == IK1_WEAPON)
        })
        .map(|(_, it)| it.obj_id())
}

/// The ammunition a bot wears in `PARTS_BULLET` (v6 `dwLinkKindBullet`): a Ranger's arrows (for its bow), and after the second
/// job a Billposter's Skill Posters and a Ringmaster's Bless Posters (the user, 2026-12-07: "billposters need the posters too";
/// without one the server refuses Asmodeus, Spiriture Fortune and the other poster skills).
pub fn ammo_kind(job: u32, a: Archetype) -> Option<u32> {
    let pro = super::jobs::is_pro(job);
    match a {
        Archetype::Ranger if job != JOB_VAGRANT => Some(IK3_ARROW),
        Archetype::Billposter if pro => Some(IK3_BCHARM),
        Archetype::Ringmaster | Archetype::FullAssist if pro => Some(IK3_RCHARM),
        _ => None,
    }
}

/// How many of ammunition `kind3` the bot has: worn and in the bag.
pub fn ammo(b: &Bot, kind3: u32) -> i64 {
    let worn = b
        .items
        .equipped_at(PARTS_BULLET)
        .filter(|it| {
            b.shared
                .item(it.item_id())
                .is_some_and(|r| r.kind3 == kind3)
        })
        .map_or(0, |it| i64::from(it.num()));
    let bag: i64 = b
        .items
        .bag()
        .into_iter()
        .filter(|(_, it)| {
            b.shared
                .item(it.item_id())
                .is_some_and(|r| r.kind3 == kind3)
        })
        .map(|(_, it)| i64::from(it.num()))
        .sum();
    worn + bag
}

/// Arrows the bot has: worn and in the bag.
pub fn arrows(b: &Bot) -> i64 {
    ammo(b, IK3_ARROW)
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
    score_up(row, 0, archetype)
}

/// The percent an upgrade adds to a weapon (`expTable.inc` `expUpitem`, January 2006, the `IK1_WEAPON` column).
const UP_WEAPON: [u64; 11] = [0, 2, 4, 6, 8, 10, 13, 16, 19, 21, 24];
/// ... and to armour (helmet, suit, gauntlets, boots and shield are the same).
const UP_ARMOR: [u64; 11] = [0, 2, 4, 6, 8, 10, 12, 14, 16, 18, 20];

/// [`score`] of an item upgraded to `+upgrade` (session 44: a granted +6 suit is not given up for a +0 one of a few levels more):
/// the minimum times the upgrade's percent plus its flat bonus (`GetItemMultiplier`, `pow(opt, 1.5)`). A jewel scores by its
/// level and then its value (v6 jewels carry their "+N" in the item).
pub fn score_up(row: &crate::bot::assets::ItemRow, upgrade: i32, archetype: Archetype) -> u64 {
    if is_jewel(row) {
        return u64::from(row.limit_level.unwrap_or(0)) * 10_000
            + u64::try_from(row.dst1.1.max(0)).unwrap_or(0);
    }
    let rank = u64::from(archetype == Archetype::Ranger && row.kind3 == IK3_BOW);
    let opt = usize::try_from(upgrade.clamp(0, 10)).unwrap_or(0);
    let pct = if row.kind1 == IK1_WEAPON {
        UP_WEAPON[opt]
    } else {
        UP_ARMOR[opt]
    };
    let flat = u64::try_from(flyff_rules::stats::upgrade_flat(upgrade.clamp(0, 10))).unwrap_or(0);
    let mut v =
        u64::from(row.ability_min) * (100 + pct) / 100 + if row.ability_min > 0 { flat } else { 0 };
    // a rare's bonus lines count as a fifth more (Claude's call, session 44): a rare weapon's two lines (Legendary Golden:
    // attack speed +300 and hit rate +10, ...; the attack minimum alone put a plain 120 drop above it), a green armour piece's
    // set bonus (the user: the bots were "just missing green equipment")
    if (row.kind1 == IK1_WEAPON || is_set_part(row)) && row.rare == RARE {
        v = v * 120 / 100;
    }
    (rank << 32) | v
}

/// `dwItemRare` of the rares with bonus lines.
pub const RARE: u32 = 200;

/// [`score_up`] of an item the bot has.
pub fn item_score(b: &Bot, it: &MirrorItem, archetype: Archetype) -> Option<u64> {
    b.shared
        .item(it.item_id())
        .map(|r| score_up(r, it.elem.ability_option, archetype))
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
    // a second job also wears its first job's items (`IsInteriorityJob`)
    let expert = flyff_rules::jobs::expert_of(i32::try_from(job).unwrap_or(-1))
        .and_then(|e| u32::try_from(e).ok());
    (is_gear(job, archetype, row, part)
        && !row.limit_level.is_some_and(|l| l > level)
        && !row
            .job
            .is_some_and(|j| j != 0 && j != job && Some(j) != expert)
        && (row.sex == NONE || row.sex == sex))
        .then_some(part)
}

/// A Blade after its second job fights with a weapon in each hand.
pub fn blade_hands(job: u32, a: Archetype) -> bool {
    a == Archetype::Blade && super::jobs::is_pro(job)
}

/// The [`score`] of the weapon worn in `part` (`PARTS_RWEAPON` or `PARTS_LWEAPON`; one of another job counts as nothing).
fn hand_ability(b: &Bot, part: u32, job: u32, archetype: Archetype) -> Option<u64> {
    let w: &MirrorItem = b.items.equipped_at(part)?;
    let row = b.shared.item(w.item_id())?;
    // a weapon of another job (the vagrant's sword in a magician's hand) counts as nothing
    weapon_of(job, archetype, row.kind3, row.handed)
        .then(|| score_up(row, w.elem.ability_option, archetype))
}

/// The [`score`] of what the bot wears in `part` (a weapon of another job counts as nothing). A Blade's weapon is the weaker of
/// its two hands, nothing while one is empty: a new sword replaces that one ([`blade_right_first`]).
pub fn worn_ability(b: &Bot, part: u32, job: u32, archetype: Archetype) -> Option<u64> {
    if part == PARTS_RWEAPON {
        let right = hand_ability(b, PARTS_RWEAPON, job, archetype);
        if blade_hands(job, archetype) {
            return right
                .zip(hand_ability(b, PARTS_LWEAPON, job, archetype))
                .map(|(r, l)| r.min(l));
        }
        return right;
    }
    let worn = |part: u32| {
        b.items
            .equipped_at(part)
            .and_then(|w: &MirrorItem| item_score(b, w, archetype))
    };
    // two rings, two earrings: the weaker one, nothing while one slot is free
    if part == PARTS_RING1 || part == PARTS_EARRING1 {
        return worn(part).zip(worn(part + 1)).map(|(a, b)| a.min(b));
    }
    worn(part)
}

/// A Blade's new weapon goes to its left hand while the right holds a one-handed one (the server's `equip_target`); when the right
/// one is the weaker, it comes off first: the left one moves over and the new one takes the left hand.
pub fn blade_right_first(b: &Bot, job: u32, archetype: Archetype) -> bool {
    blade_hands(job, archetype)
        && hand_ability(b, PARTS_RWEAPON, job, archetype)
            .zip(hand_ability(b, PARTS_LWEAPON, job, archetype))
            .is_some_and(|(r, l)| r < l)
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
        let s = score_up(row, it.elem.ability_option, archetype);
        if worn_ability(b, part, job, archetype).is_some_and(|w| w >= s) {
            continue;
        }
        // a piece below the worn set's `+N` would break its bonus: not better (session 44)
        let set_n = armor_set_level(b);
        if is_set_part(row) && set_n >= 3 && it.elem.ability_option < set_n {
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
