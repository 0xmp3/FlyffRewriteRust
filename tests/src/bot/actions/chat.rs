//! The request / settle pattern of the social actions and the chat lines (Plan/60 §11.4; WP-SOCIAL-24): a social request is answered in the
//! tick that handles it or not at all (a refusal is mostly silent), so an action sends the message, pumps the bot for a settle time of a few ticks
//! and returns a [`Receipt`] with the sequence number of the fight log taken BEFORE the request: every mirror then answers "what came since".
//! The chat actions send the lines the browser sends (`ChatReq`): a plain line is a `Say`, `/shout`, `/whisper`, `/p` and `/g` are commands.

use crate::bot::chat::{Channel, Line};
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

/// Frames an action settles after its request: 45 frames = 11 server ticks, a debug server over the real data needs a few of them.
pub const SETTLE_FRAMES: u64 = 45;
/// Frames an action waits at most for the first sign of an answer.
pub const ANSWER_FRAMES: u64 = 240;

/// What an action left behind: the point of the fight log before the request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Receipt {
    /// `FightLog::seq()` before the request: the mirrors' `*_since(seq0)` read what came after it.
    pub seq0: u64,
    /// The local frame before the request.
    pub frame0: u64,
}

impl Bot {
    /// The mark of "now" in the fight log.
    pub fn mark(&self) -> Receipt {
        Receipt {
            seq0: self.fight.seq(),
            frame0: self.frame(),
        }
    }

    /// Runs frames until the bot has caught up with the wall clock and then `frames` more (the answer window of a request).
    pub async fn settle(&mut self, frames: u64) -> Result<(), BotError> {
        self.catch_up().await?;
        self.run_frames(frames).await
    }

    /// Sends `msg` and settles for [`SETTLE_FRAMES`]; the receipt marks the point before the request.
    pub async fn request(
        &mut self,
        step: &str,
        msg: impl Into<pb::client_envelope::Msg>,
    ) -> Result<Receipt, BotError> {
        self.step(step);
        self.catch_up().await?;
        let r = self.mark();
        self.send(msg);
        self.run_frames(SETTLE_FRAMES).await?;
        Ok(r)
    }

    /// Sends `msg` and pumps until `done` holds (at most [`ANSWER_FRAMES`]) plus a short settle so that the rest of the answer arrives.
    /// `Ok(false)` when no answer came (the request was ignored).
    pub async fn request_until(
        &mut self,
        step: &str,
        msg: impl Into<pb::client_envelope::Msg>,
        mut done: impl FnMut(&Bot) -> bool,
    ) -> Result<(Receipt, bool), BotError> {
        self.step(step);
        self.catch_up().await?;
        let r = self.mark();
        self.send(msg);
        let until = self.frame() + ANSWER_FRAMES;
        while !done(self) && self.frame() < until {
            self.advance().await?;
        }
        let answered = done(self);
        self.run_frames(12).await?;
        Ok((r, answered))
    }

    /// A raw chat line (`/command ...` or plain text) as `ChatReq`; settles.
    pub async fn say_line(&mut self, text: &str) -> Result<Receipt, BotError> {
        self.request(
            "say_line",
            pb::ChatReq {
                text: text.to_owned(),
                shortcut: false,
            },
        )
        .await
    }

    /// `/p text`: the party chat.
    pub async fn party_say(&mut self, text: &str) -> Result<Receipt, BotError> {
        self.say_line(&format!("/p {text}")).await
    }

    /// `/g text`: the guild chat.
    pub async fn guild_say(&mut self, text: &str) -> Result<Receipt, BotError> {
        self.say_line(&format!("/g {text}")).await
    }

    /// `/shout text`.
    pub async fn shout_line(&mut self, text: &str) -> Result<Receipt, BotError> {
        self.say_line(&format!("/shout {text}")).await
    }

    /// `/whisper name text`.
    pub async fn whisper_to(&mut self, name: &str, text: &str) -> Result<Receipt, BotError> {
        self.say_line(&format!("/whisper {name} {text}")).await
    }

    /// The lines heard on `channel` after the receipt.
    pub fn heard(&self, r: Receipt, channel: Channel) -> Vec<Line> {
        self.chat
            .since(channel, r.seq0)
            .into_iter()
            .cloned()
            .collect()
    }

    /// Whether the bot heard `text` on `channel` after the receipt.
    pub fn heard_text(&self, r: Receipt, channel: Channel, text: &str) -> bool {
        self.chat.heard(channel, r.seq0, text)
    }

    /// The `DefinedText` ids that came after the receipt.
    pub fn texts_since(&self, r: Receipt) -> Vec<i32> {
        self.chat
            .defined
            .iter()
            .filter(|d| d.seq > r.seq0)
            .map(|d| d.tid)
            .collect()
    }

    /// Whether the defined text `tid` came after the receipt.
    pub fn got_text(&self, r: Receipt, tid: u32) -> bool {
        self.chat
            .defined
            .iter()
            .any(|d| d.seq > r.seq0 && d.tid == tid as i32) // BOUNDS: text ids are far below 2^31
    }
}
