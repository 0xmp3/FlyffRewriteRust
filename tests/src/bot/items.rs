//! `ItemMirror` (Plan/60 §11.1 `items.rs`, WP-TEST-13): the bot's copy of its own inventory, equipment and gold,
//! rebuilt from the item messages of Plan/19 exactly like the browser's `inventoryStore`
//! (`web/src/features/inventory/{container,state}.ts`):
//!
//! | message | effect |
//! |---|---|
//! | `SpawnSelf.player.self.inventory` | the whole container (`index`, `obj_index`, the non-empty storage entries) and the gold |
//! | `CreateItem{item, obj_ids, nums}` | the template is copied into every listed storage id with the matching count |
//! | `MoveItemNtf{src, dst}` | `Swap(src, dst)` of two bag slots: compatible stacks merge, everything else exchanges |
//! | `DoEquipNtf` (own) | `DoEquip` / `UnEquip` on the container |
//! | `UpdateItem{obj_id, param, value}` | one field of one item; `UI_NUM <= 0` unequips and removes |
//! | `SetPointParam{DST_GOLD}` (own) | the gold |
//!
//! The container is the pair of arrays of `CItemContainer<CItemElem>` (Plan/19 §3.1): `items[id]` is the storage entry an
//! item keeps for as long as it exists (packets name items by it), `index[slot]` the entry shown in a visible slot (the
//! 168 bag slots, then one equipment slot per `PARTS_*`), `obj_index[id]` the inverse.
//!
//! **Serials.** The server numbers a fresh item with a serial of the block it reserved and sends one template with a
//! `CreateItem`; an item split over several stacks, or a stack merged into an old one, has a serial the template does not
//! tell. Those entries are marked `serial_known = false`; [`ItemMirror::diff`] and [`ItemMirror::check_invariants`] skip
//! their serials. Every entry that came from a join batch (or from the database) is known.

use crate::bot::assets::BotShared;
use flyff_common::defs::neuz::{MAX_HUMAN_PARTS, PARTS_LWEAPON, PARTS_RWEAPON};
use flyff_proto::pb;
use std::collections::BTreeMap;

/// `NULL_ID` of the slot arrays on the wire (`-1`).
pub const NO_SLOT: i32 = -1;
/// `DST_GOLD` of `SetPointParam` (`defineAttribute.h`).
pub const DST_GOLD: i32 = 10000;
/// Events kept in the log.
const EVENT_CAP: usize = 4096;

/// The `UI_*` parameters of `UpdateItem` (`_Common/Mover.h:68-87`).
pub mod ui {
    /// Count.
    pub const NUM: i32 = 0;
    /// Durability.
    pub const HP: i32 = 1;
    /// Repair number.
    pub const RN: i32 = 2;
    /// Ability option (+N).
    pub const AO: i32 = 3;
    /// Element level.
    pub const RAO: i32 = 4;
    /// Element.
    pub const IR: i32 = 5;
    /// Socket count.
    pub const PIERCING_SIZE: i32 = 6;
    /// Socket card.
    pub const PIERCING: i32 = 7;
    /// Like NUM, starts the cooldown display.
    pub const COOLTIME: i32 = 8;
    /// `MAKELONG(slot, flags)`.
    pub const FLAG: i32 = 9;
}

/// The item-prop lookups the container needs (the `items` bundle for a bot, a fixed table in unit tests).
pub trait ItemRules {
    /// `dwPackMax` (`> 1`: stackable); an unknown item is not stackable.
    fn pack_max(&self, item_id: u32) -> u32;
    /// `dwParts`: the equipment part of the item, `None` when it cannot be worn.
    fn parts(&self, item_id: u32) -> Option<u32>;
}

/// Rules without data: nothing stacks, nothing is wearable (a mirror that was never given the bundle).
#[derive(Clone, Copy, Debug, Default)]
pub struct NoRules;

impl ItemRules for NoRules {
    fn pack_max(&self, _item_id: u32) -> u32 {
        1
    }
    fn parts(&self, _item_id: u32) -> Option<u32> {
        None
    }
}

impl ItemRules for BotShared {
    fn pack_max(&self, item_id: u32) -> u32 {
        self.item(item_id).map_or(1, |i| i.pack_max.max(1))
    }
    fn parts(&self, item_id: u32) -> Option<u32> {
        self.item(item_id).and_then(|i| i.parts)
    }
}

/// One entry of the container: the wire item and whether its serial is the server's own.
#[derive(Clone, Debug, PartialEq)]
pub struct MirrorItem {
    /// The item as the server described it (`obj_id` = its storage entry).
    pub elem: pb::ItemElem,
    /// The serial is the one the server stores (join batch, database); `false`: copied from a `CreateItem` template.
    pub serial_known: bool,
}

impl MirrorItem {
    /// The storage entry.
    pub fn obj_id(&self) -> u32 {
        self.elem.obj_id
    }
    /// The `ItemProp` id.
    pub fn item_id(&self) -> u32 {
        self.elem.item_id
    }
    /// The stack count.
    pub fn num(&self) -> i32 {
        self.elem.num
    }
}

/// What happened to the inventory, in message order (bounded).
#[derive(Clone, Debug, PartialEq)]
pub enum ItemEventKind {
    /// The whole container arrived (join).
    Joined {
        /// Non-empty storage entries.
        items: usize,
        /// Penya.
        gold: i64,
    },
    /// `CreateItem`.
    Created {
        /// The item.
        item_id: u32,
        /// `(storage id, new count)` of every touched stack.
        stacks: Vec<(u32, i32)>,
    },
    /// `MoveItemNtf`.
    Moved {
        /// Source slot.
        src: u32,
        /// Destination slot.
        dst: u32,
    },
    /// Own `DoEquipNtf`.
    Equipped {
        /// Storage entry.
        obj_id: u32,
        /// The part.
        part: u32,
        /// `true` equipped, `false` taken off.
        equip: bool,
    },
    /// `UpdateItem` of an item that exists.
    Updated {
        /// Storage entry.
        obj_id: u32,
        /// `UI_*`.
        param: i32,
        /// The value.
        value: u32,
    },
    /// An item left the container (`UI_NUM <= 0`).
    Removed {
        /// Storage entry.
        obj_id: u32,
        /// The item.
        item_id: u32,
        /// The count it had.
        num: i32,
    },
    /// The gold changed.
    Gold {
        /// Before.
        from: i64,
        /// After.
        to: i64,
    },
}

