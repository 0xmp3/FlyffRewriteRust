//! The karma of the players in view (the karma PK system before v8): the spawn messages and `SetKarma`.

use std::collections::BTreeMap;

/// `(karma, kills)` by object id.
#[derive(Clone, Debug, Default)]
pub struct KarmaMirror {
    seen: BTreeMap<u32, (i32, i32)>,
    /// The `PkRelation` messages about anybody (none may come before v8: the karma alone makes a chaotic).
    pub relations: u32,
    /// The bounty board of the last `WantedListNtf`: name and penya.
    pub wanted: Vec<(String, i64)>,
    /// The own `m_dwMode` (`ModifyMode`).
    pub mode: u32,
    /// The own running `SM_*` timers: the value of the last `SmMode` or of the join.
    pub sm: BTreeMap<usize, i64>,
}

impl KarmaMirror {
    /// The join: the mode and the timers.
    pub fn on_join(&mut self, mode: u32, sm: &[i64]) {
        self.mode = mode;
        self.sm = (0..).zip(sm.iter().copied()).filter(|t| t.1 != 0).collect();
    }

    /// `SmMode` (0: the timer ended).
    pub fn on_sm(&mut self, kind: i32, value: i64) {
        let Ok(k) = usize::try_from(kind) else { return };
        if value == 0 {
            self.sm.remove(&k);
        } else {
            self.sm.insert(k, value);
        }
    }

    /// A spawn or a `SetKarma` of player `obj`.
    pub fn set(&mut self, obj: u32, karma: i32, kills: i32) {
        self.seen.insert(obj, (karma, kills));
    }

    /// `(karma, kills)` of player `obj`, as this client knows it.
    pub fn of(&self, obj: u32) -> Option<(i32, i32)> {
        self.seen.get(&obj).copied()
    }
}
