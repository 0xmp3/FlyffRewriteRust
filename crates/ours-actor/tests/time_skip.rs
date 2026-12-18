//! The time skip (`Actor::skip`, `TestServer::skip`): the tick counter jumps, every deadline on the tick clock fires
//! at its next check. A timed buff ends, a killed monster of the world's own spawns comes back, both without waiting
//! the time out. VS19 data; run with BOTH `FLYFF_RESOURCE_VS19` and `FLYFF_RESOURCE` set.

#![allow(clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

use crate::common;

use common::must;
use flyff_game::admin::{AdminQuery, AdminQueryResult};
use ours_actor::Actor;
use ours_actor::systems::{combat, gm};
use std::time::Instant;

fn alive(a: &mut Actor<'_>) -> u32 {
    match must(a.query(AdminQuery::Census(flyff_common::WorldId(1)))) {
        AdminQueryResult::Census(c) => c.alive,
        other => panic!("census: {other:?}"),
    }
}

#[test]
fn skip_ends_buffs_fast_forward_respawns() {
    // `/AroundBuff` is a repack GM tool (`features.around_buff`, off on the clean base): on for this test only
    let Some(server) = common::start_with(&[("features.around_buff", toml::Value::Boolean(true))])
    else {
        return;
    };
    let mut a = must(Actor::spawn(&server, "ActSkip"));

    // skill buffs (GM /AroundBuff casts the GM buff set on the players around): deadlines on the tick clock
    must(gm::line(&mut a, "/AroundBuff"));
    must(a.wait_ticks(20));
    let buffs = must(a.detail()).buffs;
    assert!(!buffs.is_empty(), "no buffs from /AroundBuff");
    let longest = buffs.iter().map(|b| b.remaining_ms).max().unwrap();
    eprintln!("{} buffs, the longest {} s", buffs.len(), longest / 1000);
    // half the time: still on
    must(a.skip(u64::from(longest) * 15 / 2000));
    must(a.wait_ticks(20));
    assert!(
        !must(a.detail()).buffs.is_empty(),
        "the buffs ended halfway"
    );
    let t = Instant::now();
    must(a.skip(u64::from(longest) * 15 / 1000));
    must(a.wait_ticks(20)); // the next 16-tick buff pass
    eprintln!("skipped {} game s in {:.2?}", longest / 1000, t.elapsed());
    let left = must(a.detail()).buffs;
    assert!(left.is_empty(), "buffs outlived the skip: {left:?}");

    // a monster of the world's own spawns: killed, then back after a skip
    let field = must(a.find("Aibatt"))
        .into_iter()
        .find(|h| h.world == 1)
        .unwrap();
    must(gm::line(
        &mut a,
        &format!("/teleport 1 {} {}", field.x, field.z),
    ));
    must(gm::line(&mut a, "/ok"));
    let n = alive(&mut a);
    must(combat::kill(&mut a, field.obj_id));
    assert_eq!(alive(&mut a), n - 1, "the kill did not count");
    // a skip does not respawn it: the respawner counts passes (once a second, as retail's CRespawner)
    must(a.skip(15 * 60 * 10));
    assert_eq!(
        alive(&mut a),
        n - 1,
        "a skip respawned it (the respawner is a counter)"
    );
    // real passes do: fast-forward in one bulk step until it is back (at most ten game minutes)
    let t = Instant::now();
    let mut secs = 0;
    while alive(&mut a) < n {
        assert!(secs < 600, "no respawn after ten game minutes");
        must(a.fast_forward(15 * 10));
        secs += 10;
    }
    eprintln!(
        "respawned within {secs} game s, fast-forwarded in {:.2?}",
        t.elapsed()
    );
}
