//! Tests: finished sets, and the bots that start above level 60 (#214), with VS19's data. There are no sets yet.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common::start;
use flyff_common::rt::reply_pair;
use flyff_game::GameInput;
use flyff_game::input::{AdminActor, AdminCmd, AdminOutput};
use flyff_rules::names::NameLimits;
use ours_bots::body::Parts;
use ours_bots::host::config::Config;
use ours_bots::host::{BotHost, NewBrain, Stand};
use ours_bots::roster::store::Store;
use ours_testkit::TestServer;
use std::sync::Arc;
use std::time::Duration;

/// The levels of everybody online. Takes a tick.
fn online(s: &TestServer) -> Vec<u32> {
    let (reply, answer) = reply_pair();
    let input = GameInput::Admin {
        cmd: AdminCmd::ListOnline { limit: None },
        actor: AdminActor::Console,
        reply,
    };
    s.handle().game_sender().send(input).unwrap();
    s.step(1).unwrap();
    std::thread::sleep(Duration::from_millis(3));
    match answer.try_recv().unwrap() {
        AdminOutput::Online(all) => all.iter().map(|e| u32::from(e.level)).collect(),
        other => panic!("{other:?}"),
    }
}

/// Two bots, for levels 60 and 61. The server gives a first job no level above 60, so the second one would log in and fail
/// again and again. It stays away, and is a new bot still.
#[test]
fn a_bot_that_is_dealt_a_level_above_its_job_stays_away() {
    let Some(s) = start() else { return };
    let config = Config {
        on: true,
        count: 2,
        active_radius: 0.0,
        level_lowest: 60,
        level_spread: 61,
        ..Config::default()
    };
    let brain: NewBrain = Arc::new(|_| Box::new(Stand));
    let parts = Parts::of(&s, None);
    let limits = NameLimits::default();
    let host = BotHost::start(parts, limits, s.home(), &config, brain, Box::new(|| {})).unwrap();
    let new = |s: &TestServer| -> Vec<bool> {
        let all = Store::peek(s.home());
        all.values().map(|r| r.new).collect()
    };
    let mut ticks = 0;
    while new(&s) != [false, true] {
        assert!(online(&s).len() <= 1);
        ticks += 1;
        assert!(ticks < 3000, "{:?}", new(&s));
    }
    // longer than a login that fails takes, and the wait after it
    for _ in 0..500 {
        assert_eq!(online(&s), [60]);
    }
    assert_eq!(new(&s), [false, true]);
    host.stop();
}
