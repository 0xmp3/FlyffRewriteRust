//! The guild bank window as the bot sees it (Plan/21 §5.9, ref/07a §15; WP-SOCIAL-24): the 42 slots and the guild's penya rebuilt from the
//! messages exactly like the browser's reducers (`web/src/features/guild/reducers.ts`, the "bank" section) and the semantics the server
//! documents (`crates/flyff-game/NOTES.md`, "Message semantics"):
//!
//! | message | effect |
//! |---|---|
//! | `GuildBankWndNtf{mode 0}` | the window opens with the penya and the whole container |
//! | `PutItemGuildBankNtf{item}` (mode 1 to the actor, 3 to the other open windows) | the client's own `Add` (compatible stacks first, then the empty entries in slot order) |
//! | `GetItemGuildBankNtf::PenyaMine` | the guild penya falls (the CLIENT adds the penya to its purse: no `SetPointParam`) |
//! | `GetItemGuildBankNtf::PenyaAll` | another member took penya (or the master paid the cloak): the pool only |
//! | `GetItemGuildBankNtf::ItemMine` | the actor took `num` pieces of the BANK object `item.obj_id` (the client adds the item to its bag itself) |
//! | `GetItemGuildBankNtf::ItemAll` | another member took an item: the bank side only |
//! | `RemoveGuildBankItem` | a game master removed `num` pieces of a bank object (`NULL_ID`: penya) |
//! | `GuildLogViewNtf` | the list of a kind is replaced |
//!
//! A swap inside the window sends nothing (KEEP-QUIRK KQ-39 e): the bot moves its own mirror with [`GuildBankMirror::swap`] when it asks for one.

use crate::bot::bank::BankBox;
use crate::bot::items::ItemRules;
use flyff_proto::pb;
use flyff_proto::pb::get_item_guild_bank_ntf as get;

/// `NULL_ID` of `RemoveGuildBankItem.item_obj_id`: the penya.
pub const NULL_ID: u32 = u32::MAX;
/// Records kept per list.
const CAP: usize = 2_000;

/// Which message changed the bank.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// `GuildBankWndNtf`.
    Window,
    /// `PutItemGuildBankNtf` (mode, item id, count).
    Put(u32, u32, i32),
    /// `PenyaMine` (penya, the taker, cloak).
    PenyaMine(u32, u32, bool),
    /// `PenyaAll`.
    PenyaAll(u32, u32, bool),
    /// `ItemMine` (bank object id, count taken, item id).
    ItemMine(u32, i32, u32),
    /// `ItemAll`.
    ItemAll(u32, i32, u32),
    /// `RemoveGuildBankItem` (object, count).
    Removed(u32, u32),
    /// `GuildLogViewNtf` (kind, entries).
    Log(u32, usize),
    /// A message the mirror could not apply (an object the bank does not hold, no room).
    Miss(String),
}

/// A change with when it came.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Global sequence number.
    pub seq: u64,
    /// Local frame.
    pub frame: u64,
    /// The wire object id of the message (for a put in view: the actor).
    pub obj: u32,
    /// What.
    pub change: Change,
}

/// One line of a log view.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    /// The member's name.
    pub player: String,
    /// Unix seconds.
    pub at: i64,
    /// The item id (views 1, 2) or the penya (views 3, 4).
    pub item_id: u32,
    /// Upgrade level (views 1, 2).
    pub ability: i32,
    /// Count (views 1, 2).
    pub count: i32,
}

/// The guild bank of the window.
#[derive(Clone, Debug, Default)]
pub struct GuildBankMirror {
    /// The window is open (`GuildBankWndNtf` seen, not closed by the bot).
    pub open: bool,
    /// The guild's penya as the window and the later messages say.
    pub gold: u32,
    /// The 42 slots.
    pub items: BankBox,
    /// Every change, in order.
    pub records: Vec<Record>,
    /// The log views by kind `1..=4`.
    pub logs: [Vec<LogLine>; 4],
    /// How many `GuildLogViewNtf` came.
    pub log_answers: u32,
}

impl GuildBankMirror {
    fn push(&mut self, r: Record) {
        if self.records.len() >= CAP {
            self.records.drain(..CAP / 10);
        }
        self.records.push(r);
    }

    /// `GuildBankWndNtf`: only mode 0 opens the window.
    pub fn on_window(&mut self, m: &pb::GuildBankWndNtf, seq: u64, frame: u64) {
        if m.mode != 0 {
            return;
        }
        self.open = true;
        self.gold = m.gold;
        self.items = BankBox::from_wire(m.items.as_ref());
        self.push(Record {
            seq,
            frame,
            obj: 0,
            change: Change::Window,
        });
    }

    /// The bot closed the window (`GuildBankWndClose` sent).
    pub fn closed(&mut self) {
        self.open = false;
    }

