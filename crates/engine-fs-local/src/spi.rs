//! Synchronous platform SPI that `engine-platform-linux` and
//! `engine-platform-windows` implement.

use std::ffi::OsString;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

// `EntryKind`, `IoKind`, and `RootKind` come from engine-core.
use engine_core::{EntryKind, IoKind, RootKind};

/// Result of a platform call.
pub type PlatformResult<T> = std::result::Result<T, PlatformError>;

/// An operating-system failure, classified, without path or provider context.
///
/// EFL adds the operation name and the `VfsPath` when it converts a
/// `PlatformError` into an `EngineError`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlatformError {
    /// The path does not exist.
    NotFound,
    /// The operating system denied access.
    PermissionDenied,
    /// A directory was required but the path is not one.
    NotDirectory,
    /// A file was required but the path is a directory.
    IsDirectory,
    /// The path is malformed for this platform.
    InvalidPath {
        /// Human-readable explanation from the platform.
        reason: String,
    },
    /// The platform does not support the requested operation.
    Unsupported {
        /// Description of the unsupported operation.
        operation: String,
    },
    /// Any other I/O failure.
    ///
    /// `kind` carries the classification the platform worked out, so the engine
    /// can expose a matchable cause rather than only a message. `engine-core`
    /// rejects a bare string on purpose: "disk is full" has to be
    /// distinguishable from "the device went away" without parsing text.
    Io {
        /// What kind of failure the platform classified it as.
        kind: IoKind,
        /// Human-readable message from the operating system.
        message: String,
    },
}

impl PlatformError {
    /// Classifies a [`std::io::Error`] so every platform agrees on the mapping.
    ///
    /// `NotFound`, `PermissionDenied`, `NotADirectory`, and `IsADirectory` map
    /// to the variants of the same meaning. `InvalidInput` and
    /// `InvalidFilename` map to [`PlatformError::InvalidPath`], `Unsupported`
    /// maps to [`PlatformError::Unsupported`], and every other kind maps to
    /// [`PlatformError::Io`] carrying an [`IoKind`].
    ///
    /// On Windows, `ERROR_UNTRUSTED_MOUNT_POINT` (os error 448) — reported by
    /// Windows 11 24H2 and later when a process without the symlink
    /// privilege traverses an unprivileged symlink — maps to
    /// [`PlatformError::PermissionDenied`]: it is an access denial by policy,
    /// not a generic I/O failure.
    ///
    /// The `IoKind` arms exist so that a caller can tell "the volume is full"
    /// from "the device went away". Anything with no more specific kind is
    /// [`IoKind::Other`] — the message still says what happened.
    ///
    /// The function is total and never panics.
    pub fn from_io(err: &std::io::Error) -> Self {
        use std::io::ErrorKind;
        // Windows 11 24H2+ reports ERROR_UNTRUSTED_MOUNT_POINT when a process
        // without the symlink privilege traverses an unprivileged symlink.
        // `io::ErrorKind` has no arm for it, so it would otherwise land in
        // `IoKind::Other` and a caller could not tell a policy denial from a
        // broken disk.
        #[cfg(windows)]
        if err.raw_os_error() == Some(448) {
            return Self::PermissionDenied;
        }
        let (kind, message) = match err.kind() {
            ErrorKind::NotFound => return Self::NotFound,
            ErrorKind::PermissionDenied => return Self::PermissionDenied,
            ErrorKind::NotADirectory => return Self::NotDirectory,
            ErrorKind::IsADirectory => return Self::IsDirectory,
            ErrorKind::InvalidInput | ErrorKind::InvalidFilename => {
                return Self::InvalidPath {
                    reason: err.to_string(),
                };
            }
            ErrorKind::Unsupported => {
                return Self::Unsupported {
                    operation: err.to_string(),
                };
            }
            // The volume ran out of space, or a quota stopped the write.
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => {
                (IoKind::DiskFull, err.to_string())
            }
            // The volume is mounted read-only.
            ErrorKind::ReadOnlyFilesystem => (IoKind::ReadOnly, err.to_string()),
            // The request exceeded a timeout.
            ErrorKind::TimedOut => (IoKind::TimedOut, err.to_string()),
            // The entry is locked or in use by another process.
            ErrorKind::ResourceBusy => (IoKind::Busy, err.to_string()),
            _ => (IoKind::Other, err.to_string()),
        };
        Self::Io { kind, message }
    }
}

