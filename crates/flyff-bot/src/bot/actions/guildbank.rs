//! Guild bank actions (Plan/21 §5.9, Plan/60 §11.6 S-SOCIAL-02 step 5; WP-SOCIAL-24): the window of the banker NPC as the browser plays it
//! (`web/src/features/guild/senders.ts`). A put or a take returns a [`GuildBankReceipt`] with the numbers before and after: the wallet, the
//! guild's penya, the count of the item in the bag and in the bank, and whether anything answered. The actor adds the item or the penya
//! itself (`ItemMine`, `PenyaMine`: the session handler of the bot does it, like the browser); an observer replays the put. A swap is
//! silent (KEEP-QUIRK KQ-39 e): [`Bot::guild_bank_swap`] moves the mirror and sends the message.

use super::chat::{Receipt, SETTLE_FRAMES};
use crate::bot::{Bot, BotError};
use flyff_proto::pb;

/// The numbers a bank move changes, before and after.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GuildBankReceipt {
    /// The mark before the request.
    pub receipt: Receipt,
    /// Any message of the bank came back (`false`: the request was ignored).
    pub answered: bool,
    /// The wallet before and after.
    pub wallet: (i64, i64),
    /// The guild's penya as the bank window shows it, before and after.
    pub guild_gold: (i64, i64),
    /// The count of the item in the bag, before and after.
    pub bag: (i64, i64),
    /// The count of the item in the bank, before and after.
    pub bank: (i64, i64),
    /// The `DefinedText` ids that came.
    pub texts: Vec<i32>,
}

impl GuildBankReceipt {
    /// Pieces gained by the bag.
    pub fn bag_delta(&self) -> i64 {
        self.bag.1 - self.bag.0
    }
    /// Pieces gained by the bank.
    pub fn bank_delta(&self) -> i64 {
        self.bank.1 - self.bank.0
    }
    /// Penya gained by the wallet.
    pub fn wallet_delta(&self) -> i64 {
        self.wallet.1 - self.wallet.0
    }
    /// Penya gained by the guild.
    pub fn guild_delta(&self) -> i64 {
        self.guild_gold.1 - self.guild_gold.0
    }
}

impl Bot {
    /// `GuildBankWndReq`: waits for the window (`GuildBankWndNtf`). `false` when the server stays silent.
    pub async fn guild_bank_open(&mut self) -> Result<bool, BotError> {
        let n0 = self.guildbank.records.len();
        self.guildbank.open = false;
        let (_, ok) = self
            .request_until("guild_bank_open", pb::GuildBankWndReq {}, move |b| {
                b.guildbank.records.len() > n0 && b.guildbank.open
            })
            .await?;
        Ok(ok)
    }

    /// `GuildBankWndClose`.
    pub async fn guild_bank_close(&mut self) -> Result<Receipt, BotError> {
        self.guildbank.closed();
        self.request("guild_bank_close", pb::GuildBankWndClose {})
            .await
    }

    fn bank_numbers(&self, item_id: u32) -> (i64, i64, i64, i64, u64) {
        (
            self.items.gold(),
            self.guild.own_brief().map_or(0, |b| i64::from(b.gold)),
            self.items.count_of(item_id),
            self.guildbank.count_of(item_id),
            self.fight.seq(),
        )
    }

    async fn bank_move(
        &mut self,
        step: &str,
        item_id: u32,
        msg: impl Into<pb::client_envelope::Msg>,
    ) -> Result<GuildBankReceipt, BotError> {
        self.step(step);
        self.catch_up().await?;
        let before = self.bank_numbers(item_id);
        let r = self.mark();
        let n0 = self.guildbank.records.len();
        let texts0 = self.chat.defined.len();
        self.send(msg);
        let until = self.frame() + SETTLE_FRAMES + 30;
        self.run_frames(SETTLE_FRAMES).await?;
        while self.guildbank.records.len() == n0
            && self.chat.defined.len() == texts0
            && self.frame() < until
        {
            self.advance().await?;
        }
        let after = self.bank_numbers(item_id);
        Ok(GuildBankReceipt {
            receipt: r,
            answered: self.guildbank.records.len() > n0 || self.chat.defined.len() > texts0,
            wallet: (before.0, after.0),
            guild_gold: (before.1, after.1),
            bag: (before.2, after.2),
            bank: (before.3, after.3),
            texts: self.texts_since(r),
        })
    }

    /// `PutItemGuildBankReq{obj_id, count, mode: 1}`: puts `count` pieces of the bag entry `obj_id` (of `item_id`) into the bank.
    pub async fn guild_bank_put(
        &mut self,
        obj_id: u32,
        item_id: u32,
        count: u32,
    ) -> Result<GuildBankReceipt, BotError> {
        self.bank_move(
            "guild_bank_put",
            item_id,
            pb::PutItemGuildBankReq {
                obj_id,
                count,
                mode: 1,
            },
        )
        .await
    }

    /// `GetItemGuildBankReq{obj_id, count, mode: 1}`: takes `count` pieces of the bank entry `obj_id` (of `item_id`).
    pub async fn guild_bank_take_item(
        &mut self,
        obj_id: u32,
        item_id: u32,
        count: u32,
    ) -> Result<GuildBankReceipt, BotError> {
        self.bank_move(
            "guild_bank_take_item",
            item_id,
            pb::GetItemGuildBankReq {
                obj_id,
                count_or_gold: count,
                mode: 1,
            },
        )
        .await
    }

    /// `GetItemGuildBankReq{count_or_gold: gold, mode: 0}`: takes penya out of the guild.
    pub async fn guild_bank_take_gold(&mut self, gold: u32) -> Result<GuildBankReceipt, BotError> {
        self.bank_move(
            "guild_bank_take_gold",
            0,
            pb::GetItemGuildBankReq {
                obj_id: 0,
                count_or_gold: gold,
                mode: 0,
            },
        )
        .await
    }

    /// `GuildBankMoveItem{src, dst}`: swaps two slots; the mirror moves too, the server answers nothing.
    pub async fn guild_bank_swap(&mut self, src: u32, dst: u32) -> Result<Receipt, BotError> {
        self.guildbank.swap(src as usize, dst as usize);
        self.request("guild_bank_swap", pb::GuildBankMoveItem { src, dst })
            .await
    }

    /// `GuildLogViewReq{kind}`: waits for the `GuildLogViewNtf` of the kind (`None` when the server ignored the request).
    pub async fn guild_log_view(
        &mut self,
        kind: u32,
    ) -> Result<Option<Vec<crate::bot::guildbank::LogLine>>, BotError> {
        let n0 = self.guildbank.log_answers;
        let (_, ok) = self
            .request_until("guild_log_view", pb::GuildLogViewReq { kind }, move |b| {
                b.guildbank.log_answers > n0
            })
            .await?;
        if !ok {
            return Ok(None);
        }
        Ok(kind
            .checked_sub(1)
            .and_then(|k| self.guildbank.logs.get(k as usize).cloned()))
    }
}
