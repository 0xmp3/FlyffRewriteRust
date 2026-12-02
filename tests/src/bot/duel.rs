//! Duel messages as the bot sees them (Plan/60 §11.6 S-DUEL-01, Plan/17 §8.6; WP-TEST-22): the request of an opponent, the answers, the
//! `DuelStart` flags, the countdown `DuelCount` 3, 2, 1, 0 and every `SetDuel` (the duel fields of a mover), each with the global sequence
//! number of the fight log so that "no `Damage` between the two before duel state 1" and "the duel ended with `SetDuel{duel 0}` to both" are
//! exact statements about the order of the messages.

use flyff_proto::pb;

/// Records kept per list.
const CAP: usize = 2_000;

fn push_capped<T>(v: &mut Vec<T>, x: T) {
    if v.len() >= CAP {
        v.drain(..CAP / 10);
    }
    v.push(x);
}

/// `SetDuel.duel_state` while the countdown runs is 104, 103, 102, 101, 100; `1` is fighting, `300` out (party duels).
pub const STATE_FIGHTING: i32 = 1;
/// The first countdown state (`DuelStart{0}` sets 104).
pub const STATE_COUNTDOWN_FIRST: i32 = 104;

/// One `SetDuel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SetDuelRecord {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The mover whose duel fields these are.
    pub mover: u32,
    /// 0 none, 1 solo, 2 party.
    pub duel: i32,
    /// 104..100 countdown, 1 fighting, 300 out.
    pub state: i32,
    /// The solo opponent's object id.
    pub other: u32,
    /// The opposing party id.
    pub party: u32,
}

/// One `DuelStart` (`flag`: 0 accepted and counting, 1 the fight begins, 2 cleared, 3 win dialog, 4 lose dialog).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DuelStartRecord {
    /// Global message sequence number.
    pub seq: u64,
    /// The bot's local sim frame.
    pub frame: u64,
    /// The opponent's player id.
    pub id_target: u32,
    /// The flag.
    pub flag: i32,
}

/// The bot's duel.
#[derive(Clone, Debug, Default)]
pub struct DuelMirror {
    /// The own duel fields as the last `SetDuel` of the own mover said them: `(duel, state, other)`.
    pub own: (i32, i32, u32),
    /// Every `SetDuel` in view.
    pub sets: Vec<SetDuelRecord>,
    /// `(seq, frame, src, dst)` of every `DuelRequestNtf` (the requests made to the bot).
    pub requests: Vec<(u64, u64, u32, u32)>,
    /// `(seq, frame, decliner)` of every `DuelNoNtf`.
    pub declines: Vec<(u64, u64, u32)>,
    /// Every `DuelStart`.
    pub starts: Vec<DuelStartRecord>,
    /// `(seq, frame, count)` of every `DuelCount`.
    pub counts: Vec<(u64, u64, i32)>,
    /// `(seq, frame, opponent)` of every `DuelCancel`.
    pub cancels: Vec<(u64, u64, u32)>,
}

impl DuelMirror {
    /// `DuelRequestNtf` (the bot is the target).
    pub fn on_request(&mut self, m: &pb::DuelRequestNtf, seq: u64, frame: u64) {
        push_capped(&mut self.requests, (seq, frame, m.src, m.dst));
    }

    /// `DuelNoNtf`.
    pub fn on_no(&mut self, m: &pb::DuelNoNtf, seq: u64, frame: u64) {
        push_capped(&mut self.declines, (seq, frame, m.decliner));
    }

    /// `DuelStart`. Like the browser's `onDuelStart` (`web/src/features/pvp/duel/reducers.ts`) it also moves the own duel fields: flag 0
    /// starts the countdown (`duel 1`, state 104), flag 1 is the fight (state 1), flag 2 clears; 3 and 4 only open the result window.
    pub fn on_start(&mut self, m: &pb::DuelStart, seq: u64, frame: u64) {
        match m.flag {
            0 => self.own = (1, STATE_COUNTDOWN_FIRST, 0),
            1 => self.own.1 = STATE_FIGHTING,
            2 => self.own = (0, 0, 0),
            _ => {}
        }
        push_capped(
            &mut self.starts,
            DuelStartRecord {
                seq,
                frame,
                id_target: m.id_target,
                flag: m.flag,
            },
        );
    }

