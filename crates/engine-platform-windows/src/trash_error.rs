//! The `HRESULT` row of the Trash error table, as a pure function.
//!
//! `trash` reports a per-item shell failure as `Error::Os { code, description }`,
//! where `code` is the `HRESULT` the interface returned. Only the `WIN32`
//! facility (`0x8007_xxxx`) carries an operating-system error the engine can
//! classify; every other facility — the shell's copy-engine codes
//! (`0x8027_xxxx`) and the plain `E_*` failures among them — means nothing
//! outside the interface that produced it, so it reaches the caller as
//! [`PlatformError::Io`] with [`IoKind::Other`].
//!
//! The decoding is a pure function of the integer, so it is compiled on *every*
//! target and its rows are unit-tested on the host as well as in the Windows VM.
//! [`crate::trash`] adds the rows of the other `trash::Error` variants, which
//! need that crate and so cannot be built off Windows.

use engine_core::IoKind;
use engine_fs_local::spi::PlatformError;

/// `FACILITY_WIN32`: the low 16 bits are an `ERROR_*` code.
const FACILITY_WIN32: u32 = 0x7;

/// The facility field of an `HRESULT`, between the severity bit and the code.
const FACILITY_MASK: u32 = 0x1FFF;

/// The `ERROR_*` code field of an `HRESULT`.
const CODE_MASK: u32 = 0xFFFF;

/// Classifies one `trash::Error::Os` pair: the `HRESULT` and the description
/// `trash` wrote for it.
///
/// `ERROR_FILE_NOT_FOUND` and `ERROR_PATH_NOT_FOUND` map to
/// [`PlatformError::NotFound`], `ERROR_ACCESS_DENIED` to
/// [`PlatformError::PermissionDenied`], and the two sharing codes to
/// [`PlatformError::Io`] with [`IoKind::Busy`] — a locked file is "in use", not
/// a broken disk. Everything else is [`IoKind::Other`] carrying the crate's
/// description, which for a copy-engine failure names the reason from
/// `sherrors.h`.
///
/// Total and panic-free: any `i32` becomes some [`PlatformError`].
pub(crate) fn from_os_code(code: i32, description: &str) -> PlatformError {
    let raw = code as u32;
    if (raw >> 16) & FACILITY_MASK != FACILITY_WIN32 {
        return PlatformError::Io {
            kind: IoKind::Other,
            message: description.to_owned(),
        };
    }

    match raw & CODE_MASK {
        // `ERROR_FILE_NOT_FOUND` and `ERROR_PATH_NOT_FOUND`.
        2 | 3 => PlatformError::NotFound,
        // `ERROR_ACCESS_DENIED`.
        5 => PlatformError::PermissionDenied,
        // `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`.
        32 | 33 => PlatformError::Io {
            kind: IoKind::Busy,
            message: description.to_owned(),
        },
        _ => PlatformError::Io {
            kind: IoKind::Other,
            message: description.to_owned(),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `HRESULT` a `WIN32` facility code comes out as, e.g.
    /// `0x8007_0005` for `ERROR_ACCESS_DENIED`.
    fn hresult(code: u32) -> i32 {
        (0x8000_0000u32 | (FACILITY_WIN32 << 16) | code) as i32
    }

    #[test]
    fn a_missing_file_is_not_found() {
        // `ERROR_FILE_NOT_FOUND`: the entry vanished between the existence
        // check and the shell's own call.
        assert_eq!(
            from_os_code(hresult(2), "windows error: the file does not exist"),
            PlatformError::NotFound
        );
    }

    #[test]
    fn a_missing_folder_is_not_found() {
        // `ERROR_PATH_NOT_FOUND`.
        assert_eq!(
            from_os_code(hresult(3), "windows error: the path does not exist"),
            PlatformError::NotFound
        );
    }

    #[test]
    fn access_denied_is_permission_denied() {
        // `ERROR_ACCESS_DENIED`.
        assert_eq!(
            from_os_code(hresult(5), "windows error: access is denied"),
            PlatformError::PermissionDenied
        );
    }

    #[test]
    fn a_locked_entry_is_busy() {
        // `ERROR_SHARING_VIOLATION` and `ERROR_LOCK_VIOLATION`: another process
        // holds the entry, which the UI shows as "in use".
        for code in [32, 33] {
            assert_eq!(
                from_os_code(hresult(code), "windows error: held open"),
                PlatformError::Io {
                    kind: IoKind::Busy,
                    message: "windows error: held open".to_owned(),
                },
                "code {code}"
            );
        }
    }

    #[test]
    fn another_win32_code_keeps_the_description() {
        // `ERROR_DISK_FULL` (112) is not one of the rows, so the crate's
        // description is all the engine can pass on.
        assert_eq!(
            from_os_code(hresult(112), "windows error: the disk is full"),
            PlatformError::Io {
                kind: IoKind::Other,
                message: "windows error: the disk is full".to_owned(),
            }
        );
    }

    #[test]
    fn another_facility_is_not_read_as_a_win32_code() {
        // `COPYENGINE_E_*` lives in `FACILITY_SHELL` (0x27) and its low bits
        // collide with the `WIN32` rows: `0x8027_0005` is not access denied.
        // `E_ACCESSDENIED` (0x8000_4005) is `FACILITY_NULL`, likewise not.
        for code in [0x8027_0005u32, 0x8000_4005] {
            assert_eq!(
                from_os_code(code as i32, "windows error: the item was skipped"),
                PlatformError::Io {
                    kind: IoKind::Other,
                    message: "windows error: the item was skipped".to_owned(),
                },
                "hresult {code:#010x}"
            );
        }
    }
}
