//! The actor's event log: absolute sequence numbers over a ring.
//!
//! A mark is an absolute index (`log.len()` before an act: every event ever received counts). The log keeps the
//! last [`EventLog::KEEP`] events at least and trims the older ones in one go when it holds twice that, so a long
//! live session (a playerbot, an MCP actor that stays for hours) does not keep every message. Indexing by an
//! absolute range (`log[mark..]`) gives the events still kept from that mark on: a mark older than the ring gives
//! what is left (see [`EventLog::lost_before`]).
//!
//! State that must outlive the ring (the bag, the skill slots) is folded as events arrive
//! (`systems::observe`), never replayed from the log.

use crate::actor::Event;
use std::ops::{Index, Range, RangeFrom};

/// The events received, by absolute sequence number.
#[derive(Debug)]
pub struct EventLog {
    /// The absolute number of `events[0]` (= how many were trimmed).
    base: usize,
    events: Vec<Event>,
    keep: usize,
}

impl Default for EventLog {
    fn default() -> Self {
        Self::with_keep(Self::KEEP)
    }
}

impl EventLog {
    /// Events kept at least (about 10 minutes of a busy town; tests never come near it).
    pub const KEEP: usize = 10_000;

    /// A log that keeps at least `keep` events (at most twice that).
    pub fn with_keep(keep: usize) -> Self {
        Self {
            base: 0,
            events: Vec::new(),
            keep: keep.max(1),
        }
    }

    /// The absolute number of the next event: every event received so far. A mark.
    pub fn len(&self) -> usize {
        self.base + self.events.len()
    }

    /// No event received yet.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The absolute number of the oldest event still kept (events before it were trimmed).
    pub fn lost_before(&self) -> usize {
        self.base
    }

    /// Appends an event; trims the oldest when the log holds twice [`EventLog::KEEP`].
    pub fn push(&mut self, e: Event) {
        self.events.push(e);
        if self.events.len() >= self.keep * 2 {
            let cut = self.events.len() - self.keep;
            self.events.drain(..cut);
            self.base += cut;
        }
    }

    /// The event with absolute number `i`, if still kept.
    pub fn get(&self, i: usize) -> Option<&Event> {
        i.checked_sub(self.base).and_then(|j| self.events.get(j))
    }

    /// The events kept, oldest first.
    pub fn iter(&self) -> std::slice::Iter<'_, Event> {
        self.events.iter()
    }

    /// The kept events with absolute numbers in `from..to` (clamped to what is kept).
    fn slice(&self, from: usize, to: usize) -> &[Event] {
        let len = self.events.len();
        let a = from.saturating_sub(self.base).min(len);
        let b = to.saturating_sub(self.base).min(len).max(a);
        &self.events[a..b]
    }
}

impl Index<RangeFrom<usize>> for EventLog {
    type Output = [Event];

    fn index(&self, r: RangeFrom<usize>) -> &[Event] {
        self.slice(r.start, usize::MAX)
    }
}

impl Index<Range<usize>> for EventLog {
    type Output = [Event];

    fn index(&self, r: Range<usize>) -> &[Event] {
        self.slice(r.start, r.end)
    }
}

impl<'a> IntoIterator for &'a EventLog {
    type Item = &'a Event;
    type IntoIter = std::slice::Iter<'a, Event>;

    fn into_iter(self) -> Self::IntoIter {
        self.events.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flyff_proto::pb;
    use flyff_proto::pb::server_msg::Msg;

    fn ev(tick: u64) -> Event {
        Event {
            tick,
            obj_id: 0,
            msg: Msg::DelObj(pb::DelObj::default()),
        }
    }

    #[test]
    fn marks_stay_absolute_across_a_trim() {
        let mut log = EventLog::with_keep(3);
        for t in 0..5 {
            log.push(ev(t));
        }
        let mark = log.len();
        assert_eq!(mark, 5);
        // 6 events = twice keep: trimmed to the last 3
        log.push(ev(5));
        assert_eq!(log.len(), 6);
        assert_eq!(log.lost_before(), 3);
        assert_eq!(log.iter().count(), 3);
        // the mark taken before the trim still points at the same event
        assert_eq!(log[mark..].len(), 1);
        assert_eq!(log[mark..][0].tick, 5);
        assert_eq!(log.get(mark).map(|e| e.tick), Some(5));
        // a mark older than the ring gives what is kept
        assert_eq!(log[0..].len(), 3);
        assert_eq!(log[1..4].len(), 1);
        assert!(log.get(2).is_none());
        // a mark in the future gives nothing
        assert!(log[99..].is_empty());
    }
}
