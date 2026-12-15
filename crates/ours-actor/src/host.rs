//! Where an actor lives: a server it can step.
//!
//! Tests use [`ours_testkit::TestServer`] (manual clock: [`Host::tick`] runs exactly one tick). The live MCP
//! harness (plan step 4) will implement [`Host::tick`] as "wait until the running server finished its next tick".

use flyff_server::runtime::ServerHandle;
use ours_testkit::TestServer;
use std::sync::atomic::Ordering;

/// A running server an actor can drive.
pub trait Host {
    /// Upstream's handle: the game inbox, the database, the data, telemetry.
    fn handle(&self) -> &ServerHandle;

    /// Runs (or waits for) exactly one game tick and returns when it is done.
    fn tick(&self) -> Result<(), String>;

    /// The index of the last tick started (upstream's `telemetry().tick`).
    fn now(&self) -> u64 {
        self.handle().telemetry().tick.load(Ordering::Relaxed)
    }
}

impl Host for TestServer {
    fn handle(&self) -> &ServerHandle {
        TestServer::handle(self)
    }

    fn tick(&self) -> Result<(), String> {
        self.step(1).map_err(|e| format!("tick failed: {e:?}"))
    }
}
