//! The bag as the web client has it, against the server's (`arrows.rs`, `worn_removed.rs`): the client's slot rules, written
//! again in Rust, on the messages the server really sent. They are not the client's own code.

use super::must;
use flyff_common::defs::neuz::{PARTS_LWEAPON, PARTS_RWEAPON};
use flyff_game::admin::{AdminQuery, AdminQueryResult, ContainerLoc};
use flyff_proto::pb::server_msg::Msg;
use ours_actor::systems::{gm, items};
use ours_actor::{Actor, Event};

/// Puts `count` of `item` into the bag; its storage id.
pub fn give(a: &mut Actor<'_>, item: u32, count: u32) -> u32 {
    let before: Vec<u32> = items::held(a).iter().map(|h| h.obj_id).collect();
    must(gm::line(a, &format!("/ci {item} {count}")));
    must(a.wait_ticks(2));
    let mut held = items::held(a).into_iter();
    let new = held.find(|h| h.item_id == item && !before.contains(&h.obj_id));
    new.expect("not a stack of its own").obj_id
}

/// Fills the bag with `item`, one to a slot.
pub fn fill(a: &mut Actor<'_>, item: u32) {
    for _ in 0..ClientBag::of(a).free() {
        give(a, item, 1);
    }
    assert_eq!(ClientBag::of(a).free(), 0, "setup: a full bag");
}

/// The bag as the web client keeps it from the messages it gets (`web/src/features/inventory`: `applyCreateItem`,
/// `applyUpdateItem` and `applyEquip` in `state.ts`, on the slots of `container.ts`).
pub struct ClientBag {
    /// `(item, count)` by storage id.
    items: Vec<Option<(u32, i32)>>,
    /// Storage id by slot, the worn parts behind the bag; -1: none.
    index: Vec<i32>,
    /// Slot by storage id; -1: shown nowhere.
    obj_index: Vec<i32>,
}

const PARTS: usize = 31;
const UI_NUM: i32 = 0;

impl ClientBag {
    pub fn of(a: &Actor<'_>) -> ClientBag {
        let mut bag = None;
        for e in a.log.iter().filter(|e| [0, a.obj_id].contains(&e.obj_id)) {
            match (&e.msg, &mut bag) {
                (Msg::SpawnSelf(s), bag) => {
                    let wire = s.self_.as_ref().unwrap().inventory.as_ref().unwrap();
                    let mut items = vec![None; wire.index.len()];
                    for it in &wire.items {
                        items[it.obj_id as usize] = Some((it.item_id, it.num));
                    }
                    let (index, obj_index) = (wire.index.clone(), wire.obj_index.clone());
                    *bag = Some(ClientBag {
                        items,
                        index,
                        obj_index,
                    });
                }
                (Msg::CreateItem(c), Some(bag)) => {
                    let item = c.item.as_ref().unwrap().item_id;
                    for (id, num) in c.obj_ids.iter().zip(&c.nums) {
                        bag.items[*id as usize] = Some((item, *num));
                    }
                }
                (Msg::UpdateItem(u), Some(bag)) if u.param == UI_NUM => {
                    bag.count(u.obj_id as usize, u.value.cast_signed());
                }
                (Msg::DoEquipNtf(d), Some(bag)) => {
                    let part = usize::try_from(d.part).unwrap();
                    bag.equip(d.obj_id as usize, d.equip, bag.size() + part);
                }
                _ => {}
            }
        }
        bag.expect("no SpawnSelf")
    }

    /// The slots without the worn parts.
    fn size(&self) -> usize {
        self.index.len() - PARTS
    }

    fn count(&mut self, id: usize, num: i32) {
        if num > 0 {
            self.items[id].as_mut().unwrap().1 = num;
            return;
        }
        let worn = |bag: &Self| {
            usize::try_from(bag.obj_index[id])
                .ok()
                .filter(|s| *s >= bag.size())
        };
        if let Some(slot) = worn(self) {
            self.take_off(slot);
        }
        self.items[id] = None;
        if let Some(slot) = worn(self) {
            self.index[slot] = -1;
            self.obj_index[id] = -1;
        }
    }

