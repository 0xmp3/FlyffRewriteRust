//! Fashion for the playerbots (`Documents/Flyff/notes/bot-fashion.md`; a custom addition behind `bots.fashion`, the user's decisions
//! of 2026-12-08 in `notes/decisions.md`): cash-shop costumes worn over the armour (the costume slots `PARTS_HAT`, `PARTS_CLOTH`,
//! `PARTS_GLOVE`, `PARTS_BOOTS`, the armour stays on beneath) and masks. **Granted, never bought.**
//!
//! Each bot has one look of its own, drawn from its seed (its character id), so it does not change clothes at each login:
//! - whether it wears fashion: a fixed roll against a chance that grows with the level ([`chance_permille`]: about 3 % below 30,
//!   5 % to 20 % over 30-69, 60 % from 70; Pros more often, Noobs less). The roll stays, so a bot that starts wearing keeps on;
//! - what: a full set (about two in three) or mix and match of several sets, sometimes with a mask; below 70 half of the wearers
//!   wear only one or two pieces of it (from 70 the whole look, a superset: no new clothes);
//! - **Santa and Rudolf only in December** (the real date, UTC), for half of the wearers; the rest of the year they wear their own.
//!
//! The sets are those of the January 2006 data on the costume slots (the old copies on the armour slots would replace the armour).
//! The ids are the same in V15's data; a set missing from a profile's items is skipped.

use super::kit::Piece;
use super::names::Kind;

/// The costume slots (`PARTS_HAT`, `PARTS_CLOTH`, `PARTS_GLOVE`, `PARTS_BOOTS`) and the mask's.
pub const PARTS_HAT: u32 = 26;
/// The suit's costume slot.
pub const PARTS_CLOTH: u32 = 27;
/// The gloves' costume slot.
pub const PARTS_GLOVE: u32 = 28;
/// The shoes' costume slot.
pub const PARTS_BOOTS: u32 = 29;
/// The mask (`PARTS_MASK`).
pub const PARTS_MASK: u32 = 12;
/// The cloak (`PARTS_CLOAK`).
pub const PARTS_CLOAK: u32 = 8;

/// When a set is worn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Season {
    /// All year.
    Always,
    /// December only (Santa, Rudolf).
    December,
}

/// One costume set: the item ids of its pieces (0: the set has none) for one sex.
#[derive(Clone, Copy, Debug)]
pub struct Set {
    /// The set's name (logs, tests).
    pub name: &'static str,
    /// 0 male, 1 female.
    pub sex: u32,
    /// Hat, suit, gloves, shoes.
    pub pieces: [u32; 4],
    /// A cloak that goes with it (0: none).
    pub cloak: u32,
    /// When it is worn.
    pub season: Season,
}

const fn set(name: &'static str, sex: u32, pieces: [u32; 4]) -> Set {
    Set {
        name,
        sex,
        pieces,
        cloak: 0,
        season: Season::Always,
    }
}

const fn xmas(name: &'static str, sex: u32, pieces: [u32; 4]) -> Set {
    Set {
        name,
        sex,
        pieces,
        cloak: 0,
        season: Season::December,
    }
}

/// The costume-slot sets of the January 2006 data (`notes/bot-fashion.md`).
pub const SETS: &[Set] = &[
    set("Sailor Blue (M)", 0, [15009, 15010, 0, 15011]),
    set("Sailor Red (M)", 0, [15012, 15013, 0, 15014]),
    set("Sailor Green (M)", 0, [15015, 15016, 0, 15017]),
    set("Sailor Indigo (M)", 0, [15018, 15019, 0, 15020]),
    set("Sailor Red (F)", 1, [0, 15021, 0, 15022]),
    set("Sailor Indigo (F)", 1, [0, 15023, 0, 15024]),
    set("Sailor Green (F)", 1, [0, 15025, 0, 15026]),
    set("Sailor Blue (F)", 1, [0, 15027, 0, 15028]),
    set("Uniform (M)", 0, [15029, 15030, 15031, 15032]),
    set("Dark Nurse (F)", 1, [15033, 15034, 15035, 15036]),
    set("Pink Nurse (F)", 1, [15037, 15038, 15039, 15040]),
    set("Cats (M)", 0, [15041, 15042, 15043, 15044]),
    set("Cats (F)", 1, [15045, 15046, 15047, 15048]),
    set("Bunny (F)", 1, [15049, 15050, 15051, 15052]),
    set("Baji (M)", 0, [0, 15053, 0, 15054]),
    set("Sakdong (F)", 1, [15055, 15056, 0, 15057]),
    set("Yukata (M)", 0, [0, 15074, 0, 15075]),
    set("Yukata (F)", 1, [0, 15076, 0, 15077]),
    set("Bruce (M)", 0, [0, 15078, 0, 15079]),
    set("Chapao (F)", 1, [0, 15080, 15081, 15082]),
    Set {
        cloak: 4702,
        ..set("Dark Vader (M)", 0, [15206, 15207, 15208, 15209])
    },
    Set {
        cloak: 4702,
        ..set("Dark Vader (F)", 1, [15210, 15211, 15212, 15213])
    },
    set("Harmionr (F)", 1, [15216, 15217, 0, 15218]),
    xmas("Cloth Santa (M)", 0, [15001, 15002, 15003, 15004]),
    xmas("Cloth Santa (F)", 1, [15005, 15006, 15008, 15007]),
    xmas("Santa (M)", 0, [15058, 15059, 15060, 15061]),
    xmas("Santa (F)", 1, [15062, 15063, 15064, 15065]),
    xmas("Rudolf (M)", 0, [15066, 15067, 15068, 15069]),
    xmas("Rudolf (F)", 1, [15070, 15071, 15072, 15073]),
];

