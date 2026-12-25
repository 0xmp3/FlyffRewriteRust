//! The Play settings store (`ours-settings`, `flyff_server::ours::play_settings`) through the real server: the files
//! at start, the API's checks, a change in force at the next start. Loopback requests act as the owner.

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use ours_testbot::{get_json, put_json};
use ours_testkit::{TestServer, TestServerOptions};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::path::Path;

/// A server on a fake Resource (no game data needed for the configuration).
fn server(home: Option<&Path>, files: &[(&str, &str)]) -> (TestServer, tempfile::TempDir) {
    let fake = tempfile::tempdir().unwrap();
    std::fs::write(fake.path().join("Masquerade.prj"), b"").unwrap();
    let s = TestServer::start(TestServerOptions {
        resource: Some(fake.path().to_path_buf()),
        load_data: false,
        home: home.map(Path::to_path_buf),
        home_files: files
            .iter()
            .map(|(n, t)| ((*n).to_owned(), (*t).to_owned()))
            .collect(),
        ..Default::default()
    })
    .unwrap();
    (s, fake)
}

/// The row of `key` in upstream's `GET /admin/api/config` (it asks the game thread: step while it waits).
fn row(s: &TestServer, key: &str) -> Value {
    let addr = s.addr();
    let (status, doc) = s.stepping(600, || get_json(addr, "/admin/api/config").unwrap());
    assert_eq!(status, 200, "{doc}");
    doc["keys"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == key)
        .cloned()
        .unwrap_or_else(|| panic!("no row {key}"))
}

fn put(addr: SocketAddr, body: Value) -> (u16, Value) {
    put_json(
        addr,
        "/admin/api/ours/play-settings",
        &json!({ "body": body }),
    )
    .unwrap()
}

/// The test kit's own helper (B172): on a busy PC a request can reach the server after `stepping`'s ticks are used up.
/// Here it is sent late on purpose; it must still be answered, not end in the route's 503 after 5 s.
#[test]
fn a_request_sent_after_the_ticks_are_used_up_is_answered() {
    let (s, _r) = server(None, &[]);
    let addr = s.addr();
    let (status, doc) = s.stepping(10, || {
        std::thread::sleep(std::time::Duration::from_millis(500));
        get_json(addr, "/admin/api/config").unwrap()
    });
    assert_eq!(status, 200, "{doc}");
    assert_eq!(s.shutdown(), 0);
}

#[test]
fn without_settings_the_server_is_upstream_as_is() {
    let (s, _r) = server(None, &[]);
    let r = row(&s, "features.no_quake");
    assert_eq!(r["source"], "default", "{r}");
    assert!(!s.home().join("settings.toml").exists());
    let (status, doc) = get_json(s.addr(), "/admin/api/ours/play-settings").unwrap();
    assert_eq!(status, 200, "{doc}");
    assert_eq!(doc["settings"], json!({}));
    // The test server runs in this process, so it sees this process's supervisor: none on a developer's PC, systemd
    // on a Linux CI runner (`INVOCATION_ID`). Same variables as upstream's `detect_supervisor`.
    let supervised = ["NOTIFY_SOCKET", "INVOCATION_ID", "OURS_LAUNCHER"]
        .iter()
        .any(|k| std::env::var(k).is_ok_and(|v| !v.trim().is_empty()));
    assert_eq!(
        doc["restart_available"], supervised,
        "restart offered only under a supervisor"
    );
    // The value without the page: the built-in default, retail's `false` since #53 (upstream's config route
    // reports `default: null` for it).
    assert_eq!(doc["base"]["features.no_quake"], false, "{doc}");
    assert_eq!(s.shutdown(), 0);
}