impl fmt::Display for PlatformError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("not found"),
            Self::PermissionDenied => f.write_str("permission denied"),
            Self::NotDirectory => f.write_str("not a directory"),
            Self::IsDirectory => f.write_str("is a directory"),
            Self::InvalidPath { reason } => write!(f, "invalid path: {reason}"),
            Self::Unsupported { operation } => write!(f, "unsupported: {operation}"),
            Self::Io { message, .. } => write!(f, "I/O error: {message}"),
        }
    }
}

impl std::error::Error for PlatformError {}

/// Metadata for one filesystem entry, as reported by the platform.
///
/// Contains no OS handles. Hidden status follows the platform's own rule
/// (dotfile on Linux, attributes on Windows).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformMeta {
    /// What the entry is. A final-component symlink is `Symlink`, not its target.
    // `EntryKind`.
    pub kind: EntryKind,
    /// Size in bytes, when the platform reports one.
    pub size: Option<u64>,
    /// Last modification time, when available.
    pub modified: Option<SystemTime>,
    /// Creation time, when the filesystem records it.
    pub created: Option<SystemTime>,
    /// Last access time, when available.
    pub accessed: Option<SystemTime>,
    /// Whether the entry is read-only.
    pub readonly: bool,
    /// Whether the platform considers the entry hidden.
    pub hidden: bool,
    /// The target read from a symlink, never followed.
    pub link_target: Option<PathBuf>,
    /// The final component as stored on disk, when the platform can read it
    /// without following the entry.
    ///
    /// This exists for links. Resolving a link's path reports its *target*, so
    /// the engine derives a link's identity from the canonical parent plus this
    /// name instead. `None` means the platform makes no claim and the engine
    /// falls back to the caller's spelling. Never the link target.
    pub on_disk_name: Option<OsString>,
}

/// One enumerated directory entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformEntry {
    /// The entry's own name in native form, never converted lossily.
    pub name: OsString,
    /// Metadata, when the platform obtains it cheaply during enumeration.
    pub meta: Option<PlatformMeta>,
}

/// Bytes read from a file plus the file size observed during the read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformRead {
    /// The bytes read, at most the requested maximum.
    pub bytes: Vec<u8>,
    /// File size observed during this read, so EFL can compute end-of-file.
    pub file_size: u64,
}

/// A place the platform offers as a starting point for browsing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformRoot {
    /// Absolute native path of the root.
    pub path: PathBuf,
    /// Display label such as a volume name. EFL falls back to the path.
    pub label: Option<String>,
    /// Why the root is offered, for example the home directory or a drive.
    // `RootKind`.
    pub kind: RootKind,
}

/// Synchronous access to one operating system's filesystem.
///
/// This is the only seam that touches the operating system. Every method may
/// block; EFL calls them only from blocking threads. The trait is object-safe,
/// so `dyn PlatformFs` and `Arc<dyn PlatformFs>` work.
///
/// # Obligations on an implementation
///
/// 1. **No panics.** No method panics on any input. OS errors map through
///    [`PlatformError::from_io`] unless the platform has a more precise
///    classification.
/// 2. **Absolute paths.** [`canonicalize`](Self::canonicalize) and
///    [`roots`](Self::roots) return absolute paths. A missing path returns
///    [`PlatformError::NotFound`].
/// 3. **Hidden follows the platform.** [`PlatformMeta::hidden`] follows the
///    platform's own rule (dotfile on Linux, attributes on Windows). EFL never
///    inspects names to guess.
/// 4. **No escaping handles.** No handles, descriptors, or OS types escape
///    except inside a [`DirCursor`], which EFL owns and drops.
///
/// The obligations specific to each method are on that method.
pub trait PlatformFs: Send + Sync + 'static {
    /// Places a user can start browsing from, in priority order.
    ///
    /// Every returned [`PlatformRoot::path`] must be absolute. The method must
    /// not panic.
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>>;

    /// Opens a directory for streaming enumeration.
    ///
    /// Follows a symlink that names a directory, because opening a directory
    /// is navigation. Returns [`PlatformError::NotDirectory`] for a path that
    /// is not a directory and [`PlatformError::NotFound`] for a missing path.
    /// The returned [`DirCursor`] is the only place an OS handle may live; it
    /// is released when the cursor is dropped. The method must not panic.
    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>>;

    /// Metadata for `path` without following a final-component symlink.
    ///
    /// A symlink in the final position is reported as
    /// [`EntryKind::Symlink`](engine_core::EntryKind) with its
    /// [`link_target`](PlatformMeta::link_target) read from the link. Parent
    /// components may be resolved. [`PlatformMeta::hidden`] follows the
    /// platform's rule. A missing path returns [`PlatformError::NotFound`].
    /// The method must not panic.
    ///
    /// When the platform can read a link's own final component without
    /// following it, it reports that spelling in
    /// [`on_disk_name`](PlatformMeta::on_disk_name). `None` is always a valid
    /// answer and means "no claim"; the engine then uses the caller's spelling.
    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta>;

    /// Up to `max_bytes` bytes starting at `offset`. Follows symlinks.
    ///
    /// Returns at most `max_bytes` bytes. An `offset` at or past the end of
    /// the file returns empty bytes, not an error. A directory returns
    /// [`PlatformError::IsDirectory`] and a missing path returns
    /// [`PlatformError::NotFound`]. [`PlatformRead::file_size`] is the size
    /// observed during this read. The method must not panic, including for
    /// `max_bytes == 0` and for `offset + max_bytes` overflowing `u64`.
    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead>;

    /// The absolute path with every symlink resolved.
    ///
    /// The result is absolute. A missing path returns
    /// [`PlatformError::NotFound`]. The method must not panic.
    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf>;
}

