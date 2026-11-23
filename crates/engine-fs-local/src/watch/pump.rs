//! The `morph-watch` thread loop.
//!
//! The loop owns the `PlatformWatch`, the `Coalescer`, and the sending end of
//! the bounded channel. It never touches tokio's timer, never joins another
//! thread, and stops at the first sign that the consumer closed the watch.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engine_core::{ChangeEvent, EngineError, EntryKind, ProviderId, Result, VfsPath};

use crate::provider::is_single_name;
use crate::spi::{GoneReason, PlatformFs, PlatformWatch, RawWatchEvent};

use crate::watch::coalesce::Coalescer;
use crate::watch::deliver::{engine_error, materialize, send_all, try_send_rescan};
use crate::watch::timing::{WatchTiming, add};
use crate::watch::{WatchShared, join_name};

/// How many raw events one `next_events` call asks for.
///
/// A batch is merged anyway, so the value only trades memory against the
/// number of platform calls.
pub(crate) const RAW_BATCH_MAX: usize = 256;

/// Everything the loop needs besides the platform watch itself.
pub(crate) struct PumpCtx<P: PlatformFs + ?Sized> {
    pub(crate) platform: Arc<P>,
    pub(crate) provider: ProviderId,
    /// The watched directory in the caller's spelling.
    pub(crate) dir: VfsPath,
    /// The directory the platform watch was opened on.
    pub(crate) canonical_dir: PathBuf,
    pub(crate) timing: WatchTiming,
    pub(crate) tx: tokio::sync::mpsc::Sender<Result<ChangeEvent>>,
    pub(crate) shared: Arc<WatchShared>,
}

impl<P: PlatformFs + ?Sized> PumpCtx<P> {
    /// Whether the consumer closed the watch, by flag or by dropping the
    /// receiver.
    fn stopped(&self) -> bool {
        self.shared.is_closed() || self.tx.is_closed()
    }

    /// The liveness probe: the watched directory still canonicalises to the
    /// same path, and that path is still a directory.
    fn still_in_place(&self) -> bool {
        match self.platform.canonicalize(self.dir.as_path()) {
            Ok(canonical) if canonical == self.canonical_dir => {}
            _ => return false,
        }
        matches!(
            self.platform.lstat(&self.canonical_dir),
            Ok(meta) if meta.kind == EntryKind::Directory
        )
    }
}

/// Runs the loop, then releases the platform watch on this thread.
///
/// A panic anywhere in the loop is caught, reported as one
/// [`EngineError::Internal`] that names the directory, and the process keeps
/// running. The platform watch is dropped here — never on the consumer's
/// thread — and only then does the sender drop, so `next()` sees the queued
/// events, then `None`.
pub(crate) fn pump<P: PlatformFs + ?Sized>(ctx: PumpCtx<P>, mut watch: Box<dyn PlatformWatch>) {
    let outcome = catch_unwind(AssertUnwindSafe(|| run(&ctx, &mut *watch)));
    if outcome.is_err() {
        let _ = ctx.tx.try_send(Err(EngineError::Internal {
            message: format!("watch {}: the watch thread panicked", ctx.dir.display()),
        }));
    }
    drop(watch);
}

