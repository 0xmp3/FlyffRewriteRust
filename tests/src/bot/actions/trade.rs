//! Trade actions (Plan/60 §11.4 `trade_with`; Plan/19 §8; WP-TEST-19): the player-to-player trade as the browser plays it
//! (`web/src/features/trade/senders.ts`): `ConfirmTradeReq` -> `ConfirmTradeNtf` at the target, `TradeReq` (accept) -> `TradeNtf` at both,
//! `TradePutReq` / `TradePutGoldReq` -> `TradePutNtf` / `TradePutGoldNtf` at both, `TradeOkReq` -> `TradeOkNtf` (and `TradeLastConfirm` when both
//! pressed it), `TradeConfirm` -> `TradeLastConfirmOk` (and, when both confirmed, the commit: `UpdateItem` / `CreateItem` / `SetPointParam`
//! and `TradeConsent`), `TradeCancelReq` -> `TradeCancelNtf`.
//!
//! The single-bot operations wait for the echo the acting bot itself gets (it arrives in the same tick as the partner's); [`trade_with`]
//! drives both bots through a whole trade and returns what each side held before and after, so that a scenario can compare the exchange with
//! the plan and check the conservation of every item and of the penya.

use crate::bot::trade::EndKind;
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;
use std::collections::BTreeMap;

/// Frames a trade step waits for its echo (4 s).
pub const TRADE_WAIT_FRAMES: u64 = 240;
/// Frames both bots keep running after a step so that the partner's echo has arrived too.
pub const TRADE_SETTLE_FRAMES: u64 = 12;

/// What a bot holds: penya and the count of every item id (bag and worn).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holdings {
    /// The purse.
    pub gold: i64,
    /// Count per item id.
    pub items: BTreeMap<u32, i64>,
}

impl Holdings {
    /// What `bot`'s mirror holds now.
    pub fn of(bot: &Bot) -> Holdings {
        Holdings {
            gold: bot.items().gold(),
            items: bot.items().totals(),
        }
    }

    /// The count of `item_id`.
    pub fn count(&self, item_id: u32) -> i64 {
        self.items.get(&item_id).copied().unwrap_or(0)
    }
}

/// What one side puts into a trade.
#[derive(Clone, Debug, Default)]
pub struct Offer {
    /// `(inventory object id, count)` stacks.
    pub items: Vec<(u32, i32)>,
    /// Penya.
    pub gold: u32,
}

/// How [`trade_with`] ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TradeOutcome {
    /// `TradeConsent` reached both bots.
    Committed,
    /// The trade ended with a cancel (who, `mode`).
    Cancelled {
        /// The player that cancelled (0: the error form).
        by: u32,
        /// `TradeCancelNtf.mode`.
        mode: i32,
    },
    /// The flow did not reach an end within the time limit (where it stopped).
    Stuck(String),
}

/// What a whole trade did.
#[derive(Clone, Debug)]
pub struct TradeReport {
    /// How it ended.
    pub outcome: TradeOutcome,
    /// The first bot before the request.
    pub a_before: Holdings,
    /// The first bot after the end.
    pub a_after: Holdings,
    /// The second bot before the request.
    pub b_before: Holdings,
    /// The second bot after the end.
    pub b_after: Holdings,
}

impl TradeReport {
    /// `true` when the trade was committed.
    pub fn committed(&self) -> bool {
        self.outcome == TradeOutcome::Committed
    }
}

/// Runs both bots for `n` frames at once (neither may fall behind the server's traffic while the other waits).
pub async fn pump2(a: &mut Bot, b: &mut Bot, n: u64) -> Result<(), BotError> {
    let (ra, rb) = tokio::join!(a.run_frames(n), b.run_frames(n));
    ra.and(rb)
}

impl Bot {
    /// `ConfirmTradeReq{target}`: asks the player (object id) to trade. The requester hears nothing when the request is refused
    /// (in the guild-war world, a duelling or a trading target): check the target's mirror.
    pub async fn trade_request(&mut self, target: u32) -> Result<(), BotError> {
        self.step("trade_request");
        self.catch_up().await?;
        self.send(pb::ConfirmTradeReq { target });
        self.run_frames(6).await
    }