    fn equip(&mut self, id: usize, on: bool, worn: usize) {
        if !on {
            // a left weapon moves over when the right one comes off, not when a full bag keeps it
            let left = self.size() + PARTS_LWEAPON as usize;
            let right = self.size() + PARTS_RWEAPON as usize;
            if self.index[worn] == id as i32 && self.take_off(worn) && worn == right {
                let moved = std::mem::replace(&mut self.index[left], -1);
                if moved >= 0 {
                    self.index[right] = moved;
                    self.obj_index[moved as usize] = right as i32;
                }
            }
            return;
        }
        let from = usize::try_from(self.obj_index[id]).unwrap();
        assert!(from < self.size() && self.index[worn] < 0);
        let mut ids = 0..self.items.len();
        let free = ids.find(|i| self.items[*i].is_none() && self.obj_index[*i] < 0);
        let free = free.unwrap();
        self.index[worn] = id as i32;
        self.index[from] = free as i32;
        self.obj_index[free] = from as i32;
        self.obj_index[id] = worn as i32;
    }

    /// Into the first free slot of the bag; a full one changes nothing (`false`).
    fn take_off(&mut self, worn: usize) -> bool {
        let id = self.index[worn] as usize;
        let mut slots = 0..self.size();
        let free = slots.find(|s| self.items[self.index[*s] as usize].is_none());
        let Some(slot) = free else { return false };
        self.obj_index[self.index[slot] as usize] = -1;
        self.index[worn] = -1;
        self.index[slot] = id as i32;
        self.obj_index[id] = slot as i32;
        true
    }

    /// `(slot, item, count)` of the bag.
    pub fn bag(&self) -> Vec<(u32, u32, i32)> {
        let slots = self.index[..self.size()].iter().enumerate();
        let shown = slots.filter_map(|(slot, id)| {
            let (item, num) = self.items[*id as usize]?;
            Some((slot as u32, item, num))
        });
        shown.collect()
    }

    /// `(part, item, count)` of the worn items.
    pub fn worn(&self) -> Vec<(u32, u32, i32)> {
        let parts = self.index[self.size()..].iter().enumerate();
        let worn = parts.filter_map(|(part, id)| {
            let (item, num) = self.items[usize::try_from(*id).ok()?]?;
            Some((part as u32, item, num))
        });
        worn.collect()
    }

    /// The free slots.
    pub fn free(&self) -> usize {
        self.size() - self.bag().len()
    }
}

/// The client's bag and the server's are the same, slot by slot, and so are the worn items, part by part.
pub fn same_bag(a: &mut Actor<'_>) {
    must(a.drain());
    let bag = held_in(a, ContainerLoc::Inventory);
    let worn = held_in(a, ContainerLoc::Equipment);
    let client = ClientBag::of(a);
    assert_eq!(client.bag(), bag, "the bag: client, server");
    assert_eq!(client.worn(), worn, "worn: client, server");
}

/// `(slot, item, count)` of the server's container (`obj_id` of this list is the slot, or the part).
fn held_in(a: &mut Actor<'_>, container: ContainerLoc) -> Vec<(u32, u32, i32)> {
    let character = a.character;
    let q = AdminQuery::Containers {
        character,
        container,
    };
    let AdminQueryResult::Container(c) = must(a.query(q)) else {
        panic!("not a container")
    };
    let mut all: Vec<_> = (c.items.iter())
        .map(|i| (i.obj_id, i.item_id, i.num))
        .collect();
    all.sort_unstable();
    all
}

/// What `who` is told of the items of `a` since `from`: `(storage id, count)` or `(storage id, on, off)`.
pub fn told(who: &Actor<'_>, a: &Actor<'_>, from: usize) -> Vec<String> {
    let own = |e: &&Event| e.obj_id == a.obj_id || (e.obj_id == 0 && who.obj_id == a.obj_id);
    let all = who.log[from..].iter().filter(own);
    all.filter_map(|e| match &e.msg {
        Msg::UpdateItem(u) => Some(format!("{} = {}", u.obj_id, u.value)),
        Msg::DoEquipNtf(d) => Some(format!(
            "{} {}",
            d.obj_id,
            if d.equip { "on" } else { "off" }
        )),
        _ => None,
    })
    .collect()
}
