//! The portable watch pipeline.
//!
//! One open watch owns one OS watch and one dedicated `std::thread` named
//! `morph-watch`. That thread polls the platform, collects raw notices into
//! [`coalesce::Coalescer`] windows, merges them, resolves each delivered name
//! with one `lstat`, and sends `ChangeEvent`s through a bounded tokio channel
//! to [`LocalWatchStream`].
//!
//! Nothing here runs on a tokio worker or in the blocking pool: the opening
//! steps run in one `spawn_blocking` call, and the loop runs on its own thread.
//! Every duration and deadline comes from `std::time`; no `tokio::time` item is
//! used, so a runtime built without `enable_time` cannot make a watch panic.
//!
//! # Close and release
//!
//! [`WatchStream::close`](engine_core::WatchStream::close) never blocks: it
//! swaps a flag, wakes the parked thread once, and closes the receiver. The
//! watch thread then drops the `PlatformWatch` on its own thread, which
//! releases the OS watch. Release is therefore asynchronous and bounded by a
//! deadline, not instantaneous.

mod coalesce;
mod deliver;
mod pump;
pub(crate) mod timing;

use std::ffi::OsStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;

use engine_core::{
    ChangeEvent, EngineError, EntryKind, IoKind, ProviderId, Result, VfsPath, WatchStream,
};

use crate::error::to_engine;
use crate::spi::{PlatformError, PlatformFs, WatchWaker};

use self::pump::PumpCtx;
use self::timing::WatchTiming;

/// State shared by the consumer's stream and the watch thread.
pub(crate) struct WatchShared {
    /// Set by the first `close()`. The watch thread checks it before and after
    /// every platform call.
    closed: AtomicBool,
    /// Wakes a thread parked in `next_events`.
    waker: Arc<dyn WatchWaker>,
}

impl std::fmt::Debug for WatchShared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WatchShared")
            .field("closed", &self.is_closed())
            .finish_non_exhaustive()
    }
}

impl WatchShared {
    /// Whether `close()` has run.
    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::Acquire)
    }
}

/// The stream behind a `WatchHandle` returned by `LocalFs::watch`.
///
/// `next()` reads the closed flag and then awaits the bounded channel. It
/// makes no platform call, waits for nothing else, and joins no thread.
pub(crate) struct LocalWatchStream {
    rx: tokio::sync::mpsc::Receiver<Result<ChangeEvent>>,
    shared: Arc<WatchShared>,
}

impl LocalWatchStream {
    /// Closes the stream once: flag, one wake, and the receiver.
    fn close_once(&mut self) {
        if self.shared.closed.swap(true, Ordering::AcqRel) {
            return;
        }
        self.shared.waker.wake();
        self.rx.close();
    }
}

#[async_trait]
impl WatchStream for LocalWatchStream {
    async fn next(&mut self) -> Option<Result<ChangeEvent>> {
        if self.shared.is_closed() {
            return None;
        }
        // `None` once the watch thread has exited and the queue is drained.
        self.rx.recv().await
    }

    fn close(&mut self) {
        self.close_once();
    }
}

impl Drop for LocalWatchStream {
    fn drop(&mut self) {
        self.close_once();
    }
}

impl std::fmt::Debug for LocalWatchStream {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LocalWatchStream")
            .field("closed", &self.shared.is_closed())
            .finish_non_exhaustive()
    }
}

/// The synchronous body of `LocalFs::watch`, run on one blocking thread.
///
/// `dir` passed the scope check and `timing` is already clamped. The steps run
/// once, in this order: `canonicalize`, `lstat`, `PlatformFs::watch`, then the
/// thread start. On `Err`, no platform watch and no thread remain.
pub(crate) fn open_watch_blocking<P: PlatformFs + ?Sized>(
    platform: Arc<P>,
    provider: ProviderId,
    dir: VfsPath,
    timing: WatchTiming,
    capacity: usize,
) -> Result<LocalWatchStream> {
    let fail = |err| to_engine(err, "watch", &dir);
    let canonical_dir = platform.canonicalize(dir.as_path()).map_err(fail)?;

    let meta = platform.lstat(&canonical_dir).map_err(fail)?;
    if meta.kind != EntryKind::Directory {
        return Err(EngineError::NotDirectory { path: dir });
    }

    let watch = match platform.watch(&canonical_dir) {
        Ok(watch) => watch,
        // A platform's own operation name is passed through without the
        // `watch: ` prefix `to_engine` would add, so callers can match on
        // `watch`, `watch.network_filesystem` or `watch.filesystem`.
        Err(PlatformError::Unsupported { operation }) => {
            return Err(EngineError::unsupported(operation));
        }
        Err(err) => return Err(fail(err)),
    };

    let (tx, rx) = tokio::sync::mpsc::channel(capacity.max(1));
    let shared = Arc::new(WatchShared {
        closed: AtomicBool::new(false),
        waker: watch.waker(),
    });

    let ctx = PumpCtx {
        platform,
        provider,
        dir: dir.clone(),
        canonical_dir,
        timing,
        tx,
        shared: Arc::clone(&shared),
    };
    let spawned = std::thread::Builder::new()
        .name("morph-watch".to_owned())
        .spawn(move || pump::pump(ctx, watch));
    if let Err(err) = spawned {
        // `spawn` drops the closure when it fails, so the platform watch is
        // already released here: no thread and no OS watch remain.
        return Err(EngineError::io(
            IoKind::Other,
            format!(
                "watch {}: cannot start the watch thread: {err}",
                dir.display()
            ),
        ));
    }

    Ok(LocalWatchStream { rx, shared })
}

/// Joins `dir` with `name`, failing as `Internal` when the name cannot be
/// joined (which means a platform broke its single-component obligation).
pub(crate) fn join_name(dir: &VfsPath, name: &OsStr) -> Result<VfsPath> {
    dir.join(name).map_err(|err| EngineError::Internal {
        message: format!(
            "watch {}: platform returned an entry name that is not a single component: {err}",
            dir.display()
        ),
    })
}