#[test]
fn settings_file_values_are_in_force_at_start() {
    let (s, _r) = server(
        None,
        &[(
            "settings.toml",
            "\"features.no_quake\" = true\n\"rates.monster_exp\" = 3.0\n",
        )],
    );
    let r = row(&s, "features.no_quake");
    assert_eq!(r["value"], true, "{r}");
    assert_eq!(r["source"], "options", "{r}");
    let r = row(&s, "rates.monster_exp");
    assert_eq!(r["value"].as_f64(), Some(3.0), "{r}");
    // Without the page it would be the built-in default (retail's `false`, #53), not the start-time override.
    let (_, doc) = get_json(s.addr(), "/admin/api/ours/play-settings").unwrap();
    assert_eq!(doc["base"]["features.no_quake"], false, "{doc}");
    assert_eq!(s.shutdown(), 0);
}

#[test]
fn a_broken_settings_file_stops_the_start_naming_it() {
    let fake = tempfile::tempdir().unwrap();
    std::fs::write(fake.path().join("Masquerade.prj"), b"").unwrap();
    let err = TestServer::start(TestServerOptions {
        resource: Some(fake.path().to_path_buf()),
        load_data: false,
        home_files: vec![(
            "settings.toml".into(),
            "[rates]\nmonster_exp = 2.0\n".into(),
        )],
        ..Default::default()
    })
    .err()
    .unwrap();
    assert!(err.to_string().contains("settings.toml"), "{err}");
}

#[test]
fn the_api_checks_before_it_writes() {
    let (s, _r) = server(None, &[]);
    let (status, doc) = put(s.addr(), json!({"set": {"features.no_such_key": true}}));
    assert!(status >= 400, "unknown key accepted: {doc}");
    let (status, doc) = put(s.addr(), json!({"set": {"rates.monster_exp": "lots"}}));
    assert!(status >= 400, "bad value accepted: {doc}");
    let (status, doc) = put(s.addr(), json!({"ours_set": {"base.check": "vs19"}}));
    assert!(status >= 400, "bad switch value accepted: {doc}");
    assert!(!s.home().join("settings.toml").exists(), "nothing written");
    assert!(!s.home().join("ours.toml").exists(), "nothing written");

    // A whole number for a float key is stored as a float.
    let (status, doc) = put(
        s.addr(),
        json!({"set": {"rates.monster_exp": 2, "features.no_quake": false},
               "ours_set": {"base.check": "off"}}),
    );
    assert_eq!(status, 200, "{doc}");
    assert_eq!(
        doc["settings"]["rates.monster_exp"].as_f64(),
        Some(2.0),
        "{doc}"
    );
    assert_eq!(doc["ours"]["base"]["check"], "off", "{doc}");
    let text = std::fs::read_to_string(s.home().join("settings.toml")).unwrap();
    assert!(text.contains("\"rates.monster_exp\" = 2.0"), "{text}");

    let (status, doc) = put(
        s.addr(),
        json!({"unset": ["rates.monster_exp", "features.no_quake"], "ours_unset": ["base.check"]}),
    );
    assert_eq!(status, 200, "{doc}");
    assert_eq!(doc["settings"], json!({}));
    assert!(
        !s.home().join("settings.toml").exists(),
        "empty settings remove the file"
    );
    assert_eq!(s.shutdown(), 0);
}

#[test]
fn a_restart_key_saved_on_the_page_is_in_force_at_the_next_start() {
    let home = tempfile::tempdir().unwrap();
    let (s, _r) = server(Some(home.path()), &[]);
    let (status, doc) = put(s.addr(), json!({"set": {"features.no_quake": true}}));
    assert_eq!(status, 200, "{doc}");
    // Still upstream's value until the restart.
    assert_eq!(row(&s, "features.no_quake")["source"], "default");
    assert_eq!(s.shutdown(), 0);

    let (s, _r) = server(Some(home.path()), &[]);
    let r = row(&s, "features.no_quake");
    assert_eq!(
        (r["value"].clone(), r["source"].clone()),
        (json!(true), json!("options")),
        "{r}"
    );
    assert_eq!(s.shutdown(), 0);
}

