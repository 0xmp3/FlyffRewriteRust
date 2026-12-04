//! The bot's bank (Plan/19 §10, `proto/flyff/v1/bank.proto`; WP-TEST-19 "`ItemMirror` for the bank"): the three compartments of the account
//! (42 items and a penya balance each, the own one is `SpawnSelf.slot`) and what the bank dialog said, rebuilt from the messages exactly like the
//! browser's `bankStore` (`web/src/features/bank/state.ts`):
//!
//! | message | effect |
//! |---|---|
//! | `SpawnSelf.self.{banks, gold_bank, id_player_bank, slot}` | the whole bank ([`BankMirror::on_join`]) |
//! | `PutItemBank{slot, item}` | the client's own `Add` on the compartment: compatible stacks fill up first, then the empty entries in slot order ([`BankBox::add`]) |
//! | `UpdateBankItem{slot, obj_id, UI_NUM, rest}` | the remaining count of an entry, `0` removes it |
//! | `PutGoldBank{slot, gold, bank_gold}` | the balance of a compartment AND the wallet (the move of penya itself is silent) |
//! | `GetItemBank` | informational (the bag side of a withdrawal is a `CreateItem`) |
//! | `BankWindow` / `ConfirmBankPass` / `ChangeBankPassNtf` / `BankIsFull` | the dialog's answers, recorded with their sequence numbers |

use crate::bot::items::{ItemRules, ui};
use flyff_proto::pb;

/// Compartments of an account bank.
pub const COMPARTMENTS: usize = 3;
/// Items per compartment.
pub const CAPACITY: usize = 42;
/// `NULL_ID` of the slot arrays on the wire.
const NONE: i32 = -1;

/// A compartment's item container (`CItemContainer<CItemElem>` of 42 slots, no equipment).
#[derive(Clone, Debug, PartialEq)]
pub struct BankBox {
    /// Visible slot -> storage entry.
    index: Vec<i32>,
    /// Storage entry -> item.
    items: Vec<Option<pb::ItemElem>>,
}

impl Default for BankBox {
    fn default() -> Self {
        BankBox::empty()
    }
}

impl BankBox {
    /// An empty compartment: slot `i` shows entry `i`.
    pub fn empty() -> BankBox {
        BankBox {
            index: (0..CAPACITY as i32).collect(), // BOUNDS: 42
            items: vec![None; CAPACITY],
        }
    }

    /// The container of `SpawnSelf` (an absent or empty one is [`BankBox::empty`]).
    pub fn from_wire(c: Option<&pb::ItemContainer>) -> BankBox {
        let Some(c) = c.filter(|c| c.max > 0) else {
            return BankBox::empty();
        };
        let max = c.max as usize;
        let mut b = BankBox {
            index: (0..max)
                .map(|i| c.index.get(i).copied().unwrap_or(NONE))
                .collect(),
            items: vec![None; max],
        };
        for it in &c.items {
            if let Some(e) = b.items.get_mut(it.obj_id as usize) {
                *e = Some(it.clone());
            }
        }
        b
    }

    /// The item of a storage entry.
    pub fn get(&self, obj_id: u32) -> Option<&pb::ItemElem> {
        self.items.get(obj_id as usize)?.as_ref()
    }

    /// The items in visible slot order.
    pub fn list(&self) -> Vec<&pb::ItemElem> {
        self.index
            .iter()
            .filter_map(|e| usize::try_from(*e).ok())
            .filter_map(|e| self.items.get(e)?.as_ref())
            .collect()
    }

    /// The first stack of `item_id`.
    pub fn find(&self, item_id: u32) -> Option<&pb::ItemElem> {
        self.list().into_iter().find(|i| i.item_id == item_id)
    }

    /// The total count of `item_id`.
    pub fn count_of(&self, item_id: u32) -> i64 {
        self.items
            .iter()
            .flatten()
            .filter(|i| i.item_id == item_id)
            .map(|i| i64::from(i.num))
            .sum()
    }

    /// Entries in use.
    pub fn used(&self) -> usize {
        self.items.iter().flatten().count()
    }

    /// Free entries.
    pub fn free(&self) -> usize {
        self.items.len() - self.used()
    }

