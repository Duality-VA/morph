//! The event sink the `morph-op` thread writes to.
//!
//! The queue is bounded. `Progress` is dropped when it is full, because the
//! next one supersedes it; every other event waits for space, so a failure or
//! a finish is never lost. The sink also owns the counters, which is why the
//! summary equals the events that were sent.

use std::time::{Duration, Instant};

use engine_core::{CompletedItem, EngineError, Entry, OperationEvent, OperationSummary, VfsPath};
use tokio::sync::mpsc::{self, error::TrySendError};

/// The thread's writer for one operation.
pub(crate) struct EventSink {
    tx: mpsc::Sender<OperationEvent>,
    interval: Duration,
    last_progress: Option<Instant>,
    current: Option<VfsPath>,
    items_total: u64,
    items_done: u64,
    bytes_done: u64,
    bytes_total: u64,
    completed: Vec<CompletedItem>,
    failed: u64,
    skipped: u64,
    gone: bool,
}

impl EventSink {
    /// Builds a sink over `tx` with `items_total` already known.
    pub(crate) fn new(
        tx: mpsc::Sender<OperationEvent>,
        interval: Duration,
        items_total: usize,
    ) -> Self {
        Self {
            tx,
            interval,
            last_progress: None,
            current: None,
            items_total: u64::try_from(items_total).unwrap_or(u64::MAX),
            items_done: 0,
            bytes_done: 0,
            bytes_total: 0,
            completed: Vec::new(),
            failed: 0,
            skipped: 0,
            gone: false,
        }
    }

    /// Whether the consumer is gone, so the thread should stop.
    pub(crate) fn gone(&self) -> bool {
        self.gone
    }

    /// Names the Item in progress, or clears it between Items.
    pub(crate) fn set_current(&mut self, current: Option<VfsPath>) {
        self.current = current;
    }

    /// Raises the total by `bytes`, never below what is already done.
    pub(crate) fn add_bytes_total(&mut self, bytes: u64) {
        self.bytes_total = self.bytes_total.saturating_add(bytes).max(self.bytes_done);
    }

    /// Records copied bytes, raising the total when a file grew.
    pub(crate) fn add_bytes_done(&mut self, bytes: u64) {
        self.bytes_done = self.bytes_done.saturating_add(bytes);
        self.bytes_total = self.bytes_total.max(self.bytes_done);
    }

    /// Sends a `Progress` when the throttle allows it.
    ///
    /// `try_send` is deliberate: a full queue loses this event, not the
    /// operation's forward progress.
    pub(crate) fn progress(&mut self) {
        if self.gone {
            return;
        }
        let now = Instant::now();
        let due = match self.last_progress {
            Some(last) => now.duration_since(last) >= self.interval,
            None => true,
        };
        if !due {
            return;
        }
        self.last_progress = Some(now);
        let event = OperationEvent::Progress {
            items_done: self.items_done,
            items_total: self.items_total,
            bytes_done: self.bytes_done,
            bytes_total: self.bytes_total,
            current: self.current.clone(),
        };
        match self.tx.try_send(event) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {}
            Err(TrySendError::Closed(_)) => self.gone = true,
        }
    }

    /// One Item finished, successfully or not.
    pub(crate) fn item_done(&mut self) {
        self.items_done = self.items_done.saturating_add(1);
    }

    /// Records one successful Item.
    pub(crate) fn completed(&mut self, source: VfsPath, result: Option<Entry>) {
        self.completed.push(CompletedItem { source, result });
    }

    /// One entry was left out of an Item that otherwise completes.
    pub(crate) fn skipped(&mut self, path: VfsPath, error: EngineError) {
        self.skipped = self.skipped.saturating_add(1);
        self.send(OperationEvent::Skipped { path, error });
    }

    /// One Item failed.
    pub(crate) fn item_failed(
        &mut self,
        source: VfsPath,
        error: EngineError,
        remaining: Vec<VfsPath>,
    ) {
        self.failed = self.failed.saturating_add(1);
        self.send(OperationEvent::ItemFailed {
            source,
            error,
            remaining,
        });
    }

    /// Sends the single `Finished` event and drops nothing else.
    pub(crate) fn finished(&mut self, cancelled: bool) {
        let summary = OperationSummary {
            completed: std::mem::take(&mut self.completed),
            failed: self.failed,
            skipped: self.skipped,
            cancelled,
        };
        self.send(OperationEvent::Finished(summary));
    }

    /// Sends an event that must not be dropped, waiting for space.
    ///
    /// `morph-op` is a plain `std::thread`, never a runtime context, which is
    /// what makes `blocking_send` safe here; a `#[tokio::test]` caller is on a
    /// different thread.
    fn send(&mut self, event: OperationEvent) {
        if self.gone {
            return;
        }
        if self.tx.blocking_send(event).is_err() {
            // The consumer dropped the handle: roll back and stop sending.
            self.gone = true;
        }
    }
}