    /// `DuelCount`.
    pub fn on_count(&mut self, m: &pb::DuelCount, seq: u64, frame: u64) {
        push_capped(&mut self.counts, (seq, frame, m.count));
    }

    /// `DuelCancel`.
    pub fn on_cancel(&mut self, m: &pb::DuelCancel, seq: u64, frame: u64) {
        push_capped(&mut self.cancels, (seq, frame, m.target));
    }

    /// `SetDuel`; `me` is the bot's object id.
    pub fn on_set(&mut self, m: &pb::SetDuel, me: u32, seq: u64, frame: u64) {
        if m.mover_obj_id == me && me != 0 {
            self.own = (m.duel, m.duel_state, m.id_duel_other);
        }
        push_capped(
            &mut self.sets,
            SetDuelRecord {
                seq,
                frame,
                mover: m.mover_obj_id,
                duel: m.duel,
                state: m.duel_state,
                other: m.id_duel_other,
                party: m.id_duel_party,
            },
        );
    }

    /// The bot is in a solo duel (any state).
    pub fn dueling(&self) -> bool {
        self.own.0 != 0
    }

    /// The bot is in the fighting state of a duel.
    pub fn fighting(&self) -> bool {
        self.own.0 != 0 && self.own.1 == STATE_FIGHTING
    }

    /// The first `SetDuel` of `mover` after sequence number `after` that satisfies `pred`.
    pub fn first_set(
        &self,
        mover: u32,
        after: u64,
        pred: impl Fn(&SetDuelRecord) -> bool,
    ) -> Option<&SetDuelRecord> {
        self.sets
            .iter()
            .find(|s| s.mover == mover && s.seq > after && pred(s))
    }

    /// The countdown numbers received after sequence number `after`, in order.
    pub fn counts_after(&self, after: u64) -> Vec<i32> {
        self.counts
            .iter()
            .filter(|c| c.0 > after)
            .map(|c| c.2)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(mover: u32, duel: i32, state: i32) -> pb::SetDuel {
        pb::SetDuel {
            mover_obj_id: mover,
            duel,
            duel_state: state,
            id_duel_other: 0,
            id_duel_party: 0,
        }
    }

    #[test]
    fn the_own_duel_fields_follow_the_set_duel_of_the_own_mover_only() {
        let mut d = DuelMirror::default();
        assert!(!d.dueling());
        d.on_set(&set(9, 1, 104), 7, 1, 1);
        assert!(!d.dueling(), "another mover's fields are not the bot's");
        d.on_set(&set(7, 1, 104), 7, 2, 2);
        assert!(d.dueling() && !d.fighting());
        d.on_set(&set(7, 1, 1), 7, 3, 3);
        assert!(d.fighting());
        d.on_set(&set(7, 0, 0), 7, 4, 4);
        assert!(!d.dueling());
        assert_eq!(d.first_set(7, 2, |s| s.state == 1).map(|s| s.seq), Some(3));
        assert!(d.first_set(7, 3, |s| s.state == 1).is_none());
    }

    #[test]
    fn duel_start_moves_the_own_fields_like_the_browser_does() {
        let mut d = DuelMirror::default();
        d.on_start(
            &pb::DuelStart {
                id_target: 4,
                flag: 0,
            },
            1,
            1,
        );
        assert_eq!(d.own, (1, 104, 0));
        d.on_start(
            &pb::DuelStart {
                id_target: 4,
                flag: 1,
            },
            2,
            2,
        );
        assert!(d.fighting());
        // the result windows leave the fields to the SetDuel that clears them
        d.on_start(
            &pb::DuelStart {
                id_target: 4,
                flag: 3,
            },
            3,
            3,
        );
        assert!(d.fighting());
        d.on_set(&set(7, 0, 0), 7, 4, 4);
        assert!(!d.dueling());
    }

    #[test]
    fn the_countdown_is_read_in_order() {
        let mut d = DuelMirror::default();
        for (i, c) in [3, 2, 1, 0].into_iter().enumerate() {
            d.on_count(&pb::DuelCount { count: c }, 10 + i as u64, 100);
        }
        assert_eq!(d.counts_after(0), vec![3, 2, 1, 0]);
        assert_eq!(d.counts_after(11), vec![1, 0]);
    }
}
