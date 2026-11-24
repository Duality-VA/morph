//! Windows error classification.
//!
//! `PlatformError::from_io` already maps the common `io::ErrorKind`s. Windows
//! adds three classes the engine cares about that are easy to miss:
//!
//! - **A file held open by another process.** The UI shows that as "in use",
//!   not as a broken disk, so it must arrive as [`IoKind::Busy`].
//! - **Something already in the way.** `create_dir`, `create_new`,
//!   `create_symlink`, and `rename_noreplace` report it from a creating or a
//!   non-replacing call, and the engine answers with "keep both" rather than
//!   with a generic I/O failure.
//! - **A rename across volumes.** The engine turns it into the copy-then-delete
//!   fallback of a move, which it cannot do if the failure looks like any other
//!   I/O error.
//!
//! The raw codes are checked before the generic mapping because they are not
//! guaranteed to surface as the matching `ErrorKind` on every toolchain.

use engine_core::IoKind;
use engine_fs_local::spi::PlatformError;

/// `ERROR_SHARING_VIOLATION` — another handle holds the file.
const ERROR_SHARING_VIOLATION: i32 = 32;

/// `ERROR_LOCK_VIOLATION` — a byte range is locked.
const ERROR_LOCK_VIOLATION: i32 = 33;

/// `ERROR_FILE_EXISTS` — a file already has the target name.
const ERROR_FILE_EXISTS: i32 = 80;

/// `ERROR_ALREADY_EXISTS` — an entry, possibly a directory, already has the
/// target name.
const ERROR_ALREADY_EXISTS: i32 = 183;

/// `ERROR_NOT_SAME_DEVICE` — source and target are on different volumes.
const ERROR_NOT_SAME_DEVICE: i32 = 17;

/// `ERROR_PRIVILEGE_NOT_HELD` — the process lacks a privilege the call needs,
/// such as `SeCreateSymbolicLinkPrivilege`.
const ERROR_PRIVILEGE_NOT_HELD: i32 = 1314;

/// Classifies an OS error, then defers to the shared mapping.
///
/// Total and panic-free: every error becomes some [`PlatformError`].
pub(crate) fn platform_error(err: &std::io::Error) -> PlatformError {
    match err.raw_os_error() {
        Some(ERROR_SHARING_VIOLATION) | Some(ERROR_LOCK_VIOLATION) => PlatformError::Io {
            kind: IoKind::Busy,
            message: err.to_string(),
        },
        // A creating call or a non-replacing rename found something in the way.
        // `CreateDirectory` and `CREATE_NEW` report 183, a file created with
        // `CreateFile` reports 80; both mean "already exists" to the engine.
        Some(ERROR_FILE_EXISTS) | Some(ERROR_ALREADY_EXISTS) => PlatformError::AlreadyExists,
        // `MoveFileExW` without `MOVEFILE_COPY_ALLOWED` refuses to cross
        // volumes, which is exactly what the engine's fallback needs to know.
        Some(ERROR_NOT_SAME_DEVICE) => PlatformError::CrossDevice,
        // Reported when the process may not create a symlink and is not
        // elevated; the caller reports the entry as skipped rather than failed.
        Some(ERROR_PRIVILEGE_NOT_HELD) => PlatformError::PermissionDenied,
        _ => PlatformError::from_io(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};

    #[test]
    fn sharing_violation_is_busy() {
        let err = Error::from_raw_os_error(ERROR_SHARING_VIOLATION);
        assert_eq!(
            platform_error(&err),
            PlatformError::Io {
                kind: IoKind::Busy,
                message: err.to_string(),
            }
        );
    }

    #[test]
    fn lock_violation_is_busy() {
        let err = Error::from_raw_os_error(ERROR_LOCK_VIOLATION);
        assert_eq!(
            platform_error(&err),
            PlatformError::Io {
                kind: IoKind::Busy,
                message: err.to_string(),
            }
        );
    }

    #[test]
    fn file_exists_is_already_exists() {
        // `ERROR_FILE_EXISTS`, what `CREATE_NEW` or `MoveFileExW` reports for a
        // file that already has the name.
        let err = Error::from_raw_os_error(ERROR_FILE_EXISTS);
        assert_eq!(platform_error(&err), PlatformError::AlreadyExists);
    }

    #[test]
    fn already_exists_is_already_exists() {
        // `ERROR_ALREADY_EXISTS`, what `CreateDirectory` reports for a folder.
        let err = Error::from_raw_os_error(ERROR_ALREADY_EXISTS);
        assert_eq!(platform_error(&err), PlatformError::AlreadyExists);
    }

    #[test]
    fn not_same_device_is_cross_device() {
        let err = Error::from_raw_os_error(ERROR_NOT_SAME_DEVICE);
        assert_eq!(platform_error(&err), PlatformError::CrossDevice);
    }

    #[test]
    fn privilege_not_held_is_permission_denied() {
        // Creating a symlink without `SeCreateSymbolicLinkPrivilege`.
        let err = Error::from_raw_os_error(ERROR_PRIVILEGE_NOT_HELD);
        assert_eq!(platform_error(&err), PlatformError::PermissionDenied);
    }

    #[test]
    fn other_errors_fall_through_to_the_shared_mapping() {
        let not_found = Error::from(ErrorKind::NotFound);
        assert_eq!(platform_error(&not_found), PlatformError::NotFound);

        let denied = Error::from(ErrorKind::PermissionDenied);
        assert_eq!(platform_error(&denied), PlatformError::PermissionDenied);
    }
}
