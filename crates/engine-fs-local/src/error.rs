//! Mapping from platform errors to `EngineError` with operation and path
//! context.

// MOR-5: `EngineError`, `VfsPath`, and `Result` come from engine-core.
use engine_core::{EngineError, IoKind, VfsPath};

use crate::spi::PlatformError;

/// Converts a [`PlatformError`] into an [`EngineError`] for operation `op` on
/// `path`.
///
/// `NotFound`, `PermissionDenied`, `NotDirectory`, and `IsDirectory` carry the
/// requested path. `Io` becomes `"{op} {path}: {message}"`. `InvalidPath` and
/// `Unsupported` keep their detail and prefix it with `"{op}: "`. The function
/// is total and never panics.
// MOR-5: builds `EngineError` variants and reads `VfsPath::display`.
pub(crate) fn to_engine(err: PlatformError, op: &str, path: &VfsPath) -> EngineError {
    match err {
        PlatformError::NotFound => EngineError::NotFound { path: path.clone() },
        PlatformError::PermissionDenied => EngineError::PermissionDenied { path: path.clone() },
        PlatformError::NotDirectory => EngineError::NotDirectory { path: path.clone() },
        PlatformError::IsDirectory => EngineError::IsDirectory { path: path.clone() },
        PlatformError::InvalidPath { reason } => {
            EngineError::invalid_path(path.display(), format!("{op}: {reason}"))
        }
        PlatformError::Unsupported { operation } => {
            EngineError::unsupported(format!("{op}: {operation}"))
        }
        PlatformError::Io { message } => EngineError::Io {
            kind: IoKind::Other,
            message: format!("{op} {}: {message}", path.display()),
        },
    }
}

