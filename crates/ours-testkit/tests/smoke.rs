//! The kit itself: a server starts on the real data, runs ticks and shuts down cleanly.

#![allow(clippy::unwrap_used, clippy::print_stderr)]

use ours_testkit::{Cache, TestServer, TestServerOptions, require_resource};
use std::sync::atomic::Ordering;

#[test]
fn starts_steps_and_shuts_down() {
    let resource = require_resource!();
    let server = TestServer::start(TestServerOptions {
        resource: Some(resource),
        ..Default::default()
    })
    .unwrap();
    assert!(server.addr().ip().is_loopback());
    assert!(
        server.handle().data().items.iter().count() > 1000,
        "the game data loaded"
    );

    // `tick` is the index of the last started tick (the first tick is 0), so count from after a first step.
    let tick = || server.handle().telemetry().tick.load(Ordering::Relaxed);
    server.step(1).unwrap();
    let before = tick();
    server.step(10).unwrap();
    assert_eq!(tick(), before + 10, "exactly 10 ticks ran");
    // Nothing runs between steps: the manual clock stands still.
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(tick(), before + 10, "no tick without a step");

    eprintln!(
        "start {:?} (data {} ms, assets {} ms, derived {} ms)",
        server.start_time(),
        server.handle().startup_report().data_ms,
        server.handle().startup_report().assets_start_ms,
        server.handle().startup_report().derived_ms
    );
    assert_eq!(server.shutdown(), 0);
}

#[test]
fn empty_data_server_starts_without_resource_content() {
    // A fake Resource with only Masquerade.prj: no game data, the protocol side still runs.
    let fake = tempfile::tempdir().unwrap();
    std::fs::write(fake.path().join("Masquerade.prj"), b"").unwrap();
    let server = TestServer::start(TestServerOptions {
        resource: Some(fake.path().to_path_buf()),
        load_data: false,
        ..Default::default()
    })
    .unwrap();
    server.step(3).unwrap();
    assert_eq!(server.shutdown(), 0);
}

/// #77: a test server does not prewarm the web client's derived assets (gzip / DDS / PNG of the Resource
/// files): no test reads them, and in a fresh checkout every parallel test server re-ran the prewarm (~165 s per
/// test in a break run). With the prewarm on, `res-gz/` fills within the first second of a fresh cache.
#[test]
fn no_asset_prewarm() {
    let resource = require_resource!();
    let cache = tempfile::tempdir().unwrap();
    let server = TestServer::start(TestServerOptions {
        resource: Some(resource),
        cache: Cache::At(cache.path().to_path_buf()),
        ..Default::default()
    })
    .unwrap();
    server.step(30).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(3));
    let gz = cache.path().join("res-gz");
    let built = walk_files(&gz);
    assert_eq!(server.shutdown(), 0);
    assert_eq!(built, 0, "prewarmed files in {}", gz.display());
}

fn walk_files(dir: &std::path::Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |rd| {
        rd.flatten()
            .map(|e| {
                let p = e.path();
                if p.is_dir() { walk_files(&p) } else { 1 }
            })
            .sum()
    })
}

/// Measurement, by hand: does a shared `paths.cache_dir` make the next start cheaper?
/// `cargo test --profile fasttest -p ours-testkit --test smoke shared_cache -- --ignored --nocapture`
#[test]
#[ignore]
fn shared_cache_start_times() {
    let resource = require_resource!();
    let cache = tempfile::tempdir().unwrap();
    for run in 1..=3 {
        let server = TestServer::start(TestServerOptions {
            resource: Some(resource.clone()),
            cache: Cache::At(cache.path().to_path_buf()),
            ..Default::default()
        })
        .unwrap();
        let r = server.handle().startup_report();
        eprintln!(
            "shared cache, run {run}: start {:?} (data {} ms, assets {} ms, derived {} ms)",
            server.start_time(),
            r.data_ms,
            r.assets_start_ms,
            r.derived_ms
        );
        assert_eq!(server.shutdown(), 0);
    }
}
