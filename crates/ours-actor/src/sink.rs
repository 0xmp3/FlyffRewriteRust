//! The actor's end of the game's output: an in-memory [`SessionSink`].
//!
//! The game thread calls it during a tick with one encoded `ServerBatch`; the sink stamps it with the tick and
//! keeps it until the actor takes it. No socket, no writer task, no waiting.
//!
//! Bounded: an actor that does not drain (a live actor between calls drains on its own thread, but a stuck one
//! must not grow the server's memory) keeps the newest [`MemSink::MAX_BATCHES`] batches and counts what it dropped.

use bytes::Bytes;
use flyff_common::rt::{CloseReason, SessionSink, SinkError, Telemetry};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

struct Inner {
    telemetry: Arc<Telemetry>,
    batches: Mutex<VecDeque<(u64, Bytes)>>,
    closed: Mutex<Option<CloseReason>>,
    dropped: AtomicU64,
}

/// An in-memory sink; clones share the same queue.
#[derive(Clone)]
pub struct MemSink(Arc<Inner>);

impl MemSink {
    /// Batches kept before the oldest are dropped (one batch per flush, a flush per tick or two: minutes of
    /// output).
    pub const MAX_BATCHES: usize = 4096;

    /// A sink that stamps batches with `telemetry.tick`.
    pub fn new(telemetry: Arc<Telemetry>) -> Self {
        Self(Arc::new(Inner {
            telemetry,
            batches: Mutex::new(VecDeque::new()),
            closed: Mutex::new(None),
            dropped: AtomicU64::new(0),
        }))
    }

    /// Takes every batch queued so far, with the tick it was sent in.
    pub fn take(&self) -> Vec<(u64, Bytes)> {
        std::mem::take(&mut *self.0.batches.lock()).into()
    }

    /// Batches dropped because nobody drained the sink.
    pub fn dropped(&self) -> u64 {
        self.0.dropped.load(Ordering::Relaxed)
    }

    /// Why the game closed the session, if it did.
    pub fn closed(&self) -> Option<CloseReason> {
        *self.0.closed.lock()
    }

    /// The game holds no copy of this sink any more. A refused join (`refuse_join`: already online, shutting
    /// down ...) only drops the sink it was given, without `close`: this is how the actor sees that.
    pub fn released(&self) -> bool {
        Arc::strong_count(&self.0) == 1
    }
}

impl SessionSink for MemSink {
    fn send_batch(&self, batch: Bytes) -> Result<(), SinkError> {
        if self.0.closed.lock().is_some() {
            return Err(SinkError::Closed);
        }
        let tick = self.0.telemetry.tick.load(Ordering::Relaxed);
        let mut q = self.0.batches.lock();
        if q.len() >= Self::MAX_BATCHES {
            q.pop_front();
            self.0.dropped.fetch_add(1, Ordering::Relaxed);
        }
        q.push_back((tick, batch));
        Ok(())
    }

    fn close(&self, reason: CloseReason) {
        let mut c = self.0.closed.lock();
        if c.is_none() {
            *c = Some(reason);
        }
    }
}