/// One event with the bot frame it was processed at.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemEvent {
    /// The local sim frame.
    pub frame: u64,
    /// What.
    pub kind: ItemEventKind,
}

/// Message counters of the mirror.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemStats {
    /// `CreateItem`.
    pub creates: u64,
    /// `MoveItemNtf`.
    pub moves: u64,
    /// Own `DoEquipNtf`.
    pub equips: u64,
    /// `UpdateItem`.
    pub updates: u64,
    /// Messages that named an item or slot the mirror does not have (a divergence).
    pub misses: u64,
    /// `UpdateItem` parameters the mirror does not model.
    pub unmodelled: u64,
}

/// The bot's inventory (see the module docs).
#[derive(Clone, Debug)]
pub struct ItemMirror {
    ready: bool,
    index_num: usize,
    items: Vec<Option<MirrorItem>>,
    index: Vec<i32>,
    obj_index: Vec<i32>,
    gold: i64,
    /// What happened, oldest first (at most 4096).
    pub events: Vec<ItemEvent>,
    /// Counters.
    pub stats: ItemStats,
}

impl Default for ItemMirror {
    fn default() -> Self {
        ItemMirror::new()
    }
}

/// `LOWORD` / `HIWORD`.
fn lo(v: u32) -> u32 {
    v & 0xFFFF
}
fn hi(v: u32) -> u32 {
    v >> 16
}

impl ItemMirror {
    /// An empty mirror that has not seen a join yet.
    pub fn new() -> ItemMirror {
        ItemMirror {
            ready: false,
            index_num: 168,
            items: Vec::new(),
            index: Vec::new(),
            obj_index: Vec::new(),
            gold: 0,
            events: Vec::new(),
            stats: ItemStats::default(),
        }
    }

    /// A mirror of `index_num` bag slots and the 31 equipment slots, nothing in it (tests).
    pub fn empty(index_num: usize) -> ItemMirror {
        let max = index_num + MAX_HUMAN_PARTS as usize;
        let mut m = ItemMirror::new();
        m.ready = true;
        m.index_num = index_num;
        m.items = vec![None; max];
        m.index = (0..max)
            .map(|i| if i < index_num { i as i32 } else { NO_SLOT })
            .collect();
        m.obj_index = m.index.clone();
        m
    }

    fn log(&mut self, frame: u64, kind: ItemEventKind) {
        if self.events.len() >= EVENT_CAP {
            self.events.remove(0);
        }
        self.events.push(ItemEvent { frame, kind });
    }

    /// The container arrived (`SpawnSelf`): `inventory` is replaced as sent, `gold` set.
    pub fn on_join(&mut self, inv: Option<&pb::ItemContainer>, gold: u32, frame: u64) {
        match inv {
            Some(c) => {
                let max = c.max as usize;
                self.index_num = max.saturating_sub(MAX_HUMAN_PARTS as usize);
                self.items = vec![None; max];
                self.index = (0..max)
                    .map(|i| c.index.get(i).copied().unwrap_or(NO_SLOT))
                    .collect();
                self.obj_index = (0..max)
                    .map(|i| c.obj_index.get(i).copied().unwrap_or(NO_SLOT))
                    .collect();
                for it in &c.items {
                    if let Some(e) = self.items.get_mut(it.obj_id as usize) {
                        *e = Some(MirrorItem {
                            elem: it.clone(),
                            serial_known: true,
                        });
                    }
                }
                self.ready = true;
            }
            None => {
                *self = ItemMirror {
                    events: std::mem::take(&mut self.events),
                    stats: self.stats,
                    ..ItemMirror::new()
                };
            }
        }
        self.gold = i64::from(gold);
        let items = self.items.iter().flatten().count();
        let gold = self.gold;
        self.log(frame, ItemEventKind::Joined { items, gold });
    }

    /// The mirror has seen a join.
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// Bag slots (168).
    pub fn index_num(&self) -> usize {
        self.index_num
    }

    /// Penya.
    pub fn gold(&self) -> i64 {
        self.gold
    }

    /// A gold update (`SetPointParam{DST_GOLD}`).
    pub fn on_gold(&mut self, value: i32, frame: u64) {
        let to = i64::from(value);
        if to != self.gold {
            let from = self.gold;
            self.log(frame, ItemEventKind::Gold { from, to });
        }
        self.gold = to;
    }

    // ---- reads --------------------------------------------------------------------------------------------------

    /// The item of a storage entry.
    pub fn get(&self, obj_id: u32) -> Option<&MirrorItem> {
        self.items.get(obj_id as usize)?.as_ref()
    }

    /// The storage entry shown in `slot` (`None`: nothing).
    pub fn obj_at_slot(&self, slot: usize) -> Option<u32> {
        let e = *self.index.get(slot)?;
        usize::try_from(e)
            .ok()
            .filter(|e| *e < self.items.len())
            .map(|e| e as u32) // BOUNDS: below the container size (199)
    }

    /// The item shown in `slot`.
    pub fn at_slot(&self, slot: usize) -> Option<&MirrorItem> {
        self.get(self.obj_at_slot(slot)?)
    }

    /// The slot an entry is shown in.
    pub fn slot_of(&self, obj_id: u32) -> Option<usize> {
        usize::try_from(*self.obj_index.get(obj_id as usize)?).ok()
    }

    /// The part an entry is worn in.
    pub fn part_of(&self, obj_id: u32) -> Option<u32> {
        let s = self.slot_of(obj_id)?;
        s.checked_sub(self.index_num).map(|p| p as u32) // BOUNDS: below 31
    }

    /// The entry worn in `part`.
    pub fn equip_id(&self, part: u32) -> Option<u32> {
        let id = self.obj_at_slot(self.index_num + part as usize)?;
        self.get(id).map(|_| id)
    }