/// The masks (their own slot): Goggle, Iron Mask, Butterfly Mask, Sunglass and the eight masquerade masks (+1 to +5 of a stat).
pub const MASKS: &[u32] = &[
    4400, 4402, 4403, 4428, 4423, 4424, 4425, 4426, 4427, 4429, 4430, 4431,
];

/// The chance in thousandths that a bot of `level` and `kind` wears fashion (the user, 2026-12-08: "normal" at 70-120, "rare"
/// below 70 "but it can happen").
pub fn chance_permille(level: u32, kind: Kind) -> u32 {
    let base = match level {
        0..30 => 30,
        30..70 => 50 + (level - 30) * 150 / 39,
        _ => 600,
    };
    match kind {
        Kind::Noob => base * 6 / 10,
        Kind::Casual => base,
        Kind::Pro => (base * 5 / 4).min(1000),
    }
}

fn roll(seed: u64, salt: u64, n: u64) -> u64 {
    super::names::mix(seed ^ salt.wrapping_mul(0xD6E8_FEB8_6659_FD93)) % n.max(1)
}

fn pick<'a>(list: &[&'a Set], r: u64) -> Option<&'a Set> {
    (!list.is_empty()).then(|| list[(r % list.len() as u64) as usize]) // BOUNDS: below the length
}

/// The item ids of the look of a bot (`seed`, `sex`, `kind`) at `level` in `month` (1-12), each in its own slot; empty when it wears
/// none. `exists`: whether the profile's items have an id (a piece without one is left out).
pub fn look(
    seed: u64,
    sex: u32,
    level: u32,
    kind: Kind,
    month: u32,
    exists: &dyn Fn(u32) -> bool,
) -> Vec<u32> {
    look_at(
        seed,
        sex,
        level,
        month,
        exists,
        chance_permille(level, kind),
    )
}

/// [`look`] with the chance of wearing fashion given in thousandths (the town bots show off more, [`super::idle`]).
pub fn look_at(
    seed: u64,
    sex: u32,
    level: u32,
    month: u32,
    exists: &dyn Fn(u32) -> bool,
    permille: u32,
) -> Vec<u32> {
    if roll(seed, 1, 1000) >= u64::from(permille) {
        return Vec::new();
    }
    let usable = |s: &&Set| s.sex == sex && s.pieces.iter().any(|&i| i != 0 && exists(i));
    let mine = |season: Season| -> Vec<&Set> {
        SETS.iter()
            .filter(|s| s.season == season)
            .filter(usable)
            .collect()
    };
    // December: half of the wearers in Santa or Rudolf, the whole set
    if month == 12
        && roll(seed, 2, 2) == 0
        && let Some(s) = pick(&mine(Season::December), roll(seed, 3, 1 << 16))
    {
        return s
            .pieces
            .iter()
            .copied()
            .filter(|&i| i != 0 && exists(i))
            .collect();
    }
    let sets = mine(Season::Always);
    let Some(main) = pick(&sets, roll(seed, 4, 1 << 16)) else {
        return Vec::new();
    };
    // [hat, suit, gloves, shoes]: a full set, or mix and match: each other piece from a set of its own (or none)
    let full = roll(seed, 5, 100) < 65;
    let mut slots = main.pieces;
    if !full {
        for (k, salt) in [(0usize, 6u64), (2, 7), (3, 8)] {
            let with: Vec<&Set> = sets.iter().copied().filter(|s| s.pieces[k] != 0).collect();
            slots[k] = match roll(seed, salt, 3) {
                0 => 0,
                1 => main.pieces[k],
                _ => pick(&with, roll(seed, salt + 10, 1 << 16)).map_or(0, |s| s.pieces[k]),
            };
        }
    }
    let mask = if roll(seed, 9, 100) < 35 {
        MASKS[roll(seed, 10, MASKS.len() as u64) as usize] // BOUNDS: below the length
    } else {
        0
    };
    // what it wears first when it wears little: the eye-catchers, then the suit
    let mut all: Vec<u32> = [mask, slots[0], slots[1], main.cloak, slots[3], slots[2]]
        .into_iter()
        .filter(|&i| i != 0 && exists(i))
        .collect();
    // below 70 half of the wearers wear only one or two pieces of their look
    if level < 70 && roll(seed, 11, 2) == 0 {
        all.truncate(1 + roll(seed, 12, 2) as usize);
    }
    all
}

