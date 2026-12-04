//! Shop actions (Plan/60 §11.4 `shop_buy`, `shop_sell`; WP-TEST-19): the NPC shop of Plan/19 §7 as the browser plays it
//! (`web/src/features/npc/shop/`): `OpenShopWndReq` links the player to a vendor NPC and is answered with the four tabs of the stock
//! (`OpenShopWndNtf`), `BuyItem` / `SellItem` work on that link, `CloseShopWnd` ends it.
//!
//! Every trade returns a [`ShopReceipt`] with what the bot's mirror saw change: the penya before and after, the count of the item in
//! the bag before and after and the `DefinedText` ids that came. The scenario compares the penya with the arithmetic of the rules
//! (`flyff_rules::item::price`), so "exact penya arithmetic" is a comparison of two numbers the test did not make up. A request the
//! server drops silently (not near a trade NPC, an entry that does not exist, a total above the gold line) has `answered == false`.

use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;

/// Frames a trade waits for the first sign of an answer (3 s).
pub const SHOP_WAIT_FRAMES: u64 = 180;
/// Frames the bot keeps running after the first sign so that the rest of the answer (item, gold, texts) has arrived.
pub const SHOP_SETTLE_FRAMES: u64 = 12;

/// Which way a trade went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TradeKind {
    /// `BuyItem`.
    Buy,
    /// `SellItem`.
    Sell,
}

/// What a purchase or a sale did, as seen in the bot's mirrors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShopReceipt {
    /// Buy or sell.
    pub kind: TradeKind,
    /// The item.
    pub item_id: u32,
    /// The count the bot asked for.
    pub requested: i32,
    /// Any answer was seen (gold or item change or a text). `false`: the request was dropped.
    pub answered: bool,
    /// Penya before the request.
    pub gold_before: i64,
    /// Penya after the answer.
    pub gold_after: i64,
    /// Pieces of the item in the bag before.
    pub count_before: i64,
    /// Pieces of the item in the bag after.
    pub count_after: i64,
    /// The `DefinedText` ids that came with the answer, in order.
    pub texts: Vec<i32>,
}

impl ShopReceipt {
    /// Penya gained (positive for a sale, negative for a purchase).
    pub fn gold_delta(&self) -> i64 {
        self.gold_after - self.gold_before
    }

    /// Pieces gained in the bag (negative for a sale).
    pub fn item_delta(&self) -> i64 {
        self.count_after - self.count_before
    }
}

impl Bot {
    /// `OpenShopWndReq`: waits for the stock (`OpenShopWndNtf`). `Ok(false)` when the server stays silent (out of range, not a vendor,
    /// another partner, a dead player: Plan/19 §7.2).
    pub async fn shop_try_open(&mut self, npc: u32) -> Result<bool, BotError> {
        self.step("shop_open");
        let opened = self.shop.opened;
        self.send(pb::OpenShopWndReq { npc_obj_id: npc });
        let until = self.frame() + SHOP_WAIT_FRAMES;
        while self.shop.opened == opened && self.frame() < until {
            self.advance().await?;
        }
        Ok(self.shop.opened > opened)
    }

    /// `shop_open`: [`Bot::shop_try_open`] that fails when no stock arrives.
    pub async fn shop_open(&mut self, npc: u32) -> Result<(), BotError> {
        if self.shop_try_open(npc).await? {
            Ok(())
        } else {
            Err(self.error(BotErrorKind::Timeout(format!(
                "the shop of NPC {npc} did not open"
            ))))
        }
    }

    /// `CloseShopWnd`: ends the shop link; the window of the bot closes with it.
    pub async fn shop_close(&mut self) -> Result<(), BotError> {
        self.step("shop_close");
        self.send(pb::CloseShopWnd {});
        self.shop.close();
        self.run_frames(8).await
    }

