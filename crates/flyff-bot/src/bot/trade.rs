//! The bot's player trade (Plan/19 §8, `proto/flyff/v1/trade.proto`; WP-TEST-19): the request that reached the bot, the open trade with both
//! sides' offers (items and penya) and OK / confirm flags, and how every trade ended. It is fed by the handlers of `session.rs` exactly like the
//! browser's `tradeStore` (`web/src/features/trade/reducers.ts`): the headers say who acted (`TradePutNtf.obj_id` is the player that offered,
//! `TradeOkNtf.obj_id` the one that pressed OK, ...), so the mirror needs the bot's own object id to tell "mine" from "theirs".
//!
//! | message | effect |
//! |---|---|
//! | `ConfirmTradeNtf` (header: the requester) | a pending request in [`TradeMirror::requests`] |
//! | `ConfirmTradeCancelNtf` | the target declined: [`TradeMirror::declined`] |
//! | `TradeNtf` | the trade is open: [`TradeMirror::session`] |
//! | `TradePutNtf` / `TradePullNtf` / `TradePutGoldNtf` | an offer of the player in the header changed (the gold is the running total) |
//! | `TradeOkNtf` / `TradeLastConfirm` / `TradeLastConfirmOk` | the OK flag of a side / both OK / the confirm flag of a side |
//! | `TradeConsent` | the commit: the session ends in [`EndKind::Consent`] (the `UpdateItem` / `CreateItem` / `SetPointParam` deltas came before it) |
//! | `TradeCancelNtf` | the session ends in [`EndKind::Cancel`] (header 0 and `mode` 0: the error form of a failed commit) |

use flyff_proto::pb;
use std::collections::BTreeMap;

/// Slots of a trade (`MAX_TRADE`).
pub const SLOTS: u32 = 25;

/// One offered stack.
#[derive(Clone, Debug, PartialEq)]
pub struct Offered {
    /// The trade slot 0..24.
    pub slot: u32,
    /// The offerer's inventory object id.
    pub obj_id: u32,
    /// The offered count.
    pub num: i32,
    /// The item as the server described it (serial, upgrade level, ...).
    pub item: pb::ItemElem,
}

impl Offered {
    /// The `ItemProp` id.
    pub fn item_id(&self) -> u32 {
        self.item.item_id
    }
}

/// One side of the trade.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Side {
    /// The offered stacks by trade slot.
    pub items: BTreeMap<u32, Offered>,
    /// The penya offered so far (the running total of `TradePutGoldNtf`).
    pub gold: u32,
    /// The side pressed OK.
    pub ok: bool,
    /// The side gave the last confirmation.
    pub confirmed: bool,
}

impl Side {
    /// The total offered of `item_id`.
    pub fn count_of(&self, item_id: u32) -> i64 {
        self.items
            .values()
            .filter(|o| o.item.item_id == item_id)
            .map(|o| i64::from(o.num))
            .sum()
    }

    /// The lowest trade slot that holds nothing.
    pub fn free_slot(&self) -> Option<u32> {
        (0..SLOTS).find(|s| !self.items.contains_key(s))
    }
}

/// An open trade.
#[derive(Clone, Debug, PartialEq)]
pub struct Session {
    /// The partner's object id (the header of `TradeNtf`).
    pub partner: u32,
    /// The player id of the initiator (`TradeNtf.id_player`).
    pub initiator: u32,
    /// Sequence number of the `TradeNtf`.
    pub opened_seq: u64,
    /// Local frame of the `TradeNtf`.
    pub opened_frame: u64,
    /// The bot's offers.
    pub mine: Side,
    /// The partner's offers.
    pub theirs: Side,
    /// Both sides pressed OK and the final confirmation window opened (`TradeLastConfirm`).
    pub last_confirm: bool,
}

/// How a trade ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EndKind {
    /// `TradeConsent`: the exchange was committed.
    Consent,
    /// `TradeCancelNtf`.
    Cancel {
        /// The header: the player that cancelled, 0 in the error form.
        by: u32,
        /// `id_player` of the message.
        id_player: u32,
        /// `mode`: 0 = cancelled, non-zero = refused.
        mode: i32,
    },
}

/// A finished trade.
#[derive(Clone, Debug, PartialEq)]
pub struct Ended {
    /// Sequence number of the closing message.
    pub seq: u64,
    /// Local frame of the closing message.
    pub frame: u64,
    /// How it ended.
    pub kind: EndKind,
    /// The session as it stood (offers included).
    pub session: Session,
}

/// A trade request that reached the bot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// Sequence number of the `ConfirmTradeNtf`.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The requester's object id.
    pub from: u32,
}

/// The trade state of one bot.
#[derive(Clone, Debug, Default)]
pub struct TradeMirror {
    /// Requests that reached the bot (`ConfirmTradeNtf`), oldest first.
    pub requests: Vec<Request>,
    /// `(sequence number, header)` of every `ConfirmTradeCancelNtf` (the target declined).
    pub declined: Vec<(u64, u32)>,
    /// The open trade.
    pub session: Option<Session>,
    /// Every finished trade, oldest first.
    pub ended: Vec<Ended>,
    /// `TradeNtf` messages received.
    pub opened: u64,
    /// `TradePutError` messages received (an offer after a side was OK).
    pub put_errors: u64,
    /// Messages of this mirror that had no session to land in.
    pub stray: u64,
}

