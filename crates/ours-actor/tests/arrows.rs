//! A bow shot and a bow skill use up an arrow (B182).
//!
//! Retail V15: one arrow when a shot starts, whatever its charge and whether or not it hits (`_Common/MoverSkill.cpp:3366-3373`,
//! `DoAttackRange`), and one when a skill with a `dwLinkKindBullet` starts, however often or how many it hits
//! (`MoverSkill.cpp:873-878`, `DoUseSkill`). `CMover::ArrowDown` (`_Common/Mover.cpp:8504-8549`): a used-up stack is
//! replaced by the first one of the same item in the bag. Without a worn arrow a shot does not start
//! (`MoverSkill.cpp:3325-3327`). `__NO_ARROWS_POSTER` is not in retail; the switch keeps every arrow.
//!
//! Not covered: the browser client, a shot that waits in the queue, a stack
//! that lies in a trade window, another kind of arrow in the bag (retail's data has only one).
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
use ours_actor::Actor;
use ours_actor::systems::{combat, gm, items};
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

/// Asks for a shot at a new monster: whether it started, as `witness` sees it (the server does not tell the archer).
/// Returns in the tick after the start, before the arrow lands.
fn shoot(a: &mut Actor<'_>, witness: &mut Actor<'_>, charge: u32) -> bool {
    let target = monster(a);
    must(witness.drain());
    let (me, mark, seen) = (a.obj_id, a.log.len(), witness.log.len());
    must(a.send(ClientMsg::RangeAttackReq(pb::RangeAttackReq {
        atk_msg: OBJMSG_ATK_RANGE1,
        target,
        item_id: charge,
    })));
    for _ in 0..REST {
        must(a.tick());
        must(witness.drain());
        let mut new = witness.log[seen..].iter();
        if new.any(|e| e.obj_id == me && matches!(e.msg, Msg::RangeAttackNtf(_))) {
            must(a.tick());
            let hit = |m: &Msg| matches!(m, Msg::Damage(d) if d.attacker == me);
            assert!(
                !a.log[mark..].iter().any(|e| hit(&e.msg)),
                "it landed already"
            );
            return true;
        }
    }
    false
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
