//! Platform-neutral contracts for Morph's filesystem layer.
//!
//! This crate defines the types every filesystem operation flows through and
//! nothing else: no platform code, no providers, no watchers. Implementations
//! live in `engine-fs-local` and the `engine-platform-*` crates.
//!
//! # Invariants
//!
//! - Every public fallible operation returns [`Result`]; none of them panic on
//!   filesystem input, missing paths, or denied permissions.
//! - Paths cross this boundary as [`VfsPath`] handles. Display strings are
//!   lossy, for logs and UI only, and are never looked up or compared. The two
//!   deliberate string fields are [`EngineError::InvalidPath`], which exists
//!   precisely because an input failed to become a handle, and
//!   [`Entry::symlink_target`], which is a hint for presentation.
//! - Path normalisation is lexical. It never consults the disk, so it does not
//!   resolve symlinks or reparse points; that is the provider's job.
//! - The engine does not sort, filter, or interpret content. Ordering and
//!   presentation belong to the view layer, which is why [`VfsPath`] is not
//!   [`Ord`].

#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod dto;
pub mod error;
pub mod operation;
pub mod path;
pub mod vfs;

pub use dto::{
    ChangeEvent, DirectoryPage, DiskSpace, Entry, EntryDetails, EntryId, EntryKind, FileReadResult,
    ListOptions, ProviderId, ReadOptions, Root, RootId, RootKind, Timestamp, WatchOptions,
};
pub use error::{EngineError, IoKind, NameRule, Result};
pub use operation::{
    CompletedItem, OperationEvent, OperationKind, OperationRequest, OperationSummary,
};
pub use path::VfsPath;
pub use vfs::{OperationHandle, OperationStream, Vfs, WatchHandle, WatchStream, WriteMode};
