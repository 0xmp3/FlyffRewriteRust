//! Mail actions (Plan/60 §11.4 `mail_send`, `mail_take`; Plan/19 §11; WP-TEST-19): the post office as the browser plays it
//! (`web/src/features/mail/senders.ts`): `QueryPostMail` at a post box (an `MMI_POST` NPC within range) -> the "sent" message box, the receiver's
//! envelope (`ModifyMode`); `QueryMailBoxReq` (at most one per 3 s) -> `QueryMailBoxNtf`; `QueryGetMailItem` -> `CreateItem` + `RemoveMail{1}`;
//! `QueryGetMailGold` -> `SetPointParam` + `RemoveMail{2}`; `ReadMail` -> `RemoveMail{3}`; `QueryRemoveMail` -> `RemoveMail{0}`.
//!
//! The bot keeps the pauses of VR-029 itself (a send needs 1 s after the previous accepted one, a mailbox query 3 s after the previous query), so
//! a script can call the actions back to back.

use crate::bot::mailbox::{KIND_DELETE, KIND_READ, KIND_TAKE_GOLD, KIND_TAKE_ITEM, MailEntry};
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;

/// `QueryPostMail.obj_id` for "no item" (kept verbatim).
pub const NO_ITEM: u32 = 0xFF;
/// The postage in penya (`POSTAGE`).
pub const POSTAGE: i64 = 500;
/// Frames between two mailbox queries (3 s + a margin).
pub const QUERY_PAUSE_FRAMES: u64 = 3 * 60 + 12;
/// Frames between two sends (1 s + a margin).
pub const SEND_PAUSE_FRAMES: u64 = 66;
/// Frames a mail request waits for its first sign of an answer (3 s).
pub const MAIL_WAIT_FRAMES: u64 = 180;
/// Frames the bot keeps running after the first sign.
pub const MAIL_SETTLE_FRAMES: u64 = 12;

/// What a send did, as seen in the sender's mirrors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendReceipt {
    /// Any sign of an answer arrived (the penya moved, the item left, a text or a box).
    pub answered: bool,
    /// The wallet before and after.
    pub wallet: (i64, i64),
    /// The count of the attached item in the bag before and after (0 and 0 without an attachment).
    pub item: (i64, i64),
    /// The `Text` lines (message boxes) that came, in order.
    pub boxes: Vec<String>,
    /// The `DefinedText` ids that came.
    pub texts: Vec<i32>,
}

impl SendReceipt {
    /// Penya gained (negative for a send: the postage and the attached penya).
    pub fn wallet_delta(&self) -> i64 {
        self.wallet.1 - self.wallet.0
    }
    /// Pieces gained in the bag (negative for a send with an attachment).
    pub fn item_delta(&self) -> i64 {
        self.item.1 - self.item.0
    }
    /// `true` when the "mail sent" box came.
    pub fn sent(&self, ok_text: &str) -> bool {
        self.boxes.iter().any(|b| b == ok_text)
    }
}

/// What a take did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakeReceipt {
    /// A `RemoveMail` of the mail arrived.
    pub answered: bool,
    /// The wallet before and after.
    pub wallet: (i64, i64),
    /// The count of the attached item in the bag before and after.
    pub item: (i64, i64),
    /// The `DefinedText` ids that came.
    pub texts: Vec<i32>,
}

impl Bot {
    /// `QueryPostMail`: a letter to `receiver` with an optional attachment `(bag entry, count)` and `gold` penya. The post box must be in range.
    pub async fn mail_send(
        &mut self,
        receiver: &str,
        title: &str,
        text: &str,
        item: Option<(u32, i32)>,
        gold: i32,
    ) -> Result<SendReceipt, BotError> {
        self.step("mail_send");
        self.catch_up().await?;
        if let Some(last) = self.last_mail_send {
            let due = last + SEND_PAUSE_FRAMES;
            if self.frame() < due {
                self.run_frames(due - self.frame()).await?;
            }
        }
        let item_id = item
            .and_then(|(obj, _)| self.items.get(obj))
            .map_or(0, |i| i.item_id());
        let (w0, c0, seq0) = (
            self.items.gold(),
            self.items.count_of(item_id),
            self.fight.stamp(),
        );
        self.last_mail_send = Some(self.frame());
        let (obj_id, num) = item.unwrap_or((NO_ITEM, 0));
        self.send(pb::QueryPostMail {
            obj_id,
            num,
            receiver: receiver.to_owned(),
            gold,
            title: title.to_owned(),
            text: text.to_owned(),
        });
        let changed = |b: &Bot| {
            b.items.gold() != w0
                || b.items.count_of(item_id) != c0
                || b.notices.lines.iter().any(|n| n.seq > seq0)
                || b.fight.texts.iter().any(|(s, _)| *s > seq0)
        };
        let until = self.frame() + MAIL_WAIT_FRAMES;
        while !changed(self) && self.frame() < until {
            self.advance().await?;
        }
        let answered = changed(self);
        if answered {
            self.run_frames(MAIL_SETTLE_FRAMES).await?;
        }
        Ok(SendReceipt {
            answered,
            wallet: (w0, self.items.gold()),
            item: (c0, self.items.count_of(item_id)),
            boxes: self
                .notices
                .since(seq0)
                .iter()
                .map(|n| n.text.clone())
                .collect(),
            texts: self
                .fight
                .texts
                .iter()
                .filter(|(s, _)| *s > seq0)
                .map(|(_, t)| *t)
                .collect(),
        })
    }

