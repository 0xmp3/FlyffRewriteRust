//! The bot's personal shops (Plan/19 §9, `proto/flyff/v1/trade.proto`; WP-TEST-19): the bot's own stall (the goods it registered and the title
//! it opened with), the stalls of the other players in view (the title balloons) and the stall the bot is looking into, as the browser's
//! `vendorStore` keeps them (`web/src/features/vendor/reducers.ts`).
//!
//! | message (header) | effect |
//! |---|---|
//! | `RegisterPVendorItemNtf` / `UnregisterPVendorItemNtf` (self) | a slot of the own stall is filled / cleared |
//! | `PVendorOpenNtf` (the vendor, near including self) | the own stall opened, or a title balloon of another player |
//! | `PVendorCloseNtf{closed}` (the vendor) | `true`: the stall closed (balloon gone; the own goods are released); `false`: only this viewer's window closes |
//! | `PVendorItem` (the vendor) | the goods of the stall the bot is looking into (the answer of `QueryPVendorItem`) |
//! | `PVendorItemNum` (the vendor) | a purchase: the remaining count of a slot, the buyer's name (the vendor's chat line) |

use flyff_proto::pb;
use std::collections::BTreeMap;

/// Slots of a personal shop (`MAX_VENDOR_REVISION` is 20 for registering, 30 for the stall).
pub const SLOTS: u32 = 30;

/// A good of the own stall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Good {
    /// The shop slot.
    pub slot: u32,
    /// The inventory object id.
    pub obj_id: u32,
    /// The count for sale.
    pub num: i32,
    /// The unit price.
    pub cost: i32,
}

/// A good of a stall the bot looks into.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// The shop slot.
    pub slot: u32,
    /// The item (serial, upgrade level, ...).
    pub item: pb::ItemElem,
    /// The count for sale.
    pub count: i32,
    /// The unit price.
    pub price: i32,
}

/// The stall the bot looks into.
#[derive(Clone, Debug, PartialEq)]
pub struct Visit {
    /// The vendor's object id.
    pub vendor: u32,
    /// The goods in slot order.
    pub entries: Vec<Entry>,
    /// Whether the vendor's chat room is open.
    pub chatting: bool,
    /// Global sequence number of the `PVendorItem`.
    pub seq: u64,
}

impl Visit {
    /// The entry of a slot.
    pub fn entry(&self, slot: u32) -> Option<&Entry> {
        self.entries.iter().find(|e| e.slot == slot)
    }

    /// The first slot that sells `item_id`.
    pub fn slot_of(&self, item_id: u32) -> Option<&Entry> {
        self.entries.iter().find(|e| e.item.item_id == item_id)
    }
}

/// One `PVendorItemNum`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Sale {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The vendor.
    pub vendor: u32,
    /// The slot.
    pub slot: u32,
    /// What is left for sale.
    pub remaining: i32,
    /// The buyer's name.
    pub buyer: String,
}

/// A `PVendorOpenNtf` or `PVendorCloseNtf`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Lifecycle {
    /// Global sequence number.
    pub seq: u64,
    /// The vendor.
    pub vendor: u32,
    /// `Some(title)` for an open, `None` for a close.
    pub opened: Option<String>,
    /// For a close: the `closed` flag (`false`: only this viewer's window).
    pub closed: bool,
}

/// The vendor state of one bot.
#[derive(Clone, Debug, Default)]
pub struct VendorMirror {
    /// The goods of the own stall by slot.
    pub goods: BTreeMap<u32, Good>,
    /// The title of the own open stall.
    pub own_title: Option<String>,
    /// The titles of the other open stalls in view, by vendor object id.
    pub titles: BTreeMap<u32, String>,
    /// The stall the bot looks into.
    pub visit: Option<Visit>,
    /// Every purchase announced (the bot's own stall and the stalls it looked into).
    pub sales: Vec<Sale>,
    /// Every open and close seen.
    pub lifecycle: Vec<Lifecycle>,
    /// `PVendorItem` messages received.
    pub queries: u64,
    /// Messages that named a slot the mirror does not have.
    pub misses: u64,
}

