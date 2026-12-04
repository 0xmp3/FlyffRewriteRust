//! Vendor actions (Plan/60 §11.4 `vendor_open`, `vendor_buy`; Plan/19 §9; WP-TEST-19): the personal shop as the browser plays it
//! (`web/src/features/vendor/senders.ts`). The seller registers goods while the stall is closed (`RegisterPVendorItemReq` -> `RegisterPVendorItemNtf`;
//! the item stays in the bag, reserved), opens it with a title (`PVendorOpenReq` -> `PVendorOpenNtf` to everybody near) and closes it
//! (`PVendorCloseReq{self}`); a buyer looks in (`QueryPVendorItem` -> `PVendorItem`), buys (`BuyPVendorItem` -> `CreateItem` + `SetPointParam`
//! for the buyer, `SetPointParam` + `UpdateItem` for the seller, `PVendorItemNum` near the vendor) and leaves (`PVendorCloseReq{vendor}`).
//! There is no distance rule between buyer and seller (NA-08), but both must be in the same world and layer, and the stall must be in view for
//! the buyer to know its object id.

use crate::bot::vendor::Visit;
use crate::bot::{Bot, BotError, BotErrorKind};
use flyff_proto::pb;

/// Frames a vendor request waits for its echo (3 s).
pub const VENDOR_WAIT_FRAMES: u64 = 180;
/// Frames the bot keeps running after the first sign of an answer.
pub const VENDOR_SETTLE_FRAMES: u64 = 12;

/// One good for sale: the bag entry, the count and the unit price.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Good {
    /// The inventory object id.
    pub obj_id: u32,
    /// The count for sale.
    pub num: i32,
    /// The unit price in penya.
    pub cost: i32,
}

/// What a purchase did, as seen in the buyer's mirrors.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuyReceipt {
    /// Any sign of an answer arrived (the penya moved, the item came, a text).
    pub answered: bool,
    /// The item.
    pub item_id: u32,
    /// The count asked for.
    pub requested: i32,
    /// The buyer's wallet before and after.
    pub wallet: (i64, i64),
    /// The count of the item in the buyer's bag before and after.
    pub count: (i64, i64),
    /// The `DefinedText` ids that came.
    pub texts: Vec<i32>,
}

impl BuyReceipt {
    /// Penya gained (negative for a purchase).
    pub fn gold_delta(&self) -> i64 {
        self.wallet.1 - self.wallet.0
    }
    /// Pieces gained.
    pub fn item_delta(&self) -> i64 {
        self.count.1 - self.count.0
    }
}

impl Bot {
    /// `RegisterPVendorItemReq{slot, obj_id, num, cost}` while the stall is closed; `Ok(false)` when the server does not echo (a refused good).
    pub async fn vendor_register(
        &mut self,
        slot: u32,
        obj_id: u32,
        num: i32,
        cost: i32,
    ) -> Result<bool, BotError> {
        self.step("vendor_register");
        self.catch_up().await?;
        self.send(pb::RegisterPVendorItemReq {
            slot,
            item_type: 0,
            obj_id,
            num,
            cost,
        });
        let until = self.frame() + VENDOR_WAIT_FRAMES;
        while !self.vendor.goods.contains_key(&slot) && self.frame() < until {
            self.advance().await?;
        }
        Ok(self.vendor.goods.contains_key(&slot))
    }

    /// `UnregisterPVendorItemReq{slot}` while the stall is closed.
    pub async fn vendor_unregister(&mut self, slot: u32) -> Result<bool, BotError> {
        self.step("vendor_unregister");
        self.catch_up().await?;
        self.send(pb::UnregisterPVendorItemReq { slot });
        let until = self.frame() + VENDOR_WAIT_FRAMES;
        while self.vendor.goods.contains_key(&slot) && self.frame() < until {
            self.advance().await?;
        }
        Ok(!self.vendor.goods.contains_key(&slot))
    }

    /// `PVendorOpenReq{title}`: waits for the own `PVendorOpenNtf`; `Ok(false)` when the server refuses (a bad title answers a text, a stall
    /// without goods opens nothing).
    pub async fn vendor_open(&mut self, title: &str) -> Result<bool, BotError> {
        self.step("vendor_open");
        self.catch_up().await?;
        self.send(pb::PVendorOpenReq {
            title: title.to_owned(),
        });
        let until = self.frame() + VENDOR_WAIT_FRAMES;
        while self.vendor.own_title.is_none() && self.frame() < until {
            self.advance().await?;
        }
        Ok(self.vendor.own_title.is_some())
    }

