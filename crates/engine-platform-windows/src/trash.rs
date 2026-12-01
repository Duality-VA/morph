//! Moving one entry to the Recycle Bin, through the `trash` crate.
//!
//! The flow is the list of design §8.3, in order:
//!
//! 1. **The entry must exist.** `trash` answers a missing entry with
//!    `CouldNotAccess`, which the table only has
//!    [`PlatformError::PermissionDenied`] for; "not found" is the truthful
//!    answer and the one the caller's error message needs.
//! 2. **A removable volume or a network share is refused** with
//!    [`PlatformError::Unsupported`]. Its bin does not restore the entry for the
//!    user — a USB stick is unplugged, a share belongs to another machine — so
//!    the shell says Trash is unavailable instead of deleting the entry or
//!    copying it to another volume.
//! 3. **The Recycle Bin policy is read** through [`crate::recycle_policy`]: a
//!    volume whose bin is disabled (`NukeOnDelete`) or whose capacity
//!    (`MaxCapacity`, in megabytes) will not keep the entry is refused with
//!    [`PlatformError::Unsupported`] too, because the shell deletes such an
//!    entry permanently **and reports success**, so the outcome cannot be
//!    detected after the call. A directory is measured by its tree size, with
//!    a walk bounded by the capacity; an unreadable tree is refused.
//! 4. **Otherwise `trash::delete` runs** on the plain spelling of the path. The
//!    shell parses names with `SHCreateItemFromParsingName`, which does not
//!    accept `\\?\`, so [`strip_verbatim`] hands it `C:\…`.
//!
//! `trash` initialises COM as a single-threaded apartment on the calling thread
//! (the `coinit_apartmentthreaded` feature in the root manifest), which is the
//! `morph-op` thread. A thread that already initialised COM in another
//! apartment makes that call fail, and the crate panics rather than returning an
//! error; the operation runner's per-Item `catch_unwind` turns that into a
//! failed Item.
//!
//! The `HRESULT` row of the error table lives in [`crate::trash_error`], which
//! is compiled on every target so it can be unit-tested off Windows.

use std::path::Path;

use engine_core::{IoKind, RootKind};
use engine_fs_local::spi::{PlatformError, PlatformResult};

use crate::error::platform_error;
use crate::path::{strip_verbatim, to_verbatim};
use crate::recycle_policy;
use crate::trash_error::from_os_code;
use crate::volumes::volume_kind;

/// Moves one entry — a link as the link — to the Recycle Bin.
///
/// Returns exactly [`PlatformError::Unsupported`] with operation `trash`, and
/// touches nothing, for a removable volume or a network share, and for a
/// volume whose Recycle Bin is disabled or will not keep the entry. A missing
/// entry is [`PlatformError::NotFound`].
pub(crate) fn trash(path: &Path) -> PlatformResult<()> {
    // The verbatim form is what names `trail.` or `nul.txt` correctly, and
    // `symlink_metadata` reports a link itself: a dangling link is an existing
    // entry and is trashed as the link, leaving its target alone.
    let native = to_verbatim(path);
    let meta = std::fs::symlink_metadata(native.as_ref()).map_err(|err| platform_error(&err))?;

    // `volume_kind` answers `None` for a volume type no user browses (a RAM
    // disk, say); the refusal is only for the two kinds whose bin cannot be
    // trusted.
    if let Some(RootKind::Removable | RootKind::Network) = volume_kind(path) {
        return Err(PlatformError::Unsupported {
            operation: "trash".to_owned(),
        });
    }

    // The Recycle Bin policy, read before the shell is involved: a disabled
    // bin (`NukeOnDelete`) and an entry the bin's capacity (`MaxCapacity`, in
    // megabytes) will not keep are deleted permanently, and the shell reports
    // that as success, so it cannot be detected after the call. A file is
    // checked by its own length, a directory by its tree size (the walk stops
    // once the capacity is crossed), a link as itself.
    if recycle_policy::refusal_for(path, &meta).is_some() {
        return Err(PlatformError::Unsupported {
            operation: "trash".to_owned(),
        });
    }

    // A prefix `strip_verbatim` cannot strip — a UNC or volume-GUID spelling —
    // has no plain equivalent and is passed on unchanged; `trash` canonicalises
    // the parent itself.
    let plain = strip_verbatim(native.into_owned());
    trash::delete(&plain).map_err(|err| from_trash_error(&err))
}