impl TradeMirror {
    /// `ConfirmTradeNtf`: `from` asks the bot to trade.
    pub fn on_confirm_trade(&mut self, from: u32, seq: u64, frame: u64) {
        self.requests.push(Request { seq, frame, from });
    }

    /// `ConfirmTradeCancelNtf`.
    pub fn on_confirm_trade_cancel(&mut self, header: u32, seq: u64) {
        self.declined.push((seq, header));
    }

    /// `TradeNtf` (header: the partner of the receiver).
    pub fn on_trade(&mut self, partner: u32, m: &pb::TradeNtf, seq: u64, frame: u64) {
        self.opened += 1;
        self.session = Some(Session {
            partner,
            initiator: m.id_player,
            opened_seq: seq,
            opened_frame: frame,
            mine: Side::default(),
            theirs: Side::default(),
            last_confirm: false,
        });
    }

    fn side(&mut self, me: u32, header: u32) -> Option<&mut Side> {
        let s = self.session.as_mut()?;
        Some(if header == me {
            &mut s.mine
        } else {
            &mut s.theirs
        })
    }

    /// `TradePutNtf` (header: the offerer).
    pub fn on_put(&mut self, me: u32, header: u32, m: &pb::TradePutNtf) {
        let Some(side) = self.side(me, header) else {
            self.stray += 1;
            return;
        };
        let mut item = m.item.clone().unwrap_or_default();
        item.num = m.num;
        side.items.insert(
            m.slot,
            Offered {
                slot: m.slot,
                obj_id: m.obj_id,
                num: m.num,
                item,
            },
        );
    }

    /// `TradePutError`.
    pub fn on_put_error(&mut self) {
        self.put_errors += 1;
    }

    /// `TradePullNtf` (header: the player that pulled).
    pub fn on_pull(&mut self, me: u32, header: u32, m: &pb::TradePullNtf) {
        let Some(side) = self.side(me, header) else {
            self.stray += 1;
            return;
        };
        side.items.remove(&m.slot);
    }

    /// `TradePutGoldNtf` (header: the offerer; the total so far).
    pub fn on_put_gold(&mut self, me: u32, header: u32, m: &pb::TradePutGoldNtf) {
        let Some(side) = self.side(me, header) else {
            self.stray += 1;
            return;
        };
        side.gold = m.gold;
    }

    /// `TradeOkNtf` (header: the player that pressed OK).
    pub fn on_ok(&mut self, me: u32, header: u32) {
        let Some(side) = self.side(me, header) else {
            self.stray += 1;
            return;
        };
        side.ok = true;
    }

    /// `TradeLastConfirm`: both are OK, the final window opens. The server answers the SECOND `TradeOkReq` with this message alone (no `TradeOkNtf`
    /// for it), so it also marks both sides OK.
    pub fn on_last_confirm(&mut self) {
        match self.session.as_mut() {
            Some(s) => {
                s.last_confirm = true;
                s.mine.ok = true;
                s.theirs.ok = true;
            }
            None => self.stray += 1,
        }
    }

    /// `TradeLastConfirmOk` (header: the player that confirmed).
    pub fn on_last_confirm_ok(&mut self, me: u32, header: u32) {
        let Some(side) = self.side(me, header) else {
            self.stray += 1;
            return;
        };
        side.confirmed = true;
    }

    fn end(&mut self, kind: EndKind, seq: u64, frame: u64) {
        match self.session.take() {
            Some(session) => self.ended.push(Ended {
                seq,
                frame,
                kind,
                session,
            }),
            None => self.stray += 1,
        }
    }

    /// `TradeConsent`: the exchange was committed.
    pub fn on_consent(&mut self, seq: u64, frame: u64) {
        self.end(EndKind::Consent, seq, frame);
    }

    /// `TradeCancelNtf` (header: the player that cancelled).
    pub fn on_cancel(&mut self, header: u32, m: &pb::TradeCancelNtf, seq: u64, frame: u64) {
        self.end(
            EndKind::Cancel {
                by: header,
                id_player: m.id_player,
                mode: m.mode,
            },
            seq,
            frame,
        );
    }

    /// `true` while a trade is open.
    pub fn is_open(&self) -> bool {
        self.session.is_some()
    }

    /// How many trades ended with a commit.
    pub fn commits(&self) -> usize {
        self.ended
            .iter()
            .filter(|e| e.kind == EndKind::Consent)
            .count()
    }

    /// How many trades ended with a cancel.
    pub fn cancels(&self) -> usize {
        self.ended
            .iter()
            .filter(|e| matches!(e.kind, EndKind::Cancel { .. }))
            .count()
    }

