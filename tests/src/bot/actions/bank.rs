//! Bank actions (Plan/60 §11.4 `bank_*`; Plan/19 §10; WP-TEST-19): the bank dialog as the browser plays it (`web/src/features/bank/senders.ts`):
//! `OpenBankWnd` at the banker NPC (`obj_id = NULL_ID`) -> `BankWindow{mode}`; `ConfirmBank{pass}` -> `ConfirmBankPass{ok}`; `ChangeBankPassReq` ->
//! `ChangeBankPassNtf{ok}`; the moves `PutItemBack` / `GetItemBack` / `PutGoldBack` / `GetGoldBack` / `PutBackToBank`; `CloseBankWnd`.
//!
//! Every move returns a [`BankReceipt`]: the wallet, the compartment's penya and the counts of the item in the bag and in the compartment
//! before and after, so that the scenario compares them with the plan. A request the server ignores (no confirmed session, out of range, a
//! malformed amount) has `answered == false`. The PIN lockout of PL-061 (three wrong PINs lock `ConfirmBank` for 15 minutes of wall time)
//! shows as `ConfirmBankPass{false}` + `TID_GAME_STILLNOTUSE` even for the right PIN.

use crate::bot::bank::WindowOpened;
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;

/// `NULL_ID`: the bank window of the banker NPC.
pub const NPC_BANK: u32 = 0xFFFF_FFFF;
/// Frames the bank waits for the first sign of an answer (3 s).
pub const BANK_WAIT_FRAMES: u64 = 180;
/// Frames the bot keeps running after the first sign so that the rest of the answer has arrived.
pub const BANK_SETTLE_FRAMES: u64 = 12;

/// What a bank move did, as seen in the bot's mirrors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BankReceipt {
    /// Any sign of an answer arrived (a changed number, `BankIsFull`, a text). `false`: the request was ignored.
    pub answered: bool,
    /// The wallet before and after.
    pub wallet: (i64, i64),
    /// The penya of the compartment before and after.
    pub bank_gold: (i64, i64),
    /// The count of the item in the bag before and after.
    pub bag: (i64, i64),
    /// The count of the item in the compartment before and after.
    pub bank: (i64, i64),
    /// `BankIsFull` came.
    pub full: bool,
    /// The `DefinedText` ids that came.
    pub texts: Vec<i32>,
}

impl BankReceipt {
    /// Penya gained in the wallet.
    pub fn wallet_delta(&self) -> i64 {
        self.wallet.1 - self.wallet.0
    }
    /// Penya gained in the compartment.
    pub fn bank_gold_delta(&self) -> i64 {
        self.bank_gold.1 - self.bank_gold.0
    }
    /// Pieces gained in the bag.
    pub fn bag_delta(&self) -> i64 {
        self.bag.1 - self.bag.0
    }
    /// Pieces gained in the compartment.
    pub fn bank_delta(&self) -> i64 {
        self.bank.1 - self.bank.0
    }
}

/// The numbers a receipt compares.
#[derive(Clone, Copy)]
struct Snap {
    wallet: i64,
    bank_gold: i64,
    bag: i64,
    bank: i64,
    full: usize,
    seq: u64,
}

impl Bot {
    fn bank_snap(&self, comp: usize, item_id: u32) -> Snap {
        Snap {
            wallet: self.items.gold(),
            bank_gold: self.bank.compartment(comp).map_or(0, |c| i64::from(c.gold)),
            bag: self.items.count_of(item_id),
            bank: self
                .bank
                .compartment(comp)
                .map_or(0, |c| c.items.count_of(item_id)),
            full: self.bank.full.len(),
            seq: self.fight.seq(),
        }
    }

