//! Windows error classification.
//!
//! `PlatformError::from_io` already maps the common `io::ErrorKind`s. Windows
//! adds one class the engine cares about that is easy to miss: a file held open
//! by another process. The UI shows that as "in use", not as a broken disk, so
//! it must arrive as [`IoKind::Busy`].
//!
//! The two raw codes are checked before the generic mapping because they are
//! not guaranteed to surface as `ErrorKind::ResourceBusy` on every toolchain.

use engine_core::IoKind;
use engine_fs_local::spi::PlatformError;

/// `ERROR_SHARING_VIOLATION` — another handle holds the file.
const ERROR_SHARING_VIOLATION: i32 = 32;

/// `ERROR_LOCK_VIOLATION` — a byte range is locked.
const ERROR_LOCK_VIOLATION: i32 = 33;

/// Classifies an OS error, then defers to the shared mapping.
///
/// Total and panic-free: every error becomes some [`PlatformError`].
pub(crate) fn platform_error(err: &std::io::Error) -> PlatformError {
    match err.raw_os_error() {
        Some(ERROR_SHARING_VIOLATION) | Some(ERROR_LOCK_VIOLATION) => PlatformError::Io {
            kind: IoKind::Busy,
            message: err.to_string(),
        },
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
    fn other_errors_fall_through_to_the_shared_mapping() {
        let not_found = Error::from(ErrorKind::NotFound);
        assert_eq!(platform_error(&not_found), PlatformError::NotFound);

        let denied = Error::from(ErrorKind::PermissionDenied);
        assert_eq!(platform_error(&denied), PlatformError::PermissionDenied);
    }
}