    /// The latest request from `from` after sequence number `after`.
    pub fn request_from(&self, from: u32, after: u64) -> Option<&Request> {
        self.requests
            .iter()
            .rev()
            .find(|r| r.from == from && r.seq > after)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 10;
    const YOU: u32 = 20;

    fn put(slot: u32, obj_id: u32, item_id: u32, num: i32) -> pb::TradePutNtf {
        pb::TradePutNtf {
            slot,
            item_type: 0,
            obj_id,
            num,
            item: Some(pb::ItemElem {
                obj_id,
                item_id,
                num,
                ..Default::default()
            }),
        }
    }

    fn open() -> TradeMirror {
        let mut t = TradeMirror::default();
        t.on_trade(YOU, &pb::TradeNtf { id_player: 7 }, 1, 100);
        t
    }

    #[test]
    fn a_request_is_recorded_with_its_requester_and_found_by_sequence() {
        let mut t = TradeMirror::default();
        t.on_confirm_trade(YOU, 4, 90);
        assert_eq!(t.request_from(YOU, 0).map(|r| r.seq), Some(4));
        assert!(
            t.request_from(YOU, 4).is_none(),
            "only newer requests count"
        );
        assert!(t.request_from(99, 0).is_none());
        t.on_confirm_trade_cancel(YOU, 6);
        assert_eq!(t.declined, [(6, YOU)]);
    }

    #[test]
    fn the_headers_decide_whose_offer_changed() {
        let mut t = open();
        assert!(t.is_open() && t.opened == 1);
        assert_eq!(
            t.session.as_ref().map(|s| (s.partner, s.initiator)),
            Some((YOU, 7))
        );
        t.on_put(ME, ME, &put(0, 3, 2800, 4));
        t.on_put(ME, YOU, &put(0, 9, 2035, 2));
        t.on_put_gold(ME, ME, &pb::TradePutGoldNtf { gold: 100 });
        t.on_put_gold(ME, ME, &pb::TradePutGoldNtf { gold: 1000 });
        let s = t.session.as_ref().unwrap();
        assert_eq!(s.mine.count_of(2800), 4);
        assert_eq!(s.theirs.count_of(2035), 2);
        assert_eq!(
            s.mine.gold, 1000,
            "the running total, not a sum of the messages"
        );
        assert_eq!(s.theirs.gold, 0);
        assert_eq!(s.mine.free_slot(), Some(1));
        t.on_pull(ME, ME, &pb::TradePullNtf { slot: 0 });
        assert!(t.session.as_ref().unwrap().mine.items.is_empty());
    }

    #[test]
    fn ok_and_confirm_flags_follow_the_headers_and_the_consent_ends_the_session() {
        let mut t = open();
        t.on_ok(ME, YOU);
        t.on_ok(ME, ME);
        t.on_last_confirm();
        t.on_last_confirm_ok(ME, ME);
        {
            let s = t.session.as_ref().unwrap();
            assert!(s.mine.ok && s.theirs.ok && s.last_confirm);
            assert!(s.mine.confirmed && !s.theirs.confirmed);
        }
        t.on_last_confirm_ok(ME, YOU);
        t.on_consent(9, 200);
        assert!(!t.is_open());
        assert_eq!(t.commits(), 1);
        assert_eq!(t.cancels(), 0);
        let e = &t.ended[0];
        assert!(e.session.mine.confirmed && e.session.theirs.confirmed);
        assert_eq!((e.seq, e.frame), (9, 200));
    }

    #[test]
    fn the_last_confirm_alone_marks_both_sides_ok() {
        // the second OK is answered with TradeLastConfirm only
        let mut t = open();
        t.on_ok(ME, YOU);
        t.on_last_confirm();
        let s = t.session.as_ref().unwrap();
        assert!(s.mine.ok && s.theirs.ok && s.last_confirm);
    }

    #[test]
    fn a_cancel_keeps_the_session_as_it_stood_and_the_error_form_has_no_canceller() {
        let mut t = open();
        t.on_put(ME, ME, &put(0, 3, 2800, 4));
        t.on_cancel(
            YOU,
            &pb::TradeCancelNtf {
                id_player: 7,
                mode: 0,
            },
            5,
            150,
        );
        assert_eq!(t.cancels(), 1);
        assert_eq!(t.ended[0].session.mine.count_of(2800), 4);
        assert!(matches!(
            t.ended[0].kind,
            EndKind::Cancel {
                by: YOU,
                id_player: 7,
                mode: 0
            }
        ));
        let mut t = open();
        t.on_cancel(0, &pb::TradeCancelNtf::default(), 6, 160);
        assert!(matches!(
            t.ended[0].kind,
            EndKind::Cancel {
                by: 0,
                id_player: 0,
                mode: 0
            }
        ));
    }

    #[test]
    fn messages_without_a_session_are_counted_not_applied() {
        let mut t = TradeMirror::default();
        t.on_put(ME, ME, &put(0, 3, 2800, 4));
        t.on_ok(ME, ME);
        t.on_consent(1, 1);
        assert_eq!(t.stray, 3);
        assert!(t.ended.is_empty() && !t.is_open());
        t.on_put_error();
        assert_eq!(t.put_errors, 1);
    }
}
