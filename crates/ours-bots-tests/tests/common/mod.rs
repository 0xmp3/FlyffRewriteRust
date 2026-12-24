//! Shared by the test files (modules of the one test binary, `tests/main.rs`): [`start`] gives a test its own VS19
//! test server, as in `ours-actor`.

#![allow(dead_code, clippy::unwrap_used)]

use ours_testkit::{TestServer, TestServerOptions};

/// A VS19 server with the repo's NPC scripts, on the manual clock. Without `FLYFF_RESOURCE_VS19` the test fails, or
/// gets `None` (a skip) when `OURS_ALLOW_SKIP` is set.
pub fn start() -> Option<TestServer> {
    start_with(&[])
}

/// [`start`] with more config keys.
pub fn start_with(keys: &[(&str, toml::Value)]) -> Option<TestServer> {
    let res = ours_testkit::needs_resource_vs19()?;
    let npc = concat!(env!("CARGO_MANIFEST_DIR"), "/../../content/npc").replace('\\', "/");
    let mut o = TestServerOptions {
        resource: Some(res),
        ..Default::default()
    }
    .with("paths.npc_scripts_dir", npc);
    for (k, v) in keys {
        o = o.with(k, v.clone());
    }
    Some(TestServer::start(o).unwrap())
}
