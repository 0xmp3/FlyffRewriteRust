//! The bot's buff list (Plan/60 §11.4 buff apply / expiry; WP-TEST-19): the own buffs from `SetSkillState`,
//! `RemoveSkillInfluence` and `RemoveAllSkillInfluence` (Plan/17 §7.10), kept like the browser's `BuffSet`
//! (`web/src/features/buffs/buffSet.ts`): one entry per `(buff_type, buff_id)`; a second `SetSkillState` with the same key
//! refreshes the entry. The list records *when* (bot frame) each change arrived, so a scenario can say "the buff was removed
//! after `total_ms`".

use flyff_proto::pb;
use std::collections::{BTreeMap, HashMap};

/// `BUFF_ITEM`.
pub const BUFF_ITEM: u32 = 0;
/// `BUFF_SKILL`.
pub const BUFF_SKILL: u32 = 1;

/// How many events the log keeps.
const EVENT_CAP: usize = 512;

/// One buff on the own mover.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuffEntry {
    /// `BUFF_*`.
    pub kind: u32,
    /// The skill or item id.
    pub id: u32,
    /// The level (for `BUFF_ITEM2` the seconds remaining).
    pub level: i32,
    /// The total duration the server announced.
    pub total_ms: u32,
    /// The bot frame the (last) `SetSkillState` arrived at.
    pub frame: u64,
    /// The server frame (`ServerBatch.server_frame`) of that message.
    pub server_frame: u64,
}

/// What changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuffEventKind {
    /// A buff was added or refreshed.
    Set(BuffEntry),
    /// `RemoveSkillInfluence`.
    Removed {
        /// `BUFF_*`.
        kind: u32,
        /// Id.
        id: u32,
        /// Whether the bot had it.
        known: bool,
    },
    /// `RemoveAllSkillInfluence`.
    RemovedAll {
        /// How many entries it cleared.
        count: usize,
    },
}

/// One change with its time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuffEvent {
    /// The bot frame.
    pub frame: u64,
    /// The server frame of the carrying batch.
    pub server_frame: u64,
    /// What.
    pub kind: BuffEventKind,
}

/// The own buffs.
#[derive(Clone, Debug, Default)]
pub struct BuffMirror {
    entries: BTreeMap<(u32, u32), BuffEntry>,
    /// Every change in order (bounded).
    pub events: Vec<BuffEvent>,
    /// `SetSkillState` messages for the own mover.
    pub sets: u64,
    /// Messages for other movers (kept in `others`).
    pub foreign: u64,
    /// The skill and item buffs seen on other movers, by object: `(kind, id)` -> the bot frame it runs out at (party buffs,
    /// session 46: an Assist casts again what wore off a member). A mover that came into view with buffs on is not known here
    /// until the next cast (a buff cast twice only refreshes).
    others: HashMap<u32, HashMap<(u32, u32), u64>>,
}

impl BuffMirror {
    fn log(&mut self, e: BuffEvent) {
        if self.events.len() >= EVENT_CAP {
            self.events.remove(0);
        }
        self.events.push(e);
    }

    /// The buff list of the own `SpawnSelf` (join, world change, re-attach): replaces everything. `remain_ms` is what is
    /// left, which is what the entry's `total_ms` holds for a buff that came with a join.
    pub fn on_join(&mut self, list: &[pb::Buff], frame: u64, server_frame: u64) {
        self.entries.clear();
        for b in list {
            let e = BuffEntry {
                kind: b.r#type,
                id: b.id,
                level: i32::try_from(b.level).unwrap_or(i32::MAX),
                total_ms: b.remain_ms,
                frame,
                server_frame,
            };
            self.entries.insert((e.kind, e.id), e);
        }
    }