/// The month (1-12, UTC) of now.
pub fn month_now() -> u32 {
    let days = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() / 86_400);
    month_of_days(days)
}

/// The month (1-12) of a day count since 1970-01-01 (Howard Hinnant's `civil_from_days`).
pub fn month_of_days(days: u64) -> u32 {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    (if mp < 10 { mp + 3 } else { mp - 9 }) as u32
}

/// The pieces of a look as kit pieces (no upgrade, element or sockets) in their parts; `part_of` gives an item's part.
pub fn pieces(look: &[u32], part_of: &dyn Fn(u32) -> Option<u32>) -> Vec<Piece> {
    look.iter()
        .filter_map(|&item| {
            Some(Piece {
                item,
                part: part_of(item)?,
                upgrade: 0,
                element: None,
                piercing: Vec::new(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn any(_: u32) -> bool {
        true
    }

    #[test]
    fn chance_follows_the_users_curve() {
        assert_eq!(chance_permille(10, Kind::Casual), 30);
        assert_eq!(chance_permille(30, Kind::Casual), 50);
        assert_eq!(chance_permille(69, Kind::Casual), 200);
        assert_eq!(chance_permille(70, Kind::Casual), 600);
        assert_eq!(chance_permille(120, Kind::Pro), 750);
        assert_eq!(chance_permille(120, Kind::Noob), 360);
    }

    #[test]
    fn share_of_wearers_by_level() {
        let share = |level| {
            (0..10_000u64)
                .filter(|&s| !look(s, s as u32 % 2, level, Kind::Casual, 6, &any).is_empty())
                .count()
        };
        let (low, mid, high) = (share(10), share(50), share(90));
        assert!((200..400).contains(&low), "{low}");
        assert!((1000..1500).contains(&mid), "{mid}");
        assert!((5700..6300).contains(&high), "{high}");
    }

    #[test]
    fn a_look_is_steady_and_grows_into_the_full_one() {
        for seed in 0..2000u64 {
            let sex = (seed % 2) as u32;
            let low = look(seed, sex, 50, Kind::Pro, 6, &any);
            let high = look(seed, sex, 90, Kind::Pro, 6, &any);
            assert_eq!(high, look(seed, sex, 120, Kind::Pro, 6, &any));
            // a wearer keeps on, and its low-level pieces are part of its full look
            if !low.is_empty() {
                assert!(
                    low.iter().all(|i| high.contains(i)),
                    "{seed}: {low:?} {high:?}"
                );
            }
        }
    }

    #[test]
    fn pieces_fit_the_sex_and_one_per_slot() {
        let by_id = |id: u32| {
            SETS.iter()
                .find(|s| s.pieces.contains(&id) || s.cloak == id)
        };
        for seed in 0..3000u64 {
            let sex = (seed % 2) as u32;
            let l = look(seed, sex, 100, Kind::Pro, 6, &any);
            for id in &l {
                if let Some(s) = by_id(*id) {
                    assert!(
                        s.sex == sex || s.cloak == *id,
                        "{seed}: {} on sex {sex}",
                        s.name
                    );
                    assert_eq!(s.season, Season::Always);
                }
            }
            let mut sorted = l.clone();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted.len(), l.len(), "{seed}: {l:?}");
        }
    }

    #[test]
    fn santa_only_in_december() {
        let xmas_ids: Vec<u32> = SETS
            .iter()
            .filter(|s| s.season == Season::December)
            .flat_map(|s| s.pieces)
            .collect();
        let count = |month| {
            (0..4000u64)
                .filter(|&s| {
                    look(s, (s % 2) as u32, 100, Kind::Casual, month, &any)
                        .iter()
                        .any(|i| xmas_ids.contains(i))
                })
                .count()
        };
        assert_eq!(count(11), 0);
        assert_eq!(count(1), 0);
        let dec = count(12);
        // half of the 60 % that wear fashion
        assert!((1000..1400).contains(&dec), "{dec}");
    }

    #[test]
    fn missing_items_are_left_out() {
        let l = look(7, 0, 100, Kind::Pro, 6, &|id| id < 15000);
        assert!(l.iter().all(|&i| i < 15000));
    }

    #[test]
    fn months_from_days() {
        assert_eq!(month_of_days(0), 1); // 1970-01-01
        assert_eq!(month_of_days(20_795), 12); // 2026-12-08
        assert_eq!(month_of_days(20_819), 1); // 2027-01-01
    }
}
