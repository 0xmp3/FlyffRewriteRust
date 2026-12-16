//! Where an actor lives: a server it can step, or watch tick.
//!
//! The trait asks only for what the actor uses (the game inbox, the database, the data, telemetry), so this crate
//! does not depend on `flyff-server`: the server itself can host actors (`ours-agent`, the live MCP harness) without
//! a dependency cycle.
//!
//! - Tests use `ours_testkit::TestServer` (its `Host` impl lives in `ours-testkit`): a manual clock,
//!   [`Host::tick`] runs exactly one tick.
//! - The running server uses [`LiveHost`]: [`Host::tick`] waits until the server finished its next real tick
//!   (15 a second); [`Host::skip`] is refused (a skip would move time for every player) and so is
//!   [`Host::run_ticks`] beyond waiting.

use flyff_common::rt::Telemetry;
use flyff_data::GameData;
use flyff_db::PersistHandle;
use flyff_game::GameInput;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

/// A running server an actor can drive.
pub trait Host {
    /// The game inbox.
    fn game(&self) -> flume::Sender<GameInput>;

    /// The database.
    fn persist(&self) -> PersistHandle;

    /// The loaded game data.
    fn data(&self) -> Arc<GameData>;

    /// Upstream's telemetry (the tick counter).
    fn telemetry(&self) -> Arc<Telemetry>;

    /// Runs (or waits for) one game tick and returns the tick index reached ([`Host::now`] afterwards). On a live
    /// server more than one tick may have passed: callers count `now()` deltas, never calls.
    fn tick(&self) -> Result<u64, String>;

    /// Skips `ticks` ticks of game time at once, then runs one tick (a test's time skip). A host that cannot (a live
    /// server: a skip would move time for every player) refuses.
    fn skip(&self, ticks: u64) -> Result<(), String> {
        let _ = ticks;
        Err(
            "this host cannot skip time (a live server: it would move time for every player)"
                .to_owned(),
        )
    }

    /// Runs `n` real ticks in one go (no work between them): for timers counted per pass (respawns, online-second
    /// item modes), which a [`Host::skip`] does not advance. A live host waits them out.
    fn run_ticks(&self, n: u32) -> Result<(), String> {
        for _ in 0..n {
            self.tick()?;
        }
        Ok(())
    }

    /// The index of the last tick started (upstream's `telemetry().tick`).
    fn now(&self) -> u64 {
        self.telemetry().tick.load(Ordering::Relaxed)
    }

    /// `true` on a running server whose clock does not wait for the actor.
    fn live(&self) -> bool {
        false
    }
}

/// The running server's parts, as a [`Host`] whose ticks come by themselves.
#[derive(Clone)]
pub struct LiveHost {
    game: flume::Sender<GameInput>,
    persist: PersistHandle,
    data: Arc<GameData>,
    telemetry: Arc<Telemetry>,
}

/// How long [`LiveHost::tick`] waits for a tick before it calls the server stuck (a tick is 67 ms; the
/// watchdog's overrun is far below this).
const LIVE_TICK_TIMEOUT: Duration = Duration::from_secs(5);

impl LiveHost {
    /// A live host over the server's parts (`ServerHandle::game_sender`, `persist`, `data`, `telemetry`).
    pub fn new(
        game: flume::Sender<GameInput>,
        persist: PersistHandle,
        data: Arc<GameData>,
        telemetry: Arc<Telemetry>,
    ) -> Self {
        Self {
            game,
            persist,
            data,
            telemetry,
        }
    }
}

impl Host for LiveHost {
    fn game(&self) -> flume::Sender<GameInput> {
        self.game.clone()
    }

    fn persist(&self) -> PersistHandle {
        self.persist.clone()
    }

    fn data(&self) -> Arc<GameData> {
        Arc::clone(&self.data)
    }

    fn telemetry(&self) -> Arc<Telemetry> {
        Arc::clone(&self.telemetry)
    }

    /// Waits until a tick that started after this call has ENDED (its output is in the sinks): the end stamp
    /// changes and the counter moved past where it was. Polls every millisecond on the actor's own thread (the
    /// game publishes no per-tick signal; a tick is 67 ms, so the poll costs nothing that matters).
    fn tick(&self) -> Result<u64, String> {
        let t = &self.telemetry;
        // `begin_tick` stores the counter first, then the start stamp: compare stamps, not the counter, so a tick
        // whose stamp is not written yet never counts as ended
        let from_start = t.tick_start_ns.load(Ordering::Acquire);
        let deadline = Instant::now() + LIVE_TICK_TIMEOUT;
        loop {
            let start = t.tick_start_ns.load(Ordering::Acquire);
            let end = t.last_tick_end_ns.load(Ordering::Acquire);
            // a tick started after the call, and the last end stamp is from that tick or a later one
            if start > from_start && end >= start {
                return Ok(t.tick.load(Ordering::Acquire));
            }
            if Instant::now() > deadline {
                return Err(format!(
                    "the server ran no tick in {} s (stopped or stuck at tick {})",
                    LIVE_TICK_TIMEOUT.as_secs(),
                    t.tick.load(Ordering::Relaxed)
                ));
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn live(&self) -> bool {
        true
    }
}
