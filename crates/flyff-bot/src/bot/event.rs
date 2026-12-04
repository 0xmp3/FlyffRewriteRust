//! The Event.lua side of the world as the bot sees it (task tests-m7, WP-TEST-26; Plan/22 §2-§4, Plan/60 §11.6): the event flags (`FlyffEvent` in the join batch,
//! `SetLocalEvent` after a GM `/le`), the descriptions of the running Event.lua events (`EventLuaDesc`), the game rates (`GameRate`, one per kind; a reload of
//! `rates.*` pushes them to game-master sessions only), the event coupons (`EventCoupon`, the count after each coupon), the attendance bits (`CallTheRoll`) and the
//! texts the events show on the screen: the caption (`Caption`, the RESOLVED text, not a text id), the world message (`WorldMsg`) and the event message
//! (`EventMessage`). System notices stay with [`ChatLog::on_notice`](crate::bot::chat::ChatLog::on_notice): there is never a second handler for them.
//! Every record carries the global sequence number of the fight log (`FightLog::stamp()`), so "A before B" and "since the request" are exact statements.

use flyff_proto::pb;
use std::collections::BTreeMap;

/// Records kept per list.
const CAP: usize = 2_000;

/// A record with the point of the fight log and the local frame it arrived at.
#[derive(Clone, Debug, PartialEq)]
pub struct Stamped<T> {
    /// Global sequence number (`FightLog::stamp()`).
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The payload.
    pub v: T,
}

/// Pushes `v` and drops the oldest record when the list is full.
pub(crate) fn push_capped<T>(list: &mut Vec<Stamped<T>>, seq: u64, frame: u64, v: T) {
    if list.len() >= CAP {
        list.remove(0);
    }
    list.push(Stamped { seq, frame, v });
}

/// One `Caption`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CaptionLine {
    /// The small caption.
    pub small: bool,
    /// The world it is meant for (0 = all).
    pub world: u32,
    /// The resolved text.
    pub text: String,
}

/// One `EventMessage`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventMsg {
    /// The text.
    pub text: String,
    /// `nFlag`.
    pub flag: i32,
    /// The item shown with it.
    pub item_id: u32,
}

/// The bot's view of the events.
#[derive(Clone, Debug, Default)]
pub struct EventMirror {
    /// The event flag bytes of the last `FlyffEvent` (1 024 of them) with the `SetLocalEvent` changes applied.
    pub flags: Vec<u8>,
    /// Every `FlyffEvent` of the session.
    pub flag_batches: u32,
    /// The `SetLocalEvent` messages `(event id, state)`.
    pub local: Vec<Stamped<(i32, u32)>>,
    /// The `EventLuaDesc` lines `(state, description)`.
    pub lua_desc: Vec<Stamped<(i32, String)>>,
    /// The last rate of each kind (`GameRate`).
    pub rates: BTreeMap<u32, f32>,
    /// Every `GameRate` `(kind, rate)`.
    pub rate_log: Vec<Stamped<(u32, f32)>>,
    /// The `EventCoupon` counts.
    pub coupons: Vec<Stamped<i32>>,
    /// The `CallTheRoll` attendance bits.
    pub rolls: Vec<Stamped<i64>>,
    /// The captions.
    pub captions: Vec<Stamped<CaptionLine>>,
    /// The world messages.
    pub world_msgs: Vec<Stamped<String>>,
    /// The event messages.
    pub event_msgs: Vec<Stamped<EventMsg>>,
}

impl EventMirror {
    /// `FlyffEvent`: the whole flag array replaces the old one.
    pub fn on_flyff_event(&mut self, m: &pb::FlyffEvent) {
        self.flags = m.flags.to_vec();
        self.flag_batches += 1;
    }

