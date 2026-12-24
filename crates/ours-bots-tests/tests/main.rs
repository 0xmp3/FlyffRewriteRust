//! ours-bots' tests on a running server, ONE binary (`all`, issue #34): every file in `tests/` is a module of it, so cargo
//! links the server once instead of once per file. The files share `common/` (`start()`: a VS19 test server).
//!
//! One file's tests: `cargo nextest run --cargo-profile fasttest -p ours-bots-tests -E 'test(/^<file>::/)'`;
//! `tools/ci/data_tests.py -p ours-bots-tests -t <file>` does the same.
//! A new test file: add its `mod` line here (`autotests = false` in Cargo.toml: cargo no longer finds it alone).

mod common;

mod bands;
mod body;
mod brain;
mod fashion;
mod gear;
mod grounds;
mod host;
mod jobs;
mod kit;
mod roster;
mod skills;
mod supplies;
mod travel;
mod trial;

use flyff_common::defs::obj::MI_CLOCKWORK1;

/// Every file in `tests/` is a `mod` of this binary: without its line a file compiles nowhere and its tests silently
/// never run (#39).
#[test]
fn every_test_file_is_a_module() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let main = std::fs::read_to_string(dir.join("main.rs")).expect("main.rs");
    let mut missing = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("tests/") {
        let path = entry.expect("entry").path();
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.extension().is_some_and(|e| e == "rs")
            && stem != "main"
            && !main.contains(&format!("\nmod {stem};"))
        {
            missing.push(stem.to_owned());
        }
    }
    assert!(
        missing.is_empty(),
        "tests/ files with no `mod` line in main.rs (they never run): {missing:?}"
    );
}

/// `common::start` gives a server with VS19's data (not VS22's) that steps on the manual clock.
#[test]
fn the_test_server_has_data_and_ticks() {
    let Some(server) = common::start() else {
        return;
    };
    // Clockworks hits for 2800 in VS19's propMover.txt and for 4000 in VS22's: the kit falls back to VS22 when it is
    // given no Resource
    let data = server.handle().data();
    let boss = data.mover(MI_CLOCKWORK1).expect("the monster data");
    assert_eq!(boss.atk_min, 2800, "not VS19's data");
    let tick = || {
        server
            .handle()
            .telemetry()
            .tick
            .load(std::sync::atomic::Ordering::Relaxed)
    };
    // the counter is the index of the last tick started: 0 before the first tick and after it
    server.step(1).expect("the first tick");
    let before = tick();
    server.step(3).expect("three ticks");
    assert_eq!(tick(), before + 3);
}
