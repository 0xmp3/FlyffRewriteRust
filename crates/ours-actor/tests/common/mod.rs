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
        eprintln!("skipped: set FLYFF_RESOURCE_VS19 (and FLYFF_RESOURCE) to run this test");
        return None;
    };
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    let mut o = TestServerOptions {
        resource: Some(res),
        ..Default::default()
    }
    .with("paths.npc_scripts_dir", npc)
    .with("features.fast_jobchange", false);
    for (k, v) in keys {
        o = o.with(k, v.clone());
    }
    Some(TestServer::start(o).unwrap())
}

/// Unwraps a verb's result, panicking with the failure's evidence.
pub fn must<T>(r: Result<T, Failure>) -> T {
    r.unwrap_or_else(|f| panic!("{f}"))
}