    /// `SetLocalEvent`.
    pub fn on_set_local_event(&mut self, m: &pb::SetLocalEvent, seq: u64, frame: u64) {
        if let Ok(i) = usize::try_from(m.event_id) {
            if self.flags.len() <= i {
                self.flags.resize(i + 1, 0);
            }
            if let Some(b) = self.flags.get_mut(i) {
                *b = u8::try_from(m.state).unwrap_or(u8::MAX);
            }
        }
        push_capped(&mut self.local, seq, frame, (m.event_id, m.state));
    }

    /// `EventLuaDesc`.
    pub fn on_lua_desc(&mut self, m: &pb::EventLuaDesc, seq: u64, frame: u64) {
        push_capped(
            &mut self.lua_desc,
            seq,
            frame,
            (m.state, m.description.clone()),
        );
    }

    /// `GameRate`.
    pub fn on_game_rate(&mut self, m: &pb::GameRate, seq: u64, frame: u64) {
        self.rates.insert(m.kind, m.rate);
        push_capped(&mut self.rate_log, seq, frame, (m.kind, m.rate));
    }

    /// `EventCoupon`.
    pub fn on_coupon(&mut self, m: &pb::EventCoupon, seq: u64, frame: u64) {
        push_capped(&mut self.coupons, seq, frame, m.coupons);
    }

    /// `CallTheRoll`.
    pub fn on_call_the_roll(&mut self, m: &pb::CallTheRoll, seq: u64, frame: u64) {
        push_capped(&mut self.rolls, seq, frame, m.attendance_bits);
    }

    /// `Caption`.
    pub fn on_caption(&mut self, m: &pb::Caption, seq: u64, frame: u64) {
        push_capped(
            &mut self.captions,
            seq,
            frame,
            CaptionLine {
                small: m.small,
                world: m.world_id,
                text: m.text.clone(),
            },
        );
    }

    /// `WorldMsg`.
    pub fn on_world_msg(&mut self, m: &pb::WorldMsg, seq: u64, frame: u64) {
        push_capped(&mut self.world_msgs, seq, frame, m.text.clone());
    }

    /// `EventMessage`.
    pub fn on_event_message(&mut self, m: &pb::EventMessage, seq: u64, frame: u64) {
        push_capped(
            &mut self.event_msgs,
            seq,
            frame,
            EventMsg {
                text: m.text.clone(),
                flag: m.flag,
                item_id: m.item_id,
            },
        );
    }

    /// Whether the event flag `id` is on.
    pub fn flag(&self, id: usize) -> bool {
        self.flags.get(id).is_some_and(|b| *b != 0)
    }

    /// The count of the last `EventCoupon` (0 when none came).
    pub fn coupon_count(&self) -> i32 {
        self.coupons.last().map_or(0, |c| c.v)
    }

    /// How many `EventCoupon` messages came after `seq`.
    pub fn coupons_since(&self, seq: u64) -> usize {
        self.coupons.iter().filter(|c| c.seq > seq).count()
    }

    /// The descriptions that came after `seq`.
    pub fn lua_desc_since(&self, seq: u64) -> Vec<&str> {
        self.lua_desc
            .iter()
            .filter(|d| d.seq > seq)
            .map(|d| d.v.1.as_str())
            .collect()
    }

    /// Whether a description after `seq` contains `needle`.
    pub fn lua_desc_mentions(&self, seq: u64, needle: &str) -> bool {
        self.lua_desc_since(seq).iter().any(|d| d.contains(needle))
    }

    /// The captions after `seq` whose text contains `needle` (an empty needle matches all).
    pub fn captions_with(&self, seq: u64, needle: &str) -> Vec<&CaptionLine> {
        self.captions
            .iter()
            .filter(|c| c.seq > seq && c.v.text.contains(needle))
            .map(|c| &c.v)
            .collect()
    }

    /// Whether a caption after `seq` contains `needle`.
    pub fn caption_mentions(&self, seq: u64, needle: &str) -> bool {
        !needle.is_empty() && !self.captions_with(seq, needle).is_empty()
    }