    /// `OpenBankWnd{NULL_ID, 0}` at a banker NPC and the wait for `BankWindow`. `Ok(None)` when the server stays silent (no `MMI_BANKING` NPC
    /// within range, a dead player, a trade or a stall in progress).
    pub async fn bank_open(&mut self) -> Result<Option<WindowOpened>, BotError> {
        self.step("bank_open");
        self.catch_up().await?;
        let n0 = self.bank.windows.len();
        self.send(pb::OpenBankWnd {
            obj_id: NPC_BANK,
            item_id: 0,
        });
        let until = self.frame() + BANK_WAIT_FRAMES;
        while self.bank.windows.len() == n0 && self.frame() < until {
            self.advance().await?;
        }
        Ok(self.bank.windows.get(n0).map(|a| a.what.clone()))
    }

    /// `ConfirmBank{pin}` for the banker's window; returns the verdict of `ConfirmBankPass`. A timeout is an error (the server always answers a
    /// request that belongs to an opened session).
    pub async fn bank_confirm(&mut self, pin: &str) -> Result<bool, BotError> {
        self.step("bank_confirm");
        self.catch_up().await?;
        let n0 = self.bank.confirms.len();
        self.send(pb::ConfirmBank {
            pass: pin.to_owned(),
            obj_id: NPC_BANK,
            item_id: 0,
        });
        let until = self.frame() + BANK_WAIT_FRAMES;
        while self.bank.confirms.len() == n0 && self.frame() < until {
            self.advance().await?;
        }
        match self.bank.confirms.get(n0) {
            Some(a) => {
                let ok = a.what;
                // the lockout text (`TID_GAME_STILLNOTUSE`) follows in the same tick
                self.run_frames(6).await?;
                Ok(ok)
            }
            None => Err(self.error(BotErrorKind::Timeout("ConfirmBankPass".into()))),
        }
    }

    /// `ChangeBankPassReq{old, new}` on an opened session; returns the verdict of `ChangeBankPassNtf`.
    pub async fn bank_change_pin(&mut self, old: &str, new: &str) -> Result<bool, BotError> {
        self.step("bank_change_pin");
        self.catch_up().await?;
        let n0 = self.bank.pass_changes.len();
        self.send(pb::ChangeBankPassReq {
            old_pass: old.to_owned(),
            new_pass: new.to_owned(),
            obj_id: NPC_BANK,
            item_id: 0,
        });
        let until = self.frame() + BANK_WAIT_FRAMES;
        while self.bank.pass_changes.len() == n0 && self.frame() < until {
            self.advance().await?;
        }
        match self.bank.pass_changes.get(n0) {
            Some(a) => Ok(a.what),
            None => Err(self.error(BotErrorKind::Timeout("ChangeBankPassNtf".into()))),
        }
    }

    /// `CloseBankWnd`: ends the bank session.
    pub async fn bank_close(&mut self) -> Result<(), BotError> {
        self.step("bank_close");
        self.catch_up().await?;
        self.send(pb::CloseBankWnd {});
        self.run_frames(8).await
    }

    async fn bank_receipt(
        &mut self,
        comp: usize,
        item_id: u32,
        before: Snap,
    ) -> Result<BankReceipt, BotError> {
        let changed = |b: &Bot| {
            let now = b.bank_snap(comp, item_id);
            now.wallet != before.wallet
                || now.bank_gold != before.bank_gold
                || now.bag != before.bag
                || now.bank != before.bank
                || now.full != before.full
                || b.fight.texts.iter().any(|(s, _)| *s > before.seq)
        };
        let until = self.frame() + BANK_WAIT_FRAMES;
        while !changed(self) && self.frame() < until {
            self.advance().await?;
        }
        let answered = changed(self);
        if answered {
            self.run_frames(BANK_SETTLE_FRAMES).await?;
        }
        let now = self.bank_snap(comp, item_id);
        Ok(BankReceipt {
            answered,
            wallet: (before.wallet, now.wallet),
            bank_gold: (before.bank_gold, now.bank_gold),
            bag: (before.bag, now.bag),
            bank: (before.bank, now.bank),
            full: now.full > before.full,
            texts: self
                .fight
                .texts
                .iter()
                .filter(|(s, _)| *s > before.seq)
                .map(|(_, t)| *t)
                .collect(),
        })
    }

