//! `[view] range` (`flyff-server/src/ours/view.rs`): how far around a player the server spawns movers. Off
//! ("game") the original's window; "far" / "max" one and two cells wider. Also prints what each costs a player
//! standing and moving in the doubled Aibatt field south of Flaris (`notes/pop-in.md`).

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use flyff_proto::pb;
use ours_testbot::{Bot, post_json_idem};
use ours_testkit::{TestServer, TestServerOptions};
use prost::Message;
use serde_json::json;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Instant;

/// The Aibatt field (LH metres, Madrigal).
const FIELD: [f32; 2] = [6925.0, 2995.0];

fn server(range: Option<&str>) -> Option<TestServer> {
    let resource = ours_testkit::needs_resource()?;
    let mut home_files = Vec::new();
    if let Some(r) = range {
        home_files.push(("ours.toml".to_owned(), format!("[view]\nrange = \"{r}\"\n")));
    }
    Some(
        TestServer::start(TestServerOptions {
            resource: Some(resource),
            home_files,
            ..Default::default()
        })
        .unwrap(),
    )
}

fn teleport(server: &TestServer, id_player: u32, x: f32, z: f32) {
    let addr = server.addr();
    let body = json!({"body": {"to": {"point": {"world": 1, "pos": [x, 100.0, z]}}}});
    let path = format!("/admin/api/characters/{id_player}/position");
    static N: AtomicU32 = AtomicU32::new(0);
    let key = format!("view-{}", N.fetch_add(1, Ordering::Relaxed));
    let (status, v) = server.stepping(600, || post_json_idem(addr, &path, &body, &key).unwrap());
    assert_eq!(status, 200, "teleport: {v}");
}

fn awake_monsters(server: &TestServer) -> u64 {
    fn sum(v: &serde_json::Value) -> u64 {
        match v {
            serde_json::Value::Object(m) => m
                .iter()
                .map(|(k, x)| {
                    if k == "awake" {
                        x.as_u64().unwrap_or(0)
                    } else {
                        sum(x)
                    }
                })
                .sum(),
            serde_json::Value::Array(a) => a.iter().map(sum).sum(),
            _ => 0,
        }
    }
    let addr = server.addr();
    let (status, v) = server.stepping(600, || {
        ours_testbot::get_json(addr, "/admin/api/spawns?world=1").unwrap()
    });
    assert_eq!(status, 200, "spawns: {v}");
    sum(&v)
}

fn is_spawn(m: &pb::ServerMsg) -> bool {
    matches!(
        m.msg,
        Some(pb::server_msg::Msg::SpawnNpc(_)) | Some(pb::server_msg::Msg::SpawnPlayer(_))
    )
}

/// One run: a bot enters, goes to the field, stands 10 s, then moves 8 m every half second for 10 s.
struct Run {
    spawned_on_arrival: usize,
    awake: u64,
    stand_msgs: usize,
    stand_bytes: usize,
    stand_ms: f64,
    move_msgs: usize,
    move_bytes: usize,
    move_spawns: usize,
    move_ms: f64,
}