    /// `SetSkillState` (`me` is the own object id; a buff of another mover is not tracked).
    pub fn on_set(&mut self, me: u32, m: &pb::SetSkillState, frame: u64, server_frame: u64) {
        if me == 0 || m.target != me {
            self.foreign += 1;
            if m.target != 0 {
                if self.others.len() > 512 {
                    self.others
                        .retain(|_, b| b.values().any(|until| *until > frame));
                }
                let until = frame + u64::from(m.total_ms) * 60 / 1000;
                self.others
                    .entry(m.target)
                    .or_default()
                    .insert((m.buff_type, m.buff_id), until);
            }
            return;
        }
        let e = BuffEntry {
            kind: m.buff_type,
            id: m.buff_id,
            level: m.level,
            total_ms: m.total_ms,
            frame,
            server_frame,
        };
        self.sets += 1;
        self.entries.insert((e.kind, e.id), e.clone());
        self.log(BuffEvent {
            frame,
            server_frame,
            kind: BuffEventKind::Set(e),
        });
    }

    /// `RemoveSkillInfluence` addressed to the object `obj` (the header).
    pub fn on_remove(
        &mut self,
        me: u32,
        obj: u32,
        m: &pb::RemoveSkillInfluence,
        frame: u64,
        server_frame: u64,
    ) {
        if me == 0 || (obj != me && obj != 0) {
            self.foreign += 1;
            if let Some(b) = self.others.get_mut(&obj) {
                b.remove(&(m.buff_type, m.buff_id));
            }
            return;
        }
        let known = self.entries.remove(&(m.buff_type, m.buff_id)).is_some();
        self.log(BuffEvent {
            frame,
            server_frame,
            kind: BuffEventKind::Removed {
                kind: m.buff_type,
                id: m.buff_id,
                known,
            },
        });
    }

    /// `RemoveAllSkillInfluence` of object `obj`.
    pub fn on_remove_all(&mut self, me: u32, obj: u32, frame: u64, server_frame: u64) {
        if me == 0 || (obj != me && obj != 0) {
            self.foreign += 1;
            self.others.remove(&obj);
            return;
        }
        let count = self.entries.len();
        self.entries.clear();
        self.log(BuffEvent {
            frame,
            server_frame,
            kind: BuffEventKind::RemovedAll { count },
        });
    }

    /// The world changed or the bot left: the buffs are forgotten (the join batch re-sends them).
    pub fn clear(&mut self) {
        self.entries.clear();
        self.others.clear();
    }

    /// The entry `(kind, id)`.
    pub fn get(&self, kind: u32, id: u32) -> Option<&BuffEntry> {
        self.entries.get(&(kind, id))
    }

    /// The bot has the buff.
    pub fn has(&self, kind: u32, id: u32) -> bool {
        self.entries.contains_key(&(kind, id))
    }

    /// Another mover `obj` has the buff at bot frame `now`, as far as the bot saw it cast (a total-time estimate: the bot
    /// frame of the `SetSkillState` plus its `total_ms`).
    pub fn other_has(&self, obj: u32, kind: u32, id: u32, now: u64) -> bool {
        self.others
            .get(&obj)
            .and_then(|b| b.get(&(kind, id)))
            .is_some_and(|until| *until > now)
    }

    /// The entries in key order.
    pub fn all(&self) -> impl Iterator<Item = &BuffEntry> {
        self.entries.values()
    }

    /// Buffs on the mover.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` when there is none.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The last add of `(kind, id)` and, if the buff is gone since, the server frame of the removal (`RemoveSkillInfluence` of the
    /// key or `RemoveAllSkillInfluence`). `None` when the bot never saw the buff added.
    pub fn lifetime(&self, kind: u32, id: u32) -> Option<(BuffEntry, Option<u64>)> {
        let i = self.events.iter().rposition(
            |e| matches!(&e.kind, BuffEventKind::Set(b) if b.kind == kind && b.id == id),
        )?;
        let BuffEventKind::Set(set) = &self.events.get(i)?.kind else {
            return None;
        };
        let gone = self.events.iter().skip(i + 1).find_map(|e| match &e.kind {
            BuffEventKind::Removed { kind: k, id: n, .. } if *k == kind && *n == id => {
                Some(e.server_frame)
            }
            BuffEventKind::RemovedAll { .. } => Some(e.server_frame),
            _ => None,
        });
        Some((set.clone(), gone))
    }

