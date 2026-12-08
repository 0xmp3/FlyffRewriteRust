//! The bots' stored personalities: `data/playerbots.json` in the server's home, one [`Identity`] per bot account. Drawn once
//! ([`names::deal`], [`names::draw_as`]) when a bot has none, then read back at every start, so a change of the draw tables leaves the existing bots
//! as they are (`notes/playerbots.md`, "Review of the plan", item 3). A file beside the database, not a table: it is written only at
//! start, before the bots log in, and needs no migration; `bots.reset` removes it with the characters.
//!
//! Only the identity is stored (kind, archetype, stat weights, sex); how a kind rests and which monster levels it hunts follows
//! from today's code ([`Personality::of`]), so tuning reaches the existing bots.

use super::gate::Spot;
use super::names::{self, Identity, Personality};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The file's name, in `<home>/data`.
pub const FILE: &str = "playerbots.json";

/// The format's version.
const VERSION: u32 = 1;

#[derive(serde::Serialize, serde::Deserialize, Default)]
struct File {
    version: u32,
    /// By account name.
    bots: BTreeMap<String, Identity>,
    /// Each bot's character and last place, by account name (activity gating, [`super::gate`]): a bot's place decides when it logs
    /// in. Absent in files of before session 40 (no new version: a missing map is an empty one).
    #[serde(default)]
    spots: BTreeMap<String, Known>,
    /// The class shares the bots were dealt by ([`names::Shares`], the `bots.share_*` settings; empty in files of before session
    /// 46). When the table changes, the bots that never logged in (no spot) are dealt again, once, so the new shares reach an existing world;
    /// a bot that played keeps its class.
    #[serde(default)]
    shares: Vec<u32>,
    /// What each bot remembers of the players it met, by account name ([`super::friends`]; session 49, absent before).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    memory: BTreeMap<String, super::friends::Book>,
}

/// A bot's character, last place and level as the host last knew them.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Known {
    /// The character id.
    pub character: u32,
    /// Its last place.
    #[serde(flatten)]
    pub spot: Spot,
    /// Its level (0: not known, files of before session 41): the gating director re-homes a bot out of sight by it
    /// ([`super::gate::home_for`]).
    #[serde(default)]
    pub level: u32,
    /// Its home level ([`super::band`]; 0: not known, files of before session 42).
    #[serde(default)]
    pub home: u32,
    /// A shop bot's last restock, Unix seconds ([`super::stall`]; 0: never or not a shop bot).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub restocked: u64,
}

fn is_zero(v: &u64) -> bool {
    *v == 0
}

/// The stored character, last place and level of bots `0..count` (`None` for a bot never seen, or when the file cannot be read).
pub fn load_spots(path: &Path, prefix: &str, count: u32) -> Vec<Option<Known>> {
    load_spots_of(path, &numbered(prefix, count))
}

/// The accounts `prefix` and four digits of bots `0..count` (the hunters; the town bots' numbers: [`super::town::Roster`]).
fn numbered(prefix: &str, count: u32) -> Vec<String> {
    (0..count).map(|i| format!("{prefix}{i:04}")).collect()
}

/// The stored character, last place and level of each of `accounts` (by slot).
pub fn load_spots_of(path: &Path, accounts: &[String]) -> Vec<Option<Known>> {
    let file = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<File>(&t).ok())
        .unwrap_or_default();
    accounts
        .iter()
        .map(|a| file.spots.get(a).copied())
        .collect()
}

/// Writes the places of `spots` (by index) into the file, keeping everything else in it. Only a readable file is written: an
/// unreadable one is [`load_or_draw`]'s to set aside.
pub fn save_spots(path: &Path, prefix: &str, spots: &[Option<Known>]) -> std::io::Result<()> {
    let text = std::fs::read_to_string(path)?;
    let mut file: File = serde_json::from_str(&text).map_err(std::io::Error::other)?;
    for (i, s) in spots.iter().enumerate() {
        if let Some(k) = s {
            file.spots.insert(format!("{prefix}{i:04}"), *k);
        }
    }
    save(path, &file)
}

/// The stored memories of bots `0..count` (empty for a bot that remembers nobody, or when the file cannot be read).
pub fn load_memory(path: &Path, prefix: &str, count: u32) -> Vec<super::friends::Book> {
    load_memory_of(path, &numbered(prefix, count))
}