    /// Waits until a `ConfirmTradeNtf` from `from` newer than `after` (a sequence number) reached the bot.
    pub async fn trade_wait_request(&mut self, from: u32, after: u64) -> Result<(), BotError> {
        self.step("trade_wait_request");
        self.catch_up().await?;
        let until = self.frame() + TRADE_WAIT_FRAMES;
        while self.trade.request_from(from, after).is_none() && self.frame() < until {
            self.advance().await?;
        }
        if self.trade.request_from(from, after).is_none() {
            return Err(self.error(BotErrorKind::Timeout(format!(
                "a ConfirmTradeNtf from {from}"
            ))));
        }
        Ok(())
    }

    /// `TradeReq{requester}`: accepts the request and waits until the trade is open (`TradeNtf`).
    pub async fn trade_accept(&mut self, requester: u32) -> Result<(), BotError> {
        self.step("trade_accept");
        self.catch_up().await?;
        let n0 = self.trade.opened;
        self.send(pb::TradeReq { requester });
        let until = self.frame() + TRADE_WAIT_FRAMES;
        while self.trade.opened == n0 && self.frame() < until {
            self.advance().await?;
        }
        if self.trade.opened == n0 {
            return Err(self.error(BotErrorKind::Timeout("TradeNtf (accept)".into())));
        }
        Ok(())
    }

    /// `ConfirmTradeCancelReq{requester}`: declines a request.
    pub async fn trade_decline(&mut self, requester: u32) -> Result<(), BotError> {
        self.step("trade_decline");
        self.catch_up().await?;
        self.send(pb::ConfirmTradeCancelReq { requester });
        self.run_frames(6).await
    }

    /// `TradePutReq` of `num` pieces of the bag entry `obj_id` into the first free trade slot; waits for the own `TradePutNtf` and returns
    /// the slot. `Ok(None)` when the server did not echo (a refused offer: bound, equipped, in use ...; the partner is not told either).
    pub async fn trade_put_try(&mut self, obj_id: u32, num: i32) -> Result<Option<u32>, BotError> {
        self.step("trade_put");
        self.catch_up().await?;
        let Some(slot) = self.trade.session.as_ref().and_then(|s| s.mine.free_slot()) else {
            return Err(self.error(BotErrorKind::Protocol(
                "no trade is open or all 25 slots are used".into(),
            )));
        };
        self.send(pb::TradePutReq {
            slot,
            item_type: 0,
            obj_id,
            num,
        });
        let until = self.frame() + TRADE_WAIT_FRAMES / 2;
        loop {
            if self
                .trade
                .session
                .as_ref()
                .is_some_and(|s| s.mine.items.contains_key(&slot))
            {
                return Ok(Some(slot));
            }
            if self.frame() >= until || self.trade.session.is_none() {
                return Ok(None);
            }
            self.advance().await?;
        }
    }

    /// [`Bot::trade_put_try`] that fails when the offer is not echoed.
    pub async fn trade_put(&mut self, obj_id: u32, num: i32) -> Result<u32, BotError> {
        match self.trade_put_try(obj_id, num).await? {
            Some(slot) => Ok(slot),
            None => Err(self.error(BotErrorKind::Timeout(format!(
                "TradePutNtf for bag entry {obj_id} x{num}"
            )))),
        }
    }

    /// `TradePullReq{slot}`: takes an offer back (the repack client never sends it); waits for the own echo.
    pub async fn trade_pull(&mut self, slot: u32) -> Result<(), BotError> {
        self.step("trade_pull");
        self.catch_up().await?;
        self.send(pb::TradePullReq { slot });
        let until = self.frame() + TRADE_WAIT_FRAMES / 2;
        while self
            .trade
            .session
            .as_ref()
            .is_some_and(|s| s.mine.items.contains_key(&slot))
            && self.frame() < until
        {
            self.advance().await?;
        }
        Ok(())
    }

