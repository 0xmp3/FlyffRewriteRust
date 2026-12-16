//! The movement module: walk (click-to-move), follow another actor, a jump seen by an observer. VS19 data; run with
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

mod common;

use common::{must, start};
use ours_actor::Actor;
use ours_actor::systems::movement;

#[test]
fn walk_follow_and_jump() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActWalk"));
    let mut b = must(Actor::spawn(&server, "ActSeen"));
    let from = must(movement::position(&mut a));

    // walk 12 units east: the server's copy walks it out, no client sim
    let r = must(movement::walk_to(&mut a, from[0] + 12.0, from[2]));
    let ((x0, _), (x1, _)) = r.diff.moved.unwrap();
    assert!(
        (x1 - x0 - 12.0).abs() < 0.6,
        "walked {} not 12: {}",
        x1 - x0,
        r.to_json()
    );
    eprintln!("walk 12: {} ticks", r.settled.ticks);

    // b follows a (both start at the same spawn point, now 12 apart)
    let r = must(movement::follow(&mut b, a.obj_id, 1.0));
    eprintln!("follow: {} ticks, {}", r.settled.ticks, r.settled.data);
    let (pa, pb) = (
        must(movement::position(&mut a)),
        must(movement::position(&mut b)),
    );
    assert!(
        (pa[0] - pb[0]).hypot(pa[2] - pb[2]) <= 2.0,
        "b not at a: {pa:?} {pb:?}"
    );

    // a jumps; b sees it
    let r = must(movement::jump(&mut a, &mut b));
    assert!(r.settled.done(), "{}", r.to_json());
}