    /// `CItemContainer::Add` (what the client re-runs on `PutItemBank`): the item's count goes first into compatible stacks (same id, flag and
    /// charged state; `pack_max > 1`) in slot order up to the stack cap, the rest into empty entries in slot order. `false`: no room, nothing changed.
    pub fn add(&mut self, item: &pb::ItemElem, pack_max: u32) -> bool {
        let cap = i64::from(pack_max.max(1));
        let mut plan: Vec<(usize, i64, bool)> = Vec::new();
        let mut left = i64::from(item.num);
        if cap > 1 {
            for e in self.index.iter().filter_map(|e| usize::try_from(*e).ok()) {
                if left <= 0 {
                    break;
                }
                let Some(Some(x)) = self.items.get(e) else {
                    continue;
                };
                if x.item_id == item.item_id
                    && x.flag == item.flag
                    && x.charged == item.charged
                    && i64::from(x.num) < cap
                {
                    let put = (cap - i64::from(x.num)).min(left);
                    plan.push((e, i64::from(x.num) + put, false));
                    left -= put;
                }
            }
        }
        for e in self.index.iter().filter_map(|e| usize::try_from(*e).ok()) {
            if left <= 0 {
                break;
            }
            if matches!(self.items.get(e), Some(None)) {
                let put = cap.min(left);
                plan.push((e, put, true));
                left -= put;
            }
        }
        if left > 0 {
            return false;
        }
        for (e, count, new) in plan {
            let count = i32::try_from(count).unwrap_or(i32::MAX);
            if new {
                let mut x = item.clone();
                x.obj_id = e as u32; // BOUNDS: below 42
                x.num = count;
                self.items[e] = Some(x);
            } else if let Some(Some(x)) = self.items.get_mut(e) {
                x.num = count;
            }
        }
        true
    }

    /// The client's own swap of two visible slots (the guild bank's `GuildBankMoveItem`: the server sends nothing back). Compatible stacks are
    /// NOT merged here (the server's `ItemContainer::swap` merges them; the scenarios swap different items). `false`: a slot out of range.
    pub fn swap_slots(&mut self, a: usize, b: usize) -> bool {
        if a >= self.index.len() || b >= self.index.len() {
            return false;
        }
        self.index.swap(a, b);
        true
    }

    /// `UI_NUM` of `UpdateBankItem`: the new count of an entry, `<= 0` removes it. `false`: no such entry.
    pub fn set_num(&mut self, obj_id: u32, num: i32) -> bool {
        let Some(slot) = self.items.get_mut(obj_id as usize) else {
            return false;
        };
        match slot {
            None => false,
            Some(_) if num <= 0 => {
                *slot = None;
                true
            }
            Some(x) => {
                x.num = num;
                true
            }
        }
    }
}

/// One compartment of the account bank.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Compartment {
    /// The balance.
    pub gold: u32,
    /// The character in that slot of the account (0 = none).
    pub character_id: u32,
    /// The items.
    pub items: BankBox,
}

/// An answer of the bank dialog with when it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer<T> {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The payload.
    pub what: T,
}

/// `BankWindow`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowOpened {
    /// 0: the PIN is still `0000` (ask for a new one); 1: ask for the PIN.
    pub mode: i32,
    /// Echo of `OpenBankWnd.obj_id`.
    pub obj_id: u32,
    /// Echo of `OpenBankWnd.item_id`.
    pub item_id: u32,
}

/// The bank state of one bot.
#[derive(Clone, Debug, Default)]
pub struct BankMirror {
    /// The join batch carried the bank.
    pub ready: bool,
    /// The account slot of the character: its own compartment.
    pub slot: u32,
    /// The three compartments.
    pub compartments: Vec<Compartment>,
    /// `BankWindow` answers.
    pub windows: Vec<Answer<WindowOpened>>,
    /// `ConfirmBankPass` answers (`true`: the PIN was right).
    pub confirms: Vec<Answer<bool>>,
    /// `ChangeBankPassNtf` answers (`true`: changed).
    pub pass_changes: Vec<Answer<bool>>,
    /// `BankIsFull` answers.
    pub full: Vec<Answer<()>>,
    /// `GetItemBank` messages (informational).
    pub gets: u64,
    /// Messages that named a compartment, entry or item the mirror does not have (a divergence from the server).
    pub misses: u64,
}

impl BankMirror {
    /// `SpawnSelf`: the whole bank.
    pub fn on_join(&mut self, me: Option<&pb::PlayerSelf>) {
        let Some(s) = me else {
            *self = BankMirror {
                misses: self.misses,
                ..BankMirror::default()
            };
            return;
        };
        self.ready = true;
        self.slot = s.slot;
        self.compartments = (0..COMPARTMENTS)
            .map(|i| Compartment {
                gold: s.gold_bank.get(i).copied().unwrap_or(0),
                character_id: s.id_player_bank.get(i).copied().unwrap_or(0),
                items: BankBox::from_wire(s.banks.get(i)),
            })
            .collect();
    }