    /// `TradePutGoldReq{gold}`: adds penya to the offer; waits for the running total (`TradePutGoldNtf`) and returns it.
    pub async fn trade_put_gold(&mut self, gold: u32) -> Result<u32, BotError> {
        self.step("trade_put_gold");
        self.catch_up().await?;
        let before = self.trade.session.as_ref().map_or(0, |s| s.mine.gold);
        self.send(pb::TradePutGoldReq { gold });
        let until = self.frame() + TRADE_WAIT_FRAMES / 2;
        while self.trade.session.as_ref().map_or(0, |s| s.mine.gold) == before
            && self.frame() < until
        {
            self.advance().await?;
        }
        let now = self.trade.session.as_ref().map_or(0, |s| s.mine.gold);
        if now == before {
            return Err(self.error(BotErrorKind::Timeout(format!(
                "TradePutGoldNtf after adding {gold}"
            ))));
        }
        Ok(now)
    }

    /// `TradeOkReq`: waits until the own OK is echoed (`TradeOkNtf`; the second side's OK is answered by `TradeLastConfirm` instead, which the mirror
    /// counts as both OK).
    pub async fn trade_ok(&mut self) -> Result<(), BotError> {
        self.step("trade_ok");
        self.catch_up().await?;
        self.send(pb::TradeOkReq {});
        let until = self.frame() + TRADE_WAIT_FRAMES;
        while self.trade.session.as_ref().is_some_and(|s| !s.mine.ok) && self.frame() < until {
            self.advance().await?;
        }
        if self.trade.session.as_ref().is_some_and(|s| !s.mine.ok) {
            return Err(self.error(BotErrorKind::Timeout("TradeOkNtf (own)".into())));
        }
        Ok(())
    }

    /// `TradeConfirm`: the last confirmation; waits for the own `TradeLastConfirmOk` or for the end of the trade (the second confirmation commits).
    pub async fn trade_confirm(&mut self) -> Result<(), BotError> {
        self.step("trade_confirm");
        self.catch_up().await?;
        let ended0 = self.trade.ended.len();
        self.send(pb::TradeConfirm {});
        let until = self.frame() + TRADE_WAIT_FRAMES;
        while self
            .trade
            .session
            .as_ref()
            .is_some_and(|s| !s.mine.confirmed)
            && self.trade.ended.len() == ended0
            && self.frame() < until
        {
            self.advance().await?;
        }
        Ok(())
    }

    /// `TradeCancelReq{mode}`: cancels; waits until the trade is closed.
    pub async fn trade_cancel(&mut self) -> Result<(), BotError> {
        self.step("trade_cancel");
        self.catch_up().await?;
        let ended0 = self.trade.ended.len();
        self.send(pb::TradeCancelReq { mode: 0 });
        let until = self.frame() + TRADE_WAIT_FRAMES;
        while self.trade.ended.len() == ended0 && self.frame() < until {
            self.advance().await?;
        }
        if self.trade.ended.len() == ended0 {
            return Err(self.error(BotErrorKind::Timeout("TradeCancelNtf".into())));
        }
        Ok(())
    }

    /// Waits until the number of ended trades is above `ended0`; `false` on a timeout.
    pub async fn trade_wait_end(&mut self, ended0: usize, within: u64) -> Result<bool, BotError> {
        let until = self.frame() + within;
        while self.trade.ended.len() == ended0 && self.frame() < until {
            self.advance().await?;
        }
        Ok(self.trade.ended.len() > ended0)
    }
}

/// Offers `offer` on `bot` (items first, then the penya) and lets `other` follow.
async fn put_offer(bot: &mut Bot, other: &mut Bot, offer: &Offer) -> Result<(), BotError> {
    for &(obj_id, num) in &offer.items {
        let (r, _) = tokio::join!(bot.trade_put(obj_id, num), other.run_frames(2));
        r?;
        pump2(bot, other, 4).await?;
    }
    if offer.gold > 0 {
        let (r, _) = tokio::join!(bot.trade_put_gold(offer.gold), other.run_frames(2));
        r?;
        pump2(bot, other, 4).await?;
    }
    Ok(())
}

