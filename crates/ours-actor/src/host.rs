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

    /// Skips `ticks` ticks of game time at once, then runs one tick (a test's time skip). A host that cannot (a live
    /// server: a skip would move time for every player) refuses.
    fn skip(&self, ticks: u64) -> Result<(), String> {
        let _ = ticks;
        Err("this host cannot skip time".to_owned())
    }

    /// Runs `n` real ticks in one go (no work between them): for timers counted per pass (respawns, online-second
    /// item modes), which a [`Host::skip`] does not advance.
    fn run_ticks(&self, n: u32) -> Result<(), String> {
        for _ in 0..n {
            self.tick()?;
        }
        Ok(())
    }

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

    fn skip(&self, ticks: u64) -> Result<(), String> {
        TestServer::skip(self, ticks).map_err(|e| format!("skip failed: {e:?}"))
    }

    fn run_ticks(&self, n: u32) -> Result<(), String> {
        self.step(n).map_err(|e| format!("run failed: {e:?}"))
    }
}