    /// The server frame of the last `Removed` event of `(kind, id)`.
    pub fn removed_at(&self, kind: u32, id: u32) -> Option<u64> {
        self.events.iter().rev().find_map(|e| match &e.kind {
            BuffEventKind::Removed { kind: k, id: i, .. } if *k == kind && *i == id => {
                Some(e.server_frame)
            }
            _ => None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(target: u32, kind: u32, id: u32, total: u32) -> pb::SetSkillState {
        pb::SetSkillState {
            target,
            buff_type: kind,
            buff_id: id,
            level: 20,
            total_ms: total,
        }
    }

    #[test]
    fn own_buffs_are_kept_refreshed_and_removed() {
        let mut b = BuffMirror::default();
        b.on_set(9, &set(9, BUFF_SKILL, 100, 60_000), 10, 40);
        b.on_set(9, &set(3, BUFF_SKILL, 101, 60_000), 11, 44);
        assert!(b.has(BUFF_SKILL, 100) && !b.has(BUFF_SKILL, 101));
        assert_eq!((b.sets, b.foreign), (1, 1));
        // a refresh replaces the entry
        b.on_set(9, &set(9, BUFF_SKILL, 100, 120_000), 20, 80);
        assert_eq!(b.get(BUFF_SKILL, 100).map(|e| e.total_ms), Some(120_000));
        assert_eq!(b.len(), 1);
        b.on_remove(
            9,
            9,
            &pb::RemoveSkillInfluence {
                buff_type: BUFF_SKILL,
                buff_id: 100,
            },
            30,
            120,
        );
        assert!(b.is_empty());
        assert_eq!(b.removed_at(BUFF_SKILL, 100), Some(120));
    }

    #[test]
    fn remove_all_clears_and_counts() {
        let mut b = BuffMirror::default();
        b.on_set(1, &set(1, BUFF_ITEM, 5, 1000), 1, 4);
        b.on_set(1, &set(1, BUFF_SKILL, 6, 1000), 1, 4);
        b.on_remove_all(1, 1, 2, 8);
        assert!(b.is_empty());
        assert!(matches!(
            b.events.last().map(|e| &e.kind),
            Some(BuffEventKind::RemovedAll { count: 2 })
        ));
        // a message for another mover is not ours
        b.on_remove_all(1, 77, 3, 12);
        assert_eq!(b.foreign, 1);
    }
}

#[cfg(test)]
mod lifetime_tests {
    use super::*;

    #[test]
    fn a_lifetime_runs_from_the_last_add_to_the_removal_after_it() {
        let mut b = BuffMirror::default();
        let m = |total| pb::SetSkillState {
            target: 1,
            buff_type: BUFF_SKILL,
            buff_id: 9,
            level: 1,
            total_ms: total,
        };
        assert!(b.lifetime(BUFF_SKILL, 9).is_none());
        b.on_set(1, &m(1000), 1, 40);
        let (s, gone) = b.lifetime(BUFF_SKILL, 9).unwrap();
        assert_eq!((s.server_frame, gone), (40, None));
        // a refresh restarts the lifetime
        b.on_set(1, &m(2000), 2, 80);
        b.on_remove(
            1,
            1,
            &pb::RemoveSkillInfluence {
                buff_type: BUFF_SKILL,
                buff_id: 9,
            },
            3,
            200,
        );
        let (s, gone) = b.lifetime(BUFF_SKILL, 9).unwrap();
        assert_eq!((s.server_frame, s.total_ms, gone), (80, 2000, Some(200)));
        // removed by RemoveAll counts too
        b.on_set(1, &m(500), 4, 300);
        b.on_remove_all(1, 1, 5, 400);
        assert_eq!(b.lifetime(BUFF_SKILL, 9).map(|l| l.1), Some(Some(400)));
    }
}