    /// The compartment `slot`.
    pub fn compartment(&self, slot: usize) -> Option<&Compartment> {
        self.compartments.get(slot)
    }

    /// The own compartment.
    pub fn own(&self) -> Option<&Compartment> {
        self.compartment(self.slot as usize)
    }

    /// The penya of every compartment together.
    pub fn total_gold(&self) -> i64 {
        self.compartments.iter().map(|c| i64::from(c.gold)).sum()
    }

    /// The count of `item_id` in every compartment together.
    pub fn count_of(&self, item_id: u32) -> i64 {
        self.compartments
            .iter()
            .map(|c| c.items.count_of(item_id))
            .sum()
    }

    /// `PutItemBank`.
    pub fn on_put_item(&mut self, m: &pb::PutItemBank, rules: &dyn ItemRules) {
        let (Some(item), Some(c)) = (m.item.as_ref(), self.compartments.get_mut(m.slot as usize))
        else {
            self.misses += 1;
            return;
        };
        if !c.items.add(item, rules.pack_max(item.item_id)) {
            self.misses += 1;
        }
    }

    /// `GetItemBank`: informational.
    pub fn on_get_item(&mut self) {
        self.gets += 1;
    }

    /// `UpdateBankItem` (`UI_NUM` is the only parameter the server sends).
    pub fn on_update_item(&mut self, m: &pb::UpdateBankItem) {
        let ok = m.param == ui::NUM
            && self
                .compartments
                .get_mut(m.slot as usize)
                .is_some_and(|c| c.items.set_num(m.obj_id, m.value as i32)); // the wire carries a signed count in an unsigned field
        if !ok {
            self.misses += 1;
        }
    }

    /// `PutGoldBank`: sets the balance of the compartment and returns the wallet the message tells.
    pub fn on_put_gold(&mut self, m: &pb::PutGoldBank) -> u32 {
        match self.compartments.get_mut(m.slot as usize) {
            Some(c) => c.gold = m.bank_gold,
            None => self.misses += 1,
        }
        m.gold
    }

    /// `BankWindow`.
    pub fn on_window(&mut self, m: &pb::BankWindow, seq: u64, frame: u64) {
        self.windows.push(Answer {
            seq,
            frame,
            what: WindowOpened {
                mode: m.mode,
                obj_id: m.obj_id,
                item_id: m.item_id,
            },
        });
    }

    /// `ConfirmBankPass`.
    pub fn on_confirm(&mut self, m: &pb::ConfirmBankPass, seq: u64, frame: u64) {
        self.confirms.push(Answer {
            seq,
            frame,
            what: m.ok,
        });
    }

    /// `ChangeBankPassNtf`.
    pub fn on_change_pass(&mut self, m: &pb::ChangeBankPassNtf, seq: u64, frame: u64) {
        self.pass_changes.push(Answer {
            seq,
            frame,
            what: m.ok,
        });
    }

