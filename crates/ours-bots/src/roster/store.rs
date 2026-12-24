//! The file in the server home that remembers the bots (#162).
//!
//! Who a bot is follows from its index, and its character is found by its account ([`super::accounts`]). So a missing or
//! damaged file costs little. Its [`COPY`] is read then. Without that one too the last places are in the database too, as of the last save, and the classes are dealt
//! again. That gives everybody the same one if neither the settings nor the bots' home levels have changed since; and always one
//! that fits the job, so a Billposter may become a Ringmaster.

use super::bands::Home;
use crate::types::{BotIndex, Class, Place};
use flyff_common::CharacterId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Error, ErrorKind, Write};
use std::path::{Path, PathBuf};

/// The file's name, in the server home.
pub const FILE: &str = "playerbots.json";
/// The second copy, written after each save of [`FILE`], and read only when that one is missing or damaged (#210): a bot that
/// has played would be dealt a class that its stats and gear are not made for.
pub const COPY: &str = "playerbots.copy.json";

/// The format's version. A file of another version counts as damaged.
const VERSION: u32 = 1;

/// What is remembered of one bot.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    /// Its character. When the bot has another one now, the rest is about somebody else.
    pub character: CharacterId,
    /// Where it was last.
    pub place: Place,
    /// Its level then.
    pub level: u32,
    /// It has not been given its whole start yet.
    pub new: bool,
    /// Its class. None in the files of the first version: it is dealt one then, and keeps it.
    #[serde(default)]
    pub class: Option<Class>,
    /// Where it lives. None in the files of before #181: it is given one then.
    #[serde(default)]
    pub home: Option<Home>,
}

#[derive(Serialize, Deserialize)]
struct Contents {
    version: u32,
    /// By bot index.
    bots: BTreeMap<u32, Record>,
}

/// The remembered bots, and where they are written.
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    bots: BTreeMap<u32, Record>,
}

impl Store {
    /// Reads the file of `home`, or its [`COPY`] when it is missing or damaged. Without both the store is empty. A damaged
    /// file is kept beside the new one as `playerbots.json.bad`.
    pub fn open(home: &Path) -> Self {
        let path = home.join(FILE);
        let bots = match read(&path) {
            Ok(bots) => bots,
            Err(e) if e.kind() == ErrorKind::NotFound => copy(home),
            Err(e) => {
                let bad = path.with_extension("json.bad");
                let kept = std::fs::rename(&path, &bad);
                tracing::warn!(
                    target: "ours::bots",
                    "{}: {e}. The damaged file: {}",
                    path.display(),
                    match kept {
                        Ok(()) => format!("kept as {}", bad.display()),
                        Err(e) => format!("not moved away ({e})"),
                    }
                );
                copy(home)
            }
        };
        Self { path, bots }
    }

    /// What the file of `home` says, by bot index. For a look from outside: nothing is moved or written, and a file that
    /// cannot be read is empty.
    pub fn peek(home: &Path) -> BTreeMap<u32, Record> {
        read(&home.join(FILE))
            .or_else(|_| read(&home.join(COPY)))
            .unwrap_or_default()
    }

    /// What is remembered of a bot.
    pub fn get(&self, index: BotIndex) -> Option<&Record> {
        self.bots.get(&index.0)
    }

    /// Remembers a bot, in memory until [`Store::save`]. Bots that are not online this time (a lower count) stay in the
    /// file.
    pub fn set(&mut self, index: BotIndex, record: Record) {
        self.bots.insert(index.0, record);
    }

    /// Writes the file, through a second one: a crash leaves the old file or the new one, never half of it. Then its
    /// [`COPY`], once the file is on the disk: a power cut can damage one of the two, not both.
    pub fn save(&self) -> std::io::Result<()> {
        let contents = Contents {
            version: VERSION,
            bots: self.bots.clone(),
        };
        let mut text = serde_json::to_string_pretty(&contents).map_err(Error::other)?;
        text.push('\n');
        put(&self.path, &text)?;
        put(&self.path.with_file_name(COPY), &text)
    }

    /// Forgets all bots of the file of `home` but those with these characters, also in the [`COPY`]. Without any both are
    /// deleted. A missing one is no error.
    pub fn keep_only(home: &Path, characters: &[CharacterId]) -> std::io::Result<()> {
        if !characters.is_empty() {
            let mut store = Self::open(home);
            store.bots.retain(|_, r| characters.contains(&r.character));
            if !store.bots.is_empty() {
                return store.save();
            }
        }
        // the copy first: alone it would bring them back
        delete(&home.join(COPY))?;
        delete(&home.join(FILE))
    }
}

