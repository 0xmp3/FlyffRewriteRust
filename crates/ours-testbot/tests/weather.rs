//! The weather source (`ours-weather`, `flyff-game/src/world/ours_weather.rs`, `flyff-server/src/ours/weather.rs`)
//! through the real server: off (`[weather] mode` missing = "game") upstream's weather and no forcing; on ("ours") a
//! forced weather reaches the players in world through upstream's messages, a joining player gets its season, and
//! `GET /api/ours/weather` shows it.

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use flyff_proto::pb;
use ours_testbot::{Bot, get_json, put_json};
use ours_testkit::{TestServer, TestServerOptions, require_resource};
use serde_json::json;

fn weather_doc(s: &TestServer) -> serde_json::Value {
    let (status, doc) = get_json(s.addr(), "/api/ours/weather").unwrap();
    assert_eq!(status, 200, "{doc}");
    doc
}

fn force(s: &TestServer, weather: &str) -> (u16, serde_json::Value) {
    let addr = s.addr();
    let body = json!({"body": {"weather": weather}});
    s.stepping(600, || {
        put_json(addr, "/admin/api/ours/weather", &body).unwrap()
    })
}

/// The seasons of `EnvironmentAll` and the effects of `Environment` the bot received from message `from` on.
fn environment(bot: &Bot, from: usize) -> (Vec<i32>, Vec<bool>) {
    let mut seasons = Vec::new();
    let mut effects = Vec::new();
    for m in &bot.received[from..] {
        match &m.msg {
            Some(pb::server_msg::Msg::EnvironmentAll(e)) => seasons.push(e.season),
            Some(pb::server_msg::Msg::Environment(e)) => effects.push(e.effect),
            _ => {}
        }
    }
    (seasons, effects)
}

/// What the game's client draws after these messages: its rule (`weatherSim.ts` `WeatherController`, the original's
/// `OnEnvironmentEffect`): `EnvironmentAll` only stores the season; `Environment{on}` sets the kind of the season held,
/// `Environment{off}` clears the kind only if it is the season's kind. 0 none, 1 rain, 2 snow.
fn client_kind(bot: &Bot) -> u8 {
    let kind_of = |season: i32| match season {
        2 => 1,
        1 | 3 | 4 => 2,
        _ => 0,
    };
    let (mut season, mut kind) = (0, 0);
    for m in &bot.received {
        match &m.msg {
            Some(pb::server_msg::Msg::EnvironmentAll(e)) => season = e.season,
            Some(pb::server_msg::Msg::Environment(e)) => {
                if e.effect {
                    kind = kind_of(season);
                } else if kind_of(season) == kind {
                    kind = 0;
                }
            }
            _ => {}
        }
    }
    kind
}

#[test]
fn off_by_default_upstream_weather_and_no_forcing() {
    let fake = tempfile::tempdir().unwrap();
    std::fs::write(fake.path().join("Masquerade.prj"), b"").unwrap();
    let s = TestServer::start(TestServerOptions {
        resource: Some(fake.path().to_path_buf()),
        load_data: false,
        ..Default::default()
    })
    .unwrap();
    let doc = weather_doc(&s);
    assert_eq!(doc["mode"], "game", "{doc}");
    let (status, v) = force(&s, "storm");
    assert_eq!(status, 400, "forcing needs our mode: {v}");
    assert_eq!(weather_doc(&s)["weather"], "clear");
    assert_eq!(s.shutdown(), 0);
}

#[test]
fn our_mode_announces_a_forced_storm_and_clear_to_players() {
    let resource = require_resource!();
    let s = TestServer::start(TestServerOptions {
        resource: Some(resource),
        home_files: vec![(
            "ours.toml".to_owned(),
            "[weather]\nmode = \"ours\"\n".to_owned(),
        )],
        ..Default::default()
    })
    .unwrap();
    assert_eq!(weather_doc(&s)["mode"], "ours");

    let mut bot = Bot::connect(&s, "wxbot1").unwrap();
    let slot = bot.create_character(&s, 0, "Wxbotone").unwrap();
    bot.enter_world(&s, &slot).unwrap();
    let (seasons, effects) = environment(&bot, 0);
    assert_eq!(
        (seasons.as_slice(), effects.as_slice()),
        (&[0][..], &[false][..]),
        "a clear start"
    );

    // a storm: forced on the game thread (recorded admin input) and announced in the same tick
    let mark = bot.received.len();
    let (status, v) = force(&s, "storm");
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["weather"], "storm");
    assert_eq!(weather_doc(&s)["weather"], "storm");
    bot.wait_until(&s, 60, "the game's client rains", |b| client_kind(b) == 1)
        .unwrap();
    bot.wait_until(&s, 60, "the storm announced", |b| {
        let (se, ef) = environment(b, mark);
        se.contains(&2) && ef.contains(&true)
    })
    .unwrap();

    // a player joining in the storm gets its season at once
    let mut late = Bot::connect(&s, "wxbot2").unwrap();
    let slot2 = late.create_character(&s, 0, "Wxbottwo").unwrap();
    late.enter_world(&s, &slot2).unwrap();
    let (seasons, effects) = environment(&late, 0);
    assert_eq!(
        (seasons.first(), effects.first()),
        (Some(&2), Some(&true)),
        "join in the storm"
    );

    // clear again
    let mark = bot.received.len();
    let (status, _) = force(&s, "clear");
    assert_eq!(status, 200);
    bot.wait_until(&s, 60, "clear announced", |b| {
        environment(b, mark).1.contains(&false)
    })
    .unwrap();
    assert_eq!(environment(&bot, mark).0, vec![0]);
    // the game's client stops raining (the user, 2026-12-15: splashes went on after /sr when the season went out first)
    assert_eq!(
        client_kind(&bot),
        0,
        "the rain stopped on the game's client"
    );
    late.wait_until(&s, 60, "the late joiner's client stops raining", |b| {
        client_kind(b) == 0
    })
    .unwrap();
    assert_eq!(s.shutdown(), 0);
}