    /// `BankIsFull`.
    pub fn on_full(&mut self, seq: u64, frame: u64) {
        self.full.push(Answer {
            seq,
            frame,
            what: (),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bot::items::NoRules;

    struct Stacks;
    impl ItemRules for Stacks {
        fn pack_max(&self, item_id: u32) -> u32 {
            if item_id == 2800 { 99 } else { 1 }
        }
        fn parts(&self, _: u32) -> Option<u32> {
            None
        }
    }

    fn elem(item_id: u32, num: i32) -> pb::ItemElem {
        pb::ItemElem {
            item_id,
            num,
            ..Default::default()
        }
    }

    #[test]
    fn add_fills_compatible_stacks_first_and_then_the_empty_entries_in_slot_order() {
        let mut b = BankBox::empty();
        assert!(b.add(&elem(2800, 90), 99));
        assert!(b.add(&elem(2800, 20), 99));
        // 90 + 20: the first stack is full (99), 11 went to the next entry
        let list: Vec<(u32, i32)> = b.list().iter().map(|i| (i.obj_id, i.num)).collect();
        assert_eq!(list, [(0, 99), (1, 11)]);
        assert_eq!(b.count_of(2800), 110);
        // a non-stackable item takes the next free entry, a different item never merges
        assert!(b.add(&elem(21, 1), 1));
        assert_eq!(b.find(21).map(|i| i.obj_id), Some(2));
        assert_eq!(b.used(), 3);
        assert_eq!(b.free(), CAPACITY - 3);
    }

    #[test]
    fn a_full_compartment_refuses_and_changes_nothing() {
        let mut b = BankBox::empty();
        for _ in 0..CAPACITY {
            assert!(b.add(&elem(21, 1), 1));
        }
        let before = b.clone();
        assert!(!b.add(&elem(21, 1), 1));
        assert!(!b.add(&elem(2800, 5), 99));
        assert_eq!(b, before);
    }

    #[test]
    fn update_sets_the_count_and_zero_removes_the_entry_which_the_next_add_reuses() {
        let mut b = BankBox::empty();
        b.add(&elem(21, 1), 1);
        b.add(&elem(22, 1), 1);
        assert!(b.set_num(0, 0));
        assert!(b.get(0).is_none() && b.get(1).is_some());
        assert!(!b.set_num(0, 5), "an empty entry cannot be updated");
        assert!(b.add(&elem(23, 1), 1));
        assert_eq!(
            b.get(0).map(|i| i.item_id),
            Some(23),
            "the lowest free entry"
        );
        assert!(b.set_num(1, 7));
        assert_eq!(b.get(1).map(|i| i.num), Some(7));
    }

    #[test]
    fn the_join_builds_the_compartments_and_the_messages_keep_them_in_step() {
        let mut slot_items = pb::ItemContainer {
            max: 42,
            index: (0..42).collect(),
            obj_index: (0..42).collect(),
            items: vec![pb::ItemElem {
                obj_id: 0,
                item_id: 2800,
                num: 5,
                serial: 77,
                ..Default::default()
            }],
        };
        slot_items.items[0].num = 5;
        let me = pb::PlayerSelf {
            slot: 1,
            gold_bank: vec![0, 300, 0],
            id_player_bank: vec![0, 55, 0],
            banks: vec![
                pb::ItemContainer::default(),
                slot_items,
                pb::ItemContainer::default(),
            ],
            ..Default::default()
        };
        let mut bank = BankMirror::default();
        bank.on_join(Some(&me));
        assert!(bank.ready);
        assert_eq!(
            bank.own().map(|c| (c.gold, c.character_id)),
            Some((300, 55))
        );
        assert_eq!(bank.count_of(2800), 5);
        assert_eq!(bank.total_gold(), 300);
        // a deposit of 20 more merges into the stack, a withdrawal of the whole stack empties the entry
        bank.on_put_item(
            &pb::PutItemBank {
                slot: 1,
                item: Some(elem(2800, 20)),
            },
            &Stacks,
        );
        assert_eq!(bank.count_of(2800), 25);
        bank.on_update_item(&pb::UpdateBankItem {
            slot: 1,
            obj_id: 0,
            param: ui::NUM,
            value: 0,
        });
        assert_eq!(bank.count_of(2800), 0);
        let wallet = bank.on_put_gold(&pb::PutGoldBank {
            slot: 1,
            gold: 40,
            bank_gold: 360,
        });
        assert_eq!((wallet, bank.total_gold()), (40, 360));
        assert_eq!(bank.misses, 0);
    }

    #[test]
    fn a_message_for_a_compartment_or_entry_that_does_not_exist_is_a_miss() {
        let mut bank = BankMirror::default();
        bank.on_join(Some(&pb::PlayerSelf::default()));
        bank.on_put_item(
            &pb::PutItemBank {
                slot: 9,
                item: Some(elem(21, 1)),
            },
            &NoRules,
        );
        bank.on_update_item(&pb::UpdateBankItem {
            slot: 0,
            obj_id: 3,
            param: ui::NUM,
            value: 1,
        });
        bank.on_put_gold(&pb::PutGoldBank {
            slot: 7,
            gold: 0,
            bank_gold: 0,
        });
        assert_eq!(bank.misses, 3);
    }

    #[test]
    fn the_dialog_answers_are_recorded_in_order() {
        let mut bank = BankMirror::default();
        bank.on_window(
            &pb::BankWindow {
                mode: 1,
                obj_id: u32::MAX,
                item_id: 0,
            },
            4,
            40,
        );
        bank.on_confirm(
            &pb::ConfirmBankPass {
                ok: false,
                obj_id: u32::MAX,
                item_id: 0,
            },
            5,
            50,
        );
        bank.on_confirm(
            &pb::ConfirmBankPass {
                ok: true,
                obj_id: u32::MAX,
                item_id: 0,
            },
            6,
            60,
        );
        bank.on_full(7, 70);
        assert_eq!(bank.windows[0].what.mode, 1);
        assert_eq!(
            bank.confirms.iter().map(|a| a.what).collect::<Vec<_>>(),
            [false, true]
        );
        assert_eq!(bank.full.len(), 1);
    }
}