/// Writes a file whole or not at all, and has it on the disk when it returns.
fn put(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension("json.tmp");
    let mut file = std::fs::File::create(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)
}

/// The bots of the [`COPY`]; none when it cannot be read either.
fn copy(home: &Path) -> BTreeMap<u32, Record> {
    let path = home.join(COPY);
    match read(&path) {
        Ok(bots) => {
            tracing::warn!(target: "ours::bots", "the bots are taken from {}", path.display());
            bots
        }
        Err(e) => {
            if e.kind() != ErrorKind::NotFound {
                tracing::warn!(target: "ours::bots", "{}: {e}. The bots are taken from the database", path.display());
            }
            BTreeMap::new()
        }
    }
}

/// Deletes a file; a missing one is no error.
fn delete(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

// ---- the reset ----

/// The file that says how far the reset is that the settings ask for. Not in the bots' own file: that one may get lost
/// or damaged, and then a `reset = true` left in the settings would delete all bots once more.
pub const RESET_FILE: &str = "playerbots.reset";

/// How far the reset is that the settings ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reset {
    /// Not begun.
    Asked,
    /// Begun, and cut short if this is found at a start: it goes on.
    Begun,
    /// Carried out: `reset = true` does nothing any more until it was taken back once.
    Done,
}

impl Reset {
    /// What the file of `home` says. One that cannot be understood says [`Reset::Done`]: rather no reset than one that
    /// nobody asked for.
    pub fn read(home: &Path) -> Self {
        match std::fs::read_to_string(home.join(RESET_FILE)) {
            Ok(text) if text.trim() == "begun" => Self::Begun,
            Err(e) if e.kind() == ErrorKind::NotFound => Self::Asked,
            _ => Self::Done,
        }
    }

