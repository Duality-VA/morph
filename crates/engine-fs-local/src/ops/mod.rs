//! The operation engine: validation, the `morph-op` thread, and the stream.
//!
//! [`start`] runs on the caller's executor only long enough to check the
//! request's scope, shape, and roots, then builds a [`Plan`] on a blocking
//! thread. Everything after that runs on one named `morph-op` thread, which
//! sends [`OperationEvent`]s through a bounded queue to the returned
//! [`OperationHandle`].
//!
//! An `ItemResult` carries its error and the engine-created paths that remain;
//! both are only built on failure, so the tuple stays unboxed. On Windows
//! `EngineError` alone exceeds clippy's `result_large_err` threshold, so the
//! lint is allowed once here rather than at every internal signature.
#![allow(clippy::result_large_err)]

mod copy;
mod count;
mod delete;
mod moving;
mod plan;
mod rollback;
mod runner;
mod sink;
mod trash;
mod walk;

use std::ffi::OsStr;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use engine_core::{
    EngineError, Entry, OperationEvent, OperationHandle, OperationKind, OperationRequest,
    OperationStream, OperationSummary, ProviderId, Result, VfsPath,
};
use tokio::sync::mpsc;

use crate::blocking::blocking;
use crate::provider::LocalFsConfig;
use crate::spi::PlatformFs;

pub(crate) use plan::{Destination, Plan, PlanItem};

/// An Item failure: the error and the engine-created entries that remain.
pub(crate) type ItemError = (EngineError, Vec<VfsPath>);

/// The result of one Item: its new entry for a copy or move, `None` otherwise.
pub(crate) type ItemResult = std::result::Result<Option<Entry>, ItemError>;

/// Everything one `morph-op` thread needs.
pub(crate) struct ThreadCtx<P: PlatformFs + ?Sized> {
    pub(crate) platform: Arc<P>,
    pub(crate) provider: ProviderId,
    pub(crate) sink: sink::EventSink,
    pub(crate) cancel: Arc<AtomicBool>,
    /// The chunk buffer, allocated once per Operation and reused.
    pub(crate) buf: Vec<u8>,
}

impl<P: PlatformFs + ?Sized> ThreadCtx<P> {
    /// Whether the consumer asked for cancellation.
    pub(crate) fn cancelled(&self) -> bool {
        self.cancel.load(Ordering::SeqCst)
    }

    /// Wraps an absolute platform path as a `VfsPath` of this provider.
    pub(crate) fn vpath(&self, path: &Path) -> Result<VfsPath> {
        VfsPath::new(self.provider.clone(), path).map_err(|err| EngineError::Internal {
            message: format!("operation path {}: {err}", path.display()),
        })
    }

    /// Joins one name below `dir`, as a `VfsPath`.
    pub(crate) fn child(&self, dir: &VfsPath, name: &OsStr) -> Result<VfsPath> {
        dir.join(name).map_err(|err| EngineError::Internal {
            message: format!(
                "operation path {}/{}: {err}",
                dir.display(),
                name.to_string_lossy()
            ),
        })
    }
}

/// Starts one operation: validation, the plan, then the `morph-op` thread.
pub(crate) async fn start<P: PlatformFs + ?Sized>(
    platform: Arc<P>,
    provider: ProviderId,
    config: &LocalFsConfig,
    request: OperationRequest,
) -> Result<OperationHandle> {
    // Steps 1 to 3 of the design run on the caller's thread and touch no
    // filesystem. The provider has already run its scope check.
    match request.kind {
        OperationKind::Copy | OperationKind::Move if request.destination.is_none() => {
            return Err(EngineError::invalid_path(
                "operation",
                format!("{} needs a destination", kind_name(request.kind)),
            ));
        }
        OperationKind::Trash | OperationKind::DeletePermanently
            if request.destination.is_some() =>
        {
            return Err(EngineError::invalid_path(
                "operation",
                format!("{} takes no destination", kind_name(request.kind)),
            ));
        }
        _ => {}
    }
    if let Some(source) = request.sources.iter().find(|source| source.is_root()) {
        return Err(EngineError::invalid_path(
            source.display(),
            "cannot operate on a root",
        ));
    }

    // Step 4 onward: canonicalize and lstat, still writing nothing.
    let plan_platform = Arc::clone(&platform);
    let plan_request = request.clone();
    let plan = blocking("start", None, move || {
        plan::build_plan(&*plan_platform, &plan_request)
    })
    .await?;

    let queue_capacity = config.operation_queue_capacity();
    let (tx, rx) = mpsc::channel(queue_capacity);
    let cancel = Arc::new(AtomicBool::new(false));
    let chunk_size = config.operation_chunk_size_bytes();
    let interval = config.operation_progress_interval;

    let thread_cancel = Arc::clone(&cancel);
    let thread_plan = plan.clone();
    let thread_provider = provider.clone();
    let sink = sink::EventSink::new(tx, interval, thread_plan.items.len());
    let ctx = ThreadCtx {
        platform,
        provider: thread_provider,
        sink,
        cancel: thread_cancel,
        buf: vec![0u8; chunk_size],
    };
    std::thread::Builder::new()
        .name("morph-op".to_owned())
        .spawn(move || runner::run(ctx, &thread_plan))
        .map_err(|err| EngineError::Internal {
            message: format!("start: cannot spawn morph-op: {err}"),
        })?;

    Ok(OperationHandle::new(Box::new(LocalOperationStream {
        rx,
        cancel,
        done: false,
        seen_failed: 0,
        seen_skipped: 0,
    })))
}

/// The name used in a request-shape error.
fn kind_name(kind: OperationKind) -> &'static str {
    match kind {
        OperationKind::Copy => "copy",
        OperationKind::Move => "move",
        OperationKind::Trash => "trash",
        OperationKind::DeletePermanently => "delete",
        _ => "operation",
    }
}

/// The provider's stream over one operation.
struct LocalOperationStream {
    rx: mpsc::Receiver<OperationEvent>,
    cancel: Arc<AtomicBool>,
    done: bool,
    seen_failed: u64,
    seen_skipped: u64,
}

#[async_trait]
impl OperationStream for LocalOperationStream {
    async fn next(&mut self) -> Option<OperationEvent> {
        if self.done {
            return None;
        }
        match self.rx.recv().await {
            Some(event) => {
                match &event {
                    OperationEvent::ItemFailed { .. } => self.seen_failed += 1,
                    OperationEvent::Skipped { .. } => self.seen_skipped += 1,
                    OperationEvent::Finished(_) => self.done = true,
                    _ => {}
                }
                Some(event)
            }
            // The thread ended without a `Finished`, which `catch_unwind`
            // makes unreachable in practice. Still tell the caller how it
            // ended.
            None => {
                self.done = true;
                Some(OperationEvent::Finished(OperationSummary {
                    completed: Vec::new(),
                    failed: self.seen_failed,
                    skipped: self.seen_skipped,
                    cancelled: true,
                }))
            }
        }
    }

    fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}

impl Drop for LocalOperationStream {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::SeqCst);
    }
}
