//! Our client switches route (`flyff_server::ours::client`, `GET /api/ours/client`) through the real server:
//! `[graphics] upgrades` from `<home>/ours.toml` at start, its default, a bad value, and the admin page's key list.

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use ours_testbot::get_json;
use ours_testkit::{TestServer, TestServerOptions};
use serde_json::json;

/// A server on a fake Resource (no game data needed), with these files in its home.
fn server(files: &[(&str, &str)]) -> (TestServer, tempfile::TempDir) {
    let fake = tempfile::tempdir().unwrap();
    std::fs::write(fake.path().join("Masquerade.prj"), b"").unwrap();
    let s = TestServer::start(TestServerOptions {
        resource: Some(fake.path().to_path_buf()),
        load_data: false,
        home_files: files
            .iter()
            .map(|(n, t)| ((*n).to_owned(), (*t).to_owned()))
            .collect(),
        ..Default::default()
    })
    .unwrap();
    (s, fake)
}

fn upgrades(s: &TestServer) -> serde_json::Value {
    let (status, doc) = get_json(s.addr(), "/api/ours/client").unwrap();
    assert_eq!(status, 200, "{doc}");
    doc["graphics"]["upgrades"].clone()
}

#[test]
fn without_ours_toml_upgrades_are_allowed() {
    let (s, _r) = server(&[]);
    assert_eq!(upgrades(&s), "allowed");
    assert_eq!(s.shutdown(), 0);
}

#[test]
fn the_switch_off_reaches_the_client() {
    let (s, _r) = server(&[("ours.toml", "[graphics]\nupgrades = \"off\"\n")]);
    assert_eq!(upgrades(&s), "off");
    assert_eq!(s.shutdown(), 0);
}

#[test]
fn an_unknown_value_takes_the_default() {
    let (s, _r) = server(&[("ours.toml", "[graphics]\nupgrades = \"maybe\"\n")]);
    assert_eq!(upgrades(&s), "allowed");
    assert_eq!(s.shutdown(), 0);
}

#[test]
fn the_play_settings_page_offers_the_switch() {
    let (s, _r) = server(&[]);
    let (status, doc) = get_json(s.addr(), "/admin/api/ours/play-settings").unwrap();
    assert_eq!(status, 200, "{doc}");
    let keys = doc["ours_keys"].as_array().unwrap();
    assert!(
        keys.contains(&json!({"key": "graphics.upgrades", "values": ["allowed", "off"]})),
        "{doc}"
    );
    assert_eq!(s.shutdown(), 0);
}