impl VendorMirror {
    /// `RegisterPVendorItemNtf`.
    pub fn on_register(&mut self, m: &pb::RegisterPVendorItemNtf) {
        self.goods.insert(
            m.slot,
            Good {
                slot: m.slot,
                obj_id: m.obj_id,
                num: m.num,
                cost: m.cost,
            },
        );
    }

    /// `UnregisterPVendorItemNtf`.
    pub fn on_unregister(&mut self, m: &pb::UnregisterPVendorItemNtf) {
        if self.goods.remove(&m.slot).is_none() {
            self.misses += 1;
        }
    }

    /// `PVendorOpenNtf` of `vendor`; `me` is the bot's object id.
    pub fn on_open(&mut self, me: u32, vendor: u32, m: &pb::PVendorOpenNtf, seq: u64) {
        if vendor == me {
            self.own_title = Some(m.title.clone());
        } else {
            self.titles.insert(vendor, m.title.clone());
        }
        self.lifecycle.push(Lifecycle {
            seq,
            vendor,
            opened: Some(m.title.clone()),
            closed: false,
        });
    }

    /// `PVendorCloseNtf` of `vendor`.
    pub fn on_close(&mut self, me: u32, vendor: u32, m: &pb::PVendorCloseNtf, seq: u64) {
        self.lifecycle.push(Lifecycle {
            seq,
            vendor,
            opened: None,
            closed: m.closed,
        });
        if m.closed {
            if vendor == me {
                self.own_title = None;
                self.goods.clear();
            } else {
                self.titles.remove(&vendor);
            }
        }
        if self.visit.as_ref().is_some_and(|v| v.vendor == vendor) {
            self.visit = None;
        }
    }

    /// `PVendorItem` of `vendor`.
    pub fn on_item(&mut self, vendor: u32, m: &pb::PVendorItem, seq: u64) {
        self.queries += 1;
        self.visit = Some(Visit {
            vendor,
            entries: m
                .entries
                .iter()
                .map(|e| Entry {
                    slot: e.slot,
                    item: e.item.clone().unwrap_or_default(),
                    count: e.count,
                    price: e.price,
                })
                .collect(),
            chatting: m.chatting_state,
            seq,
        });
    }

    /// `PVendorItemNum` of `vendor`.
    pub fn on_item_num(
        &mut self,
        me: u32,
        vendor: u32,
        m: &pb::PVendorItemNum,
        seq: u64,
        frame: u64,
    ) {
        self.sales.push(Sale {
            seq,
            frame,
            vendor,
            slot: m.slot,
            remaining: m.remaining,
            buyer: m.buyer_name.clone(),
        });
        if vendor == me {
            if m.remaining <= 0 {
                if self.goods.remove(&m.slot).is_none() {
                    self.misses += 1;
                }
            } else if let Some(g) = self.goods.get_mut(&m.slot) {
                g.num = m.remaining;
            } else {
                self.misses += 1;
            }
        }
        if let Some(v) = self.visit.as_mut().filter(|v| v.vendor == vendor) {
            if m.remaining <= 0 {
                v.entries.retain(|e| e.slot != m.slot);
            } else if let Some(e) = v.entries.iter_mut().find(|e| e.slot == m.slot) {
                e.count = m.remaining;
            }
        }
    }