/// Converts a [`PlatformError`] from `PlatformFs::roots`, which has no path.
///
/// Every variant becomes `EngineError::Io` with a message that starts with
/// `roots:`, because the path-carrying variants have no path to report.
// MOR-5: builds `EngineError::Io`.
pub(crate) fn roots_to_engine(err: PlatformError) -> EngineError {
    EngineError::Io {
        kind: IoKind::Other,
        message: format!("roots: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // MOR-5: `ProviderId` comes from engine-core.
    use engine_core::ProviderId;

    fn path() -> VfsPath {
        let abs = if cfg!(windows) { r"C:\a\b" } else { "/a/b" };
        match VfsPath::new(ProviderId::new("local"), abs) {
            Ok(p) => p,
            Err(e) => panic!("fixture path rejected: {e}"),
        }
    }

    #[test]
    fn not_found_carries_path() {
        let p = path();
        assert_eq!(
            to_engine(PlatformError::NotFound, "stat", &p),
            EngineError::NotFound { path: p }
        );
    }

    #[test]
    fn permission_denied_carries_path() {
        let p = path();
        assert_eq!(
            to_engine(PlatformError::PermissionDenied, "list", &p),
            EngineError::PermissionDenied { path: p }
        );
    }

    #[test]
    fn not_directory_carries_path() {
        let p = path();
        assert_eq!(
            to_engine(PlatformError::NotDirectory, "list", &p),
            EngineError::NotDirectory { path: p }
        );
    }

    #[test]
    fn is_directory_carries_path() {
        let p = path();
        assert_eq!(
            to_engine(PlatformError::IsDirectory, "read", &p),
            EngineError::IsDirectory { path: p }
        );
    }

    #[test]
    fn invalid_path_prefixes_reason_with_op() {
        let p = path();
        let got = to_engine(
            PlatformError::InvalidPath {
                reason: "bad byte".into(),
            },
            "stat",
            &p,
        );
        assert_eq!(
            got,
            EngineError::InvalidPath {
                path: p.display(),
                reason: "stat: bad byte".into(),
            }
        );
    }

    #[test]
    fn unsupported_prefixes_operation_with_op() {
        let got = to_engine(
            PlatformError::Unsupported {
                operation: "xattr".into(),
            },
            "read",
            &path(),
        );
        assert_eq!(
            got,
            EngineError::Unsupported {
                operation: "read: xattr".into()
            }
        );
    }

    #[test]
    fn io_message_has_op_path_and_message() {
        let p = path();
        let got = to_engine(
            PlatformError::Io {
                message: "disk on fire".into(),
            },
            "list",
            &p,
        );
        assert_eq!(
            got,
            EngineError::Io {
                kind: IoKind::Other,
                message: format!("list {}: disk on fire", p.display())
            }
        );
    }

    #[test]
    fn roots_io_starts_with_roots_prefix() {
        let got = roots_to_engine(PlatformError::Io {
            message: "no mounts".into(),
        });
        assert_eq!(
            got,
            EngineError::Io {
                kind: IoKind::Other,
                message: "roots: I/O error: no mounts".into()
            }
        );
    }

    #[test]
    fn roots_maps_every_variant_to_io_with_roots_prefix() {
        let all = [
            PlatformError::NotFound,
            PlatformError::PermissionDenied,
            PlatformError::NotDirectory,
            PlatformError::IsDirectory,
            PlatformError::InvalidPath { reason: "r".into() },
            PlatformError::Unsupported {
                operation: "o".into(),
            },
            PlatformError::Io {
                message: "m".into(),
            },
        ];
        for e in all {
            match roots_to_engine(e) {
                EngineError::Io { message, .. } => assert!(message.starts_with("roots:")),
                other => panic!("expected Io, got {other:?}"),
            }
        }
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use engine_core::ProviderId;
    use proptest::prelude::*;
    use std::io::ErrorKind;

    /// Every stable `io::ErrorKind`, listed explicitly. `ErrorKind` is
    /// `#[non_exhaustive]`, so a new std kind falls under the catch-all arm
    /// of `from_io` and is covered by the `Other` entry's expectation.
    const ALL_KINDS: &[ErrorKind] = &[
        ErrorKind::NotFound,
        ErrorKind::PermissionDenied,
        ErrorKind::ConnectionRefused,
        ErrorKind::ConnectionReset,
        ErrorKind::HostUnreachable,
        ErrorKind::NetworkUnreachable,
        ErrorKind::ConnectionAborted,
        ErrorKind::NotConnected,
        ErrorKind::AddrInUse,
        ErrorKind::AddrNotAvailable,
        ErrorKind::NetworkDown,
        ErrorKind::BrokenPipe,
        ErrorKind::AlreadyExists,
        ErrorKind::WouldBlock,
        ErrorKind::NotADirectory,
        ErrorKind::IsADirectory,
        ErrorKind::DirectoryNotEmpty,
        ErrorKind::ReadOnlyFilesystem,
        ErrorKind::StaleNetworkFileHandle,
        ErrorKind::InvalidInput,
        ErrorKind::InvalidData,
        ErrorKind::TimedOut,
        ErrorKind::WriteZero,
        ErrorKind::StorageFull,
        ErrorKind::NotSeekable,
        ErrorKind::QuotaExceeded,
        ErrorKind::FileTooLarge,
        ErrorKind::ResourceBusy,
        ErrorKind::ExecutableFileBusy,
        ErrorKind::Deadlock,
        ErrorKind::CrossesDevices,
        ErrorKind::TooManyLinks,
        ErrorKind::InvalidFilename,
        ErrorKind::ArgumentListTooLong,
        ErrorKind::Interrupted,
        ErrorKind::Unsupported,
        ErrorKind::UnexpectedEof,
        ErrorKind::OutOfMemory,
        ErrorKind::Other,
    ];

    fn platform_error() -> impl Strategy<Value = PlatformError> {
        prop_oneof![
            Just(PlatformError::NotFound),
            Just(PlatformError::PermissionDenied),
            Just(PlatformError::NotDirectory),
            Just(PlatformError::IsDirectory),
            any::<String>().prop_map(|reason| PlatformError::InvalidPath { reason }),
            any::<String>().prop_map(|operation| PlatformError::Unsupported { operation }),
            any::<String>().prop_map(|message| PlatformError::Io { message }),
        ]
    }

    /// An absolute, already-normalised path. Segments never start with `.`,
    /// so `VfsPath::new` cannot reject them.
    fn vfs_path() -> impl Strategy<Value = VfsPath> {
        let root = if cfg!(windows) { r"C:\" } else { "/" };
        prop::collection::vec("[a-zA-Z0-9_-][a-zA-Z0-9 _.-]{0,7}", 0..5).prop_map(move |segs| {
            let mut p = std::path::PathBuf::from(root);
            p.extend(segs);
            match VfsPath::new(ProviderId::new("local"), p) {
                Ok(v) => v,
                Err(e) => panic!("generated path rejected: {e}"),
            }
        })
    }

    proptest! {
        // Property P4: Error mapping totality
        // **Validates: Requirements 13.7**
        #[test]
        fn p4_to_engine_is_total_and_follows_the_table(
            err in platform_error(),
            op in any::<String>(),
            path in vfs_path(),
        ) {
            let got = to_engine(err.clone(), &op, &path);
            match (err, got) {
                (PlatformError::NotFound, EngineError::NotFound { path: p })
                | (PlatformError::PermissionDenied, EngineError::PermissionDenied { path: p })
                | (PlatformError::NotDirectory, EngineError::NotDirectory { path: p })
                | (PlatformError::IsDirectory, EngineError::IsDirectory { path: p }) => {
                    prop_assert_eq!(p, path);
                }
                (PlatformError::InvalidPath { reason }, EngineError::InvalidPath { path: p, reason: r }) => {
                    prop_assert_eq!(p, path.display());
                    prop_assert!(r.contains(&op));
                    prop_assert!(r.contains(&reason));
                }
                (PlatformError::Unsupported { operation }, EngineError::Unsupported { operation: o }) => {
                    prop_assert!(o.contains(&op));
                    prop_assert!(o.contains(&operation));
                }
                (PlatformError::Io { message }, EngineError::Io { message: m, .. }) => {
                    prop_assert!(m.contains(&op));
                    prop_assert!(m.contains(&path.display()));
                    prop_assert!(m.contains(&message));
                }
                (err, got) => prop_assert!(false, "{err:?} mapped to wrong variant {got:?}"),
            }
        }

        // Property P4: Error mapping totality
        // **Validates: Requirements 13.7**
        #[test]
        fn p4_roots_to_engine_is_always_io_with_roots_prefix(err in platform_error()) {
            match roots_to_engine(err) {
                EngineError::Io { message, .. } => prop_assert!(message.starts_with("roots:")),
                other => prop_assert!(false, "expected Io, got {other:?}"),
            }
        }

        // Property P4: Error mapping totality
        // **Validates: Requirements 13.7**
        #[test]
        fn p4_from_io_classifies_every_error_kind(
            kind in prop::sample::select(ALL_KINDS),
            msg in any::<String>(),
            with_message in any::<bool>(),
        ) {
            let io_err = if with_message {
                std::io::Error::new(kind, msg)
            } else {
                std::io::Error::from(kind)
            };
            let got = PlatformError::from_io(&io_err);
            let ok = match kind {
                ErrorKind::NotFound => got == PlatformError::NotFound,
                ErrorKind::PermissionDenied => got == PlatformError::PermissionDenied,
                ErrorKind::NotADirectory => got == PlatformError::NotDirectory,
                ErrorKind::IsADirectory => got == PlatformError::IsDirectory,
                ErrorKind::InvalidInput | ErrorKind::InvalidFilename => {
                    matches!(got, PlatformError::InvalidPath { .. })
                }
                ErrorKind::Unsupported => matches!(got, PlatformError::Unsupported { .. }),
                _ => matches!(got, PlatformError::Io { .. }),
            };
            prop_assert!(ok, "{kind:?} classified as {got:?}");
        }
    }
}