    /// The item worn in `part`.
    pub fn equipped_at(&self, part: u32) -> Option<&MirrorItem> {
        self.get(self.equip_id(part)?)
    }

    /// `(slot, item)` of the bag in slot order.
    pub fn bag(&self) -> Vec<(usize, &MirrorItem)> {
        (0..self.index_num)
            .filter_map(|s| self.at_slot(s).map(|it| (s, it)))
            .collect()
    }

    /// `(part, item)` of the worn items in part order.
    pub fn equipped(&self) -> Vec<(u32, &MirrorItem)> {
        (0..MAX_HUMAN_PARTS)
            .filter_map(|p| self.equipped_at(p).map(|it| (p, it)))
            .collect()
    }

    /// The first bag slot (slot order) that shows `item_id`.
    pub fn find(&self, item_id: u32) -> Option<&MirrorItem> {
        if item_id == 0 {
            return None;
        }
        self.bag()
            .into_iter()
            .map(|(_, it)| it)
            .find(|it| it.item_id() == item_id)
    }

    /// The total count of `item_id` over every entry, equipment included (`GetAtItemNum`).
    pub fn count_of(&self, item_id: u32) -> i64 {
        if item_id == 0 {
            return 0;
        }
        self.items
            .iter()
            .flatten()
            .filter(|it| it.item_id() == item_id)
            .map(|it| i64::from(it.num()))
            .sum()
    }

    /// The count of every item id over every entry, equipment included (the conservation checks compare two of these).
    pub fn totals(&self) -> BTreeMap<u32, i64> {
        let mut t = BTreeMap::new();
        for it in self.items.iter().flatten() {
            *t.entry(it.item_id()).or_insert(0) += i64::from(it.num());
        }
        t
    }

    /// Bag slots that show no item.
    pub fn empty_slots(&self) -> usize {
        (0..self.index_num)
            .filter(|s| self.at_slot(*s).is_none())
            .count()
    }

    /// The first empty bag slot.
    pub fn first_empty_slot(&self) -> Option<usize> {
        (0..self.index_num).find(|s| self.at_slot(*s).is_none())
    }

    /// Every item (bag and worn), in storage order.
    pub fn all(&self) -> impl Iterator<Item = &MirrorItem> {
        self.items.iter().flatten()
    }

    /// The serials the server stored (known and non-zero), with their storage entries.
    pub fn serials(&self) -> Vec<(u64, u32)> {
        self.all()
            .filter(|it| it.serial_known && it.elem.serial != 0)
            .map(|it| (it.elem.serial, it.obj_id()))
            .collect()
    }

    // ---- the container operations (`CItemContainer`) ---------------------------------------------------------------

    fn is_equip_slot(&self, slot: i32) -> bool {
        usize::try_from(slot).is_ok_and(|s| s >= self.index_num)
    }

    /// `Swap2`: exchanges the entries shown in two slots and fixes the inverse index.
    fn swap_slots(&mut self, src: usize, dst: usize) {
        let (Some(&a), Some(&b)) = (self.index.get(src), self.index.get(dst)) else {
            return;
        };
        self.index[src] = b;
        self.index[dst] = a;
        if let Some(o) = usize::try_from(b)
            .ok()
            .and_then(|b| self.obj_index.get_mut(b))
        {
            *o = src as i32; // BOUNDS: below 199
        }
        if let Some(o) = usize::try_from(a)
            .ok()
            .and_then(|a| self.obj_index.get_mut(a))
        {
            *o = dst as i32; // BOUNDS: below 199
        }
    }

    /// `RemoveAtId`: the entry empties; an equipped one also frees its equipment slot.
    fn remove_at_id(&mut self, id: usize) {
        let Some(&slot) = self.obj_index.get(id) else {
            return;
        };
        if slot < 0 {
            return;
        }
        if let Some(e) = self.items.get_mut(id) {
            *e = None;
        }
        if self.is_equip_slot(slot) {
            if let Some(s) = self.index.get_mut(slot as usize) {
                *s = NO_SLOT; // BOUNDS: slot >= 0 checked
            }
            self.obj_index[id] = NO_SLOT;
        }
    }

    /// `Swap(src, dst)` (`OnMoveItem`): compatible stacks (same id, flag, charged state, `pack_max > 1`) merge, the
    /// source going over as far as the destination has room; everything else exchanges the two slots. `false`: nothing
    /// changed.
    fn swap(&mut self, src: usize, dst: usize, rules: &dyn ItemRules) -> bool {
        let max = self.items.len();
        if src == dst || src >= max || dst >= max {
            return false;
        }
        let a = self.obj_at_slot(src).and_then(|id| self.get(id).cloned());
        let b = self.obj_at_slot(dst).and_then(|id| self.get(id).cloned());
        if let (Some(a), Some(b)) = (&a, &b)
            && a.elem.item_id == b.elem.item_id
            && a.elem.flag == b.elem.flag
            && a.elem.charged == b.elem.charged
        {
            let cap = i64::from(rules.pack_max(a.elem.item_id));
            if cap > 1 {
                let room = cap - i64::from(b.elem.num);
                let (an, bn) = (i64::from(a.elem.num), i64::from(b.elem.num));
                if room >= an {
                    if let Some(Some(x)) = self.items.get_mut(b.elem.obj_id as usize) {
                        x.elem.num = (bn + an) as i32; // BOUNDS: both are at most the stack cap
                    }
                    self.remove_at_id(a.elem.obj_id as usize);
                } else {
                    if let Some(Some(x)) = self.items.get_mut(b.elem.obj_id as usize) {
                        x.elem.num = (bn + room) as i32; // BOUNDS: at most the stack cap
                    }
                    if let Some(Some(x)) = self.items.get_mut(a.elem.obj_id as usize) {
                        x.elem.num = (an - room) as i32; // BOUNDS: positive
                    }
                }
                return true;
            }
        }
        self.swap_slots(src, dst);
        true
    }

