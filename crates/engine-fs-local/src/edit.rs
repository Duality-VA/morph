//! The synchronous bodies of `create_dir` and `rename`.
//!
//! Both run on a blocking thread, after the provider has checked the scope,
//! the name rules, and the no-op case on the caller's thread. Every path here
//! names the entry the caller asked about, so an error message points at the
//! right one.

use engine_core::{EngineError, Entry, ProviderId, Result, VfsPath};

use crate::error::to_engine;
use crate::provider::stat_blocking;
use crate::spi::{PlatformError, PlatformFs};

/// Creates one directory and returns its entry.
pub(crate) fn create_dir_blocking<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
    parent: &VfsPath,
    target: &VfsPath,
) -> Result<Entry> {
    match platform.create_dir(target.as_path()) {
        Ok(()) => stat_blocking(platform, provider, target),
        Err(PlatformError::AlreadyExists) => Err(EngineError::AlreadyExists {
            path: target.clone(),
        }),
        Err(PlatformError::NotFound) => Err(EngineError::NotFound {
            path: parent.clone(),
        }),
        Err(PlatformError::NotDirectory) => Err(EngineError::NotDirectory {
            path: parent.clone(),
        }),
        Err(other) => Err(to_engine(other, "create_dir", target)),
    }
}

/// Renames one entry within its folder and returns the new entry.
pub(crate) fn rename_blocking<P: PlatformFs + ?Sized>(
    platform: &P,
    provider: &ProviderId,
    path: &VfsPath,
    target: &VfsPath,
) -> Result<Entry> {
    match platform.rename_noreplace(path.as_path(), target.as_path()) {
        Ok(()) => stat_blocking(platform, provider, target),
        Err(PlatformError::AlreadyExists) => Err(EngineError::AlreadyExists {
            path: target.clone(),
        }),
        Err(PlatformError::NotFound) => Err(EngineError::NotFound { path: path.clone() }),
        Err(other) => Err(to_engine(other, "rename", path)),
    }
}
