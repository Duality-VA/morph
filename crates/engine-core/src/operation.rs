//! Typed requests and events for long-running file operations.
//!
//! These types are plain data. The shell builds an [`OperationRequest`], hands
//! it to [`Vfs::start`](crate::Vfs::start), and reads [`OperationEvent`]s from
//! the returned handle. Providers own every policy decision: this module only
//! defines what crosses the boundary.

use crate::dto::Entry;
use crate::error::EngineError;
use crate::path::VfsPath;

/// What a long operation does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OperationKind {
    /// Copy every source into the destination folder.
    Copy,
    /// Move every source into the destination folder.
    Move,
    /// Move every source to the user's Trash or Recycle Bin.
    Trash,
    /// Remove every source permanently.
    DeletePermanently,
}

/// One operation request.
///
/// `sources` is in request order; a provider collapses duplicates and, for
/// [`OperationKind::Move`], [`OperationKind::Trash`], and
/// [`OperationKind::DeletePermanently`], drops a source that lies inside
/// another source directory. `destination` is `Some` exactly for
/// [`OperationKind::Copy`] and [`OperationKind::Move`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperationRequest {
    /// What the operation does.
    pub kind: OperationKind,
    /// The entries to act on, in request order.
    pub sources: Vec<VfsPath>,
    /// The folder to copy or move into; `None` for `Trash` and
    /// `DeletePermanently`.
    pub destination: Option<VfsPath>,
}

/// Something that happened during an operation.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum OperationEvent {
    /// Progress of the operation as a whole.
    ///
    /// Both byte values are cumulative, never decrease, and always satisfy
    /// `bytes_done <= bytes_total`. `current` is the source of the Item in
    /// progress, or `None` between Items.
    Progress {
        /// Items finished, successfully or not.
        items_done: u64,
        /// Items in the operation after collapsing.
        items_total: u64,
        /// Bytes copied so far.
        bytes_done: u64,
        /// Bytes the operation will copy, as far as it knows.
        bytes_total: u64,
        /// The source of the Item in progress.
        current: Option<VfsPath>,
    },
    /// One entry inside an Item was left out, and the Item otherwise
    /// completed: a special file or a link a copy could not recreate.
    Skipped {
        /// The entry that was left out.
        path: VfsPath,
        /// Why it was left out.
        error: EngineError,
    },
    /// One Item failed. Later Items still run unless the operation was
    /// cancelled or panicked.
    ItemFailed {
        /// The Item's top-level source.
        source: VfsPath,
        /// Why it failed.
        error: EngineError,
        /// Entries the engine created for this Item that still exist: the
        /// complete copy of a move whose source could not be deleted, or the
        /// entries rollback could not remove. Empty after a clean rollback.
        remaining: Vec<VfsPath>,
    },
    /// The operation ended. Always the last event.
    Finished(OperationSummary),
}

/// How an operation ended.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OperationSummary {
    /// Items that succeeded, in request order.
    pub completed: Vec<CompletedItem>,
    /// Items that failed, equal to the number of `ItemFailed` events.
    pub failed: u64,
    /// Entries left out, equal to the number of `Skipped` events.
    pub skipped: u64,
    /// Whether the operation stopped before its Items were exhausted.
    pub cancelled: bool,
}

/// One Item that succeeded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletedItem {
    /// The Item's top-level source.
    pub source: VfsPath,
    /// The new entry for a copy or move; `None` for Trash and delete.
    pub result: Option<Entry>,
}
