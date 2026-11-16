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
//! - Paths crossing this boundary are [`VfsPath`] handles, never display
//!   strings. Display strings are lossy and exist for presentation only.
//! - The engine does not sort, filter, or interpret content. Ordering and
//!   presentation belong to the view layer.

#![warn(missing_docs)]

pub mod dto;
pub mod error;
pub mod path;
pub mod vfs;

pub use dto::{
    ChangeEvent, DirectoryPage, Entry, EntryId, EntryKind, FileReadResult, ListOptions, ProviderId,
    ReadOptions, Root, RootId, RootKind, Timestamp, WatchOptions,
};
pub use error::{EngineError, Result};
pub use path::VfsPath;
pub use vfs::{Vfs, WatchHandle};

/// Historical name for [`Vfs`], kept so the engine specification and the code
/// agree while the rename settles.
pub use vfs::Vfs as FileSystemProvider;

/// Historical name for [`FileReadResult`].
pub use dto::FileReadResult as ReadResult;
