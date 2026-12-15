//! The actor's end of the game's output: an in-memory [`SessionSink`].
//!
//! The game thread calls it during a tick with one encoded `ServerBatch`; the sink stamps it with the tick and
//! keeps it until the actor takes it. No socket, no writer task, no waiting.

use bytes::Bytes;
use flyff_common::rt::{CloseReason, SessionSink, SinkError, Telemetry};
use parking_lot::Mutex;
use std::sync::Arc;
use std::sync::atomic::Ordering;

struct Inner {
    telemetry: Arc<Telemetry>,
    batches: Mutex<Vec<(u64, Bytes)>>,
    closed: Mutex<Option<CloseReason>>,
}

/// An in-memory sink; clones share the same queue.
#[derive(Clone)]
pub struct MemSink(Arc<Inner>);

impl MemSink {
    /// A sink that stamps batches with `telemetry.tick`.
    pub fn new(telemetry: Arc<Telemetry>) -> Self {
        Self(Arc::new(Inner {
            telemetry,
            batches: Mutex::new(Vec::new()),
            closed: Mutex::new(None),
        }))
    }

    /// Takes every batch queued so far, with the tick it was sent in.
    pub fn take(&self) -> Vec<(u64, Bytes)> {
        std::mem::take(&mut *self.0.batches.lock())
    }

    /// Why the game closed the session, if it did.
    pub fn closed(&self) -> Option<CloseReason> {
        *self.0.closed.lock()
    }
}

impl SessionSink for MemSink {
    fn send_batch(&self, batch: Bytes) -> Result<(), SinkError> {
        if self.0.closed.lock().is_some() {
            return Err(SinkError::Closed);
        }
        let tick = self.0.telemetry.tick.load(Ordering::Relaxed);
        self.0.batches.lock().push((tick, batch));
        Ok(())
    }

    fn close(&self, reason: CloseReason) {
        let mut c = self.0.closed.lock();
        if c.is_none() {
            *c = Some(reason);
        }
    }
}