    /// `PutItemGuildBankNtf`: the client re-runs `Add` whatever the mode.
    pub fn on_put(
        &mut self,
        obj: u32,
        m: &pb::PutItemGuildBankNtf,
        rules: &dyn ItemRules,
        seq: u64,
        frame: u64,
    ) {
        let Some(item) = m.item.as_ref() else { return };
        let ok = self.open && self.items.add(item, rules.pack_max(item.item_id));
        let change = if ok {
            Change::Put(m.mode, item.item_id, item.num)
        } else if self.open {
            Change::Miss(format!("no room for {} x{}", item.item_id, item.num))
        } else {
            // a window that is closed ignores the message (the browser's `s.bank.container` is null)
            Change::Put(m.mode, item.item_id, item.num)
        };
        self.push(Record {
            seq,
            frame,
            obj,
            change,
        });
    }

    fn take_gold(&mut self, gold: u32) {
        self.gold = self.gold.saturating_sub(gold);
    }

    fn take_item(&mut self, obj_id: u32, num: i32) -> bool {
        let Some(it) = self.items.get(obj_id) else {
            return false;
        };
        let left = it.num - num;
        self.items.set_num(obj_id, left.max(0))
    }

    /// `GetItemGuildBankNtf`.
    pub fn on_get(&mut self, m: &pb::GetItemGuildBankNtf, seq: u64, frame: u64) {
        let change = match m.sub.as_ref() {
            Some(get::Sub::PenyaMine(p)) => {
                self.take_gold(p.gold);
                Change::PenyaMine(p.gold, p.id_player, p.cloak)
            }
            Some(get::Sub::PenyaAll(p)) => {
                self.take_gold(p.gold);
                Change::PenyaAll(p.gold, p.id_player, p.cloak)
            }
            Some(get::Sub::ItemMine(i)) => match i.item.as_ref() {
                Some(it) if self.take_item(it.obj_id, it.num) => {
                    Change::ItemMine(it.obj_id, it.num, it.item_id)
                }
                Some(it) => Change::Miss(format!("ItemMine: no bank object {}", it.obj_id)),
                None => return,
            },
            Some(get::Sub::ItemAll(i)) => match i.item.as_ref() {
                Some(it) if self.take_item(it.obj_id, it.num) => {
                    Change::ItemAll(it.obj_id, it.num, it.item_id)
                }
                Some(it) => Change::Miss(format!("ItemAll: no bank object {}", it.obj_id)),
                None => return,
            },
            None => return,
        };
        self.push(Record {
            seq,
            frame,
            obj: 0,
            change,
        });
    }

    /// `RemoveGuildBankItem`.
    pub fn on_removed(&mut self, m: &pb::RemoveGuildBankItem, seq: u64, frame: u64) {
        if m.item_obj_id == NULL_ID {
            self.take_gold(m.num);
        } else {
            self.take_item(m.item_obj_id, i32::try_from(m.num).unwrap_or(i32::MAX));
        }
        self.push(Record {
            seq,
            frame,
            obj: 0,
            change: Change::Removed(m.item_obj_id, m.num),
        });
    }

    /// `GuildLogViewNtf`: the list of a kind is replaced.
    pub fn on_log(&mut self, m: &pb::GuildLogViewNtf, seq: u64, frame: u64) {
        self.log_answers += 1;
        let Some(slot) = usize::try_from(m.kind)
            .ok()
            .and_then(|k| k.checked_sub(1))
            .filter(|k| *k < 4)
        else {
            return;
        };
        self.logs[slot] = m
            .entries
            .iter()
            .map(|e| LogLine {
                player: e.player.clone(),
                at: e.logged_at,
                item_id: e.item_id,
                ability: e.ability_option,
                count: e.count,
            })
            .collect();
        self.push(Record {
            seq,
            frame,
            obj: 0,
            change: Change::Log(m.kind, m.entries.len()),
        });
    }

    /// The bot's own put of an item: nothing to do (the server answers with the Ntf); kept for symmetry with [`GuildBankMirror::swap`].
    /// Moves slot `src` to `dst` in the mirror like the client does when it sends `GuildBankMoveItem` (the server sends nothing back).
    pub fn swap(&mut self, src: usize, dst: usize) {
        self.items.swap_slots(src, dst);
    }

    /// The total count of `item_id` in the bank.
    pub fn count_of(&self, item_id: u32) -> i64 {
        self.items.count_of(item_id)
    }

