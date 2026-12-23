//! A bow shot and a bow skill use up an arrow (B182).
//!
//! Retail V15: one arrow when a shot starts, whatever its charge and whether or not it hits (`_Common/MoverSkill.cpp:3366-3373`,
//! `DoAttackRange`), and one when a skill with a `dwLinkKindBullet` starts, however often or how many it hits
//! (`MoverSkill.cpp:873-878`, `DoUseSkill`). `CMover::ArrowDown` (`_Common/Mover.cpp:8504-8549`): a used-up stack is
//! replaced by the first one of the same item in the bag. Without a worn arrow a shot does not start
//! (`MoverSkill.cpp:3325-3327`). `__NO_ARROWS_POSTER` is not in retail; the switch keeps every arrow.
//!
//! A stack that runs out is first taken off into the bag, as in retail's `RemoveItemId` (`Mover.cpp:4764`), so that the
//! client, which does the same, has every item in the slot the server has it in ([`ClientBag`]).
//!
//! The arrow is looked at again when it leaves the bow: without one the shot deals no damage. So does retail, unless its
//! client hears of the empty stack too late (`_Common/MoverActEvent.cpp:717`). A bow skill does not ask.
//!
//! Not covered: the browser client itself, another kind of arrow in the bag (retail's data has only one).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^arrows::/)'`.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common;

use common::{must, start, start_with};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as ClientMsg;
use flyff_proto::pb::server_msg::Msg;
use flyff_sim::types::{NULL_ID, OBJMSG_ATK_RANGE1};
use ours_actor::systems::{combat, gm, items, trade};
use ours_actor::{Actor, Event};
use ours_testkit::TestServer;

const ARROW: &str = "II_WEA_SEC_ACR_ARROW";
/// Long enough for a shot or a skill to end.
const REST: u32 = 60;

/// Puts `count` of `item` into the bag; its storage id.
fn give(a: &mut Actor<'_>, item: u32, count: u32) -> u32 {
    let before: Vec<u32> = items::held(a).iter().map(|h| h.obj_id).collect();
    must(gm::line(a, &format!("/ci {item} {count}")));
    must(a.wait_ticks(2));
    let mut held = items::held(a).into_iter();
    let new = held.find(|h| h.item_id == item && !before.contains(&h.obj_id));
    new.expect("not a stack of its own").obj_id
}

/// An archer with a bow and `arrows` worn; the arrows' storage id.
fn archer<'a>(server: &'a TestServer, name: &str, arrows: u32) -> (Actor<'a>, u32) {
    let mut a = must(Actor::spawn(server, name));
    for line in ["/lv acrobat 60", "/skilllevelAll", "/ud"] {
        must(gm::line(&mut a, line));
    }
    let (bow, arrow) = (must(a.define("II_WEA_BOW_BOW15")), must(a.define(ARROW)));
    let bow = give(&mut a, bow, 1);
    must(items::equip(&mut a, bow));
    let worn = give(&mut a, arrow, arrows);
    must(items::equip(&mut a, worn));
    (a, worn)
}

/// `(count, worn)` of the stack `id`, if it is still there.
fn stack(a: &Actor<'_>, id: u32) -> Option<(i32, bool)> {
    let held = items::held(a).into_iter().find(|h| h.obj_id == id)?;
    Some((held.num, held.worn))
}

fn monster(a: &mut Actor<'_>) -> u32 {
    must(combat::spawn(a, "MI_AIBATT1", 1, false)).0[0]
}

fn ask(a: &mut Actor<'_>, target: u32, charge: u32) {
    must(a.send(ClientMsg::RangeAttackReq(pb::RangeAttackReq {
        atk_msg: OBJMSG_ATK_RANGE1,
        target,
        item_id: charge,
    })));
}

/// How many shots of `a` the `witness` has seen since `from` (the server does not tell the archer).
fn shots(a: &Actor<'_>, witness: &mut Actor<'_>, from: usize) -> usize {
    must(witness.drain());
    let shot = |e: &&Event| e.obj_id == a.obj_id && matches!(e.msg, Msg::RangeAttackNtf(_));
    witness.log[from..].iter().filter(shot).count()
}

/// An attack of `a` has reached `target` since `from`.
fn landed(a: &Actor<'_>, target: u32, from: usize) -> bool {
    a.log[from..].iter().any(|e| {
        e.obj_id == target
            && match &e.msg {
                Msg::Damage(d) => d.attacker == a.obj_id,
                Msg::MoverDeath(_) => true,
                _ => false,
            }
    })
}

