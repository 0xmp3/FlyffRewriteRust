//! The bot's open NPC shop (Plan/60 §11.4 `shop_buy` / `shop_sell`; WP-TEST-19): the four tabs of 100 slots that
//! `OpenShopWndNtf` carries (Plan/19 §7.2), as the browser's shop store keeps them (`web/src/features/npc/shop/`). The stock is infinite
//! (a purchase never changes it), so the window is read once; `BuyItem` names an entry by its tab and its storage id.

use flyff_proto::pb;

/// Tabs of a shop (`MAX_VENDOR_INVENTORY_TAB`).
pub const TABS: usize = 4;

/// One stock entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShopEntry {
    /// The tab 0..3.
    pub tab: usize,
    /// The storage id inside the tab (`BuyItem.obj_id`).
    pub obj_id: u32,
    /// The `ItemProp` id (`BuyItem.item_id`, checked by the server against the entry).
    pub item_id: u32,
    /// The stack the entry offers (at most one purchase, clamped by the server).
    pub count: i32,
}

/// The shop window of the bot.
#[derive(Clone, Debug, Default)]
pub struct ShopWindow {
    /// The window is open.
    pub open: bool,
    /// The vendor NPC.
    pub npc: u32,
    /// The stock of the four tabs in slot order.
    pub tabs: Vec<Vec<ShopEntry>>,
    /// `OpenShopWndNtf` messages received.
    pub opened: u64,
}

impl ShopWindow {
    /// `OpenShopWndNtf` of `npc`.
    pub fn on_open(&mut self, npc: u32, m: &pb::OpenShopWndNtf) {
        self.open = true;
        self.npc = npc;
        self.opened += 1;
        self.tabs = m
            .tabs
            .iter()
            .enumerate()
            .map(|(tab, c)| {
                // visible order: the slot index of the container, storage ids behind it
                let mut entries: Vec<(i32, ShopEntry)> = c
                    .items
                    .iter()
                    .map(|it| {
                        let slot = c
                            .obj_index
                            .get(it.obj_id as usize)
                            .copied()
                            .unwrap_or(i32::MAX);
                        (
                            slot,
                            ShopEntry {
                                tab,
                                obj_id: it.obj_id,
                                item_id: it.item_id,
                                count: it.num,
                            },
                        )
                    })
                    .collect();
                entries.sort_by_key(|(slot, e)| (*slot, e.obj_id));
                entries.into_iter().map(|(_, e)| e).collect()
            })
            .collect();
    }

    /// The window closes (`CloseShopWnd` sent, or the NPC went away).
    pub fn close(&mut self) {
        self.open = false;
    }

    /// The first entry of `item_id` over the tabs.
    pub fn find(&self, item_id: u32) -> Option<&ShopEntry> {
        self.tabs.iter().flatten().find(|e| e.item_id == item_id)
    }

    /// Every entry of every tab.
    pub fn entries(&self) -> impl Iterator<Item = &ShopEntry> {
        self.tabs.iter().flatten()
    }

    /// Entries in all tabs.
    pub fn len(&self) -> usize {
        self.tabs.iter().map(Vec::len).sum()
    }

    /// `true` when there is no stock.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn elem(obj_id: u32, item_id: u32, num: i32) -> pb::ItemElem {
        pb::ItemElem {
            obj_id,
            item_id,
            num,
            ..Default::default()
        }
    }

    #[test]
    fn the_tabs_keep_slot_order_and_find_reads_across_tabs() {
        let tab0 = pb::ItemContainer {
            max: 100,
            index: vec![],
            items: vec![elem(0, 100, 5), elem(1, 101, 9)],
            // storage entry 0 shows in slot 1, entry 1 in slot 0
            obj_index: vec![1, 0],
        };
        let tab1 = pb::ItemContainer {
            max: 100,
            index: vec![],
            items: vec![elem(0, 200, 1)],
            obj_index: vec![0],
        };
        let mut w = ShopWindow::default();
        w.on_open(
            42,
            &pb::OpenShopWndNtf {
                tabs: vec![tab0, tab1],
            },
        );
        assert!(w.open && w.npc == 42 && w.opened == 1);
        assert_eq!(
            w.tabs[0].iter().map(|e| e.item_id).collect::<Vec<_>>(),
            [101, 100]
        );
        assert_eq!(w.find(200).map(|e| (e.tab, e.obj_id)), Some((1, 0)));
        assert_eq!(w.len(), 3);
        w.close();
        assert!(!w.open);
    }
}