/// Puts the newest Recycle Bin item that came from `path` back at `path`.
///
/// `trash` starts COM on the calling thread, and it panics, instead of
/// returning an error, on a thread already in another apartment, so the call
/// is wrapped and a panic is an error. A file already at `path` is never
/// replaced: that is `AlreadyExists`.
pub(crate) fn restore(path: &Path) -> PlatformResult<()> {
    let plain = strip_verbatim(to_verbatim(path).into_owned());
    let attempt = std::panic::catch_unwind(|| {
        let items = trash::os_limited::list().map_err(|err| from_trash_error(&err))?;
        let newest = items
            .into_iter()
            .filter(|item| item.original_path() == plain)
            .max_by_key(|item| item.time_deleted)
            .ok_or(PlatformError::NotFound)?;
        trash::os_limited::restore_all([newest]).map_err(from_restore_error)
    });
    attempt.unwrap_or_else(|_| {
        Err(PlatformError::Io {
            kind: IoKind::Other,
            message: "the Recycle Bin could not be opened from this thread".to_owned(),
        })
    })
}

/// Maps a restore error: a collision means an entry already sits at the
/// original path, so it is the one case that is not in the shared table.
fn from_restore_error(err: trash::Error) -> PlatformError {
    match err {
        trash::Error::RestoreCollision { .. } => PlatformError::AlreadyExists,
        other => from_trash_error(&other),
    }
}

/// Maps one [`trash::Error`] to a [`PlatformError`], per the table of design
/// §8.3.
fn from_trash_error(err: &trash::Error) -> PlatformError {
    match err {
        // What the shell reports per item: an `HRESULT`.
        trash::Error::Os { code, description } => from_os_code(*code, description),
        // The entry cannot be read at all. The existence check just above
        // passed, so it was removed or a permission changed in between; the
        // table has no better answer than the denial.
        trash::Error::CouldNotAccess { .. } => PlatformError::PermissionDenied,
        // `trash` canonicalises the parent, so this is a parent that is gone.
        trash::Error::CanonicalizePath { .. } => PlatformError::NotFound,
        trash::Error::TargetedRoot => PlatformError::InvalidPath {
            reason: "cannot move a root to the Trash".to_owned(),
        },
        trash::Error::ConvertOsString { .. } => PlatformError::InvalidPath {
            reason: "this name cannot be passed to the Trash".to_owned(),
        },
        trash::Error::Unknown { description } => PlatformError::Io {
            kind: IoKind::Other,
            message: description.clone(),
        },
        // The restore-only variants, and any variant behind a feature this
        // build does not enable: no row exists, so the crate's own rendering is
        // all the engine can pass on.
        other => PlatformError::Io {
            kind: IoKind::Other,
            message: other.to_string(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;
    use std::path::PathBuf;

    // These rows are values, not syscalls, but the `trash::Error` type itself
    // only exists for a Windows build of the crate: they run in the Windows VM.
    // The `HRESULT` row runs on every target, in `crate::trash_error`.

    #[test]
    fn a_root_is_an_invalid_path() {
        assert_eq!(
            from_trash_error(&trash::Error::TargetedRoot),
            PlatformError::InvalidPath {
                reason: "cannot move a root to the Trash".to_owned(),
            }
        );
    }

    #[test]
    fn a_name_the_shell_cannot_take_is_an_invalid_path() {
        let err = trash::Error::ConvertOsString {
            original: OsString::from("a\u{0}b"),
        };
        assert_eq!(
            from_trash_error(&err),
            PlatformError::InvalidPath {
                reason: "this name cannot be passed to the Trash".to_owned(),
            }
        );
    }

    #[test]
    fn an_unreadable_entry_is_permission_denied() {
        let err = trash::Error::CouldNotAccess {
            target: r"C:\locked".to_owned(),
        };
        assert_eq!(from_trash_error(&err), PlatformError::PermissionDenied);
    }

    #[test]
    fn a_vanished_parent_is_not_found() {
        let err = trash::Error::CanonicalizePath {
            original: PathBuf::from(r"C:\gone"),
        };
        assert_eq!(from_trash_error(&err), PlatformError::NotFound);
    }

    #[test]
    fn a_restore_collision_is_already_exists() {
        let err = trash::Error::RestoreCollision {
            path: PathBuf::from(r"C:\already-there"),
            remaining_items: vec![],
        };
        assert_eq!(from_restore_error(err), PlatformError::AlreadyExists);
    }

    #[test]
    fn an_unknown_failure_keeps_the_crates_description() {
        let err = trash::Error::Unknown {
            description: "Some operations were aborted".to_owned(),
        };
        assert_eq!(
            from_trash_error(&err),
            PlatformError::Io {
                kind: IoKind::Other,
                message: "Some operations were aborted".to_owned(),
            }
        );
    }
}