/// The stored memories of each of `accounts` (by slot).
pub fn load_memory_of(path: &Path, accounts: &[String]) -> Vec<super::friends::Book> {
    let file = std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str::<File>(&t).ok())
        .unwrap_or_default();
    accounts
        .iter()
        .map(|a| file.memory.get(a).cloned().unwrap_or_default())
        .collect()
}

/// Writes the places of `spots` and the memories of `memory` (both by index) into the file, keeping everything else in it. Only
/// a readable file is written: an unreadable one is [`load_or_draw`]'s to set aside.
pub fn save_state(
    path: &Path,
    prefix: &str,
    spots: &[Option<Known>],
    memory: &[super::friends::Book],
) -> std::io::Result<()> {
    let n = u32::try_from(spots.len().max(memory.len())).unwrap_or(u32::MAX);
    save_state_of(path, &numbered(prefix, n), spots, memory)
}

/// [`save_state`] for `accounts` (by slot).
pub fn save_state_of(
    path: &Path,
    accounts: &[String],
    spots: &[Option<Known>],
    memory: &[super::friends::Book],
) -> std::io::Result<()> {
    let text = std::fs::read_to_string(path)?;
    let mut file: File = serde_json::from_str(&text).map_err(std::io::Error::other)?;
    for (a, s) in accounts.iter().zip(spots) {
        if let Some(k) = s {
            file.spots.insert(a.clone(), *k);
        }
    }
    for (a, m) in accounts.iter().zip(memory) {
        let key = a.clone();
        if m.is_empty() {
            file.memory.remove(&key);
        } else {
            file.memory.insert(key, m.clone());
        }
    }
    save(path, &file)
}

/// The file in `home`.
pub fn path_in(home: &Path) -> PathBuf {
    home.join("data").join(FILE)
}

/// What [`load_or_draw`] did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    /// Bots whose personality was read from the file.
    pub kept: usize,
    /// Bots that got a new one (and it was saved).
    pub drawn: usize,
    /// The file was unreadable and set aside (`.bad`): every bot was drawn again.
    pub set_aside: bool,
    /// Of the drawn ones, bots that had a personality but never logged in, dealt again for a changed share table.
    pub redealt: usize,
}

/// The personalities of bots `0..count` (accounts `prefix` and four digits), classes dealt by `shares`: the stored ones, the others
/// drawn and saved (and, when `shares` changed since the last start, the ones that never logged in dealt again). Entries of
/// accounts beyond `count` stay in the file (a lower count later keeps them). An unreadable file is renamed to `playerbots.json.bad`
/// and the draw starts anew; a file that cannot be written only costs the storing (the bots play with the drawn ones).
pub fn load_or_draw(
    path: &Path,
    prefix: &str,
    count: u32,
    shares: &names::Shares,
) -> (Vec<Personality>, Loaded, Option<String>) {
    load_or_draw_roster(path, prefix, &super::town::Roster::hunters(count), shares)
}

