//! Mapping from platform errors to `EngineError` with operation and path
//! context.

// `EngineError`, `VfsPath`, and `Result` come from engine-core.
use engine_core::{EngineError, IoKind, VfsPath};

use crate::spi::PlatformError;

/// Converts a [`PlatformError`] into an [`EngineError`] for operation `op` on
/// `path`.
///
/// `NotFound`, `PermissionDenied`, `NotDirectory`, and `IsDirectory` carry the
/// requested path. `Io` becomes `"{op} {path}: {message}"`. `InvalidPath` and
/// `Unsupported` keep their detail and prefix it with `"{op}: "`.
/// `AlreadyExists` carries the path. `CrossDevice` has no engine variant of
/// its own — it is an internal signal for the move fallback — so it becomes
/// `Io { Other }` naming `"{op} {path}: cross-device rename"`. The function is
/// total and never panics.
// Builds `EngineError` variants and reads `VfsPath::display`.
pub(crate) fn to_engine(err: PlatformError, op: &str, path: &VfsPath) -> EngineError {
    match err {
        PlatformError::NotFound => EngineError::NotFound { path: path.clone() },
        PlatformError::PermissionDenied => EngineError::PermissionDenied { path: path.clone() },
        PlatformError::NotDirectory => EngineError::NotDirectory { path: path.clone() },
        PlatformError::IsDirectory => EngineError::IsDirectory { path: path.clone() },
        PlatformError::AlreadyExists => EngineError::AlreadyExists { path: path.clone() },
        PlatformError::CrossDevice => EngineError::io(
            IoKind::Other,
            format!("{op} {}: cross-device rename", path.display()),
        ),
        PlatformError::InvalidPath { reason } => {
            EngineError::invalid_path(path.display(), format!("{op}: {reason}"))
        }
        PlatformError::Unsupported { operation } => {
            EngineError::unsupported(format!("{op}: {operation}"))
        }
        PlatformError::Io { kind, message } => {
            EngineError::io(kind, format!("{op} {}: {message}", path.display()))
        }
    }
}

/// Converts a [`PlatformError`] keeping an `Unsupported` operation name exactly
/// as the platform reported it.
///
/// The shell matches `Unsupported { operation: "trash" }` exactly, and the
/// engine's own copy errors (`copy.special_file`, `copy.junction`) are matched
/// the same way, so those calls must not be prefixed with `"{op}: "`.
// Used by the operation engine (Task 9) to keep `trash`, `copy.special_file`,
// and `copy.junction` unprefixed.
#[allow(dead_code)]
pub(crate) fn to_engine_exact_unsupported(
    err: PlatformError,
    op: &str,
    path: &VfsPath,
) -> EngineError {
    match err {
        PlatformError::Unsupported { operation } => EngineError::Unsupported { operation },
        other => to_engine(other, op, path),
    }
}