    /// The last rate of the kind `kind` (`GameRate`); `None` before the first message of that kind.
    pub fn rate(&self, kind: u32) -> Option<f32> {
        self.rates.get(&kind).copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_follow_the_join_batch_and_the_local_changes() {
        let mut e = EventMirror::default();
        let mut flags = vec![0u8; 1024];
        flags[11] = 1;
        e.on_flyff_event(&pb::FlyffEvent {
            flags: flags.into(),
        });
        assert!(e.flag(11) && !e.flag(600));
        e.on_set_local_event(
            &pb::SetLocalEvent {
                event_id: 600,
                state: 3,
            },
            5,
            5,
        );
        assert!(e.flag(600));
        e.on_set_local_event(
            &pb::SetLocalEvent {
                event_id: 11,
                state: 0,
            },
            6,
            6,
        );
        assert!(!e.flag(11));
        assert_eq!(e.local.len(), 2);
        // an id past the array grows it; a negative id changes nothing but the log
        e.on_set_local_event(
            &pb::SetLocalEvent {
                event_id: 2000,
                state: 1,
            },
            7,
            7,
        );
        assert!(e.flag(2000));
        e.on_set_local_event(
            &pb::SetLocalEvent {
                event_id: -1,
                state: 1,
            },
            8,
            8,
        );
        assert_eq!(e.local.len(), 4);
    }

    #[test]
    fn rates_coupons_descriptions_and_captions_are_stamped() {
        let mut e = EventMirror::default();
        e.on_game_rate(&pb::GameRate { kind: 3, rate: 2.5 }, 1, 1);
        e.on_game_rate(&pb::GameRate { kind: 3, rate: 1.0 }, 9, 9);
        assert_eq!(e.rate(3), Some(1.0));
        assert_eq!(e.rate(4), None);
        assert_eq!(e.rate_log.len(), 2);
        for (n, seq) in [(1, 2), (2, 4), (3, 6)] {
            e.on_coupon(&pb::EventCoupon { coupons: n }, seq, seq);
        }
        assert_eq!(e.coupon_count(), 3);
        assert_eq!(e.coupons_since(2), 2);
        assert_eq!(e.coupons_since(6), 0);
        e.on_lua_desc(
            &pb::EventLuaDesc {
                state: 1,
                description: "Cheer Exp x2".into(),
            },
            3,
            3,
        );
        assert!(e.lua_desc_mentions(0, "Cheer"));
        assert!(!e.lua_desc_mentions(3, "Cheer"));
        e.on_caption(
            &pb::Caption {
                small: false,
                world_id: 0,
                text: "Secret Room: opening".into(),
            },
            10,
            10,
        );
        assert!(e.caption_mentions(9, "opening"));
        assert!(!e.caption_mentions(10, "opening"));
        assert!(!e.caption_mentions(0, ""));
        assert_eq!(e.captions_with(0, "").len(), 1);
        e.on_world_msg(&pb::WorldMsg { text: "w".into() }, 11, 11);
        e.on_event_message(
            &pb::EventMessage {
                text: "e".into(),
                flag: 2,
                item_id: 5,
            },
            12,
            12,
        );
        e.on_call_the_roll(
            &pb::CallTheRoll {
                attendance_bits: 0b101,
            },
            13,
            13,
        );
        assert_eq!(
            (e.world_msgs.len(), e.event_msgs[0].v.flag, e.rolls[0].v),
            (1, 2, 5)
        );
    }

    #[test]
    fn a_full_list_drops_the_oldest_record() {
        let mut e = EventMirror::default();
        for i in 0..(CAP as i32 + 10) {
            e.on_coupon(&pb::EventCoupon { coupons: i }, i as u64 + 1, 0);
        }
        assert_eq!(e.coupons.len(), CAP);
        assert_eq!(e.coupons[0].v, 10);
        assert_eq!(e.coupon_count(), CAP as i32 + 9);
    }
}