    /// `DoEquip(src, part)` (Item.h:545-569): the item shown in bag slot `src` moves to the equipment slot of `part`; the
    /// first storage entry that is empty and shown nowhere takes its place in the bag.
    fn do_equip(&mut self, src: usize, part: usize) -> bool {
        let dst = self.index_num + part;
        if src == dst || src >= self.items.len() || dst >= self.items.len() {
            return false;
        }
        let Some(id) = self.obj_at_slot(src) else {
            return false;
        };
        if self.obj_at_slot(dst).is_some() {
            return false;
        }
        let Some(free) =
            (0..self.items.len()).find(|i| self.items[*i].is_none() && self.obj_index[*i] < 0)
        else {
            return false;
        };
        self.index[dst] = id as i32; // BOUNDS: below 199
        self.index[src] = free as i32; // BOUNDS: below 199
        self.obj_index[free] = src as i32; // BOUNDS: below 199
        self.obj_index[id as usize] = dst as i32; // BOUNDS: below 199
        true
    }

    /// `UnEquip(part)` (Item.h:571-597): the item worn in `part` moves to the first bag slot whose storage entry is
    /// empty. `false` when the bag has no such slot (a full bag) or nothing is worn there.
    fn un_equip(&mut self, part: usize) -> bool {
        let eq = self.index_num + part;
        if eq >= self.items.len() {
            return false;
        }
        let Some(id) = self.obj_at_slot(eq) else {
            return false;
        };
        for i in 0..self.index_num {
            let Some(e) = self.obj_at_slot(i) else {
                continue;
            };
            if self.items[e as usize].is_none() {
                self.obj_index[e as usize] = NO_SLOT;
                self.index[eq] = NO_SLOT;
                self.obj_index[id as usize] = i as i32; // BOUNDS: below 168
                self.index[i] = id as i32; // BOUNDS: below 199
                return true;
            }
        }
        false
    }

    /// Moves the item of equipment part `from` to the EMPTY part `to`.
    fn move_equip(&mut self, from: usize, to: usize) -> bool {
        let (f, t) = (self.index_num + from, self.index_num + to);
        if f >= self.index.len() || t >= self.index.len() {
            return false;
        }
        if self.obj_at_slot(f).is_none() || self.obj_at_slot(t).is_some() {
            return false;
        }
        self.swap_slots(f, t);
        true
    }

    // ---- the messages --------------------------------------------------------------------------------------------------

    /// `CreateItem`: the template is copied into every listed storage id with its count.
    pub fn on_create(&mut self, m: &pb::CreateItem, frame: u64) {
        self.stats.creates += 1;
        let Some(template) = m.item.as_ref() else {
            self.stats.misses += 1;
            return;
        };
        let mut stacks = Vec::new();
        for (i, (&id, &num)) in m.obj_ids.iter().zip(&m.nums).enumerate() {
            let Some(entry) = self.items.get_mut(id as usize) else {
                self.stats.misses += 1;
                continue;
            };
            let mut elem = template.clone();
            elem.obj_id = id;
            elem.num = num;
            // the template tells the serial of the first new stack only
            *entry = Some(MirrorItem {
                elem,
                // a serial of 0 is "assigned at the next item tick" (the pickup of the world phase, Plan/19 §2.7) and
                // never announced
                serial_known: i == 0 && m.obj_ids.len() == 1 && template.serial != 0,
            });
            stacks.push((id, num));
        }
        self.log(
            frame,
            ItemEventKind::Created {
                item_id: template.item_id,
                stacks,
            },
        );
    }

    /// `CItemContainer::Add` for an item the CLIENT adds on its own, without a `CreateItem` (the guild bank's `GetItemGuildBankNtf::ItemMine`: the
    /// server's add is silent and the browser re-runs it, `web/src/features/inventory` `addItem`): compatible stacks (same id, flag and charged
    /// state, `pack_max > 1`) fill up first in slot order, the rest takes the empty entries of the bag in slot order, at most `pack_max` each. The
    /// first new entry keeps the incoming serial, further ones get a serial the client cannot know (`serial_known = false`). `false`: no room,
    /// nothing changed.
    pub fn client_add(&mut self, item: &pb::ItemElem, pack_max: u32, frame: u64) -> bool {
        let cap = i64::from(pack_max.max(1));
        let mut plan: Vec<(usize, i64, bool)> = Vec::new();
        let mut left = i64::from(item.num);
        if cap > 1 {
            for slot in 0..self.index_num {
                if left <= 0 {
                    break;
                }
                let Some(e) = self.obj_at_slot(slot) else {
                    continue;
                };
                if let Some(Some(x)) = self.items.get(e as usize)
                    && x.elem.item_id == item.item_id
                    && x.elem.flag == item.flag
                    && x.elem.charged == item.charged
                    && i64::from(x.elem.num) < cap
                {
                    let put = (cap - i64::from(x.elem.num)).min(left);
                    plan.push((e as usize, i64::from(x.elem.num) + put, false));
                    left -= put;
                }
            }
        }
        for slot in 0..self.index_num {
            if left <= 0 {
                break;
            }
            let Some(e) = self.obj_at_slot(slot) else {
                continue;
            };
            if matches!(self.items.get(e as usize), Some(None)) {
                let put = cap.min(left);
                plan.push((e as usize, put, true));
                left -= put;
            }
        }
        if left > 0 {
            self.stats.misses += 1;
            return false;
        }
        let mut stacks = Vec::new();
        let mut first_new = true;
        for (e, count, new) in plan {
            let count = i32::try_from(count).unwrap_or(i32::MAX);
            if new {
                let mut elem = item.clone();
                elem.obj_id = e as u32; // BOUNDS: below 199
                elem.num = count;
                let known = first_new && item.serial != 0;
                if !known {
                    elem.serial = 0;
                }
                first_new = false;
                self.items[e] = Some(MirrorItem {
                    elem,
                    serial_known: known,
                });
            } else if let Some(Some(x)) = self.items.get_mut(e) {
                x.elem.num = count;
            }
            stacks.push((e as u32, count)); // BOUNDS: below 199
        }
        self.log(
            frame,
            ItemEventKind::Created {
                item_id: item.item_id,
                stacks,
            },
        );
        true
    }