    /// Registers `goods` into the slots 0, 1, 2 ... and opens the stall with `title`.
    pub async fn vendor_open_shop(&mut self, title: &str, goods: &[Good]) -> Result<(), BotError> {
        for (slot, g) in goods.iter().enumerate() {
            let slot = u32::try_from(slot).unwrap_or(u32::MAX);
            if !self.vendor_register(slot, g.obj_id, g.num, g.cost).await? {
                return Err(self.error(BotErrorKind::Protocol(format!(
                    "the good {g:?} was not registered in slot {slot}"
                ))));
            }
        }
        if !self.vendor_open(title).await? {
            return Err(self.error(BotErrorKind::Protocol(format!(
                "the stall {title:?} did not open"
            ))));
        }
        Ok(())
    }

    /// `PVendorCloseReq{vendor: self}`: closes the own stall; waits for the `PVendorCloseNtf`.
    pub async fn vendor_close(&mut self) -> Result<(), BotError> {
        self.step("vendor_close");
        self.catch_up().await?;
        let me = self.me.obj_id;
        self.send(pb::PVendorCloseReq { vendor: me });
        let until = self.frame() + VENDOR_WAIT_FRAMES;
        while self.vendor.own_title.is_some() && self.frame() < until {
            self.advance().await?;
        }
        if self.vendor.own_title.is_some() {
            return Err(self.error(BotErrorKind::Timeout("PVendorCloseNtf".into())));
        }
        Ok(())
    }

    /// The stalls in view: `(vendor object id, title)`.
    pub fn vendors_in_view(&self) -> Vec<(u32, String)> {
        self.vendor
            .titles
            .iter()
            .map(|(id, t)| (*id, t.clone()))
            .collect()
    }

    /// `QueryPVendorItem{vendor}`: looks into a stall; waits for the `PVendorItem`. `Ok(None)` when the server stays silent (a closed stall,
    /// oneself, another layer).
    pub async fn vendor_visit(&mut self, vendor: u32) -> Result<Option<Visit>, BotError> {
        self.step("vendor_visit");
        self.catch_up().await?;
        let n0 = self.vendor.queries;
        self.send(pb::QueryPVendorItem { vendor });
        let until = self.frame() + VENDOR_WAIT_FRAMES;
        while self.vendor.queries == n0 && self.frame() < until {
            self.advance().await?;
        }
        Ok(if self.vendor.queries > n0 {
            self.vendor.visit.clone()
        } else {
            None
        })
    }

    /// `PVendorCloseReq{vendor}`: the visitor closes the stall window.
    pub async fn vendor_leave(&mut self, vendor: u32) -> Result<(), BotError> {
        self.step("vendor_leave");
        self.catch_up().await?;
        self.send(pb::PVendorCloseReq { vendor });
        let until = self.frame() + VENDOR_WAIT_FRAMES;
        while self.vendor.visit.is_some() && self.frame() < until {
            self.advance().await?;
        }
        Ok(())
    }

    /// `BuyPVendorItem{vendor, slot, item_id, num}`: buys `num` pieces of the good in `slot`.
    pub async fn vendor_buy(
        &mut self,
        vendor: u32,
        slot: u32,
        item_id: u32,
        num: i32,
    ) -> Result<BuyReceipt, BotError> {
        self.step("vendor_buy");
        self.catch_up().await?;
        let (w0, c0, seq0) = (
            self.items.gold(),
            self.items.count_of(item_id),
            self.fight.seq(),
        );
        self.send(pb::BuyPVendorItem {
            vendor,
            slot,
            item_id,
            num,
        });
        let changed = |b: &Bot| {
            b.items.gold() != w0
                || b.items.count_of(item_id) != c0
                || b.fight.texts.iter().any(|(s, _)| *s > seq0)
        };
        let until = self.frame() + VENDOR_WAIT_FRAMES;
        while !changed(self) && self.frame() < until {
            self.advance().await?;
        }
        let answered = changed(self);
        if answered {
            self.run_frames(VENDOR_SETTLE_FRAMES).await?;
        }
        Ok(BuyReceipt {
            answered,
            item_id,
            requested: num,
            wallet: (w0, self.items.gold()),
            count: (c0, self.items.count_of(item_id)),
            texts: self
                .fight
                .texts
                .iter()
                .filter(|(s, _)| *s > seq0)
                .map(|(_, t)| *t)
                .collect(),
        })
    }
}
