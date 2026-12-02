//! The karma of the players in view (the karma PK system before v8): the spawn messages and `SetKarma`.

use std::collections::BTreeMap;

/// `(karma, kills)` by object id.
#[derive(Clone, Debug, Default)]
pub struct KarmaMirror {
    seen: BTreeMap<u32, (i32, i32)>,
}

impl KarmaMirror {
    /// A spawn or a `SetKarma` of player `obj`.
    pub fn set(&mut self, obj: u32, karma: i32, kills: i32) {
        self.seen.insert(obj, (karma, kills));
    }

    /// `(karma, kills)` of player `obj`, as this client knows it.
    pub fn of(&self, obj: u32) -> Option<(i32, i32)> {
        self.seen.get(&obj).copied()
    }
}