    /// Writes it down. [`Reset::Asked`]: no file.
    pub fn write(self, home: &Path) -> std::io::Result<()> {
        let path = home.join(RESET_FILE);
        let text = match self {
            Self::Asked => return delete(&path),
            Self::Begun => "begun\n",
            Self::Done => "done\n",
        };
        let tmp = path.with_extension("reset.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &path)
    }
}

fn read(path: &Path) -> std::io::Result<BTreeMap<u32, Record>> {
    let contents: Contents = serde_json::from_slice(&std::fs::read(path)?)?;
    if contents.version == VERSION {
        Ok(contents.bots)
    } else {
        Err(Error::other(format!(
            "version {} is not {VERSION}",
            contents.version
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roster::bands::Spot;
    use flyff_common::WorldId;

    fn record(character: u32, level: u32) -> Record {
        Record {
            character: CharacterId(character),
            place: Place {
                world: WorldId(1),
                x: 6968.5,
                z: 3328.25,
            },
            level,
            new: false,
            class: Some(Class::FullAssist),
            home: Some(Home {
                level: 12,
                ground: Some(Spot {
                    monster: 21,
                    entry: Place {
                        world: WorldId(1),
                        x: 7012.25,
                        z: 3300.1,
                    },
                }),
            }),
        }
    }

    /// The files of before: the first version's had no classes, the one after it no homes.
    #[test]
    fn an_entry_without_a_class_or_a_home_is_read() {
        let home = tempfile::tempdir().unwrap();
        let old = r#"{"version": 1, "bots": {"3": {"character": 7,
            "place": {"world": 1, "x": 6968.5, "z": 3328.25}, "level": 9, "new": false}}}"#;
        std::fs::write(home.path().join(FILE), old).unwrap();
        let expected = Record {
            class: None,
            home: None,
            ..record(7, 9)
        };
        let s = Store::open(home.path());
        assert_eq!(s.get(BotIndex(3)), Some(&expected));
        let old = old.replace("false}", "false, \"class\": \"full_assist\"}");
        std::fs::write(home.path().join(FILE), old).unwrap();
        let expected = Record {
            class: Some(Class::FullAssist),
            ..expected
        };
        let s = Store::open(home.path());
        assert_eq!(s.get(BotIndex(3)), Some(&expected));
    }

    #[test]
    fn a_reset_is_remembered_and_a_broken_note_asks_for_none() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        assert_eq!(Reset::read(home), Reset::Asked);
        for r in [Reset::Begun, Reset::Done, Reset::Asked, Reset::Asked] {
            r.write(home).unwrap();
            assert_eq!(Reset::read(home), r);
        }
        for broken in [&b""[..], b"beg", b"\xff\xfe"] {
            std::fs::write(home.join(RESET_FILE), broken).unwrap();
            assert_eq!(Reset::read(home), Reset::Done, "{broken:?}");
        }
    }

    #[test]
    fn what_is_saved_comes_back() {
        let home = tempfile::tempdir().unwrap();
        let mut s = Store::open(home.path());
        assert_eq!(s.get(BotIndex(0)), None);
        s.set(BotIndex(0), record(7, 3));
        s.set(BotIndex(12), record(8, 9));
        s.save().unwrap();
        // over an existing file too
        s.set(BotIndex(0), record(7, 4));
        s.save().unwrap();
        let s = Store::open(home.path());
        assert_eq!(s.get(BotIndex(0)), Some(&record(7, 4)));
        assert_eq!(s.get(BotIndex(12)), Some(&record(8, 9)));
        assert_eq!(s.get(BotIndex(1)), None);
    }

    #[test]
    fn the_copy_is_read_when_the_file_is_missing_or_damaged() {
        let home = tempfile::tempdir().unwrap();
        let (file, copy) = (home.path().join(FILE), home.path().join(COPY));
        let mut s = Store::open(home.path());
        for level in [3, 4] {
            s.set(BotIndex(0), record(7, level));
            s.save().unwrap();
        }
        let level = || {
            let peeked = Store::peek(home.path()).get(&0).map(|r| r.level);
            let opened = Store::open(home.path()).get(BotIndex(0)).map(|r| r.level);
            assert_eq!(peeked, opened);
            opened
        };
        std::fs::remove_file(&file).unwrap();
        assert_eq!(level(), Some(4), "without the file");
        std::fs::write(&file, b"{\"version\": 1, \"bo").unwrap();
        assert_eq!(level(), Some(4), "with half of it");
        assert!(!file.exists() && home.path().join("playerbots.json.bad").exists());

        // an older copy says nothing while the file is good
        s.set(BotIndex(0), record(7, 5));
        s.save().unwrap();
        let old = std::fs::read_to_string(&copy).unwrap();
        let old = old.replace("\"level\": 5", "\"level\": 2");
        std::fs::write(&copy, &old).unwrap();
        assert_eq!(level(), Some(5));
        // nor do its bots come back when the file has none
        std::fs::write(&file, b"{\"version\": 1, \"bots\": {}}").unwrap();
        assert_eq!(level(), None);
        // and the next save brings it up to date
        s.save().unwrap();
        std::fs::remove_file(&file).unwrap();
        assert_eq!(level(), Some(5));
    }

    #[test]
    fn who_is_forgotten_is_forgotten_in_the_copy_too() {
        let home = tempfile::tempdir().unwrap();
        let mut s = Store::open(home.path());
        s.set(BotIndex(0), record(7, 3));
        s.set(BotIndex(1), record(8, 3));
        s.save().unwrap();
        Store::keep_only(home.path(), &[CharacterId(8)]).unwrap();
        for f in [FILE, COPY] {
            let bots = read(&home.path().join(f)).unwrap();
            assert_eq!(bots.keys().collect::<Vec<_>>(), [&1], "{f}");
        }
        Store::keep_only(home.path(), &[]).unwrap();
        assert!([FILE, COPY].iter().all(|f| !home.path().join(f).exists()));
    }

    #[test]
    fn a_damaged_file_is_set_aside() {
        let home = tempfile::tempdir().unwrap();
        let file = home.path().join(FILE);
        let mut good = Store::open(home.path());
        good.set(BotIndex(0), record(7, 3));
        good.save().unwrap();
        let text = std::fs::read(&file).unwrap();
        let other_version = String::from_utf8(text.clone())
            .unwrap()
            .replace("\"version\": 1", "\"version\": 2")
            .into_bytes();
        assert_ne!(other_version, text);
        for damaged in [
            &b""[..],
            b"{}",
            b"\xff\xfe\x00",
            &text[..text.len() / 2],
            &other_version,
        ] {
            std::fs::write(&file, damaged).unwrap();
            std::fs::write(home.path().join(COPY), damaged).unwrap();
            assert_eq!(Store::peek(home.path()), BTreeMap::new());
            let mut s = Store::open(home.path());
            assert_eq!(s.get(BotIndex(0)), None);
            assert!(!file.exists());
            assert_eq!(
                std::fs::read(home.path().join("playerbots.json.bad")).unwrap(),
                damaged
            );
            // and the store works on
            s.set(BotIndex(0), record(7, 5));
            s.save().unwrap();
            let s = Store::open(home.path());
            assert_eq!(s.get(BotIndex(0)), Some(&record(7, 5)));
        }
    }
}