/// Converts a [`PlatformError`] from `PlatformFs::roots`, which has no path.
///
/// Every variant becomes `EngineError::Io` with a message that starts with
/// `roots:`, because the path-carrying variants have no path to report.
// Builds `EngineError::Io`.
pub(crate) fn roots_to_engine(err: PlatformError) -> EngineError {
    // A `roots` failure has no path, but it can still be classified: a
    // permission denial on a mount table is `Other`, not silently flattened.
    let kind = match err {
        PlatformError::Io { kind, .. } => kind,
        _ => IoKind::Other,
    };
    EngineError::io(kind, format!("roots: {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    // `ProviderId` comes from engine-core.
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
                kind: IoKind::DiskFull,
                message: "disk on fire".into(),
            },
            "list",
            &p,
        );
        // The platform's classification survives the mapping: this is the
        // property that makes `IoKind` worth having.
        assert_eq!(
            got,
            EngineError::Io {
                kind: IoKind::DiskFull,
                message: format!("list {}: disk on fire", p.display())
            }
        );
    }

    #[test]
    fn io_kind_is_forwarded_unchanged_for_every_kind() {
        let p = path();
        for kind in [
            IoKind::DiskFull,
            IoKind::ReadOnly,
            IoKind::TimedOut,
            IoKind::Busy,
            IoKind::Other,
        ] {
            let got = to_engine(
                PlatformError::Io {
                    kind,
                    message: "m".into(),
                },
                "stat",
                &p,
            );
            match got {
                EngineError::Io { kind: got, .. } => assert_eq!(got, kind),
                other => panic!("expected Io, got {other:?}"),
            }
        }
    }

    #[test]
    fn already_exists_carries_path() {
        let p = path();
        assert_eq!(
            to_engine(PlatformError::AlreadyExists, "create_dir", &p),
            EngineError::AlreadyExists { path: p }
        );
    }

    #[test]
    fn cross_device_becomes_io_other_naming_op_and_path() {
        let p = path();
        assert_eq!(
            to_engine(PlatformError::CrossDevice, "rename", &p),
            EngineError::Io {
                kind: IoKind::Other,
                message: format!("rename {}: cross-device rename", p.display())
            }
        );
    }

    #[test]
    fn exact_unsupported_keeps_the_operation_name() {
        let p = path();
        assert_eq!(
            to_engine_exact_unsupported(
                PlatformError::Unsupported {
                    operation: "trash".into()
                },
                "trash",
                &p
            ),
            EngineError::Unsupported {
                operation: "trash".into()
            }
        );
        // Every other variant goes through the normal mapping.
        assert_eq!(
            to_engine_exact_unsupported(PlatformError::NotFound, "trash", &p),
            EngineError::NotFound { path: p }
        );
    }

    #[test]
    fn roots_io_starts_with_roots_prefix() {
        let got = roots_to_engine(PlatformError::Io {
            kind: IoKind::ReadOnly,
            message: "no mounts".into(),
        });
        assert_eq!(
            got,
            EngineError::Io {
                kind: IoKind::ReadOnly,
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
                kind: IoKind::Other,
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

    /// Every `IoKind`, listed explicitly because the enum is
    /// `#[non_exhaustive]` and a new kind should be a deliberate edit here.
    fn io_kind() -> impl Strategy<Value = IoKind> {
        prop::sample::select(vec![
            IoKind::DiskFull,
            IoKind::ReadOnly,
            IoKind::TimedOut,
            IoKind::Busy,
            IoKind::Other,
        ])
    }

    fn platform_error() -> impl Strategy<Value = PlatformError> {
        prop_oneof![
            Just(PlatformError::NotFound),
            Just(PlatformError::PermissionDenied),
            Just(PlatformError::NotDirectory),
            Just(PlatformError::IsDirectory),
            Just(PlatformError::AlreadyExists),
            Just(PlatformError::CrossDevice),
            any::<String>().prop_map(|reason| PlatformError::InvalidPath { reason }),
            any::<String>().prop_map(|operation| PlatformError::Unsupported { operation }),
            (io_kind(), any::<String>())
                .prop_map(|(kind, message)| PlatformError::Io { kind, message }),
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
        // Feature: engine-operations, Property 6: Error mapping is total
        // **Validates: Requirements 4.5, 4.6, 4.7, 4.8, 4.9, 24.6**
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
                | (PlatformError::IsDirectory, EngineError::IsDirectory { path: p })
                | (PlatformError::AlreadyExists, EngineError::AlreadyExists { path: p }) => {
                    prop_assert_eq!(p, path);
                }
                (PlatformError::CrossDevice, EngineError::Io { kind, message }) => {
                    prop_assert_eq!(kind, IoKind::Other);
                    prop_assert!(message.contains(&op));
                    prop_assert!(message.contains(&path.display()));
                    prop_assert!(message.contains("cross-device rename"));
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
                (PlatformError::Io { kind, message }, EngineError::Io { kind: k, message: m }) => {
                    // The classification is forwarded, never re-derived.
                    prop_assert_eq!(k, kind);
                    prop_assert!(m.contains(&op));
                    prop_assert!(m.contains(&path.display()));
                    prop_assert!(m.contains(&message));
                }
                (err, got) => prop_assert!(false, "{err:?} mapped to wrong variant {got:?}"),
            }
        }

        // Feature: engine-operations, Property 6: Error mapping is total
        // **Validates: Requirements 4.5, 4.6, 4.7, 4.8, 4.9, 24.6**
        #[test]
        fn p4_roots_to_engine_is_always_io_with_roots_prefix(err in platform_error()) {
            match roots_to_engine(err) {
                EngineError::Io { message, .. } => prop_assert!(message.starts_with("roots:")),
                other => prop_assert!(false, "expected Io, got {other:?}"),
            }
        }

        // Feature: engine-operations, Property 6: Error mapping is total
        // **Validates: Requirements 4.5, 4.6, 4.7, 4.8, 4.9, 24.6**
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
                ErrorKind::AlreadyExists => got == PlatformError::AlreadyExists,
                ErrorKind::CrossesDevices => got == PlatformError::CrossDevice,
                ErrorKind::InvalidInput | ErrorKind::InvalidFilename => {
                    matches!(got, PlatformError::InvalidPath { .. })
                }
                ErrorKind::Unsupported => matches!(got, PlatformError::Unsupported { .. }),
                // The kind-carrying arms: the classification must land in the
                // right `IoKind`, not merely in `Io`.
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
                    matches!(got, PlatformError::Io { kind: IoKind::DiskFull, .. })
                }
                ErrorKind::ReadOnlyFilesystem => {
                    matches!(got, PlatformError::Io { kind: IoKind::ReadOnly, .. })
                }
                ErrorKind::TimedOut => {
                    matches!(got, PlatformError::Io { kind: IoKind::TimedOut, .. })
                }
                ErrorKind::ResourceBusy => {
                    matches!(got, PlatformError::Io { kind: IoKind::Busy, .. })
                }
                _ => matches!(got, PlatformError::Io { .. }),
            };
            prop_assert!(ok, "{kind:?} classified as {got:?}");
        }
    }
}