/// The playerbots' settings (#210): checked here too, and the file keeps what a person wrote.
#[test]
fn the_playerbots_settings_are_checked_and_leave_the_file_as_it_is() {
    let text = "[bots]\non = false  # none yet\ncount = 100   # many\nmine = 1\nreset = true\n";
    let (s, _r) = server(None, &[("ours.toml", text)]);
    let file = || std::fs::read_to_string(s.home().join("ours.toml")).unwrap();
    let (_, doc) = get_json(s.addr(), "/admin/api/ours/play-settings").unwrap();
    let bots = &doc["bots"];
    let field = |bots: &Value, key: &str| {
        let all = bots["fields"].as_array().unwrap();
        all.iter().find(|f| f["key"] == key).cloned()
    };
    let expected = json!({"key": "count", "least": 1, "most": 1000, "applies": "restart",
        "default": 20, "saved": 100, "running": null});
    assert_eq!(field(bots, "count"), Some(expected), "{bots}");
    let expected = json!({"key": "costumes_high", "least": 0, "most": 100, "applies": "now",
        "default": 80, "saved": 80, "running": null});
    assert_eq!(field(bots, "costumes_high"), Some(expected), "{bots}");
    let expected = json!({"key": "upgrades", "least": null, "most": null, "applies": "now",
        "default": true, "saved": true, "running": null});
    assert_eq!(field(bots, "upgrades"), Some(expected), "{bots}");
    assert_eq!(field(bots, "reset"), None);
    assert_eq!(
        (&bots["running"], &bots["reset_waits"], &bots["fates"]),
        (&json!(false), &json!(true), &json!([]))
    );
    assert!(
        bots["wrong"][0].as_str().unwrap().contains("mine"),
        "{bots}"
    );

    for (change, says) in [
        (json!({"bots.count": 1001}), "count"),
        (json!({"bots.count": "many"}), "count"),
        (json!({"bots.level_lowest": 15}), "level_lowest"),
        (
            json!({"bots.level_lowest": 5, "bots.level_spread": 4}),
            "level_lowest",
        ),
        (json!({"bots.share_mage": 1}), "share_mage"),
        (json!({"bots.maxed": 101}), "maxed"),
        (json!({"bots.costumes": 1}), "costumes"),
        // a chance that falls with the level
        (json!({"bots.costumes_from": 21}), "above costumes_to"),
        (json!({"bots.costumes_high": 10}), "above costumes_high"),
        // it would remove all bots
        (json!({"bots.reset": false}), "reset"),
        (
            json!({"bots.count": 50, "base.check": "vs19"}),
            "base.check",
        ),
    ] {
        let (status, doc) = put(s.addr(), json!({"ours_set": change}));
        assert!(
            status >= 400 && doc.to_string().contains(says),
            "{change}: {doc}"
        );
    }
    let (status, _) = put(s.addr(), json!({"ours_unset": ["bots.reset"]}));
    assert!(status >= 400);
    assert_eq!(file(), text, "nothing written");

    let change = json!({"bots.count": 50, "bots.on": true, "bots.active_radius": 62.5, "bots.costumes": false,
        "bots.costumes_low": 4, "bots.maxed": 0, "bots.upgrades": false});
    let (status, doc) = put(s.addr(), json!({"ours_set": change}));
    assert_eq!(status, 200, "{doc}");
    assert_eq!(field(&doc["bots"], "count").unwrap()["saved"], 50);
    let expected = text
        .replace("false", "true")
        .replace("100", "50")
        .replace("reset = true\n", "reset = true\nactive_radius = 62.5\ncostumes = false\ncostumes_low = 4\nmaxed = 0\nupgrades = false\n");
    assert_eq!(file(), expected);
    // of these switches none is `reset`
    assert_eq!(field(&doc["bots"], "costumes").unwrap()["saved"], false);
    assert_eq!(doc["bots"]["reset_waits"], true, "{doc}");
    assert_eq!(s.shutdown(), 0);
}
