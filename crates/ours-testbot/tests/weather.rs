//! The weather source (`ours-weather`, `flyff-game/src/world/ours_weather.rs`, `flyff-server/src/ours/weather.rs`)
//! through the real server: off (`[weather] mode` missing = "game") upstream's weather and no forcing; on ("ours") a
//! forced weather starts and stops on the GAME'S CLIENT as it really reads upstream's messages (see [`ClientModel`]),
//! for a player in world and one joining later, and `GET /api/ours/weather` shows it.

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

/// The game's client as it really reads these messages (`web/src/render/sky/weatherSim.ts` `WeatherController`, the original's
/// `OnEnvironmentEffect`): the message handlers only write a store; once per frame the controller reads the store's latest season
/// and effect and applies a changed season FIRST, then a changed effect: `on` sets the kind of the season held, `off` clears
/// the kind only if it is the season's kind. A first test replayed the messages one by one and passed while the real client kept
/// raining (the user, 2026-12-15): the messages of one server tick land in one frame. So [`ClientModel::frame`] takes every
/// message since the last frame at once, the worst case. Kinds: 0 none, 1 rain, 2 snow.
#[derive(Clone)]
struct ClientModel {
    next: usize,
    store: (i32, bool),
    seen: (i32, bool),
    season: i32,
    kind: u8,
}

impl ClientModel {
    fn new() -> ClientModel {
        ClientModel {
            next: 0,
            store: (0, false),
            seen: (0, false),
            season: 0,
            kind: 0,
        }
    }

    fn kind_of(season: i32) -> u8 {
        match season {
            2 => 1,
            1 | 3 | 4 => 2,
            _ => 0,
        }
    }

    /// One client frame after everything the bot has received since the last one; returns the kind drawn.
    fn frame(&mut self, bot: &Bot) -> u8 {
        for m in &bot.received[self.next..] {
            match &m.msg {
                Some(pb::server_msg::Msg::EnvironmentAll(e)) => self.store.0 = e.season,
                Some(pb::server_msg::Msg::Environment(e)) => self.store.1 = e.effect,
                _ => {}
            }
        }
        self.next = bot.received.len();
        let (season, effect) = self.store;
        if season != self.seen.0 {
            self.seen.0 = season;
            self.season = season;
        }
        if effect != self.seen.1 {
            self.seen.1 = effect;
            let k = Self::kind_of(self.season);
            if effect {
                self.kind = k;
            } else if k == self.kind {
                self.kind = 0;
            }
        }
        self.kind
    }
}

/// Waits until the bot's model client draws `kind`; each poll is one model frame over everything received since the model's last
/// frame (the worst case: all in one frame).
fn wait_kind(bot: &mut Bot, model: &mut ClientModel, s: &TestServer, kind: u8, what: &str) {
    let start = model.clone();
    let r = bot.wait_until(s, 60, what, |b| start.clone().frame(b) == kind);
    let drawn = model.frame(bot);
    r.unwrap_or_else(|e| panic!("{what}: the game's client draws {drawn} ({e:?})"));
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
    let mut client = ClientModel::new();
    assert_eq!(client.frame(&bot), 0, "a clear start");

    // a storm: forced on the game thread (recorded admin input) and announced in the same tick
    let (status, v) = force(&s, "storm");
    assert_eq!(status, 200, "{v}");
    assert_eq!(v["weather"], "storm");
    assert_eq!(weather_doc(&s)["weather"], "storm");
    wait_kind(&mut bot, &mut client, &s, 1, "the storm rains");

    // clear: the rain stops on the game's client (the user, 2026-12-15: splashes went on after /sr, twice)
    let (status, _) = force(&s, "clear");
    assert_eq!(status, 200);
    wait_kind(&mut bot, &mut client, &s, 0, "clear stops the rain");

    // a player joining after the storm, then rain again: it rains for both
    let mut late = Bot::connect(&s, "wxbot2").unwrap();
    let slot2 = late.create_character(&s, 0, "Wxbottwo").unwrap();
    late.enter_world(&s, &slot2).unwrap();
    let mut late_client = ClientModel::new();
    assert_eq!(late_client.frame(&late), 0, "joins in the clear");
    let (status, _) = force(&s, "rain");
    assert_eq!(status, 200);
    wait_kind(&mut bot, &mut client, &s, 1, "rain again");
    wait_kind(
        &mut late,
        &mut late_client,
        &s,
        1,
        "rain for the late joiner",
    );

    // and clear again for both
    let (status, _) = force(&s, "clear");
    assert_eq!(status, 200);
    wait_kind(&mut bot, &mut client, &s, 0, "clear again");
    wait_kind(
        &mut late,
        &mut late_client,
        &s,
        0,
        "clear for the late joiner",
    );
    assert_eq!(s.shutdown(), 0);
}
