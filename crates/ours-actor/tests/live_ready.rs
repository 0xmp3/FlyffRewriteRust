//! What the live MCP harness rests on (harness step 4, prerequisites): an actor on a host whose clock it does not
//! drive (tick accounting by `now()` deltas, a refused time skip), other objects and players named by NAME in verb
//! arguments (two actors, a party by names, accepted without naming the leader; objects by define and name), the
//! argument schema and its checks, and `world.observe`. Only the first test runs on a live-like clock; the second
//! uses the test host. VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::{must, start};
use ours_actor::systems::presets;
use ours_actor::{Actor, Host, LiveHost, Outcome, Registry};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// A clock the actor does not drive: a thread steps the test server TWO ticks at a time, every 4 ms, until
/// `stop`. One live-host wait then sees two ticks pass, so counting waits instead of ticks would be wrong twice
/// over.
fn clock(server: &ours_testkit::TestServer, stop: &AtomicBool) {
    while !stop.load(Ordering::Relaxed) {
        server.step(2).unwrap();
        std::thread::sleep(Duration::from_millis(4));
    }
}

/// Sets the flag when dropped.
struct StopOnDrop<'a>(&'a AtomicBool);

impl Drop for StopOnDrop<'_> {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

#[test]
fn an_actor_on_a_clock_it_does_not_drive() {
    let Some(server) = start() else { return };
    let live = LiveHost::new(
        server.game(),
        server.persist(),
        server.data(),
        server.telemetry(),
    );
    let stop = AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| clock(&server, &stop));
        // the clock stops when this closure ends, also by a failed assertion (else the scope waits forever)
        let _stop = StopOnDrop(&stop);
        let t0 = Instant::now();
        let mut a = must(Actor::spawn(&live, "LiveOne"));
        eprintln!("spawn on the live host: {:?}", t0.elapsed());

        // a settle that never ends by itself: it must stop after 20 TICKS of the server, not 20 waits
        let from = live.now();
        let mark = a.log.len();
        let s20 = must(a.settle(mark, 20, None, |_, _| None));
        let passed = live.now() - from;
        eprintln!(
            "settle(max 20): {:?} after {} ticks, server passed {passed}",
            s20.outcome, s20.ticks
        );
        assert_eq!(s20.outcome, Outcome::Timeout);
        assert!(
            (20..=27).contains(&passed),
            "the server passed {passed} ticks for a 20-tick settle"
        );
        assert!(
            (20..=27).contains(&s20.ticks),
            "settle counted {} ticks",
            s20.ticks
        );

        // a verb works as on the test host: a GM line and its report
        let r = must(ours_actor::systems::gm::line(&mut a, "/lv mercenary 15"));
        eprintln!("gm on live: {}", r.to_json());
        assert!(must(a.detail()).level == 15);

        // a time skip would move every player's clock: refused live
        let f = a.skip(100).unwrap_err();
        eprintln!("skip on live: {f}");
        assert!(f.why.contains("every player"), "{f}");

        must(a.leave());
    });
}

#[test]
fn two_actors_by_name_and_the_argument_schema() {
    let Some(server) = start() else { return };
    let reg = Registry::with_all();
    let mut a = must(Actor::spawn(&server, "NameLead"));
    let mut b = must(Actor::spawn(&server, "NameMate"));
    for x in [&mut a, &mut b] {
        must(presets::apply(x, "field"));
    }

    // the schema: every verb has an object schema; required arguments listed
    let invite = reg.get("party.invite").unwrap();
    let schema = invite.schema();
    eprintln!("party.invite schema: {schema}");
    assert_eq!(schema["required"], json!(["character"]));
    for v in reg.verbs() {
        assert_eq!(v.schema()["type"], "object", "{}", v.name);
    }
    // checks: a missing, an unknown and a mistyped argument fail naming what the verb takes
    for (args, want) in [
        (
            json!({}),
            "argument character is missing; it takes: character",
        ),
        (
            json!({"character": "NameMate", "who": 1}),
            "unknown argument who",
        ),
        (
            json!({"character": true}),
            "argument character should be Character",
        ),
    ] {
        let f = reg.call(&mut a, "party.invite", &args).unwrap_err();
        eprintln!("refused: {}", f.why);
        assert!(f.why.contains(want), "{f}");
    }

    // a name that is nobody: the error names what is near (the other actor stands next to us)
    let f = reg
        .call(&mut a, "party.invite", &json!({"character": "Nobody"}))
        .unwrap_err();
    eprintln!("not found: {}", f.why);
    assert!(f.why.contains("no online player named \"Nobody\""), "{f}");
    assert!(
        f.why.contains("NameMate"),
        "the error does not name what is near: {f}"
    );

    // the party by names: a invites "NameMate", b accepts without naming the leader (the last invite)
    let r = must(reg.call(&mut a, "party.invite", &json!({"character": "NameMate"})));
    eprintln!("invite by name: {}", r.to_json());
    must(b.drain());
    let r = must(reg.call(&mut b, "party.accept", &json!({})));
    eprintln!("accept: {}", r.to_json());
    assert!(r.diff.value("party").is_some(), "{}", r.to_json());

    // an object by DEFINE resolves to a monster of that prop in view, nearest; a display name to the same kind;
    // a name nobody near has fails in the actor's own world (the server's Find is only the fallback)
    let aibatt = a.define("MI_AIBATT1").unwrap();
    let by_define = must(ours_actor::verbs::args::object(
        &mut a,
        "t",
        "target",
        "MI_AIBATT1",
    ));
    let seen = ours_actor::systems::world::in_view(&a);
    let hit = seen.iter().find(|(id, _)| *id == by_define).unwrap();
    eprintln!("MI_AIBATT1 -> #{by_define} {:?}", hit.1);
    assert_eq!(hit.1.prop, aibatt, "the define resolved to another prop");
    let name = hit.1.name.clone();
    let by_name = must(ours_actor::verbs::args::object(
        &mut a, "t", "target", &name,
    ));
    assert_eq!(
        seen.iter().find(|(id, _)| *id == by_name).unwrap().1.name,
        name
    );
    let f = ours_actor::verbs::args::object(&mut a, "t", "target", "Nobodyhere").unwrap_err();
    assert!(f.why.contains("in your world"), "{f}");
    // the invite was used: a second accept without a leader finds no open invite
    let f = reg.call(&mut b, "party.accept", &json!({})).unwrap_err();
    eprintln!("second accept: {}", f.why);
    assert!(f.why.contains("no party invite received"), "{f}");

    // observe: the party, the bag with storage ids, and the other actor near by
    let o = must(reg.call(&mut a, "world.observe", &json!({"near": 5})));
    let o = &o.settled.data;
    eprintln!("observe: {o}");
    assert_ne!(o["party_id"], 0);
    assert!(o["bag"].as_array().is_some_and(|b| !b.is_empty()));
    assert!(
        o["near"]
            .as_array()
            .unwrap()
            .iter()
            .any(|n| n["name"] == "NameMate" && n["kind"] == "player"),
        "{o}"
    );
}
