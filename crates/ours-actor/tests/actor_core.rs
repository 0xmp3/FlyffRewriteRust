//! Step 1 of `Documents\Flyff\notes\harness-basics-plan.md`: the actor core, proven on the Mercenary job chain
//! (VS19 data, `fast_jobchange` off; the chain the removed `ours-testbot/tests/vs19_quests.rs` ran on the WebSocket
//! bot; every job chain is in `job_chains.rs` since 2026-12-17) and a tick-rate measurement with awake monsters
//! around.
//!
//! Run with BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set (the tests skip silently without VS19).

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use ours_actor::systems::{combat, gm, npc, travel};
use ours_actor::{Actor, Failure, Registry};
use ours_testkit::{TestServer, TestServerOptions, resource_vs19_from_env};
use serde_json::json;
use std::time::Instant;

/// `QS_END`: a finished quest.
const QS_END: u32 = 14;
/// `JOB_MERCENARY`.
const JOB_MERCENARY: u32 = 1;

fn start() -> Option<TestServer> {
    let Some(res) = resource_vs19_from_env() else {
        eprintln!("skipped: set FLYFF_RESOURCE_VS19 (and FLYFF_RESOURCE) to run this test");
        return None;
    };
    // the NPC dialogs of the repo (`content/npc`), as the real homes have them
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    Some(
        TestServer::start(
            TestServerOptions {
                resource: Some(res),
                ..Default::default()
            }
            .with("paths.npc_scripts_dir", npc)
            .with("features.fast_jobchange", false),
        )
        .unwrap(),
    )
}

fn must<T>(r: Result<T, Failure>) -> T {
    r.unwrap_or_else(|f| panic!("{f}"))
}

/// One quest of a chain.
struct Step {
    quest: &'static str,
    giver: &'static str,
    ender: &'static str,
    /// `(monster define, count)` to kill while it runs.
    kills: &'static [(&'static str, u32)],
    /// `(item, count)` to collect while it runs (GM-created: collecting is not under test here).
    items: &'static [(&'static str, u32)],
}

/// Mercenary (VS19 `propQuest.inc`): BFTRN at Mustang (10 Aibatts), TRN1 Mustang -> Andy (5 Twinkle Stones), TRN2
/// Andy -> Langdrong, TRN3 Langdrong -> Hyuit (the letter, 1 Babari); Hyuit's `#questEndComplete` changes the job.
const MERCENARY: &[Step] = &[
    Step {
        quest: "QUEST_VOCMER_BFTRN",
        giver: "MaFl_Mustang",
        ender: "MaFl_Mustang",
        kills: &[("MI_AIBATT1", 10)],
        items: &[],
    },
    Step {
        quest: "QUEST_VOCMER_TRN1",
        giver: "MaFl_Mustang",
        ender: "MaFl_Andy",
        kills: &[],
        items: &[("II_GEN_GEM_GEM_TWINKLESTONE", 5)],
    },
    Step {
        quest: "QUEST_VOCMER_TRN2",
        giver: "MaFl_Andy",
        ender: "MaFl_Langdrong",
        kills: &[],
        items: &[],
    },
    Step {
        quest: "QUEST_VOCMER_TRN3",
        giver: "MaFl_Langdrong",
        ender: "MaFl_Hyuit",
        kills: &[("MI_BABARI", 1)],
        items: &[],
    },
];

/// Runs a chain on `a` with the typed module calls; returns the reports' verbs in order.
fn run_chain(a: &mut Actor<'_>, chain: &[Step]) {
    for step in chain {
        let q = must(a.define(step.quest));
        let npc = travel::npc_of(&must(travel::to_npc(a, step.giver)));
        let r = must(npc::quest(a, npc, q, |s| s.is_some()));
        eprintln!(
            "{} accepted at {}: path {}, quests {:?}",
            step.quest, step.giver, r.settled.data["path"], r.diff.quests
        );
        assert!(
            r.settled.done(),
            "{}: not accepted at {}: {}",
            step.quest,
            step.giver,
            r.to_json()
        );
        for &(mover, n) in step.kills {
            let r = must(combat::hunt(a, mover, n));
            eprintln!(
                "  killed {n} {mover} with real swings: {} ({:?})",
                r.settled.data["killed"],
                r.diff.value("exp_permille")
            );
            assert!(r.settled.done(), "{}: {}", step.quest, r.to_json());
        }
        for &(item, n) in step.items {
            must(gm::line(a, &format!("/ci {item} {n}")));
        }
        let npc = travel::npc_of(&must(travel::to_npc(a, step.ender)));
        let r = must(npc::quest(a, npc, q, |s| s == Some(QS_END)));
        // the diff of the completing talk carries the quest's change to QS_END
        assert!(
            r.diff
                .quests
                .iter()
                .any(|&(id, _, after)| id == q && after == Some(QS_END)),
            "{}: not completed at {}: {}",
            step.quest,
            step.ender,
            r.to_json()
        );
        eprintln!(
            "{} completed at {}: path {}, quests {:?}, items {:?}, values {:?} (tick {})",
            step.quest,
            step.ender,
            r.settled.data["path"],
            r.diff.quests,
            r.diff.items,
            r.diff.values,
            a.now()
        );
    }
}