/// `trade_with` (Plan/60 §11.4: request, put, gold, ok, confirm): `a` asks `b`, `b` accepts, both put their offers, both press OK, both give the last
/// confirmation, and the report says what each side held before and after. The bots must be in the same world; there is no distance rule.
/// A trade that does not open or commit within the time limits is reported as [`TradeOutcome::Stuck`] (the mirrors show where it stopped);
/// only a transport failure is an `Err`.
pub async fn trade_with(
    a: &mut Bot,
    b: &mut Bot,
    offer_a: &Offer,
    offer_b: &Offer,
) -> Result<TradeReport, BotError> {
    let a_before = Holdings::of(a);
    let b_before = Holdings::of(b);
    let (a_obj, b_obj) = (a.obj_id(), b.obj_id());
    let (a_ended, b_ended) = (a.trade.ended.len(), b.trade.ended.len());
    let report = |a: &Bot, b: &Bot, why: String| TradeReport {
        outcome: TradeOutcome::Stuck(why),
        a_before: a_before.clone(),
        a_after: Holdings::of(a),
        b_before: b_before.clone(),
        b_after: Holdings::of(b),
    };
    // sequence numbers are per bot: the target's own counter marks "newer than now"
    let seq0 = b.fight.seq();
    // the request and the accept
    a.trade_request(b_obj).await?;
    let (r, _) = tokio::join!(b.trade_wait_request(a_obj, seq0), a.run_frames(2));
    if let Err(e) = r {
        return Ok(report(
            a,
            b,
            format!("the request did not reach the target: {e}"),
        ));
    }
    let (r, _) = tokio::join!(b.trade_accept(a_obj), a.run_frames(2));
    if let Err(e) = r {
        return Ok(report(
            a,
            b,
            format!("the accept did not open the trade: {e}"),
        ));
    }
    pump2(a, b, TRADE_SETTLE_FRAMES).await?;
    if !a.trade.is_open() || !b.trade.is_open() {
        return Ok(report(
            a,
            b,
            format!(
                "the trade is not open on both sides (a {}, b {})",
                a.trade.is_open(),
                b.trade.is_open()
            ),
        ));
    }
    // the offers
    if let Err(e) = put_offer(a, b, offer_a).await {
        return Ok(report(a, b, format!("the offer of the first side: {e}")));
    }
    if let Err(e) = put_offer(b, a, offer_b).await {
        return Ok(report(a, b, format!("the offer of the second side: {e}")));
    }
    pump2(a, b, TRADE_SETTLE_FRAMES).await?;
    // OK, OK, then the last confirmation of each
    for first_is_a in [true, false] {
        let r = if first_is_a {
            let (r, _) = tokio::join!(a.trade_ok(), b.run_frames(2));
            r
        } else {
            let (r, _) = tokio::join!(b.trade_ok(), a.run_frames(2));
            r
        };
        if let Err(e) = r {
            return Ok(report(
                a,
                b,
                format!(
                    "the OK of the {} side: {e}",
                    if first_is_a { "first" } else { "second" }
                ),
            ));
        }
        pump2(a, b, 6).await?;
    }
    for first_is_a in [true, false] {
        if first_is_a {
            let (r, _) = tokio::join!(a.trade_confirm(), b.run_frames(2));
            r?;
        } else {
            let (r, _) = tokio::join!(b.trade_confirm(), a.run_frames(2));
            r?;
        }
        pump2(a, b, 6).await?;
    }
    // the end reaches both
    let (ra, rb) = tokio::join!(
        a.trade_wait_end(a_ended, TRADE_WAIT_FRAMES),
        b.trade_wait_end(b_ended, TRADE_WAIT_FRAMES)
    );
    let (ea, eb) = (ra?, rb?);
    pump2(a, b, TRADE_SETTLE_FRAMES).await?;
    let outcome = match (
        a.trade.ended.last().filter(|_| ea).map(|e| e.kind.clone()),
        b.trade.ended.last().filter(|_| eb).map(|e| e.kind.clone()),
    ) {
        (Some(EndKind::Consent), Some(EndKind::Consent)) => TradeOutcome::Committed,
        (Some(EndKind::Cancel { by, mode, .. }), _)
        | (_, Some(EndKind::Cancel { by, mode, .. })) => TradeOutcome::Cancelled { by, mode },
        _ => TradeOutcome::Stuck("no end reached both bots".into()),
    };
    Ok(TradeReport {
        outcome,
        a_before: a_before.clone(),
        a_after: Holdings::of(a),
        b_before: b_before.clone(),
        b_after: Holdings::of(b),
    })
}
