//! The player-data cache of the bot (Plan/21 §3, ref/05 §5; WP-SOCIAL-08 f, WP-SOCIAL-24): what the browser keeps in `playerDataOf` -
//! name, job, level, sex, version and the login number of every character the server told about. `QueryPlayerDataNtf` is the answer to a
//! query (and what the join batch pushes for friends and guild mates), `UpdatePlayerData` the push to the contact set when a level, a job, a
//! rename or a login changes, `PresenceLogout` the push of a logout, `QuerySetPlayerNameNtf` the rename of a character. Every message is also
//! recorded with the global sequence number of the fight log, so "ONE `UpdatePlayerData` for a `/lv`" and "a stranger gets nothing" are
//! exact statements.

use flyff_proto::pb;
use std::collections::BTreeMap;

/// Records kept per list.
const CAP: usize = 4_000;

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() >= CAP {
        v.drain(..CAP / 10);
    }
    v.push(x);
}

/// One cached character.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    /// The name (empty until a `QueryPlayerDataNtf` or a rename brought it).
    pub name: String,
    /// Job.
    pub job: u32,
    /// Level.
    pub level: u32,
    /// Sex.
    pub sex: u32,
    /// The data version.
    pub version: i32,
    /// `0` offline, else the channel / multi number.
    pub login: u32,
}

/// What kind of message touched the cache.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `QueryPlayerDataNtf`.
    Query,
    /// `UpdatePlayerData`.
    Update,
    /// `PresenceLogout`.
    Logout,
    /// `QuerySetPlayerNameNtf`.
    Rename,
}

/// One message with when it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// Which message.
    pub kind: Kind,
    /// The character.
    pub id: u32,
    /// The cache entry after the message.
    pub after: Entry,
}

/// The cache.
#[derive(Clone, Debug, Default)]
pub struct PlayerCache {
    /// Every character the bot heard about.
    pub entries: BTreeMap<u32, Entry>,
    /// Every message in order.
    pub records: Vec<Record>,
}

impl PlayerCache {
    fn touch(&mut self, id: u32, seq: u64, frame: u64, kind: Kind, f: impl FnOnce(&mut Entry)) {
        let e = self.entries.entry(id).or_default();
        f(e);
        let after = e.clone();
        push_capped(
            &mut self.records,
            Record {
                seq,
                frame,
                kind,
                id,
                after,
            },
        );
    }

    /// `QueryPlayerDataNtf`.
    pub fn on_query(&mut self, m: &pb::QueryPlayerDataNtf, seq: u64, frame: u64) {
        self.touch(m.id_player, seq, frame, Kind::Query, |e| {
            e.name.clone_from(&m.name);
            if let Some(d) = m.data.as_ref() {
                e.job = d.job;
                e.level = d.level;
                e.sex = d.sex;
                e.version = d.version;
                e.login = d.login;
            }
        });
    }

    /// `UpdatePlayerData`.
    pub fn on_update(&mut self, m: &pb::UpdatePlayerData, seq: u64, frame: u64) {
        self.touch(m.id_player, seq, frame, Kind::Update, |e| {
            if let Some(d) = m.data.as_ref() {
                e.job = d.job;
                e.level = d.level;
                e.sex = d.sex;
                e.version = d.version;
                e.login = d.login;
            }
        });
    }

    /// `PresenceLogout`.
    pub fn on_logout(&mut self, m: &pb::PresenceLogout, seq: u64, frame: u64) {
        self.touch(m.id_player, seq, frame, Kind::Logout, |e| e.login = 0);
    }

    /// `QuerySetPlayerNameNtf`.
    pub fn on_rename(&mut self, m: &pb::QuerySetPlayerNameNtf, seq: u64, frame: u64) {
        self.touch(m.id_player, seq, frame, Kind::Rename, |e| {
            e.name.clone_from(&m.name);
        });
    }

    /// The entry of a character.
    pub fn get(&self, id: u32) -> Option<&Entry> {
        self.entries.get(&id)
    }

    /// The id of the character named `name` (case-insensitive).
    pub fn id_of(&self, name: &str) -> Option<u32> {
        self.entries
            .iter()
            .find(|(_, e)| e.name.eq_ignore_ascii_case(name))
            .map(|(id, _)| *id)
    }

    /// The messages about `id` after `seq`, of `kind`.
    pub fn since(&self, id: u32, kind: Kind, seq: u64) -> Vec<&Record> {
        self.records
            .iter()
            .filter(|r| r.id == id && r.kind == kind && r.seq > seq)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(level: u32, login: u32, version: i32) -> Option<pb::PlayerData> {
        Some(pb::PlayerData {
            job: 0,
            level,
            sex: 1,
            version,
            login,
        })
    }

    #[test]
    fn query_update_logout_and_rename_build_one_entry() {
        let mut c = PlayerCache::default();
        c.on_query(
            &pb::QueryPlayerDataNtf {
                id_player: 5,
                name: "Ann".into(),
                data: data(10, 1, 3),
            },
            1,
            1,
        );
        c.on_update(
            &pb::UpdatePlayerData {
                id_player: 5,
                data: data(20, 1, 4),
            },
            2,
            2,
        );
        let e = c.get(5).unwrap();
        assert_eq!((e.name.as_str(), e.level, e.version), ("Ann", 20, 4));
        c.on_logout(&pb::PresenceLogout { id_player: 5 }, 3, 3);
        assert_eq!(c.get(5).unwrap().login, 0);
        c.on_rename(
            &pb::QuerySetPlayerNameNtf {
                id_player: 5,
                name: "Anna".into(),
            },
            4,
            4,
        );
        assert_eq!(c.id_of("ANNA"), Some(5));
        assert_eq!(c.id_of("Ann"), None);
        assert_eq!(c.since(5, Kind::Update, 0).len(), 1);
        assert_eq!(c.since(5, Kind::Update, 2).len(), 0);
        assert_eq!(c.since(5, Kind::Logout, 0)[0].after.login, 0);
        assert_eq!(c.records.len(), 4);
    }
}