/// A live directory enumeration. Dropping it releases the OS handle.
///
/// # Obligations on an implementation
///
/// - It never yields the names `.` or `..`.
/// - [`next_batch`](Self::next_batch) never returns more than `max` entries.
/// - Once `next_batch` returns an empty vector, every later call also returns
///   an empty vector.
/// - Dropping the cursor releases any OS handle it holds, and dropping must
///   not panic.
pub trait DirCursor: Send {
    /// Up to `max` entries.
    ///
    /// An empty vector means the enumeration is exhausted, and every later
    /// call also returns an empty vector. The result never holds more than
    /// `max` entries and never contains `.` or `..`. The method must not
    /// panic.
    fn next_batch(&mut self, max: usize) -> PlatformResult<Vec<PlatformEntry>>;
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Error, ErrorKind};
    use std::sync::Arc;

    /// Compile-time check that both traits are object-safe and usable behind
    /// the pointer types EFL relies on.
    #[test]
    fn traits_are_object_safe() {
        fn takes_ref(_: &dyn PlatformFs) {}
        fn takes_arc(_: Arc<dyn PlatformFs>) {}
        fn takes_box(_: Box<dyn DirCursor>) {}
        fn takes_open(p: &dyn PlatformFs) -> PlatformResult<Box<dyn DirCursor>> {
            p.open_dir(Path::new("/"))
        }
        fn is_send<T: Send + ?Sized>() {}
        fn is_send_sync_static<T: Send + Sync + 'static + ?Sized>() {}

        let _ = (takes_ref, takes_arc, takes_box, takes_open);
        is_send::<dyn DirCursor>();
        is_send_sync_static::<dyn PlatformFs>();
    }

    struct Empty;

    impl DirCursor for Empty {
        fn next_batch(&mut self, _max: usize) -> PlatformResult<Vec<PlatformEntry>> {
            Ok(Vec::new())
        }
    }

    struct Minimal;

    impl PlatformFs for Minimal {
        fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
            Ok(Vec::new())
        }
        fn open_dir(&self, _path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
            Ok(Box::new(Empty))
        }
        fn lstat(&self, _path: &Path) -> PlatformResult<PlatformMeta> {
            Err(PlatformError::NotFound)
        }
        fn read_at(&self, _: &Path, _: u64, _: u64) -> PlatformResult<PlatformRead> {
            Err(PlatformError::NotFound)
        }
        fn canonicalize(&self, _path: &Path) -> PlatformResult<PathBuf> {
            Err(PlatformError::NotFound)
        }
    }

    #[test]
    fn minimal_impl_works_through_trait_objects() {
        let fs: Arc<dyn PlatformFs> = Arc::new(Minimal);
        assert_eq!(fs.roots(), Ok(Vec::new()));
        assert_eq!(
            fs.lstat(Path::new("/x")).err(),
            Some(PlatformError::NotFound)
        );
        let mut cursor: Box<dyn DirCursor> = match fs.open_dir(Path::new("/")) {
            Ok(c) => c,
            Err(e) => panic!("open_dir failed: {e}"),
        };
        assert_eq!(cursor.next_batch(8), Ok(Vec::new()));
        assert_eq!(cursor.next_batch(8), Ok(Vec::new()));
    }

    #[test]
    fn from_io_not_found() {
        let e = Error::from(ErrorKind::NotFound);
        assert_eq!(PlatformError::from_io(&e), PlatformError::NotFound);
    }

    #[test]
    fn from_io_permission_denied() {
        let e = Error::from(ErrorKind::PermissionDenied);
        assert_eq!(PlatformError::from_io(&e), PlatformError::PermissionDenied);
    }

    /// Windows 11 24H2+ reports ERROR_UNTRUSTED_MOUNT_POINT when a process
    /// without the symlink privilege traverses an unprivileged symlink. It is
    /// a policy denial, so it maps to `PermissionDenied` rather than the
    /// unclassified `IoKind::Other` bucket.
    #[cfg(windows)]
    #[test]
    fn from_io_untrusted_mount_point_is_permission_denied() {
        let e = Error::from_raw_os_error(448);
        assert_eq!(PlatformError::from_io(&e), PlatformError::PermissionDenied);
    }

    #[test]
    fn from_io_not_a_directory() {
        let e = Error::from(ErrorKind::NotADirectory);
        assert_eq!(PlatformError::from_io(&e), PlatformError::NotDirectory);
    }

    #[test]
    fn from_io_is_a_directory() {
        let e = Error::from(ErrorKind::IsADirectory);
        assert_eq!(PlatformError::from_io(&e), PlatformError::IsDirectory);
    }

    #[test]
    fn from_io_invalid_input_and_filename_are_invalid_path() {
        for kind in [ErrorKind::InvalidInput, ErrorKind::InvalidFilename] {
            let e = Error::new(kind, "bad name");
            assert_eq!(
                PlatformError::from_io(&e),
                PlatformError::InvalidPath {
                    reason: e.to_string()
                }
            );
        }
    }

    #[test]
    fn from_io_unsupported_carries_message() {
        let e = Error::new(ErrorKind::Unsupported, "no symlinks here");
        assert_eq!(
            PlatformError::from_io(&e),
            PlatformError::Unsupported {
                operation: "no symlinks here".to_owned()
            }
        );
    }

    #[test]
    fn from_io_classifies_disk_full() {
        for kind in [ErrorKind::StorageFull, ErrorKind::QuotaExceeded] {
            let e = Error::new(kind, "no space");
            assert_eq!(
                PlatformError::from_io(&e),
                PlatformError::Io {
                    kind: IoKind::DiskFull,
                    message: "no space".to_owned()
                },
                "{kind:?}"
            );
        }
    }

    #[test]
    fn from_io_classifies_read_only_timeout_and_busy() {
        for (io_kind, want) in [
            (ErrorKind::ReadOnlyFilesystem, IoKind::ReadOnly),
            (ErrorKind::TimedOut, IoKind::TimedOut),
            (ErrorKind::ResourceBusy, IoKind::Busy),
        ] {
            let e = Error::new(io_kind, "m");
            assert_eq!(
                PlatformError::from_io(&e),
                PlatformError::Io {
                    kind: want,
                    message: "m".to_owned()
                },
                "{io_kind:?}"
            );
        }
    }

    #[test]
    fn from_io_unclassified_kind_is_io_with_other() {
        let e = Error::new(ErrorKind::BrokenPipe, "pipe");
        assert_eq!(
            PlatformError::from_io(&e),
            PlatformError::Io {
                kind: IoKind::Other,
                message: "pipe".to_owned()
            }
        );
    }

    #[test]
    fn display_is_non_empty_for_every_variant() {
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
        for e in &all {
            assert!(!e.to_string().is_empty());
        }
        assert_eq!(all[4].to_string(), "invalid path: r");
    }

    #[test]
    fn platform_error_is_std_error() {
        fn assert_error<E: std::error::Error + Send + Sync + 'static>() {}
        assert_error::<PlatformError>();
    }
}