/// The loop. Returns when the consumer closed the watch, the platform watch
/// failed, or the watched directory is gone.
fn run<P: PlatformFs + ?Sized>(ctx: &PumpCtx<P>, watch: &mut dyn PlatformWatch) {
    let mut coalescer = Coalescer::new(ctx.timing);
    let mut next_probe = add(Instant::now(), ctx.timing.liveness);
    let mut rescan_pending = false;

    loop {
        if ctx.stopped() {
            return;
        }

        let now = Instant::now();
        let rescan_due = rescan_pending.then(|| add(now, ctx.timing.debounce));
        let wake_at = [coalescer.deadline(), Some(next_probe), rescan_due]
            .into_iter()
            .flatten()
            .min();
        let timeout = wake_at.map(|at| at.saturating_duration_since(now));

        let events = match watch.next_events(RAW_BATCH_MAX, timeout) {
            // A failed reader cannot recover: report once and stop. The open
            // window is deliberately not flushed (D23).
            Err(err) => {
                let _ = ctx.tx.try_send(Err(engine_error(err, &ctx.dir)));
                return;
            }
            Ok(events) => events,
        };
        if ctx.stopped() {
            return;
        }

        let now = Instant::now();
        coalescer.push(now, validated(ctx, events));

        if now >= next_probe {
            next_probe = add(now, ctx.timing.liveness);
            if !ctx.still_in_place() {
                coalescer.push(
                    now,
                    [RawWatchEvent::WatchedGone {
                        reason: GoneReason::Moved,
                    }],
                );
            }
        }

        // A pending rescan is always retried before a new flush, so it is
        // placed before any event of that flush.
        if rescan_pending {
            rescan_pending = !try_send_rescan(&ctx.tx, &ctx.dir);
        }

        if !coalescer.is_due(now) {
            continue;
        }

        let flush = coalescer.flush(now);
        if flush.gone.is_some() {
            // When the window holds an overflow or a pending rescan, the final
            // `RescanRequired` is the only one delivered for this window.
            if !rescan_pending && !flush.is_rescan() {
                let events = materialize(
                    &*ctx.platform,
                    &ctx.provider,
                    &ctx.dir,
                    &ctx.canonical_dir,
                    flush.changes,
                );
                let _ = send_all(&ctx.tx, events);
            }
            deliver_final_rescan(ctx);
            return;
        }

        if rescan_pending {
            // The pending rescan could not be placed; the flush is dropped
            // whole, because that rescan covers it.
            continue;
        }

        let events = materialize(
            &*ctx.platform,
            &ctx.provider,
            &ctx.dir,
            &ctx.canonical_dir,
            flush.changes,
        );
        rescan_pending = !send_all(&ctx.tx, events);
    }
}

/// Drops raw events whose name is not one normal component.
///
/// A platform that reports `a/b`, `.`, or an empty name broke the SPI, so the
/// event is excluded and one `Internal` error is delivered; the stream stays
/// open and later valid events still arrive.
///
/// The stream staying open is why a full queue needs the extra branch below: the
/// error is the only notice the consumer gets, and a dropped one leaves its map
/// stale with no rescan to repair it.
fn validated(
    ctx: &PumpCtx<impl PlatformFs + ?Sized>,
    events: Vec<RawWatchEvent>,
) -> Vec<RawWatchEvent> {
    let mut kept = Vec::with_capacity(events.len());
    for event in events {
        let name = match &event {
            RawWatchEvent::Created { name }
            | RawWatchEvent::Modified { name }
            | RawWatchEvent::Removed { name }
            | RawWatchEvent::MovedFrom { name, .. }
            | RawWatchEvent::MovedTo { name, .. } => Some(name),
            RawWatchEvent::Overflow | RawWatchEvent::WatchedGone { .. } => None,
        };
        if let Some(name) = name
            && !is_single_name(name)
        {
            let path = join_name(&ctx.dir, name)
                .map(|path| path.display())
                .unwrap_or_default();
            let reported = ctx.tx.try_send(Err(EngineError::Internal {
                message: format!(
                    "watch {}: platform returned an entry name that is not a single component ({path})",
                    ctx.dir.display()
                ),
            }));
            // Requirement 16.5 allows dropping a fatal error when the queue is
            // full, but this stream does not end there. An `Overflow` among the
            // kept events becomes the window's `RescanRequired`, so the consumer
            // repairs its map instead of staying silently stale.
            if reported.is_err() {
                kept.push(RawWatchEvent::Overflow);
            }
            continue;
        }
        kept.push(event);
    }
    kept
}

/// Places the final `RescanRequired`, retrying once per debounce for at most
/// `max_latency`, then giving up.
///
/// Waits in slices of at most 50 ms and returns at once when the consumer
/// closed the watch, so the 5 s release bound holds even here.
fn deliver_final_rescan<P: PlatformFs + ?Sized>(ctx: &PumpCtx<P>) {
    let started = Instant::now();
    loop {
        if ctx.stopped() {
            return;
        }
        if try_send_rescan(&ctx.tx, &ctx.dir) {
            return;
        }
        if started.elapsed() >= ctx.timing.max_latency {
            return;
        }
        let wait_until = add(Instant::now(), ctx.timing.debounce);
        while Instant::now() < wait_until {
            if ctx.stopped() {
                return;
            }
            let left = wait_until.saturating_duration_since(Instant::now());
            std::thread::sleep(Duration::from_millis(50).min(left));
        }
    }
}