/// [`load_or_draw`] for every role of `roster` (by slot): the hunters as before; the idlers dealt by `shares` among themselves;
/// the buff sellers get their fixed class ([`super::town::Roster::fixed_archetype`]), and a stored one of another class is
/// drawn again.
pub fn load_or_draw_roster(
    path: &Path,
    prefix: &str,
    roster: &super::town::Roster,
    shares: &names::Shares,
) -> (Vec<Personality>, Loaded, Option<String>) {
    let count = roster.len();
    let mut out = Loaded::default();
    let mut warning = None;
    let mut file = match std::fs::read_to_string(path) {
        Ok(text) => match serde_json::from_str::<File>(&text) {
            Ok(f) if f.version == VERSION => f,
            r => {
                let why = match r {
                    Ok(f) => format!("unknown version {}", f.version),
                    Err(e) => e.to_string(),
                };
                let bad = path.with_extension("json.bad");
                let _ = std::fs::rename(path, &bad);
                out.set_aside = true;
                warning = Some(format!(
                    "{} unreadable ({why}): set aside as {}, personalities drawn anew",
                    path.display(),
                    bad.display()
                ));
                File::default()
            }
        },
        Err(_) => File::default(),
    };
    file.version = VERSION;
    // a changed share table: the bots that never played are dealt again (their kind and sex come from the index, as before)
    let shares = names::usable(shares);
    let redeal = file.shares != shares;
    file.shares = shares.to_vec();
    // the kept ones first, so the new ones are dealt around them (the classes keep their shares after a raised count too)
    let accounts = roster.accounts(prefix);
    // a build of all zeros would leave the stat points nowhere to go: drawn again
    let kept: Vec<Option<Identity>> = accounts
        .iter()
        .enumerate()
        .map(|(slot, a)| {
            let fixed = roster.fixed_archetype(slot as u32);
            file.bots
                .get(a)
                .copied()
                .filter(|id| id.build.iter().any(|w| *w > 0))
                .filter(|id| fixed.is_none_or(|f| f == id.archetype))
                .filter(|_| fixed.is_some() || !redeal || file.spots.contains_key(a))
        })
        .collect();
    // the class counts the dealing keeps even, one table per role (the idlers' classes do not tilt the hunters')
    let group = |slot: u32| usize::from(roster.role(slot) != super::town::Role::Hunter);
    let mut counts = [[0u32; 9]; 2];
    for (slot, id) in kept.iter().enumerate() {
        if let Some(id) = id {
            counts[group(slot as u32)][id.archetype.slot()] += 1;
        }
    }
    let mut all = Vec::with_capacity(count as usize);
    for (slot, (account, id)) in (0..count).zip(accounts.into_iter().zip(kept)) {
        let id = match id {
            Some(id) => {
                out.kept += 1;
                id
            }
            None => {
                let n = roster.number(slot);
                let c = &mut counts[group(slot)];
                let archetype = roster
                    .fixed_archetype(slot)
                    .unwrap_or_else(|| names::deal(n, c, &shares));
                let id = names::draw_as(n, archetype);
                c[id.archetype.slot()] += 1;
                if file.bots.insert(account, id).is_some() {
                    out.redealt += 1;
                }
                out.drawn += 1;
                id
            }
        };
        all.push(Personality::of(id));
    }
    if (out.drawn > 0 || redeal)
        && let Err(e) = save(path, &file)
    {
        warning = Some(format!(
            "{}: the personalities were not saved: {e}",
            path.display()
        ));
    }
    (all, out, warning)
}

/// Writes through a temporary file, so a crash leaves the old file or the new one.
fn save(path: &Path, file: &File) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = serde_json::to_string_pretty(file).map_err(std::io::Error::other)?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text + "\n")?;
    std::fs::rename(&tmp, path)
}