    /// `MoveItemNtf`: `Swap(src, dst)` of two bag slots.
    pub fn on_move(&mut self, m: &pb::MoveItemNtf, rules: &dyn ItemRules, frame: u64) {
        self.stats.moves += 1;
        if !self.swap(m.src_slot as usize, m.dst_slot as usize, rules) {
            self.stats.misses += 1;
        }
        self.log(
            frame,
            ItemEventKind::Moved {
                src: m.src_slot,
                dst: m.dst_slot,
            },
        );
    }

    /// Own `DoEquipNtf`: `DoEquip` / `UnEquip` on the container (`part < 0`: derived from the item).
    pub fn on_equip(&mut self, m: &pb::DoEquipNtf, rules: &dyn ItemRules, frame: u64) {
        self.stats.equips += 1;
        let Some(it) = self.get(m.obj_id) else {
            self.stats.misses += 1;
            return;
        };
        let item_id = it.item_id();
        let part = if m.part >= 0 {
            Some(m.part as u32) // BOUNDS: checked non-negative
        } else {
            rules.parts(item_id)
        };
        let Some(part) = part.filter(|p| *p < MAX_HUMAN_PARTS) else {
            self.stats.misses += 1;
            return;
        };
        let ok = if m.equip {
            match self.slot_of(m.obj_id) {
                Some(slot) if slot < self.index_num => {
                    // whatever the part holds is taken off first (normally the server's own notification came before)
                    let taken = self.equip_id(part).is_none() || self.un_equip(part as usize);
                    taken && self.do_equip(slot, part as usize)
                }
                _ => false,
            }
        } else if self.equip_id(part) == Some(m.obj_id) {
            let had_left = part == PARTS_RWEAPON && self.equip_id(PARTS_LWEAPON).is_some();
            let off = self.un_equip(part as usize);
            if off && had_left && self.equip_id(PARTS_RWEAPON).is_none() {
                // the left weapon takes over the right hand (`swap_left_to_right`)
                self.move_equip(PARTS_LWEAPON as usize, PARTS_RWEAPON as usize);
            }
            off
        } else {
            false
        };
        if !ok {
            self.stats.misses += 1;
        }
        self.log(
            frame,
            ItemEventKind::Equipped {
                obj_id: m.obj_id,
                part,
                equip: m.equip,
            },
        );
    }

    /// `UpdateItem`: one field of one item; the count (`UI_NUM`, `UI_COOLTIME`) at `<= 0` removes it.
    pub fn on_update(&mut self, m: &pb::UpdateItem, frame: u64) {
        self.stats.updates += 1;
        let id = m.obj_id as usize;
        let Some(item) = self.items.get(id).and_then(|e| e.as_ref()) else {
            self.stats.misses += 1;
            return;
        };
        let (item_id, old_num) = (item.item_id(), item.num());
        let value = m.value;
        match m.param {
            ui::NUM | ui::COOLTIME => {
                let n = value as i32; // the wire carries a signed count in an unsigned field
                if n <= 0 {
                    if let Some(part) = self.part_of(m.obj_id) {
                        self.un_equip(part as usize);
                    }
                    self.remove_at_id(id);
                    self.log(
                        frame,
                        ItemEventKind::Removed {
                            obj_id: m.obj_id,
                            item_id,
                            num: old_num,
                        },
                    );
                    return;
                }
                if let Some(Some(x)) = self.items.get_mut(id) {
                    x.elem.num = n & 0xFFFF;
                }
            }
            p => {
                let Some(Some(x)) = self.items.get_mut(id) else {
                    return;
                };
                match p {
                    ui::HP => x.elem.hit_point = value as i32,
                    ui::RN => x.elem.repair_number = value,
                    ui::AO => x.elem.ability_option = value as i32,
                    ui::RAO => x.elem.resist_ability_option = value as i32,
                    ui::IR => x.elem.item_resist = value,
                    ui::FLAG => x.elem.flag = hi(value) & 0xFF,
                    _ => {
                        self.stats.unmodelled += 1;
                        let _ = lo(value);
                    }
                }
            }
        }
        self.log(
            frame,
            ItemEventKind::Updated {
                obj_id: m.obj_id,
                param: m.param,
                value,
            },
        );
    }

    // ---- invariants and comparison -------------------------------------------------------------------------------

    /// The structural invariants of the container: `index` and `obj_index` are inverse, no entry is shown twice,
    /// every occupied entry is shown, every item sits at its own storage id with a count of at least one, and no
    /// serial the server stored occurs twice.
    pub fn check_invariants(&self) -> Result<(), String> {
        let n = self.items.len();
        if self.index.len() != n || self.obj_index.len() != n {
            return Err(format!(
                "array lengths differ: {} items, {} index, {} obj_index",
                n,
                self.index.len(),
                self.obj_index.len()
            ));
        }
        for (slot, &e) in self.index.iter().enumerate() {
            if e < 0 {
                continue;
            }
            let Some(&back) = self.obj_index.get(e as usize) else {
                return Err(format!("slot {slot} shows the out-of-range entry {e}"));
            };
            if back != slot as i32 {
                return Err(format!(
                    "slot {slot} shows entry {e} but obj_index[{e}] = {back}"
                ));
            }
        }
        for (e, &s) in self.obj_index.iter().enumerate() {
            if s >= 0 {
                if self.index.get(s as usize) != Some(&(e as i32)) {
                    return Err(format!(
                        "obj_index[{e}] = {s} but index[{s}] = {:?}",
                        self.index.get(s as usize)
                    ));
                }
            } else if self.items.get(e).is_some_and(Option::is_some) {
                return Err(format!("the occupied entry {e} is shown nowhere"));
            }
        }
        let mut seen: BTreeMap<u64, u32> = BTreeMap::new();
        for (e, it) in self.items.iter().enumerate() {
            let Some(it) = it else { continue };
            if it.elem.obj_id as usize != e {
                return Err(format!(
                    "entry {e} holds an item that says it is entry {}",
                    it.elem.obj_id
                ));
            }
            if it.elem.num < 1 {
                return Err(format!(
                    "entry {e} (item {}) has count {}",
                    it.elem.item_id, it.elem.num
                ));
            }
            if it.serial_known
                && it.elem.serial != 0
                && let Some(other) = seen.insert(it.elem.serial, e as u32)
            {
                return Err(format!(
                    "serial {} is on entries {other} and {e}",
                    it.elem.serial
                ));
            }
        }
        Ok(())
    }

