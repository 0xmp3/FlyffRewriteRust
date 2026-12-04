//! The generic event actions (task tests-m7, WP-TEST-26): a request that moves penya returns an [`EventReceipt`] with the purse before and after and the
//! defined texts it was answered with; `kill_all_around` is the pair of game-master lines `/ok` + `/ak` the scenarios use to end a monster wave; `heaven_tower`
//! sends the floor request of the Forsaken Tower manager.

use super::chat::Receipt;
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

/// What an action that may move penya left behind: the point of the fight log before the request, the purse before and after (the pump settles after the
/// request, so the purse of a successful bid has dropped) and the defined texts that answered it, in order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventReceipt {
    /// The point before the request.
    pub receipt: Receipt,
    /// The purse (penya) before.
    pub wallet_before: i64,
    /// The purse after the settle.
    pub wallet_after: i64,
    /// The defined texts that came after the request.
    pub texts: Vec<i32>,
}

impl EventReceipt {
    /// What the request took from the purse (negative: it paid).
    pub fn spent(&self) -> i64 {
        self.wallet_before - self.wallet_after
    }

    /// Whether the text id `tid` answered the request.
    pub fn has_text(&self, tid: u32) -> bool {
        self.texts.contains(&(tid as i32)) // BOUNDS: text ids are far below 2^31
    }
}

impl Bot {
    /// Sends `msg`, settles, and reports the purse and the texts ([`EventReceipt`]).
    pub async fn event_request(
        &mut self,
        step: &str,
        msg: impl Into<pb::client_envelope::Msg>,
    ) -> Result<EventReceipt, BotError> {
        self.catch_up().await?;
        let wallet_before = self.items.gold();
        let receipt = self.request(step, msg).await?;
        Ok(EventReceipt {
            receipt,
            wallet_before,
            wallet_after: self.items.gold(),
            texts: self.texts_since(receipt),
        })
    }

    /// Like [`Bot::event_request`] for a request the server answers by a message of the mirrors, not by the purse: pumps until `done` holds (at most
    /// the answer window of [`Bot::request_until`]) and reports whether it did.
    pub async fn event_request_until(
        &mut self,
        step: &str,
        msg: impl Into<pb::client_envelope::Msg>,
        done: impl FnMut(&Bot) -> bool,
    ) -> Result<(EventReceipt, bool), BotError> {
        self.catch_up().await?;
        let wallet_before = self.items.gold();
        let (receipt, answered) = self.request_until(step, msg, done).await?;
        Ok((
            EventReceipt {
                receipt,
                wallet_before,
                wallet_after: self.items.gold(),
                texts: self.texts_since(receipt),
            },
            answered,
        ))
    }

    /// `/ok` (one-kill mode: every blow kills) and `/ak` (one blow on every monster within 64 m): the pair a scenario uses to end a wave. `/ak` is silent
    /// without a weapon, so the character must wear one. Needs the game-master tier `gm3`. Settles after the second line.
    pub async fn kill_all_around(&mut self) -> Result<Receipt, BotError> {
        self.say_line("/ok").await?;
        self.say_line("/ak").await
    }

    /// Only `/ak` (the one-kill mode was set before): for a loop that kills wave after wave.
    pub async fn kill_again(&mut self) -> Result<Receipt, BotError> {
        self.say_line("/ak").await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_receipt_reports_the_spent_penya_and_the_texts() {
        let r = EventReceipt {
            receipt: Receipt { seq0: 3, frame0: 9 },
            wallet_before: 300_000_000,
            wallet_after: 200_000_000,
            texts: vec![3704, 12],
        };
        assert_eq!(r.spent(), 100_000_000);
        assert!(r.has_text(3704) && !r.has_text(3702));
        let refund = EventReceipt {
            wallet_before: 200_000_000,
            wallet_after: 280_000_000,
            ..r
        };
        assert_eq!(refund.spent(), -80_000_000);
    }
}