#[test]
fn mercenary_chain_on_the_actor() {
    let Some(server) = start() else { return };
    let t = Instant::now();
    let mut a = must(Actor::spawn(&server, "ActMer"));
    let spawned = t.elapsed();
    let first = a.now();
    must(gm::line(&mut a, "/lv vagrant 15"));
    must(gm::line(&mut a, "/ok"));
    run_chain(&mut a, MERCENARY);
    let d = must(a.detail());
    let ticks = a.now() - first;
    let wall = t.elapsed();
    eprintln!(
        "mercenary chain: job {} level {}; {ticks} ticks in {wall:.2?} (join {spawned:.2?}), server start {:.2?}",
        d.job,
        d.level,
        server.start_time()
    );
    assert_eq!(d.job, JOB_MERCENARY, "not a Mercenary after the chain");
}

/// The same verbs by name, through the registry (the door the MCP tools and the bot brain will use).
#[test]
fn verbs_by_name() {
    let Some(server) = start() else { return };
    let reg = Registry::with_all();
    let names: Vec<_> = reg.verbs().map(|v| v.name).collect();
    for v in [
        "gm.line",
        "travel.npc",
        "npc.talk",
        "npc.quest",
        "combat.kill",
        "combat.hunt",
    ] {
        assert!(names.contains(&v), "{v} not registered: {names:?}");
    }
    let mut a = must(Actor::spawn(&server, "ActVerb"));
    must(reg.call(&mut a, "gm.line", &json!({"line": "/ok"})));
    let r = must(reg.call(&mut a, "travel.npc", &json!({"npc": "MaFl_Mustang"})));
    let npc = travel::npc_of(&r);
    assert!(
        r.diff.moved.is_some(),
        "travel did not move: {}",
        r.to_json()
    );
    let r = must(reg.call(&mut a, "npc.talk", &json!({"npc": npc})));
    assert!(r.settled.done(), "no #init answer: {}", r.to_json());
    assert!(
        !r.settled.data["ops"].as_array().unwrap().is_empty(),
        "{}",
        r.to_json()
    );
    let r = must(reg.call(
        &mut a,
        "combat.hunt",
        &json!({"monster": "MI_AIBATT1", "count": 2}),
    ));
    assert_eq!(
        r.settled.data["killed"].as_array().unwrap().len(),
        2,
        "{}",
        r.to_json()
    );
    assert!(
        r.diff.value("exp_permille").is_some(),
        "no EXP from two kills: {}",
        r.to_json()
    );
    // a GM line that did not run is a failure, not "ran"
    let e = gm::line(&mut a, "/nosuchcommand").unwrap_err();
    assert!(e.why.contains("Unknown command"), "{e}");
    // a usage error, and a handler's free-text refusal (B89: these used to come back as plain lines)
    let e = gm::line(&mut a, "/shutdown").unwrap_err();
    assert!(e.why.contains("Usage: /shutdown"), "{e}");
    let e = gm::line(&mut a, "/shutdown cancel").unwrap_err();
    assert!(e.why.contains("no shutdown is running"), "{e}");
    // an unknown verb says what exists
    let e = reg.call(&mut a, "fly.moon", &json!({})).unwrap_err();
    assert!(e.why.contains("travel.npc"), "{e}");
}

/// Ticks per second: the actor alone in town (one step per tick, and one `step(300)` for the tick work without a
/// handoff per tick), then in the field with 40 aggressive Aibatts fighting the actor (undying). Measures, asserts
/// only that the busy span really was busy.
#[test]
fn tick_rate_with_awake_monsters() {
    let Some(server) = start() else { return };
    let mut a = must(Actor::spawn(&server, "ActTps"));
    must(gm::line(&mut a, "/ud"));
    let rate = |a: &mut Actor<'_>, n: u32| {
        let t = Instant::now();
        for _ in 0..n {
            must(a.tick());
        }
        f64::from(n) / t.elapsed().as_secs_f64()
    };
    let quiet = rate(&mut a, 300);
    let t = Instant::now();
    server.step(300).unwrap();
    let batched = 300.0 / t.elapsed().as_secs_f64();
    must(a.drain());
    // out of town, where the data's own Aibatts live: in town aggressive monsters chase but never swing
    let hits = must(a.find("Aibatt"));
    let field = hits
        .iter()
        .find(|h| h.world == 1)
        .unwrap_or_else(|| panic!("no Aibatt in world 1"));
    let (fx, fz) = (field.x, field.z);
    must(gm::line(&mut a, &format!("/teleport 1 {fx} {fz}")));
    // `/cn <mover> <count> <aggressive 0/1>`
    must(gm::line(&mut a, "/cn MI_AIBATT1 40 1"));
    let mark = a.log.len();
    let busy = rate(&mut a, 300);
    // monster swings (an undying actor gets no `Damage`)
    let swings = a.log[mark..]
        .iter()
        .filter(|e| e.name() == "MeleeAttackNtf")
        .count();
    let events = a.log.len() - mark;
    eprintln!(
        "ticks/s: {quiet:.0} alone (step(1) each), {batched:.0} alone (one step(300)), {busy:.0} with 40 aggressive Aibatts ({swings} swings, {events} messages to the actor in 300 ticks)"
    );
    assert!(
        swings > 0,
        "the monsters never attacked: not a busy measurement"
    );
}
