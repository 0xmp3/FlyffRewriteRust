//! The file in the server home that remembers the bots (#162).
//!
//! Who a bot is follows from its index, and its character is found by its account ([`super::accounts`]). So a missing or
//! damaged file costs little: the last places are in the database too, as of the last save, and the classes are dealt
//! again. That gives everybody the same one, unless the shares were changed since; and always one that fits the job.

use crate::types::{BotIndex, Class, Place};
use flyff_common::CharacterId;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Error, ErrorKind};
use std::path::{Path, PathBuf};

/// The file's name, in the server home.
pub const FILE: &str = "playerbots.json";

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
    /// Reads the file of `home`. A missing one is an empty store; a damaged one too, and it is kept beside the new one
    /// as `playerbots.json.bad`.
    pub fn open(home: &Path) -> Self {
        let path = home.join(FILE);
        let bots = match read(&path) {
            Ok(bots) => bots,
            Err(e) if e.kind() == ErrorKind::NotFound => BTreeMap::new(),
            Err(e) => {
                let bad = path.with_extension("json.bad");
                let kept = std::fs::rename(&path, &bad);
                tracing::warn!(
                    target: "ours::bots",
                    "{}: {e}. The bots' places are taken from the database instead; the damaged file: {}",
                    path.display(),
                    match kept {
                        Ok(()) => format!("kept as {}", bad.display()),
                        Err(e) => format!("not moved away ({e})"),
                    }
                );
                BTreeMap::new()
            }
        };
        Self { path, bots }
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

    /// Writes the file, through a second one: a crash leaves the old file or the new one, never half of it.
    pub fn save(&self) -> std::io::Result<()> {
        let contents = Contents {
            version: VERSION,
            bots: self.bots.clone(),
        };
        let mut text = serde_json::to_string_pretty(&contents).map_err(Error::other)?;
        text.push('\n');
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &self.path)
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
        }
    }

    /// The first version's file, before there were classes.
    #[test]
    fn an_entry_without_a_class_is_read() {
        let home = tempfile::tempdir().unwrap();
        let old = r#"{"version": 1, "bots": {"3": {"character": 7,
            "place": {"world": 1, "x": 6968.5, "z": 3328.25}, "level": 9, "new": false}}}"#;
        std::fs::write(home.path().join(FILE), old).unwrap();
        let expected = Record {
            class: None,
            ..record(7, 9)
        };
        let s = Store::open(home.path());
        assert_eq!(s.get(BotIndex(3)), Some(&expected));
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