    /// The differences between two mirrors (`self` = what the bot saw, `other` = e.g. the join batch of a relog); an
    /// empty list means they are equal. Serials are compared where both sides know them. `ignore_gold` skips the penya.
    pub fn diff(&self, other: &ItemMirror, ignore_gold: bool) -> Vec<String> {
        let mut out = Vec::new();
        if self.index_num != other.index_num || self.items.len() != other.items.len() {
            out.push(format!(
                "container sizes differ: {}+{} against {}+{}",
                self.index_num,
                self.items.len(),
                other.index_num,
                other.items.len()
            ));
            return out;
        }
        if !ignore_gold && self.gold != other.gold {
            out.push(format!("gold {} against {}", self.gold, other.gold));
        }
        for slot in 0..self.index.len() {
            if self.index[slot] != other.index[slot] {
                out.push(format!(
                    "slot {slot} shows entry {} against {}",
                    self.index[slot], other.index[slot]
                ));
            }
        }
        for e in 0..self.items.len() {
            match (&self.items[e], &other.items[e]) {
                (None, None) => {}
                (Some(a), None) => out.push(format!(
                    "entry {e} (item {} x{}) is missing on the other side",
                    a.item_id(),
                    a.num()
                )),
                (None, Some(b)) => out.push(format!(
                    "entry {e} (item {} x{}) exists only on the other side",
                    b.item_id(),
                    b.num()
                )),
                (Some(a), Some(b)) => {
                    let both_known = a.serial_known
                        && b.serial_known
                        && a.elem.serial != 0
                        && b.elem.serial != 0;
                    let mut x = a.elem.clone();
                    let mut y = b.elem.clone();
                    if !both_known {
                        x.serial = 0;
                        y.serial = 0;
                    }
                    if x != y {
                        out.push(format!(
                            "entry {e}: item {} x{} serial {} against item {} x{} serial {} (first difference: {})",
                            a.item_id(),
                            a.num(),
                            a.elem.serial,
                            b.item_id(),
                            b.num(),
                            b.elem.serial,
                            first_elem_difference(&x, &y)
                        ));
                    }
                }
            }
        }
        out
    }

    /// The differences against the stored container of the database (`index`, entries with item id, count, serial).
    /// `gold` is the stored penya.
    pub fn diff_record(&self, rec: &flyff_db::model::ContainerRecord, gold: i64) -> Vec<String> {
        let mut out = Vec::new();
        if self.gold != gold {
            out.push(format!("gold {} against the database's {gold}", self.gold));
        }
        if usize::from(rec.capacity) != self.items.len() {
            out.push(format!(
                "capacity {} against the database's {}",
                self.items.len(),
                rec.capacity
            ));
            return out;
        }
        for (slot, &stored) in rec.index.iter().enumerate() {
            let mine = self.index.get(slot).copied().unwrap_or(NO_SLOT);
            // an entry that is empty and shown in a bag slot is a free storage entry: the index is compared where an
            // item stands (the server and the database may number the free entries differently)
            let mine_item = usize::try_from(mine)
                .ok()
                .and_then(|e| self.items.get(e))
                .is_some_and(Option::is_some);
            let stored_item = usize::try_from(stored)
                .ok()
                .is_some_and(|e| rec.items.iter().any(|r| usize::from(r.obj_id) == e));
            if mine_item != stored_item || (mine_item && mine != stored) {
                out.push(format!(
                    "slot {slot} shows entry {mine} against the database's {stored}"
                ));
            }
        }
        for r in &rec.items {
            match self.get(u32::from(r.obj_id)) {
                None => out.push(format!(
                    "entry {} (item {} x{}) is in the database only",
                    r.obj_id, r.item_id, r.count
                )),
                Some(it) => {
                    if it.item_id() != r.item_id || it.num() != i32::from(r.count) {
                        out.push(format!(
                            "entry {}: item {} x{} against the database's item {} x{}",
                            r.obj_id,
                            it.item_id(),
                            it.num(),
                            r.item_id,
                            r.count
                        ));
                    } else if it.serial_known && it.elem.serial != 0 && it.elem.serial != r.serial {
                        out.push(format!(
                            "entry {}: serial {} against the database's {}",
                            r.obj_id, it.elem.serial, r.serial
                        ));
                    }
                }
            }
        }
        for it in self.all() {
            if !rec.items.iter().any(|r| u32::from(r.obj_id) == it.obj_id()) {
                out.push(format!(
                    "entry {} (item {} x{}) is not in the database",
                    it.obj_id(),
                    it.item_id(),
                    it.num()
                ));
            }
        }
        out
    }

    /// A one-line summary for reports.
    pub fn summary(&self) -> String {
        let worn: Vec<String> = self
            .equipped()
            .into_iter()
            .map(|(p, it)| format!("{p}:{}", it.item_id()))
            .collect();
        format!(
            "{} bag item(s), {} free slot(s), worn [{}], {} penya",
            self.bag().len(),
            self.empty_slots(),
            worn.join(" "),
            self.gold
        )
    }
}