    /// `QueryMailBoxReq`: loads the mailbox (at most one query per 3 s: the bot waits out the rest of the pause). `Ok(None)` when the server stays
    /// silent (no post box in range, a dead player).
    pub async fn mail_open_box(&mut self) -> Result<Option<Vec<MailEntry>>, BotError> {
        self.step("mail_open_box");
        self.catch_up().await?;
        if let Some(last) = self.last_mail_query {
            let due = last + QUERY_PAUSE_FRAMES;
            if self.frame() < due {
                self.run_frames(due - self.frame()).await?;
            }
        }
        let n0 = self.mailbox.loaded;
        self.last_mail_query = Some(self.frame());
        self.send(pb::QueryMailBoxReq {});
        let until = self.frame() + MAIL_WAIT_FRAMES;
        while self.mailbox.loaded == n0 && self.frame() < until {
            self.advance().await?;
        }
        Ok((self.mailbox.loaded > n0).then(|| self.mailbox.letters.clone()))
    }

    async fn mail_change(&mut self, mail_id: u32, kind: i32) -> Result<bool, BotError> {
        let n0 = self.mailbox.changes.len();
        let until = self.frame() + MAIL_WAIT_FRAMES;
        let seen = |b: &Bot| {
            b.mailbox
                .changes
                .iter()
                .skip(n0)
                .any(|c| c.mail_id == mail_id && c.kind == kind)
        };
        while !seen(self) && self.frame() < until {
            self.advance().await?;
        }
        let ok = seen(self);
        if ok {
            self.run_frames(MAIL_SETTLE_FRAMES).await?;
        }
        Ok(ok)
    }

    /// `QueryGetMailItem{mail_id}`: takes the attachment into the bag.
    pub async fn mail_take_item(&mut self, mail_id: u32) -> Result<TakeReceipt, BotError> {
        self.step("mail_take_item");
        self.catch_up().await?;
        let item_id = self
            .mailbox
            .letter(mail_id)
            .and_then(|l| l.item.as_ref())
            .map_or(0, |i| i.item_id);
        let (w0, c0, seq0) = (
            self.items.gold(),
            self.items.count_of(item_id),
            self.fight.seq(),
        );
        self.send(pb::QueryGetMailItem { mail_id });
        let answered = self.mail_change(mail_id, KIND_TAKE_ITEM).await?;
        Ok(self.take_receipt(answered, w0, c0, item_id, seq0))
    }

    /// `QueryGetMailGold{mail_id}`: takes the attached penya into the wallet.
    pub async fn mail_take_gold(&mut self, mail_id: u32) -> Result<TakeReceipt, BotError> {
        self.step("mail_take_gold");
        self.catch_up().await?;
        let (w0, seq0) = (self.items.gold(), self.fight.seq());
        self.send(pb::QueryGetMailGold { mail_id });
        let answered = self.mail_change(mail_id, KIND_TAKE_GOLD).await?;
        Ok(self.take_receipt(answered, w0, 0, 0, seq0))
    }

    fn take_receipt(
        &self,
        answered: bool,
        w0: i64,
        c0: i64,
        item_id: u32,
        seq0: u64,
    ) -> TakeReceipt {
        TakeReceipt {
            answered,
            wallet: (w0, self.items.gold()),
            item: (c0, self.items.count_of(item_id)),
            texts: self
                .fight
                .texts
                .iter()
                .filter(|(s, _)| *s > seq0)
                .map(|(_, t)| *t)
                .collect(),
        }
    }

    /// `ReadMail{mail_id}`: marks the letter read.
    pub async fn mail_read(&mut self, mail_id: u32) -> Result<bool, BotError> {
        self.step("mail_read");
        self.catch_up().await?;
        self.send(pb::ReadMail { mail_id });
        self.mail_change(mail_id, KIND_READ).await
    }

    /// `QueryRemoveMail{mail_id}`: deletes the letter with whatever it still holds.
    pub async fn mail_delete(&mut self, mail_id: u32) -> Result<bool, BotError> {
        self.step("mail_delete");
        self.catch_up().await?;
        self.send(pb::QueryRemoveMail { mail_id });
        self.mail_change(mail_id, KIND_DELETE).await
    }

    /// Waits (bot time) until the letter titled `title` is in the opened mailbox, querying the box every pause; the envelope of the receiver
    /// (`ModifyMode`) is not read, the box is asked.
    pub async fn mail_wait_letter(
        &mut self,
        title: &str,
        within_secs: u64,
    ) -> Result<MailEntry, BotError> {
        self.step("mail_wait_letter");
        self.catch_up().await?;
        let until = self.frame() + within_secs * 60;
        loop {
            self.mail_open_box().await?;
            if let Some(l) = self.mailbox.with_title(title) {
                return Ok(l.clone());
            }
            if self.frame() >= until {
                return Err(self.error(BotErrorKind::Timeout(format!(
                    "a letter titled {title:?} in the mailbox"
                ))));
            }
        }
    }
}
