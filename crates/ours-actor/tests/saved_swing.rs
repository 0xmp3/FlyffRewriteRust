//! A character that leaves in the middle of a melee swing can walk and fight after the next login (B175).
//!
//! The save keeps the action state (`characters.act_state`), a swing under way included. No motion runs after a login, so
//! the swing never ended, and a character in a swing takes no walk and no other swing. The login now drops it.
//!
//! Retail saves and loads the state too (`_Database/DbManagerSave.cpp:52`, `DbManagerFun.cpp:1066`), but its login then
//! clears it: `CDPDatabaseClient::OnJoin` calls `ClearState` (`WORLDSERVER/DPDatabaseClient.cpp:855`), which resets every
//! action state (`_AIInterface/Action.cpp:147`), not only a swing.
//!
//! The leave is the actor's immediate one, as after a kick. Not covered: the browser client, a server crash, the second to
//! fourth swing of a combo, the other action states (a saved shot, spell or resurrection still holds a character).
//!
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set: `cargo nextest run --cargo-profile fasttest -p ours-actor
//! -E 'test(/^saved_swing::/)'`.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common;

use common::{must, start};
use flyff_proto::pb;
use flyff_proto::pb::client_envelope::Msg as ClientMsg;
use flyff_proto::pb::server_msg::Msg;
use flyff_sim::types::{OBJMSG_ATK1, OBJSTA_ATK_ALL};
use ours_actor::systems::{combat, gm, movement};
use ours_actor::{Actor, Host};
use ours_testkit::TestServer;

/// Asks for one melee swing at `target`.
fn ask_swing(a: &mut Actor<'_>, target: u32) {
    must(a.send(ClientMsg::MeleeAttackReq(pb::MeleeAttackReq {
        atk_msg: OBJMSG_ATK1,
        target,
        param2: 0,
        param3: 0,
    })));
}

/// One swing at a new monster beside the actor, until it was resolved, hit or miss.
fn swing(a: &mut Actor<'_>) {
    let target = must(combat::spawn(a, "MI_AIBATT1", 1, false)).0[0];
    let mark = a.log.len();
    ask_swing(a, target);
    let me = a.obj_id;
    let landed = |e: &ours_actor::Event| {
        e.obj_id == target && matches!(&e.msg, Msg::Damage(d) if d.attacker == me)
    };
    for _ in 0..60 {
        must(a.tick());
        if a.log[mark..].iter().any(landed) {
            return;
        }
    }
    panic!("the swing never landed");
}

/// The action state in the database.
fn saved_state(server: &TestServer, a: &Actor<'_>) -> u32 {
    let (account, character) = (a.account, a.character);
    let load = move |c: &_| flyff_db::queries::load_character(c, account, character);
    server.persist().read_blocking(load).unwrap().row.act_state
}

/// A character that has left 4 ticks into a swing, back in the world.
fn back<'a>(server: &'a TestServer, name: &str) -> Actor<'a> {
    let mut a = must(Actor::spawn(server, name));
    must(gm::line(&mut a, "/ud"));
    // after a hit, so that the swing is no first one
    swing(&mut a);
    must(a.wait_ticks(30));
    let next = must(combat::spawn(&mut a, "MI_AIBATT1", 1, false)).0[0];
    ask_swing(&mut a, next);
    must(a.wait_ticks(4));
    must(a.leave());
    let state = saved_state(server, &a);
    assert_ne!(
        state & OBJSTA_ATK_ALL,
        0,
        "not saved in a swing: {state:#x}"
    );
    drop(a);
    let a = must(Actor::spawn(server, name));
    assert!(a.rejoined);
    a
}

#[test]
fn a_character_that_left_in_a_swing_walks_and_fights_again() {
    let Some(server) = start() else { return };
    let mut a = back(&server, "Swinger");
    let [x, _, z] = must(movement::position(&mut a));
    must(movement::walk_to(&mut a, x + 5.0, z));
    swing(&mut a);
    must(a.leave());
    // and without a step before it
    let mut b = back(&server, "Standing");
    swing(&mut b);
}