/// Shoots at `target`: whether the shot started. Returns in the tick after the start, before the arrow lands.
fn shoot_at(a: &mut Actor<'_>, witness: &mut Actor<'_>, target: u32, charge: u32) -> bool {
    must(witness.drain());
    let (mark, seen) = (a.log.len(), witness.log.len());
    ask(a, target, charge);
    for _ in 0..REST {
        must(a.tick());
        if shots(a, witness, seen) > 0 {
            must(a.tick());
            assert!(!landed(a, target, mark), "it landed already");
            return true;
        }
    }
    false
}

/// [`shoot_at`] a new monster.
fn shoot(a: &mut Actor<'_>, witness: &mut Actor<'_>, charge: u32) -> bool {
    let target = monster(a);
    shoot_at(a, witness, target, charge)
}

fn rest(a: &mut Actor<'_>) {
    must(a.wait_ticks(REST));
}

#[test]
fn a_shot_uses_one_arrow() {
    let Some(server) = start() else { return };
    let mut w = must(Actor::spawn(&server, "Witness"));
    let (mut a, arrows) = archer(&server, "Archer", 100);
    let mut left = 100;
    for charge in 0..=4 {
        assert!(shoot(&mut a, &mut w, charge), "charge {charge}: no shot");
        left -= 1;
        assert_eq!(stack(&a, arrows), Some((left, true)), "charge {charge}");
        rest(&mut a);
        assert_eq!(stack(&a, arrows), Some((left, true)), "landed, {charge}");
    }
    // the server holds what it told
    must(a.leave());
    drop(a);
    let a = must(Actor::spawn(&server, "Archer"));
    assert_eq!(items::find(&a, ARROW, Some(true)).unwrap().num, left);
}

/// Casts every skill of the archer that a bow does; the arrows each used.
fn skills(a: &mut Actor<'_>, arrows: u32) -> Vec<(u32, i32)> {
    let data = a.host().data();
    let known = combat::skill_slots(a);
    let bow: Vec<u32> = known
        .into_iter()
        .filter(|id| {
            data.skills
                .get(*id)
                .is_some_and(|s| s.link_kind_bullet != NULL_ID)
        })
        .collect();
    let mut used = Vec::new();
    for skill in bow {
        let target = monster(a);
        must(gm::line(a, "/heal"));
        let before = stack(a, arrows).unwrap().0;
        let r = must(combat::cast(a, skill, target, 90));
        assert_eq!(
            r.settled.data["cast_seen"],
            true,
            "{skill}: {}",
            r.to_json()
        );
        rest(a);
        used.push((skill, before - stack(a, arrows).unwrap().0));
    }
    used
}

#[test]
fn a_bow_skill_uses_one_arrow() {
    let Some(server) = start() else { return };
    let (mut a, arrows) = archer(&server, "Archer", 100);
    let used = skills(&mut a, arrows);
    // junk bow, aimed shot, silent shot, arrow rain, auto shot
    assert_eq!(used.len(), 5, "{used:?}");
    assert!(used.iter().all(|(_, n)| *n == 1), "{used:?}");
    // a skill that needs no bullet
    let me = a.obj_id;
    let before = stack(&a, arrows);
    let walker = must(a.define("SI_ACR_SUP_FASTWALKER"));
    let r = must(combat::cast(&mut a, walker, me, 60));
    assert_eq!(r.settled.data["cast_seen"], true, "{}", r.to_json());
    assert_eq!(stack(&a, arrows), before);
}

#[test]
fn the_next_stack_of_arrows_is_put_on() {
    let Some(server) = start() else { return };
    let mut w = must(Actor::spawn(&server, "Witness"));
    let (mut a, first) = archer(&server, "Archer", 2);
    let arrow = must(a.define(ARROW));
    let pack = a.host().data().item(arrow).unwrap().pack_max;
    // a full stack, so the last one is not added to it
    let mut more = [give(&mut a, arrow, pack), give(&mut a, arrow, 30)];
    // the first in the bag, by storage id (`GetAtItemId`)
    more.sort_unstable();
    let [second, third] = more;
    let full = stack(&a, second).unwrap().0;
    let rest_of_it = stack(&a, third);
    assert!(shoot(&mut a, &mut w, 0));
    assert_eq!(stack(&a, first), Some((1, true)));
    assert_eq!(stack(&a, second), Some((full, false)));
    rest(&mut a);
    assert!(shoot(&mut a, &mut w, 0));
    assert_eq!(stack(&a, first), None);
    assert_eq!(stack(&a, second), Some((full, true)));
    // the others see it put on
    let (me, id) = (a.obj_id, second);
    let on = |m: &Msg| matches!(m, Msg::DoEquipNtf(d) if d.equip && d.obj_id == id);
    must(w.drain());
    assert!(w.log.iter().any(|e| e.obj_id == me && on(&e.msg)));
    rest(&mut a);
    assert!(shoot(&mut a, &mut w, 0));
    assert_eq!(stack(&a, second), Some((full - 1, true)));
    assert_eq!(stack(&a, third), rest_of_it);
}

