//! Where the bots of this process spend their CPU (the playerbots load test, `tests/bot_load.rs`): nanoseconds summed over all bots,
//! by part of the bot's loop. Cheap enough to stay on (one clock read per part and frame).
#![allow(clippy::disallowed_types, clippy::disallowed_methods)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

/// One part of the loop.
#[derive(Clone, Copy, Debug)]
pub enum Part {
    /// The client sim and the bookkeeping of each 60 Hz frame (`step_frames`).
    Step,
    /// Decoding and applying the server's batches (`ingest_frame`).
    Ingest,
    /// Building the collision of a fetched terrain chunk (`on_chunk`).
    Chunk,
    /// Inside `Step`: the client sim's own `step(1)`.
    Sim,
}

static NS: [AtomicU64; 4] = [
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
    AtomicU64::new(0),
];

/// Times `f` as `part`.
pub fn timed<T>(part: Part, f: impl FnOnce() -> T) -> T {
    let t = Instant::now();
    let r = f();
    NS[part as usize].fetch_add(t.elapsed().as_nanos() as u64, Ordering::Relaxed);
    r
}

/// The sums so far: `[step, ingest, chunk, sim]` in ns.
pub fn totals() -> [u64; 4] {
    [0, 1, 2, 3].map(|i| NS[i].load(Ordering::Relaxed))
}
