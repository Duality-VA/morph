//! Directory listing shared by copy, delete, and the counting walk.
//!
//! [`list_dir_checked`] reads one directory completely, closes the cursor, and
//! then re-checks the directory's canonical path. That catches a directory
//! replaced by a link between `lstat` and `open_dir`, which would otherwise let
//! a delete remove the link target's contents. A narrower window remains
//! between this check and each removal; the SPI has no handle-relative calls to
//! close it (engine.md §5.6, D20).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use engine_core::EntryKind;

use crate::spi::{PlatformError, PlatformFs};

/// One child of a checked listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct WalkEntry {
    /// The entry's own name, in native form.
    pub(crate) name: OsString,
    /// What the entry is.
    pub(crate) kind: EntryKind,
    /// Size in bytes, when the platform reported one.
    pub(crate) size: Option<u64>,
}

/// Why a checked listing failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WalkError {
    /// The platform refused a call.
    Platform(PlatformError),
    /// The directory's canonical path differed from the expected one.
    Changed {
        /// The directory that moved.
        dir: PathBuf,
    },
}

/// Lists `dir`, then proves it still is `expected`.
pub(crate) fn list_dir_checked<P: PlatformFs + ?Sized>(
    platform: &P,
    dir: &Path,
    expected: &Path,
) -> Result<Vec<WalkEntry>, WalkError> {
    let mut cursor = platform.open_dir(dir).map_err(WalkError::Platform)?;
    let mut entries = Vec::new();
    loop {
        let batch = cursor.next_batch(256).map_err(WalkError::Platform)?;
        if batch.is_empty() {
            break;
        }
        for entry in batch {
            let (kind, size) = match entry.meta {
                Some(meta) => (meta.kind, meta.size),
                None => {
                    let meta = platform
                        .lstat(&dir.join(&entry.name))
                        .map_err(WalkError::Platform)?;
                    (meta.kind, meta.size)
                }
            };
            entries.push(WalkEntry {
                name: entry.name,
                kind,
                size,
            });
        }
    }
    drop(cursor);
    let actual = platform.canonicalize(dir).map_err(WalkError::Platform)?;
    if actual != expected {
        return Err(WalkError::Changed {
            dir: dir.to_path_buf(),
        });
    }
    Ok(entries)
}