    /// `BuyItem{tab, obj_id, num, item_id}` for the stock entry `(tab, obj_id)`, whose item id the shop window knows.
    pub async fn shop_buy(
        &mut self,
        tab: usize,
        obj_id: u32,
        num: i32,
    ) -> Result<ShopReceipt, BotError> {
        self.step("shop_buy");
        let item_id = self
            .shop
            .tabs
            .get(tab)
            .and_then(|t| t.iter().find(|e| e.obj_id == obj_id))
            .map_or(0, |e| e.item_id);
        self.shop_buy_raw(tab, obj_id, num, item_id).await
    }

    /// `BuyItem` with every field given as it is (a wrong item id, a tab that does not exist: the refusals).
    pub async fn shop_buy_raw(
        &mut self,
        tab: usize,
        obj_id: u32,
        num: i32,
        item_id: u32,
    ) -> Result<ShopReceipt, BotError> {
        let before = self.trade_snapshot(item_id);
        self.send(pb::BuyItem {
            tab: i32::try_from(tab).unwrap_or(i32::MAX),
            obj_id,
            num,
            item_id,
        });
        self.trade_receipt(TradeKind::Buy, item_id, num, before)
            .await
    }

    /// `shop_buy` by item id: the first stock entry of `item_id`.
    pub async fn shop_buy_item(&mut self, item_id: u32, num: i32) -> Result<ShopReceipt, BotError> {
        let Some(e) = self.shop.find(item_id).cloned() else {
            return Err(self.error(BotErrorKind::Protocol(format!(
                "the open shop has no item {item_id}"
            ))));
        };
        self.shop_buy(e.tab, e.obj_id, num).await
    }

    /// `SellItem{obj_id, num}` for the bag entry `obj_id`.
    pub async fn shop_sell(&mut self, obj_id: u32, num: i32) -> Result<ShopReceipt, BotError> {
        self.step("shop_sell");
        let item_id = self.items.get(obj_id).map_or(0, |i| i.item_id());
        let before = self.trade_snapshot(item_id);
        self.send(pb::SellItem { obj_id, num });
        self.trade_receipt(TradeKind::Sell, item_id, num, before)
            .await
    }

    /// `shop_sell` of the first bag stack of `item_id` (the whole count when `num` is `None`).
    pub async fn shop_sell_item(
        &mut self,
        item_id: u32,
        num: Option<i32>,
    ) -> Result<ShopReceipt, BotError> {
        let Some((obj, have)) = self
            .items
            .bag()
            .into_iter()
            .find(|(_, it)| it.item_id() == item_id)
            .map(|(_, it)| (it.obj_id(), it.num()))
        else {
            return Err(self.error(BotErrorKind::Protocol(format!(
                "the bag has no item {item_id} to sell"
            ))));
        };
        self.shop_sell(obj, num.unwrap_or(have)).await
    }

    fn trade_snapshot(&self, item_id: u32) -> (i64, i64, u64) {
        (
            self.items.gold(),
            self.items.count_of(item_id),
            self.fight.seq(),
        )
    }

    async fn trade_receipt(
        &mut self,
        kind: TradeKind,
        item_id: u32,
        requested: i32,
        before: (i64, i64, u64),
    ) -> Result<ShopReceipt, BotError> {
        let (gold0, count0, seq0) = before;
        let changes = |b: &Bot| {
            b.items.gold() != gold0
                || b.items.count_of(item_id) != count0
                || b.fight.texts.iter().any(|(s, _)| *s > seq0)
        };
        let until = self.frame() + SHOP_WAIT_FRAMES;
        while !changes(self) && self.frame() < until {
            self.advance().await?;
        }
        let answered = changes(self);
        if answered {
            self.run_frames(SHOP_SETTLE_FRAMES).await?;
        }
        let texts = self
            .fight
            .texts
            .iter()
            .filter(|(s, _)| *s > seq0)
            .map(|(_, tid)| *tid)
            .collect();
        Ok(ShopReceipt {
            kind,
            item_id,
            requested,
            answered,
            gold_before: gold0,
            gold_after: self.items.gold(),
            count_before: count0,
            count_after: self.items.count_of(item_id),
            texts,
        })
    }
}