fn window(
    bot: &mut Bot,
    server: &TestServer,
    ticks: u32,
    mut each: impl FnMut(u32),
) -> (usize, usize, usize, f64) {
    bot.poll().unwrap();
    let start = bot.received.len();
    let mut busy = 0.0;
    for t in 0..ticks {
        each(t);
        let t0 = Instant::now();
        server.step(1).unwrap();
        busy += t0.elapsed().as_secs_f64() * 1000.0;
        bot.poll().unwrap();
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    bot.poll().unwrap();
    let got = &bot.received[start..];
    let bytes = got.iter().map(Message::encoded_len).sum();
    let spawns = got.iter().filter(|m| is_spawn(m)).count();
    (got.len(), bytes, spawns, busy / f64::from(ticks))
}

fn run(range: Option<&str>) -> Option<Run> {
    let server = server(range)?;
    let mut bot = Bot::connect(&server, "viewbot").unwrap();
    let slot = bot.create_character(&server, 0, "Viewbot").unwrap();
    bot.enter_world(&server, &slot).unwrap();
    // the first respawn pass fills the field
    server.step(120).unwrap();
    bot.poll().unwrap();
    let before = bot.received.len();
    teleport(&server, slot.id_player, FIELD[0], FIELD[1]);
    server.step(60).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    bot.poll().unwrap();
    let spawned_on_arrival = bot.received[before..]
        .iter()
        .filter(|m| is_spawn(m))
        .count();
    let awake = awake_monsters(&server);
    let (stand_msgs, stand_bytes, _, stand_ms) = window(&mut bot, &server, 600, |_| {});
    let id = slot.id_player;
    let mut z = FIELD[1];
    let mut moves = Vec::new();
    for t in 0..600_u32 {
        if t % 30 == 0 {
            z -= 8.0;
            moves.push((t, z));
        }
    }
    // the teleports go through the admin API, which needs its own stepping: do them between the measured ticks
    let mut msgs = 0;
    let mut bytes = 0;
    let mut spawns = 0;
    let mut ms = 0.0;
    for (_, z) in moves {
        teleport(&server, id, FIELD[0], z);
        let (a, b, c, d) = window(&mut bot, &server, 30, |_| {});
        msgs += a;
        bytes += b;
        spawns += c;
        ms += d / 20.0;
    }
    assert!(bot.closed().is_none());
    assert_eq!(server.shutdown(), 0);
    Some(Run {
        spawned_on_arrival,
        awake,
        stand_msgs,
        stand_bytes,
        stand_ms,
        move_msgs: msgs,
        move_bytes: bytes,
        move_spawns: spawns,
        move_ms: ms,
    })
}

fn report(name: &str, r: &Run) {
    eprintln!(
        "{name:5}: arrival {} spawns, {} monsters awake | standing 10 s: {} msgs {} KiB, {:.3} ms/tick | moving 10 s (8 m / 0.5 s): {} msgs {} KiB, {} spawns, {:.3} ms/tick",
        r.spawned_on_arrival,
        r.awake,
        r.stand_msgs,
        r.stand_bytes / 1024,
        r.stand_ms,
        r.move_msgs,
        r.move_bytes / 1024,
        r.move_spawns,
        r.move_ms,
    );
}

#[test]
fn wider_ranges_spawn_more_and_cost_more() {
    let Some(game) = run(None) else {
        return; // skipped, allowed by OURS_ALLOW_SKIP (needs_resource)
    };
    let far = run(Some("far")).unwrap();
    let max = run(Some("max")).unwrap();
    report("game", &game);
    report("far", &far);
    report("max", &max);
    assert!(game.spawned_on_arrival > 0, "the field is populated");
    assert!(
        far.spawned_on_arrival > game.spawned_on_arrival,
        "far sees more than game"
    );
    assert!(
        max.spawned_on_arrival > far.spawned_on_arrival,
        "max sees more than far"
    );
}

#[test]
fn the_play_settings_page_offers_the_range() {
    let Some(s) = server(None) else { return };
    let addr = s.addr();
    let (status, doc) = ours_testbot::get_json(addr, "/admin/api/ours/play-settings").unwrap();
    assert_eq!(status, 200, "{doc}");
    let keys = doc["ours_keys"].as_array().unwrap();
    assert!(
        keys.contains(&json!({"key": "view.range", "values": ["game", "far", "max"]})),
        "{doc}"
    );
    assert_eq!(s.shutdown(), 0);
}

#[test]
fn unknown_range_is_the_game_window() {
    let Some(game) = run(None) else { return };
    let odd = run(Some("huge")).unwrap();
    assert_eq!(
        odd.spawned_on_arrival, game.spawned_on_arrival,
        "an unknown value = the original window"
    );
}
