//! Shared by the actor's test files (modules of the one test binary, `tests/main.rs`): `start()` gives a test its
//! own VS19 test server (with the repo's NPC scripts and retail job changes), and `must` prints a `Failure` with
//! its evidence.

#![allow(dead_code, clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

pub mod batch;
pub mod guild;
pub mod siege;

use ours_actor::Failure;
use ours_testkit::{TestServer, TestServerOptions};

/// A VS19 server. Without `FLYFF_RESOURCE_VS19` the test fails, or gets `None` (a skip) when `OURS_ALLOW_SKIP` is
/// set (`ours_testkit::needs_resource_vs19`).
pub fn start() -> Option<TestServer> {
    start_with(&[])
}

/// [`start`] with more config keys.
pub fn start_with(keys: &[(&str, toml::Value)]) -> Option<TestServer> {
    // a skip reported as a pass hid three debug runs (2026-12-16) and would turn every sweep green: it fails,
    // unless skipping is asked for (tier-1 review, 2026-12-17; the rule moved into ours-testkit with #3)
    let res = ours_testkit::needs_resource_vs19()?;
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    let mut o = TestServerOptions {
        resource: Some(res),
        ..Default::default()
    }
    .with("paths.npc_scripts_dir", npc);
    // the clean V15 base as the user plays it (`homes\vs19-clean`): every repack `[features]` switch off
    // (upstream's defaults are the VS22 repack's, mostly on; DECISIONS 2026-12-16 "mostly off is the direction")
    for k in flyff_common::config::KEY_REGISTRY {
        if k.section == "features" && k.ty == "bool" {
            o = o.with(k.key, false);
        }
    }
    for (k, v) in keys {
        o = o.with(k, v.clone());
    }
    Some(TestServer::start(o).unwrap())
}

/// Unwraps a verb's result, panicking with the failure's evidence.
pub fn must<T>(r: Result<T, Failure>) -> T {
    r.unwrap_or_else(|f| panic!("{f}"))
}