    /// The sales of the stall of `vendor` after sequence number `after`.
    pub fn sales_of(&self, vendor: u32, after: u64) -> Vec<&Sale> {
        self.sales
            .iter()
            .filter(|s| s.vendor == vendor && s.seq > after)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ME: u32 = 5;
    const SHOP: u32 = 9;

    fn good(slot: u32, obj_id: u32, num: i32, cost: i32) -> pb::RegisterPVendorItemNtf {
        pb::RegisterPVendorItemNtf {
            slot,
            item_type: 0,
            obj_id,
            num,
            cost,
        }
    }

    fn goods_of_shop() -> pb::PVendorItem {
        pb::PVendorItem {
            entries: vec![
                pb::p_vendor_item::Entry {
                    slot: 0,
                    item: Some(pb::ItemElem {
                        item_id: 2035,
                        num: 5,
                        ..Default::default()
                    }),
                    count: 5,
                    price: 200,
                },
                pb::p_vendor_item::Entry {
                    slot: 2,
                    item: Some(pb::ItemElem {
                        item_id: 21,
                        num: 1,
                        ..Default::default()
                    }),
                    count: 1,
                    price: 50,
                },
            ],
            chatting_state: true,
        }
    }

    #[test]
    fn the_own_stall_follows_register_open_sale_and_close() {
        let mut v = VendorMirror::default();
        v.on_register(&good(0, 3, 5, 200));
        v.on_register(&good(1, 4, 1, 50));
        v.on_unregister(&pb::UnregisterPVendorItemNtf { slot: 1 });
        assert_eq!(v.goods.len(), 1);
        v.on_open(
            ME,
            ME,
            &pb::PVendorOpenNtf {
                title: "Bob's goods".into(),
            },
            3,
        );
        assert_eq!(v.own_title.as_deref(), Some("Bob's goods"));
        v.on_item_num(
            ME,
            ME,
            &pb::PVendorItemNum {
                slot: 0,
                remaining: 3,
                buyer_name: "Alice".into(),
            },
            4,
            40,
        );
        assert_eq!(v.goods[&0].num, 3);
        assert_eq!(v.sales_of(ME, 0).len(), 1);
        v.on_item_num(
            ME,
            ME,
            &pb::PVendorItemNum {
                slot: 0,
                remaining: 0,
                buyer_name: "Alice".into(),
            },
            5,
            50,
        );
        assert!(v.goods.is_empty());
        assert_eq!(v.sales_of(ME, 4).len(), 1, "only the newer sale");
        v.on_close(ME, ME, &pb::PVendorCloseNtf { closed: true }, 6);
        assert!(v.own_title.is_none());
        assert_eq!(v.misses, 0);
    }

    #[test]
    fn titles_of_other_stalls_come_and_go_with_open_and_close() {
        let mut v = VendorMirror::default();
        v.on_open(
            ME,
            SHOP,
            &pb::PVendorOpenNtf {
                title: "Wares".into(),
            },
            1,
        );
        assert_eq!(v.titles.get(&SHOP).map(String::as_str), Some("Wares"));
        v.on_close(ME, SHOP, &pb::PVendorCloseNtf { closed: true }, 2);
        assert!(v.titles.is_empty());
        assert_eq!(v.lifecycle.len(), 2);
    }

    #[test]
    fn a_visit_lists_the_goods_follows_the_sales_and_ends_with_the_viewers_close() {
        let mut v = VendorMirror::default();
        v.on_item(SHOP, &goods_of_shop(), 7);
        {
            let visit = v.visit.as_ref().unwrap();
            assert!(visit.chatting);
            assert_eq!(
                visit.slot_of(2035).map(|e| (e.slot, e.price)),
                Some((0, 200))
            );
            assert_eq!(visit.entry(2).map(|e| e.count), Some(1));
        }
        v.on_item_num(
            ME,
            SHOP,
            &pb::PVendorItemNum {
                slot: 0,
                remaining: 3,
                buyer_name: "Me".into(),
            },
            8,
            80,
        );
        assert_eq!(v.visit.as_ref().unwrap().entry(0).map(|e| e.count), Some(3));
        v.on_item_num(
            ME,
            SHOP,
            &pb::PVendorItemNum {
                slot: 2,
                remaining: 0,
                buyer_name: "Me".into(),
            },
            9,
            90,
        );
        assert!(v.visit.as_ref().unwrap().entry(2).is_none());
        // the viewer's own window closes without the stall closing
        v.on_close(ME, SHOP, &pb::PVendorCloseNtf { closed: false }, 10);
        assert!(v.visit.is_none());
        assert_eq!(v.misses, 0, "a sale in someone else's stall is no miss");
    }

    #[test]
    fn a_sale_of_a_slot_the_own_stall_does_not_have_is_a_miss() {
        let mut v = VendorMirror::default();
        v.on_item_num(
            ME,
            ME,
            &pb::PVendorItemNum {
                slot: 4,
                remaining: 1,
                buyer_name: "x".into(),
            },
            1,
            1,
        );
        assert_eq!(v.misses, 1);
        v.on_unregister(&pb::UnregisterPVendorItemNtf { slot: 4 });
        assert_eq!(v.misses, 2);
    }
}