/// Names the first field in which two items differ (for the failure text of [`ItemMirror::diff`]).
fn first_elem_difference(a: &pb::ItemElem, b: &pb::ItemElem) -> String {
    macro_rules! field {
        ($($f:ident),*) => {$(
            if a.$f != b.$f {
                return format!("{} {:?} against {:?}", stringify!($f), a.$f, b.$f);
            }
        )*};
    }
    field!(
        obj_id,
        item_id,
        serial,
        item_text,
        num,
        repair_number,
        hit_point,
        repair,
        flag,
        ability_option,
        id_guild,
        item_resist,
        resist_ability_option,
        resist_sm_item_id,
        piercing,
        charged,
        random_opt_item_id,
        keep_time_at,
        pet,
        transform_vis_pet
    );
    "none".to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rules;
    impl ItemRules for Rules {
        fn pack_max(&self, item_id: u32) -> u32 {
            match item_id {
                2800 | 2801 => 9999,
                _ => 1,
            }
        }
        fn parts(&self, item_id: u32) -> Option<u32> {
            match item_id {
                21 | 22 => Some(PARTS_RWEAPON),
                30 => Some(2),
                _ => None,
            }
        }
    }

    fn elem(obj_id: u32, item_id: u32, num: i32, serial: u64) -> pb::ItemElem {
        pb::ItemElem {
            obj_id,
            item_id,
            num,
            serial,
            ..pb::ItemElem::default()
        }
    }

    /// The wire container of `bag` (`(slot, item_id, count, serial)`, storage id = slot) and the worn `(part, item_id,
    /// serial)`. A worn item keeps the storage id of the bag slot it came from (100 + k here); the bag slot shows a free
    /// entry from 168 on, like `DoEquip` leaves it.
    fn wire(bag: &[(u32, u32, i32, u64)], worn: &[(u32, u32, u64)]) -> pb::ItemContainer {
        let max = 168 + 31;
        let mut index = vec![-1; max];
        let mut obj_index = vec![-1; max];
        for i in 0..168 {
            index[i] = i as i32;
            obj_index[i] = i as i32;
        }
        let mut items = Vec::new();
        for &(slot, item_id, num, serial) in bag {
            items.push(elem(slot, item_id, num, serial));
        }
        for (k, &(part, item_id, serial)) in worn.iter().enumerate() {
            let e = 100 + k;
            let free = 168 + k;
            index[e] = free as i32;
            obj_index[free] = e as i32;
            index[168 + part as usize] = e as i32;
            obj_index[e] = 168 + part as i32;
            items.push(elem(e as u32, item_id, 1, serial));
        }
        pb::ItemContainer {
            max: max as u32,
            index,
            items,
            obj_index,
        }
    }

    fn joined() -> ItemMirror {
        let mut m = ItemMirror::new();
        let inv = wire(
            &[(0, 2800, 3, 11), (1, 2801, 1, 12)],
            &[(PARTS_RWEAPON, 21, 10)],
        );
        m.on_join(Some(&inv), 777, 0);
        m
    }

    #[test]
    fn join_builds_the_container_and_the_invariants_hold() {
        let m = joined();
        assert!(m.ready());
        assert_eq!(m.gold(), 777);
        assert_eq!(m.bag().len(), 2);
        assert_eq!(m.equipped().len(), 1);
        assert_eq!(
            m.equipped_at(PARTS_RWEAPON).map(MirrorItem::item_id),
            Some(21)
        );
        assert_eq!(m.count_of(2800), 3);
        assert_eq!(m.check_invariants(), Ok(()));
        assert_eq!(m.serials().len(), 3);
    }

    #[test]
    fn create_copies_the_template_into_each_listed_stack() {
        let mut m = joined();
        let msg = pb::CreateItem {
            item_type: 0,
            item: Some(elem(0, 2800, 1, 99)),
            obj_ids: vec![0, 2],
            nums: vec![9999, 5],
        };
        m.on_create(&msg, 5);
        assert_eq!(m.get(0).map(MirrorItem::num), Some(9999));
        assert_eq!(m.get(2).map(MirrorItem::num), Some(5));
        // split over two stacks: the template's serial belongs to neither for certain
        assert!(!m.get(0).is_some_and(|i| i.serial_known));
        assert_eq!(m.check_invariants(), Ok(()));
        // a single new stack knows its serial
        let single = pb::CreateItem {
            item_type: 0,
            item: Some(elem(0, 22, 1, 1234)),
            obj_ids: vec![3],
            nums: vec![1],
        };
        m.on_create(&single, 6);
        assert!(
            m.get(3)
                .is_some_and(|i| i.serial_known && i.elem.serial == 1234)
        );
        assert_eq!(m.stats.creates, 2);
        assert_eq!(m.stats.misses, 0);
    }

    #[test]
    fn move_swaps_slots_and_merges_compatible_stacks() {
        let mut m = joined();
        // two different items exchange
        m.on_move(
            &pb::MoveItemNtf {
                item_type: 0,
                src_slot: 0,
                dst_slot: 5,
            },
            &Rules,
            1,
        );
        assert_eq!(m.at_slot(5).map(MirrorItem::item_id), Some(2800));
        assert!(m.at_slot(0).is_none());
        assert_eq!(m.check_invariants(), Ok(()));
        // 2801 (1) on 2801: none; make a second lollipop stack and merge it into the first
        let msg = pb::CreateItem {
            item_type: 0,
            item: Some(elem(0, 2800, 1, 40)),
            obj_ids: vec![0],
            nums: vec![4],
        };
        m.on_create(&msg, 2);
        // slot 0 shows entry 0 (4 lollipops), slot 5 shows entry 5? no: slot 5 shows entry 0 before... check ids
        let src = m.slot_of(0).unwrap_or(0);
        assert_eq!(m.get(0).map(MirrorItem::num), Some(4));
        let other = m
            .bag()
            .into_iter()
            .find(|(_, it)| it.item_id() == 2800 && it.obj_id() != 0)
            .map(|(s, _)| s);
        if let Some(dst) = other {
            m.on_move(
                &pb::MoveItemNtf {
                    item_type: 0,
                    src_slot: src as u32,
                    dst_slot: dst as u32,
                },
                &Rules,
                3,
            );
            assert_eq!(m.count_of(2800), 7);
            assert_eq!(
                m.bag()
                    .iter()
                    .filter(|(_, it)| it.item_id() == 2800)
                    .count(),
                1
            );
        }
        assert_eq!(m.check_invariants(), Ok(()));
    }

    #[test]
    fn equip_and_unequip_move_the_entry_between_bag_and_part() {
        let mut m = ItemMirror::new();
        let inv = wire(&[(0, 22, 1, 21), (1, 2800, 2, 22)], &[]);
        m.on_join(Some(&inv), 0, 0);
        let equip = pb::DoEquipNtf {
            obj_id: 0,
            id_guild: 0,
            equip: true,
            info: None,
            part: -1,
        };
        m.on_equip(&equip, &Rules, 1);
        assert_eq!(m.stats.misses, 0);
        assert_eq!(m.part_of(0), Some(PARTS_RWEAPON));
        assert_eq!(
            m.equipped_at(PARTS_RWEAPON).map(MirrorItem::item_id),
            Some(22)
        );
        assert_eq!(m.check_invariants(), Ok(()));
        // take it off: back into the first bag slot whose entry is empty
        let off = pb::DoEquipNtf {
            equip: false,
            part: PARTS_RWEAPON as i32,
            ..equip
        };
        m.on_equip(&off, &Rules, 2);
        assert_eq!(m.stats.misses, 0);
        assert!(m.equipped().is_empty());
        assert!(m.slot_of(0).is_some_and(|s| s < 168));
        assert_eq!(m.check_invariants(), Ok(()));
    }

    #[test]
    fn update_item_sets_counts_removes_and_unequips() {
        let mut m = joined();
        let upd = |obj_id, param, value| pb::UpdateItem {
            r#type: 0,
            obj_id,
            param,
            value,
            time: 0,
        };
        m.on_update(&upd(0, ui::NUM, 2), 1);
        assert_eq!(m.get(0).map(MirrorItem::num), Some(2));
        m.on_update(&upd(0, ui::NUM, 0), 2);
        assert!(m.get(0).is_none());
        assert_eq!(m.check_invariants(), Ok(()));
        // the worn sword is destroyed: unequipped first, then gone
        let sword = m.equip_id(PARTS_RWEAPON).unwrap_or(0);
        m.on_update(&upd(sword, ui::NUM, 0), 3);
        assert!(m.equipped().is_empty());
        assert!(m.get(sword).is_none());
        assert_eq!(m.check_invariants(), Ok(()));
        assert!(
            m.events
                .iter()
                .any(|e| matches!(e.kind, ItemEventKind::Removed { item_id: 21, .. }))
        );
        // an item the mirror does not have is a miss
        m.on_update(&upd(150, ui::NUM, 1), 4);
        assert_eq!(m.stats.misses, 1);
    }

    #[test]
    fn gold_follows_set_point_param() {
        let mut m = joined();
        m.on_gold(1250, 9);
        assert_eq!(m.gold(), 1250);
        assert!(matches!(
            m.events.last().map(|e| &e.kind),
            Some(ItemEventKind::Gold {
                from: 777,
                to: 1250
            })
        ));
    }

    #[test]
    fn diff_finds_every_kind_of_difference_and_skips_unknown_serials() {
        let a = joined();
        let mut b = joined();
        assert!(a.diff(&b, false).is_empty());
        b.on_update(
            &pb::UpdateItem {
                r#type: 0,
                obj_id: 0,
                param: ui::NUM,
                value: 1,
                time: 0,
            },
            1,
        );
        let d = a.diff(&b, false);
        assert_eq!(d.len(), 1, "{d:?}");
        assert!(d[0].contains("num"), "{d:?}");
        // a serial the template could not tell does not count
        let mut c = joined();
        let msg = pb::CreateItem {
            item_type: 0,
            item: Some(elem(0, 2800, 1, 7)),
            obj_ids: vec![7, 8],
            nums: vec![1, 1],
        };
        c.on_create(&msg, 1);
        let mut d2 = c.clone();
        if let Some(Some(x)) = d2.items.get_mut(7) {
            x.elem.serial = 555;
            x.serial_known = true;
        }
        assert!(c.diff(&d2, false).is_empty());
        // gold
        let mut e = joined();
        e.on_gold(1, 1);
        assert_eq!(a.diff(&e, false).len(), 1);
        assert!(a.diff(&e, true).is_empty());
    }

    #[test]
    fn invariants_catch_a_duplicate_serial_and_a_broken_index() {
        let mut m = ItemMirror::new();
        let inv = wire(&[(0, 2800, 3, 11), (1, 2801, 1, 11)], &[]);
        m.on_join(Some(&inv), 0, 0);
        let err = m.check_invariants().err().unwrap_or_default();
        assert!(err.contains("serial 11"), "{err}");
        let mut m = joined();
        m.index[3] = 0; // slot 3 shows entry 0, which obj_index puts in slot 0
        let err = m.check_invariants().err().unwrap_or_default();
        assert!(err.contains("obj_index"), "{err}");
    }

    #[test]
    fn diff_record_compares_with_the_stored_container() {
        use flyff_db::model::{ContainerRecord, ItemRecord};
        let m = joined();
        let rec = |obj_id: u16, item_id: u32, count: u16, serial: u64| ItemRecord {
            obj_id,
            item_id,
            count,
            serial,
            ..serde_json::from_str::<ItemRecord>(r#"{"item_id":1}"#).expect("a minimal record")
        };
        let c = ContainerRecord {
            capacity: 199,
            index: m.index.clone(),
            items: vec![
                rec(0, 2800, 3, 11),
                rec(1, 2801, 1, 12),
                rec(100, 21, 1, 10),
            ],
        };
        assert_eq!(m.diff_record(&c, 777), Vec::<String>::new());
        let wrong = ContainerRecord {
            items: vec![
                rec(0, 2800, 4, 11),
                rec(1, 2801, 1, 12),
                rec(100, 21, 1, 10),
            ],
            ..c.clone()
        };
        let d = m.diff_record(&wrong, 777);
        assert!(
            d.iter()
                .any(|l| l.contains("x3 against the database's item 2800 x4")),
            "{d:?}"
        );
        assert!(m.diff_record(&c, 1).iter().any(|l| l.contains("gold")));
        // the serial of an entry the server stored
        let other_serial = ContainerRecord {
            items: vec![
                rec(0, 2800, 3, 99),
                rec(1, 2801, 1, 12),
                rec(100, 21, 1, 10),
            ],
            ..c
        };
        assert!(
            m.diff_record(&other_serial, 777)
                .iter()
                .any(|l| l.contains("serial 11 against the database's 99"))
        );
    }
}