#[test]
fn the_last_arrow_leaves_the_slot_empty() {
    let Some(server) = start() else { return };
    let mut w = must(Actor::spawn(&server, "Witness"));
    let (mut a, last) = archer(&server, "Archer", 1);
    assert!(shoot(&mut a, &mut w, 0));
    assert_eq!(stack(&a, last), None);
    rest(&mut a);
    assert!(items::find(&a, ARROW, None).is_err());
    assert!(!shoot(&mut a, &mut w, 0), "a shot without an arrow");
}

#[test]
fn no_arrows_poster_keeps_the_arrows() {
    let Some(server) = start_with(&[("features.no_arrows_poster", true.into())]) else {
        return;
    };
    let mut w = must(Actor::spawn(&server, "Witness"));
    let (mut a, arrows) = archer(&server, "Archer", 100);
    for _ in 0..3 {
        assert!(shoot(&mut a, &mut w, 0));
        rest(&mut a);
    }
    assert_eq!(stack(&a, arrows), Some((100, true)));
    let used = skills(&mut a, arrows);
    assert_eq!(used.len(), 5, "{used:?}");
    assert!(used.iter().all(|(_, n)| *n == 0), "{used:?}");
}

/// The bag as the web client keeps it from the messages it gets (`web/src/features/inventory`: `applyCreateItem`,
/// `applyUpdateItem` and `applyEquip` in `state.ts`, on the slots of `container.ts`).
struct ClientBag {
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
    fn of(a: &Actor<'_>) -> ClientBag {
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
            if self.index[worn] == id as i32 {
                self.take_off(worn);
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

    /// Into the first free slot of the bag; a full one changes nothing.
    fn take_off(&mut self, worn: usize) {
        let id = self.index[worn] as usize;
        let mut slots = 0..self.size();
        let free = slots.find(|s| self.items[self.index[*s] as usize].is_none());
        let Some(slot) = free else { return };
        self.obj_index[self.index[slot] as usize] = -1;
        self.index[worn] = -1;
        self.index[slot] = id as i32;
        self.obj_index[id] = slot as i32;
    }

    /// `(slot, item, count)` of the bag.
    fn bag(&self) -> Vec<(u32, u32, i32)> {
        let slots = self.index[..self.size()].iter().enumerate();
        let shown = slots.filter_map(|(slot, id)| {
            let (item, num) = self.items[*id as usize]?;
            Some((slot as u32, item, num))
        });
        shown.collect()
    }
}

/// The client's bag and the server's are the same, slot by slot.
fn same_bag(a: &mut Actor<'_>) {
    must(a.drain());
    let items = must(a.inventory()).items.into_iter();
    // `obj_id` of this list is the slot
    let mut server: Vec<_> = items.map(|i| (i.obj_id, i.item_id, i.num)).collect();
    server.sort_unstable();
    assert_eq!(ClientBag::of(a).bag(), server, "client, server");
}

/// What `who` is told of the arrows of `a` since `from`: `(storage id, count)` or `(storage id, on, off)`.
fn told(who: &Actor<'_>, a: &Actor<'_>, from: usize) -> Vec<String> {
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

/// Uses up the only worn arrow; the bag has another stack or not, a free slot or not.
fn runs_out(more: bool, full: bool) {
    let Some(server) = start() else { return };
    let mut w = must(Actor::spawn(&server, "Witness"));
    let (mut a, last) = archer(&server, "Archer", 1);
    let bow = must(a.define("II_WEA_BOW_BOW15"));
    let next = more.then(|| {
        let arrow = must(a.define(ARROW));
        give(&mut a, arrow, 30)
    });
    if full {
        let free = |a: &Actor<'_>| {
            let bag = ClientBag::of(a);
            bag.size() - bag.bag().len()
        };
        for _ in 0..free(&a) {
            give(&mut a, bow, 1);
        }
        assert_eq!(free(&a), 0);
    }
    same_bag(&mut a);
    let target = monster(&mut a);
    must(w.drain());
    let (mark, seen) = (a.log.len(), w.log.len());
    assert!(shoot_at(&mut a, &mut w, target, 0));
    let mut told_all = vec![format!("{last} off")];
    told_all.extend(next.map(|n| format!("{n} on")));
    assert_eq!(told(&w, &a, seen), told_all, "the others");
    told_all.insert(1, format!("{last} = 0"));
    assert_eq!(told(&a, &a, mark), told_all, "the archer");
    assert_eq!(stack(&a, last), None);
    if let Some(next) = next {
        assert_eq!(stack(&a, next), Some((30, true)));
    }
    same_bag(&mut a);
    rest(&mut a);
    // new items go into the same slots; looked at one by one, as two of a kind would hide swapped slots
    let room = usize::from(more) + 2 * usize::from(!full);
    for _ in 0..room.min(2) {
        give(&mut a, bow, 1);
        same_bag(&mut a);
    }
    // without an arrow when it leaves the bow
    assert_eq!(landed(&a, target, mark), more);
}

#[test]
fn it_runs_out_with_another_stack() {
    runs_out(true, false);
}

#[test]
fn it_runs_out_without_another_stack() {
    runs_out(false, false);
}

#[test]
fn it_runs_out_with_a_full_bag() {
    runs_out(true, true);
}

#[test]
fn it_runs_out_with_a_full_bag_and_no_other_stack() {
    runs_out(false, true);
}

#[test]
fn a_bow_skill_hits_with_the_last_arrow() {
    let Some(server) = start() else { return };
    let (mut a, last) = archer(&server, "Archer", 1);
    let (target, mark) = (monster(&mut a), a.log.len());
    must(gm::line(&mut a, "/heal"));
    must(combat::use_skill(&mut a, "SI_ACR_BOW_JUNKBOW", target));
    assert_eq!(stack(&a, last), None);
    assert!(landed(&a, target, mark));
}

/// Asks for two shots, the second `later` ticks after the first; how many started.
fn two_shots(a: &mut Actor<'_>, w: &mut Actor<'_>, later: u32) -> usize {
    let (one, two) = (monster(a), monster(a));
    must(w.drain());
    let seen = w.log.len();
    ask(a, one, 0);
    must(a.wait_ticks(later));
    ask(a, two, 0);
    let mut most = 0;
    for _ in 0..2 * REST {
        must(a.tick());
        most = shots(a, w, seen);
    }
    most
}

#[test]
fn a_shot_that_waits_uses_its_arrow_when_it_starts() {
    let Some(server) = start() else { return };
    let mut w = must(Actor::spawn(&server, "Witness"));
    let (mut a, arrows) = archer(&server, "Archer", 100);
    for (later, left) in [(3, 98), (0, 96)] {
        assert_eq!(two_shots(&mut a, &mut w, later), 2, "{later} ticks later");
        assert_eq!(stack(&a, arrows), Some((left, true)), "{later} ticks later");
    }
}

#[test]
fn one_arrow_is_one_shot() {
    let Some(server) = start() else { return };
    let mut w = must(Actor::spawn(&server, "Witness"));
    let (mut a, last) = archer(&server, "Archer", 1);
    assert_eq!(two_shots(&mut a, &mut w, 0), 1);
    assert_eq!(stack(&a, last), None);
    same_bag(&mut a);
}

#[test]
fn a_stack_in_a_trade_is_passed_over() {
    let Some(server) = start() else { return };
    let mut w = must(Actor::spawn(&server, "Witness"));
    let (mut a, _) = archer(&server, "Archer", 1);
    let arrow = must(a.define(ARROW));
    let pack = a.host().data().item(arrow).unwrap().pack_max;
    let mut more = [give(&mut a, arrow, pack), give(&mut a, arrow, 30)];
    more.sort_unstable();
    let [offered, free] = more;
    let (me, other, target) = (a.obj_id, w.obj_id, monster(&mut a));
    must(trade::request(&mut a, other));
    must(trade::accept(&mut w, me));
    must(trade::put(&mut a, 0, offered, 5));
    assert!(shoot_at(&mut a, &mut w, target, 0));
    assert!(!stack(&a, offered).unwrap().1);
    assert!(stack(&a, free).unwrap().1);
}
