//! Tests: finished sets, and the bots that start above level 60 (#214), with VS19's data. There are no sets yet.

#![allow(clippy::unwrap_used, clippy::panic)]

use crate::common::{start, start_with};
use flyff_common::defs::define::OT_MOVER;
use flyff_common::rt::reply_pair;
use flyff_data::worlds::RespawnDef;
use flyff_game::GameInput;
use flyff_game::input::{AdminActor, AdminCmd, AdminOutput};
use flyff_rules::names::NameLimits;
use ours_bots::body::Parts;
use ours_bots::brain::Shared;
use ours_bots::host::config::Config;
use ours_bots::host::{BotHost, Brains, NewBrain, Stand};
use ours_bots::roster::levels::level_between;
use ours_bots::roster::store::Store;
use ours_bots::types::BotIndex;
use ours_bots::world::grounds::{Grounds, SpawnRates};
use ours_bots::world::path::Maps;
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

/// Madrigal with a single hunting ground, for monsters of level 63, that holds one bot.
fn one_ground(s: &TestServer) -> Shared {
    let maps = Maps::new(s.handle().derived().collision.clone(), &s.handle().data());
    for count in 1..100 {
        let mut data = (*s.handle().data()).clone();
        let is = |l: &RespawnDef| {
            let level = data.mover(l.index).map(|m| m.level);
            l.obj_type == OT_MOVER && level == Some(63)
        };
        let folder = &data.worlds.folders["wdmadrigal"];
        let mut line = folder.respawns.iter().find(|l| is(l)).unwrap().clone();
        line.max_count = count;
        data.worlds.folders.get_mut("wdmadrigal").unwrap().respawns = vec![line];
        let grounds = Grounds::build(&data, &maps, SpawnRates::default());
        let here = grounds.list().iter().filter(|g| g.area.world.0 == 1);
        if here.map(|g| g.room).collect::<Vec<_>>() == [1] {
            return Shared::new(Arc::new(data), maps, grounds);
        }
    }
    panic!("no count gives a ground for one");
}

/// The only place is for the only bot that can play: the one of level 60, though two of level 61 and 63 are asked before it.
#[test]
fn bots_that_stay_away_take_nobodys_ground() {
    let quiet = [("events.respawn", toml::Value::from(0))];
    let Some(s) = start_with(&quiet) else { return };
    let levels = [59, 61, 63, 60];
    let of = |i| level_between(BotIndex(i), 59, 63);
    assert_eq!([0, 1, 2, 3].map(of), levels);
    let shared = Arc::new(one_ground(&s));
    let config = Config {
        on: true,
        count: 4,
        active_radius: 0.0,
        level_lowest: 59,
        level_spread: 63,
        ..Config::default()
    };
    let brains = Brains {
        new: Arc::new(|_| Box::new(Stand)),
        shared: Some(Arc::new(move || Some(Arc::clone(&shared)))),
    };
    let parts = Parts::of(&s, None);
    let limits = NameLimits::default();
    let host = BotHost::start(parts, limits, s.home(), &config, brains, Box::new(|| {})).unwrap();
    let mut ticks = 0;
    while online(&s) != [60] {
        ticks += 1;
        assert!(ticks < 3000, "it has no home");
    }
    for _ in 0..100 {
        assert_eq!(online(&s), [60]);
    }
    host.stop();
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