    /// Whether any record after `seq` is a `Miss` (the mirror and the server disagree).
    pub fn misses_since(&self, seq: u64) -> Vec<&Change> {
        self.records
            .iter()
            .filter(|r| r.seq > seq && matches!(r.change, Change::Miss(_)))
            .map(|r| &r.change)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rules;
    impl ItemRules for Rules {
        fn pack_max(&self, item_id: u32) -> u32 {
            if item_id == 2802 { 99 } else { 1 }
        }
        fn parts(&self, _item_id: u32) -> Option<u32> {
            None
        }
    }

    fn elem(obj: u32, id: u32, num: i32) -> pb::ItemElem {
        pb::ItemElem {
            obj_id: obj,
            item_id: id,
            num,
            ..pb::ItemElem::default()
        }
    }

    fn container(items: Vec<pb::ItemElem>) -> pb::ItemContainer {
        let mut index: Vec<i32> = (0..42).collect();
        for (i, it) in items.iter().enumerate() {
            index[i] = it.obj_id as i32;
        }
        pb::ItemContainer {
            max: 42,
            index,
            items,
            ..pb::ItemContainer::default()
        }
    }

    fn opened(items: Vec<pb::ItemElem>, gold: u32) -> GuildBankMirror {
        let mut b = GuildBankMirror::default();
        b.on_window(
            &pb::GuildBankWndNtf {
                mode: 0,
                gold,
                items: Some(container(items)),
            },
            1,
            1,
        );
        b
    }

    #[test]
    fn a_put_replays_add_into_compatible_stacks_then_empty_slots() {
        let mut b = opened(vec![elem(0, 2802, 90)], 500);
        assert!(b.open && b.gold == 500);
        b.on_put(
            7,
            &pb::PutItemGuildBankNtf {
                mode: 3,
                item: Some(elem(1, 2802, 20)),
            },
            &Rules,
            2,
            2,
        );
        // 9 fill the first stack, 11 go to the first empty entry
        assert_eq!(b.items.get(0).unwrap().num, 99);
        assert_eq!(b.items.get(1).unwrap().num, 11);
        assert_eq!(b.count_of(2802), 110);
        assert!(matches!(b.records[1].change, Change::Put(3, 2802, 20)));
        assert_eq!(b.records[1].obj, 7);
    }

    #[test]
    fn the_four_takes_and_the_removal_follow_the_client() {
        let mut b = opened(vec![elem(0, 2802, 10), elem(1, 600, 1)], 5_000);
        b.on_get(
            &pb::GetItemGuildBankNtf {
                sub: Some(get::Sub::PenyaMine(get::PenyaMineUpdate {
                    gold: 1_000,
                    id_player: 3,
                    cloak: false,
                })),
            },
            2,
            2,
        );
        assert_eq!(b.gold, 4_000);
        b.on_get(
            &pb::GetItemGuildBankNtf {
                sub: Some(get::Sub::PenyaAll(get::PenyaAllUpdate {
                    gold: 9_000,
                    id_player: 3,
                    cloak: true,
                })),
            },
            3,
            3,
        );
        assert_eq!(b.gold, 0, "the pool never goes below zero");
        b.on_get(
            &pb::GetItemGuildBankNtf {
                sub: Some(get::Sub::ItemMine(get::ItemMineUpdate {
                    item: Some(elem(0, 2802, 4)),
                })),
            },
            4,
            4,
        );
        assert_eq!(b.items.get(0).unwrap().num, 6);
        b.on_get(
            &pb::GetItemGuildBankNtf {
                sub: Some(get::Sub::ItemAll(get::ItemAllUpdate {
                    item: Some(elem(1, 600, 1)),
                })),
            },
            5,
            5,
        );
        assert!(b.items.get(1).is_none());
        // an object the bank does not hold is a miss
        b.on_get(
            &pb::GetItemGuildBankNtf {
                sub: Some(get::Sub::ItemAll(get::ItemAllUpdate {
                    item: Some(elem(9, 600, 1)),
                })),
            },
            6,
            6,
        );
        assert_eq!(b.misses_since(0).len(), 1);
        b.on_removed(
            &pb::RemoveGuildBankItem {
                id_guild: 1,
                item_obj_id: 0,
                num: 6,
            },
            7,
            7,
        );
        assert!(b.items.get(0).is_none());
    }

    #[test]
    fn a_closed_window_ignores_the_item_messages_and_a_log_replaces_its_kind() {
        let mut b = GuildBankMirror::default();
        b.on_put(
            1,
            &pb::PutItemGuildBankNtf {
                mode: 1,
                item: Some(elem(0, 2802, 1)),
            },
            &Rules,
            1,
            1,
        );
        assert_eq!(b.count_of(2802), 0);
        b.on_log(
            &pb::GuildLogViewNtf {
                kind: 1,
                entries: vec![pb::guild_log_view_ntf::Entry {
                    player: "Ann".into(),
                    logged_at: 5,
                    item_id: 2802,
                    ability_option: 0,
                    count: 3,
                }],
            },
            2,
            2,
        );
        b.on_log(
            &pb::GuildLogViewNtf {
                kind: 1,
                entries: vec![],
            },
            3,
            3,
        );
        assert!(b.logs[0].is_empty());
        assert_eq!(b.log_answers, 2);
        // kind 5 is not a view
        b.on_log(
            &pb::GuildLogViewNtf {
                kind: 5,
                entries: vec![],
            },
            4,
            4,
        );
        assert_eq!(b.records.len(), 3);
    }

    #[test]
    fn the_swap_moves_the_mirror_without_a_message() {
        let mut b = opened(vec![elem(0, 2802, 10), elem(1, 600, 1)], 0);
        b.swap(0, 5);
        let ids: Vec<u32> = b.items.list().iter().map(|i| i.item_id).collect();
        assert_eq!(ids.len(), 2);
        assert_eq!(b.items.list()[0].item_id, 600);
    }
}
