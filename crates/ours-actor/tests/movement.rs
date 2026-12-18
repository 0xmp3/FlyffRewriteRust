//! The movement module: walk (click-to-move), follow another actor, a jump seen by an observer. VS19 data; run with
//! BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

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
    assert_eq!(
        r.settled.outcome,
        ours_actor::Outcome::Done("arrived".into())
    );
    // the server's rule: range 1 + 0.8 x (0.633 + 0.633) = 2.013 (both scale 1); a walker stops within one step
    // (~0.4 m a tick) inside it
    let d = r.settled.data["distance"].as_f64().unwrap();
    assert!(
        (1.5..2.02).contains(&d),
        "stopped at {d}, not just inside 2.013"
    );

    // the same target again while following it: upstream sends nothing (duplicate), still arrived
    let r = must(movement::follow(&mut b, a.obj_id, 1.0));
    assert!(
        r.settled.data["distance"].as_f64().unwrap() < 2.02,
        "{}",
        r.to_json()
    );

    // a long walk (60 m+): the budget holds at walking speed; 70 m takes a out of b's view
    let r = must(movement::walk_to(&mut a, from[0] + 12.0, from[2] + 70.0));
    eprintln!("walk 70: {} ticks", r.settled.ticks);
    // b still follows a (a retail follow keeps tracking; it trailed a until a left its view), so the same follow
    // again is a duplicate upstream drops: b does not move, and the verb says so instead of "stopped near"
    let e = movement::follow(&mut b, a.obj_id, 1.0).unwrap_err();
    assert!(e.why.contains("Idle"), "{e}");
    // a walk clears b's follow; a fresh follow of a target out of view at the start: its scale is learnt on the
    // way, the server's rule applies
    let pb = must(movement::position(&mut b));
    must(movement::walk_to(&mut b, pb[0] + 2.0, pb[2]));
    let r = must(movement::follow(&mut b, a.obj_id, 1.0));
    eprintln!("far follow: {} ticks, {}", r.settled.ticks, r.settled.data);
    assert_eq!(
        r.settled.outcome,
        ours_actor::Outcome::Done("arrived".into()),
        "{}",
        r.to_json()
    );

    // a jumps; b sees it
    let r = must(movement::jump(&mut a, &mut b));
    assert!(r.settled.done(), "{}", r.to_json());
}