    /// `PutItemBack{slot, obj_id, num}`: moves `num` pieces of the bag entry into compartment `comp`.
    pub async fn bank_put_item(
        &mut self,
        comp: u32,
        obj_id: u32,
        num: i32,
    ) -> Result<BankReceipt, BotError> {
        self.step("bank_put_item");
        self.catch_up().await?;
        let item_id = self.items.get(obj_id).map_or(0, |i| i.item_id());
        let before = self.bank_snap(comp as usize, item_id);
        self.send(pb::PutItemBack {
            slot: comp,
            obj_id,
            num,
        });
        self.bank_receipt(comp as usize, item_id, before).await
    }

    /// `GetItemBack{slot, obj_id, num}`: takes `num` pieces of the entry `obj_id` of compartment `comp` into the bag.
    pub async fn bank_get_item(
        &mut self,
        comp: u32,
        obj_id: u32,
        num: i32,
    ) -> Result<BankReceipt, BotError> {
        self.step("bank_get_item");
        self.catch_up().await?;
        let item_id = self
            .bank
            .compartment(comp as usize)
            .and_then(|c| c.items.get(obj_id))
            .map_or(0, |i| i.item_id);
        let before = self.bank_snap(comp as usize, item_id);
        self.send(pb::GetItemBack {
            slot: comp,
            obj_id,
            num,
        });
        self.bank_receipt(comp as usize, item_id, before).await
    }

    /// `PutGoldBack{slot, gold}`: moves penya from the wallet into compartment `comp`.
    pub async fn bank_put_gold(&mut self, comp: u32, gold: u32) -> Result<BankReceipt, BotError> {
        self.step("bank_put_gold");
        self.catch_up().await?;
        let before = self.bank_snap(comp as usize, 0);
        self.send(pb::PutGoldBack { slot: comp, gold });
        self.bank_receipt(comp as usize, 0, before).await
    }

    /// `GetGoldBack{slot, gold}`: moves penya from compartment `comp` into the wallet.
    pub async fn bank_get_gold(&mut self, comp: u32, gold: u32) -> Result<BankReceipt, BotError> {
        self.step("bank_get_gold");
        self.catch_up().await?;
        let before = self.bank_snap(comp as usize, 0);
        self.send(pb::GetGoldBack { slot: comp, gold });
        self.bank_receipt(comp as usize, 0, before).await
    }

    /// `PutBackToBank{flag 1, src, dst, obj_id, num}`: moves an item between two compartments (needs the remote-bank premium mode).
    pub async fn bank_item_between(
        &mut self,
        src: u32,
        dst: u32,
        obj_id: u32,
        num: i32,
    ) -> Result<BankReceipt, BotError> {
        self.step("bank_item_between");
        self.catch_up().await?;
        let item_id = self
            .bank
            .compartment(src as usize)
            .and_then(|c| c.items.get(obj_id))
            .map_or(0, |i| i.item_id);
        let before = self.bank_snap(dst as usize, item_id);
        self.send(pb::PutBackToBank {
            flag: 1,
            src_slot: src,
            dst_slot: dst,
            obj_id,
            num,
            gold: 0,
        });
        self.bank_receipt(dst as usize, item_id, before).await
    }

    /// `PutBackToBank{flag 0, src, dst, gold}`: moves penya between two compartments (needs the remote-bank premium mode).
    pub async fn bank_gold_between(
        &mut self,
        src: u32,
        dst: u32,
        gold: u32,
    ) -> Result<BankReceipt, BotError> {
        self.step("bank_gold_between");
        self.catch_up().await?;
        let before = self.bank_snap(dst as usize, 0);
        self.send(pb::PutBackToBank {
            flag: 0,
            src_slot: src,
            dst_slot: dst,
            obj_id: 0,
            num: 0,
            gold,
        });
        self.bank_receipt(dst as usize, 0, before).await
    }
}
