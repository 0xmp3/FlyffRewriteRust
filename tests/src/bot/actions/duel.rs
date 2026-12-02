//! Duel actions (Plan/60 §11.4 `duel_request`, `duel_accept`; §11.6 S-DUEL-01; WP-TEST-22): the solo duel of Plan/17 §8.6 as the browser
//! sends it (`DuelRequestReq`, `DuelYes`, `DuelNoReq`). The countdown and the state changes come back as `DuelStart`, `DuelCount` and
//! `SetDuel`; the [`DuelMirror`](crate::bot::duel::DuelMirror) has them in order.

use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;

/// Frames to wait for an answer.
pub const DUEL_WAIT_FRAMES: u64 = 240;

impl Bot {
    /// `DuelRequestReq{dst}`: challenges the character `dst` (character id). The request itself is silent for the challenger; a refusal
    /// arrives as a `DefinedText`.
    pub async fn duel_request(&mut self, dst: u32) -> Result<u64, BotError> {
        self.step("duel_request");
        let seq0 = self.fight.seq();
        let src = self.me.id_player;
        self.send(pb::DuelRequestReq { src, dst });
        self.run_frames(8).await?;
        Ok(seq0)
    }

    /// Waits for the `DuelRequestNtf` newer than the `n0` requests the bot knew; returns the requester's character id.
    pub async fn wait_duel_request(&mut self, n0: usize, within: u64) -> Result<u32, BotError> {
        self.step("wait_duel_request");
        let until = self.frame() + within;
        while self.duel.requests.len() <= n0 && self.frame() < until {
            self.advance().await?;
        }
        self.duel
            .requests
            .get(n0)
            .map(|r| r.2)
            .ok_or_else(|| self.error(BotErrorKind::Timeout("a DuelRequestNtf".into())))
    }

    /// `DuelYes{src}`: accepts the duel of the character `src`.
    pub async fn duel_accept(&mut self, src: u32) -> Result<(), BotError> {
        self.step("duel_accept");
        self.send(pb::DuelYes { src });
        self.run_frames(4).await
    }

    /// `DuelNoReq{src}`: declines the duel of the character `src` (character id).
    pub async fn duel_decline(&mut self, src: u32) -> Result<(), BotError> {
        self.step("duel_decline");
        self.send(pb::DuelNoReq { src });
        self.run_frames(8).await
    }

    /// One melee swing at `target` (`MeleeAttackReq{ATK1}`) from where the bot stands, then `settle` frames: the damage (if any) lands in
    /// [`Bot::fight`]. The sequence number before the swing is returned.
    pub async fn swing(&mut self, target: u32, settle: u64) -> Result<u64, BotError> {
        self.step("swing");
        let seq0 = self.fight.seq();
        self.target(target);
        self.send(pb::MeleeAttackReq {
            atk_msg: crate::bot::actions::combat::ATK1,
            target,
            param2: 0,
            param3: 0,
        });
        self.run_frames(settle).await?;
        Ok(seq0)
    }

    /// Waits until the bot's own duel fields satisfy `pred(duel, state)`.
    pub async fn wait_duel_state(
        &mut self,
        within: u64,
        what: &str,
        pred: impl Fn(i32, i32) -> bool,
    ) -> Result<(), BotError> {
        let until = self.frame() + within;
        while !pred(self.duel.own.0, self.duel.own.1) && self.frame() < until {
            self.advance().await?;
        }
        if pred(self.duel.own.0, self.duel.own.1) {
            Ok(())
        } else {
            let texts: Vec<i32> = self.fight.texts.iter().rev().take(6).map(|t| t.1).collect();
            Err(self.error(BotErrorKind::Timeout(format!(
                "the duel state {what} (own duel {:?}, last texts {texts:?}, duel messages {:?})",
                self.duel.own,
                (
                    self.duel.requests.len(),
                    self.duel.declines.len(),
                    self.duel.starts.len(),
                    self.duel.sets.len()
                ),
            ))))
        }
    }
}