/// Removes the file (`bots.reset`): the next start draws every bot again. A missing file is no error.
pub fn remove(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::playerbots::names::{Archetype, Kind};

    fn temp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("flyff-bot-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d.join("data").join(FILE)
    }

    #[test]
    fn memories_are_kept() {
        let p = temp("memory");
        let _ = load_or_draw(&p, "pbot", 3, &Archetype::shares());
        let mut book = crate::playerbots::friends::Book::new();
        book.insert(
            7,
            crate::playerbots::friends::Memory {
                name: "Neo".into(),
                party_s: 600,
                friend: true,
                ..Default::default()
            },
        );
        save_state(
            &p,
            "pbot",
            &[None, None, None],
            &[Default::default(), book.clone(), Default::default()],
        )
        .unwrap();
        let back = load_memory(&p, "pbot", 3);
        assert_eq!(back[1], book);
        assert!(back[0].is_empty() && back[2].is_empty());
        // the identities stay
        let (_, l, _) = load_or_draw(&p, "pbot", 3, &Archetype::shares());
        assert_eq!(l.kept, 3);
    }

    #[test]
    fn drawn_once_then_kept() {
        let p = temp("kept");
        let (a, l, w) = load_or_draw(&p, "pbot", 5, &Archetype::shares());
        assert_eq!((l.kept, l.drawn, w), (0, 5, None));
        assert_eq!(a[3].identity(), names::draw(3));
        // a stored bot keeps its identity even when the draw would now give another one
        let text = std::fs::read_to_string(&p).unwrap();
        let mut f: File = serde_json::from_str(&text).unwrap();
        let changed = Identity {
            kind: Kind::Pro,
            archetype: Archetype::FullAssist,
            build: [0, 0, 0, 100],
            sex: 1,
        };
        f.bots.insert("pbot0002".to_owned(), changed);
        save(&p, &f).unwrap();
        let (b, l, _) = load_or_draw(&p, "pbot", 7, &Archetype::shares());
        assert_eq!((l.kept, l.drawn), (5, 2));
        assert_eq!(b[2].identity(), changed);
        assert_eq!(b[2].level_ideal, 1, "the pro's tuning comes from the code");
        // the new ones are dealt around the kept ones: bot 2 took the Full Assist's place, so the two new ones are second jobs
        assert!(b[5..].iter().all(|p| p.archetype != Archetype::FullAssist));
        // a lower count keeps the others in the file
        let (c, l, _) = load_or_draw(&p, "pbot", 2, &Archetype::shares());
        assert_eq!((c.len(), l.drawn), (2, 0));
        let f: File = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(f.bots.len(), 7);
        remove(&p).unwrap();
        remove(&p).unwrap();
        assert!(!p.exists());
    }

    #[test]
    fn spots_are_kept_beside_the_personalities() {
        let p = temp("spots");
        let _ = load_or_draw(&p, "pbot", 3, &Archetype::shares());
        assert_eq!(load_spots(&p, "pbot", 3), vec![None, None, None]);
        let s = Spot {
            world: 1,
            x: 6900.0,
            z: 3300.5,
        };
        let k = Known {
            character: 42,
            spot: s,
            level: 61,
            home: 58,
            restocked: 0,
        };
        save_spots(&p, "pbot", &[None, Some(k)]).unwrap();
        assert_eq!(load_spots(&p, "pbot", 3), vec![None, Some(k), None]);
        // the personalities are untouched and a later draw keeps the places
        let (a, l, _) = load_or_draw(&p, "pbot", 4, &Archetype::shares());
        assert_eq!((a.len(), l.kept, l.drawn), (4, 3, 1));
        assert_eq!(load_spots(&p, "pbot", 2)[1], Some(k));
        // a place of before session 41 (no level) reads as level 0
        let text = std::fs::read_to_string(&p).unwrap().replace(
            ",
      \"level\": 61",
            "",
        );
        assert!(!text.contains("level"), "{text}");
        std::fs::write(&p, text).unwrap();
        assert_eq!(load_spots(&p, "pbot", 2)[1].unwrap().level, 0);
    }

    /// A changed share table (session 46: more Ringmasters) deals the bots that never logged in again, once; the ones that
    /// played keep their class.
    #[test]
    fn a_new_share_table_reaches_the_bots_that_never_played() {
        let p = temp("shares");
        let _ = load_or_draw(&p, "pbot", 100, &Archetype::shares());
        // an older world: dealt by another table (every bot a Blade), bots 0..10 played
        let mut f: File = serde_json::from_str(&std::fs::read_to_string(&p).unwrap()).unwrap();
        f.shares.clear();
        for id in f.bots.values_mut() {
            id.archetype = Archetype::Blade;
        }
        save(&p, &f).unwrap();
        let k = Known {
            character: 1,
            spot: Spot {
                world: 1,
                x: 0.0,
                z: 0.0,
            },
            level: 30,
            home: 30,
            restocked: 0,
        };
        save_spots(&p, "pbot", &[Some(k); 10]).unwrap();
        let (a, l, w) = load_or_draw(&p, "pbot", 100, &Archetype::shares());
        assert_eq!((l.kept, l.drawn, l.redealt, w), (10, 90, 90, None));
        assert!(a[..10].iter().all(|p| p.archetype == Archetype::Blade));
        let mut c = [0u32; 9];
        for p in &a {
            c[p.archetype.slot()] += 1;
        }
        // the ten Blades that played are more than their 11; every other class gets its share of the hundred
        assert_eq!(c[Archetype::Ringmaster.slot()], 19, "{c:?}");
        assert_eq!(c[Archetype::FullAssist.slot()], 4, "{c:?}");
        // once only, and the kind and sex stay those of the index
        assert_eq!(
            a[50].identity().sex,
            names::draw_as(50, a[50].archetype).sex
        );
        let (_, l, _) = load_or_draw(&p, "pbot", 100, &Archetype::shares());
        assert_eq!((l.kept, l.drawn), (100, 0));
        // the user's own weights (the play settings): only Ringmasters for the ones that never played
        let mut w = [0u32; 9];
        w[Archetype::Ringmaster.slot()] = 1;
        let (a, l, _) = load_or_draw(&p, "pbot", 100, &w);
        assert_eq!((l.kept, l.redealt), (10, 90));
        assert!(a[10..].iter().all(|p| p.archetype == Archetype::Ringmaster));
    }

    #[test]
    fn unreadable_file_is_set_aside() {
        let p = temp("bad");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "{ not json").unwrap();
        let (a, l, w) = load_or_draw(&p, "pbot", 3, &Archetype::shares());
        assert!(l.set_aside && w.is_some());
        assert_eq!((a.len(), l.drawn), (3, 3));
        assert!(p.with_extension("json.bad").exists());
        assert!(p.exists());
    }
}
