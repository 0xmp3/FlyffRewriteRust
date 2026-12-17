//! Shared by the actor's test files: one VS19 test server per file (with the repo's NPC scripts and retail job
//! changes), and `must` that prints a `Failure` with its evidence.

#![allow(dead_code, clippy::unwrap_used, clippy::print_stderr, clippy::panic)]

pub mod batch;

use ours_actor::Failure;
use ours_testkit::{TestServer, TestServerOptions, resource_vs19_from_env};

/// A VS19 server, or `None` (the test skips) without `FLYFF_RESOURCE_VS19`.
pub fn start() -> Option<TestServer> {
    start_with(&[])
}

/// [`start`] with more config keys.
pub fn start_with(keys: &[(&str, toml::Value)]) -> Option<TestServer> {
    let Some(res) = resource_vs19_from_env() else {
        // a skip reported as a pass hid three debug runs (2026-12-16) and would turn every sweep green: it fails,
        // unless skipping is asked for (tier-1 review, 2026-12-17)
        assert!(
            std::env::var_os("OURS_ALLOW_SKIP").is_some(),
            "FLYFF_RESOURCE_VS19 is not set: this test needs VS19 data (set OURS_ALLOW_SKIP=1 to skip instead)"
        );
        eprintln!("skipped: set FLYFF_RESOURCE_VS19 (and FLYFF_RESOURCE) to run this test");
        return None;
    };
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
