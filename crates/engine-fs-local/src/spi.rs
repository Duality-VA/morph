//! Synchronous platform SPI that `engine-platform-linux` and
//! `engine-platform-windows` implement.

use std::ffi::{OsStr, OsString};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

// `EntryKind`, `IoKind`, `NameRule`, and `RootKind` come from engine-core.
use engine_core::{EntryKind, IoKind, NameRule, RootKind};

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
    /// Something already exists at the path a creating call targeted.
    ///
    /// Reported by `create_dir`, `create_new`, `create_symlink`, and
    /// `rename_noreplace` when anything, including a dangling link, is in the
    /// way.
    AlreadyExists,
    /// Source and target of a rename are on different filesystems.
    ///
    /// Only `rename_noreplace` reports it; EFL turns it into the copy-then-
    /// delete fallback of a move.
    CrossDevice,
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
            ErrorKind::AlreadyExists => return Self::AlreadyExists,
            ErrorKind::CrossesDevices => return Self::CrossDevice,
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
            Self::AlreadyExists => f.write_str("already exists"),
            Self::CrossDevice => f.write_str("cross-device rename"),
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
    /// Permission bits, owner, group and the Windows attributes, for the parts
    /// the platform has. See [`engine_core::EntryDetails`].
    pub details: engine_core::EntryDetails,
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

/// The capacity of the volume that holds a path, as the platform reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatformDiskSpace {
    /// The size of the volume in bytes.
    pub total: u64,
    /// The bytes available to the calling user.
    pub available: u64,
}

/// What a link points at, as far as the platform distinguishes it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinkKind {
    /// The platform does not distinguish link kinds (Linux, the fake).
    #[default]
    Unspecified,
    /// A Windows file symbolic link.
    File,
    /// A Windows directory symbolic link.
    Directory,
    /// A Windows junction (mount point reparse point).
    Junction,
}

/// A link read without following it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformLink {
    /// The stored target, byte for byte; relative targets stay relative.
    pub target: PathBuf,
    /// What kind of link the platform reports.
    pub kind: LinkKind,
}

/// Sequential reader over one regular file. Owns the OS handle.
///
/// This and [`PlatformWriter`] are, with [`DirCursor`] and [`PlatformWatch`],
/// the only places an OS handle may live. Dropping one releases the handle.
pub trait PlatformReader: Send {
    /// Reads into `buf` from the current position. `Ok(0)` means end of file.
    /// Never returns more than `buf.len()`.
    fn read_chunk(&mut self, buf: &mut [u8]) -> PlatformResult<usize>;
}

/// Writer over one newly created file. Owns the OS handle.
///
/// Dropping it without `finish` closes the file and leaves what was written.
pub trait PlatformWriter: Send {
    /// Writes all of `bytes` or fails.
    fn write_chunk(&mut self, bytes: &[u8]) -> PlatformResult<()>;
    /// Flushes and closes. `durable: true` also forces the data to stable
    /// storage (`fsync` / `FlushFileBuffers`).
    fn finish(self: Box<Self>, durable: bool) -> PlatformResult<()>;
}

/// The default body's error for a method a platform does not implement.
fn unsupported<T>(operation: &str) -> PlatformResult<T> {
    Err(PlatformError::Unsupported {
        operation: operation.to_owned(),
    })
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
///    except inside a [`DirCursor`] or a [`PlatformWatch`], which EFL owns and
///    drops. Every [`RawWatchEvent`] is plain data.
/// 5. **Watching is non-recursive and pull-based.** [`watch`](Self::watch)
///    opens one watch on one directory and yields plain data; it never calls
///    back into EFL and never reads the clock for its own schedules.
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

    /// Starts a non-recursive watch on `dir`.
    ///
    /// EFL passes the Canonical_Directory: an absolute path that `lstat`
    /// reported as a directory. The default returns
    /// [`PlatformError::Unsupported`] with operation `watch`, so a platform
    /// that cannot watch needs no code and the caller falls back to a manual
    /// refresh.
    ///
    /// The returned [`PlatformWatch`] owns the OS watch; dropping it releases
    /// every resource. Errors are [`PlatformError::Unsupported`] when the
    /// message source cannot notify at all, or the usual classification
    /// (`PermissionDenied`, `NotFound`, `Io`) otherwise. The method must not
    /// panic.
    fn watch(&self, dir: &Path) -> PlatformResult<Box<dyn PlatformWatch>> {
        let _ = dir;
        Err(PlatformError::Unsupported {
            operation: "watch".to_owned(),
        })
    }

    /// The capacity of the volume holding `path`.
    ///
    /// `path` is an existing absolute path; a file or a directory is fine. The
    /// default returns [`PlatformError::Unsupported`] with operation
    /// `disk_space`. The method must not panic.
    fn disk_space(&self, path: &Path) -> PlatformResult<PlatformDiskSpace> {
        let _ = path;
        unsupported("disk_space")
    }

    /// Creates one directory.
    ///
    /// Fails with [`PlatformError::AlreadyExists`] if anything exists at
    /// `path`, and [`PlatformError::NotFound`] if the parent is missing. The
    /// method must not panic.
    fn create_dir(&self, path: &Path) -> PlatformResult<()> {
        let _ = path;
        unsupported("create_dir")
    }

    /// Renames `from` to `to`, never replacing an existing `to`.
    ///
    /// Returns [`PlatformError::CrossDevice`] when the two are on different
    /// filesystems. A case-only rename on a case-insensitive filesystem
    /// succeeds. Both the source and the target are moved as themselves; a
    /// link is never followed. The method must not panic.
    fn rename_noreplace(&self, from: &Path, to: &Path) -> PlatformResult<()> {
        let _ = (from, to);
        unsupported("rename_noreplace")
    }

    /// Opens a regular file for sequential reading.
    ///
    /// The final link is never followed, and the open must not block on a
    /// FIFO. Anything that is not a regular file, and a path whose final
    /// component is a link, is [`PlatformError::Unsupported`]. The returned
    /// reader owns the handle. The method must not panic.
    fn open_read(&self, path: &Path) -> PlatformResult<Box<dyn PlatformReader>> {
        let _ = path;
        unsupported("open_read")
    }

    /// Creates and opens a new file for writing.
    ///
    /// Fails with [`PlatformError::AlreadyExists`] if anything, including a
    /// dangling link, exists at `path`. The returned writer owns the handle.
    /// The method must not panic.
    fn create_new(&self, path: &Path) -> PlatformResult<Box<dyn PlatformWriter>> {
        let _ = path;
        unsupported("create_new")
    }

    /// Atomically replaces the directory entry at `target` with `temp`.
    ///
    /// `temp` is a regular file the caller created in the same directory as
    /// `target`, which is what makes the replacement atomic: after this
    /// returns, readers see `target`'s old bytes or `temp`'s bytes, never a
    /// partial file. The final component of `target` is never followed, so a
    /// link at `target` is replaced as the link, not as its target.
    ///
    /// A missing `temp` returns [`PlatformError::NotFound`]. The method must
    /// not panic.
    fn replace_file(&self, temp: &Path, target: &Path) -> PlatformResult<()> {
        let _ = (temp, target);
        unsupported("replace_file")
    }

    /// Reads a link without following it.
    ///
    /// A path that is not a link returns [`PlatformError::InvalidPath`] or
    /// [`PlatformError::NotFound`] as the platform reports it. The method must
    /// not panic.
    fn read_link(&self, path: &Path) -> PlatformResult<PlatformLink> {
        let _ = path;
        unsupported("read_link")
    }

    /// Creates a link at `path` with `link`'s target and kind.
    ///
    /// Fails with [`PlatformError::AlreadyExists`] if anything exists at
    /// `path`. The method must not panic.
    fn create_symlink(&self, link: &PlatformLink, path: &Path) -> PlatformResult<()> {
        let _ = (link, path);
        unsupported("create_symlink")
    }

    /// Applies the metadata a copy keeps from `source` to `copy`.
    ///
    /// Copies the modified time, Linux permission bits, and the Windows
    /// read-only and hidden attributes. `copy` is always a file or directory
    /// the engine created. The method must not panic.
    fn set_copied_meta(&self, source: &Path, copy: &Path) -> PlatformResult<()> {
        let _ = (source, copy);
        unsupported("set_copied_meta")
    }

    /// Removes one file, special file, or link of any kind, never its target.
    ///
    /// A read-only file is removed like any other. The method must not panic.
    fn remove_file(&self, path: &Path) -> PlatformResult<()> {
        let _ = path;
        unsupported("remove_file")
    }

    /// Removes one empty directory.
    ///
    /// A non-empty directory fails; the platform's error is classified by
    /// [`PlatformError::from_io`]. The method must not panic.
    fn remove_dir(&self, path: &Path) -> PlatformResult<()> {
        let _ = path;
        unsupported("remove_dir")
    }

    /// Puts the newest Trash item that came from `path` back at `path`.
    ///
    /// Never replaces an entry: one already at `path` is
    /// [`PlatformError::AlreadyExists`]. Nothing in the Trash from `path` is
    /// [`PlatformError::NotFound`]. The default returns
    /// [`PlatformError::Unsupported`] with operation `restore_from_trash`. The
    /// method must not panic.
    fn restore_from_trash(&self, path: &Path) -> PlatformResult<()> {
        let _ = path;
        unsupported("restore_from_trash")
    }

    /// Moves one entry to the user's Trash or Recycle Bin.
    ///
    /// Returns exactly [`PlatformError::Unsupported`] with operation `trash`,
    /// without touching the entry, where no restorable trash exists. A link is
    /// trashed as the link. The method must not panic.
    fn trash(&self, path: &Path) -> PlatformResult<()> {
        let _ = path;
        unsupported("trash")
    }

    /// Applies this platform's filename rules.
    ///
    /// Pure: no syscall, no panic, deterministic. The default applies the
    /// portable rules, so a platform that has no extra rules needs no code.
    fn validate_name(&self, name: &OsStr) -> std::result::Result<(), NameRule> {
        crate::names::portable_rules(name)
    }
}

/// Pairs the two halves of one rename.
///
/// Linux uses the inotify cookie; Windows synthesises a key per watch. The
/// only defined meaning is equality: two events with the same key describe one
/// rename, and two events with different keys do not. Nothing else about the
/// number is promised, and a rename that arrives in two windows simply stays
/// unpaired.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RenameKey(pub u64);

/// Why the watched directory stopped being watchable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GoneReason {
    /// The directory was deleted.
    Deleted,
    /// The directory itself was moved or renamed.
    Moved,
    /// The filesystem holding the directory was unmounted.
    Unmounted,
    /// The operating system dropped the watch for another reason.
    Revoked,
}

/// One notice from the operating system, translated to plain data.
///
/// `name` is the entry's own native name: exactly one path component, never a
/// path, never lossy. No OS handle, descriptor, or third-party type appears in
/// any variant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RawWatchEvent {
    /// An entry appeared in the watched directory.
    Created {
        /// The new entry's own name.
        name: OsString,
    },
    /// An entry's content or attributes changed.
    Modified {
        /// The changed entry's own name.
        name: OsString,
    },
    /// An entry disappeared.
    Removed {
        /// The removed entry's own name.
        name: OsString,
    },
    /// An entry left this directory, as the source half of a rename.
    MovedFrom {
        /// The entry's own name before the move.
        name: OsString,
        /// Pairs this half with its destination half.
        key: RenameKey,
    },
    /// An entry arrived in this directory, as the destination half of a rename.
    MovedTo {
        /// The entry's own name after the move.
        name: OsString,
        /// Pairs this half with its source half.
        key: RenameKey,
    },
    /// The operating system lost notices. Everything pending is unreliable.
    Overflow,
    /// The watched directory is gone. Always the last event of a watch.
    WatchedGone {
        /// Why the watch ended.
        reason: GoneReason,
    },
}

/// Wakes a blocked [`PlatformWatch::next_events`] from another thread.
///
/// EFL calls this when a consumer closes its watch, so it must be safe to call
/// at any time from any thread.
pub trait WatchWaker: Send + Sync {
    /// Unblocks a waiting [`PlatformWatch::next_events`].
    ///
    /// Never blocks. Harmless to call any number of times, including after the
    /// watch has been dropped, and produces no [`RawWatchEvent`].
    fn wake(&self);
}

/// A live, non-recursive watch on one directory.
///
/// Dropping it releases every OS resource it holds, on the thread that drops
/// it, without waiting for another thread for more than a short, bounded time.
///
/// # Obligations on an implementation
///
/// 1. **No panics.** [`next_events`](Self::next_events),
///    [`waker`](Self::waker) and drop never panic, for any input or OS reply.
/// 2. **Bounded batches.** `next_events` returns at most `max` events and
///    keeps the surplus, in arrival order, for later calls.
/// 3. **No needless waiting.** While an event is pending, `next_events`
///    returns a non-empty vector without waiting for `timeout`.
/// 4. **Timeouts and wake-ups.** `Some(d)` returns an empty vector once `d`
///    passes with nothing pending; `None` blocks until an event is pending or
///    [`WatchWaker::wake`] is called; a call to `wake` returns a blocked
///    `next_events` within 50 ms. An empty vector therefore means "timed out or
///    woken", never "nothing happened".
/// 5. **Fatal errors.** `Err` ends the watch: the caller makes no further
///    `next_events` call and drops it.
/// 6. **Names are single components in native form.** Every `name` is
///    non-empty, holds no separator, root, or drive prefix, is neither `.`
///    nor `..`, and carries the on-disk name without lossy conversion.
/// 7. **Self notices stay silent or end the watch.** A notice about the watched
///    directory itself becomes [`RawWatchEvent::WatchedGone`] or nothing at
///    all.
/// 8. **Loss is reported.** Lost notices become [`RawWatchEvent::Overflow`],
///    never a silent gap.
/// 9. **`WatchedGone` is last.** It is the final event of a returned vector,
///    and later calls return an empty vector or `Err`.
/// 10. **No access-only noise.** Reads, opens, close-without-write, and
///     last-access changes are never reported.
/// 11. **`waker` is repeatable.** Calling it more than once yields values that
///     all wake this same watch, and `wake` never blocks.
pub trait PlatformWatch: Send {
    /// Up to `max` raw events, oldest first.
    ///
    /// Blocks until an event is pending, `timeout` passes (`None` means no
    /// limit), or [`WatchWaker::wake`] is called. An empty vector means
    /// "timed out or woken". `Err` is fatal for this watch: the caller drops it
    /// and reports the error once.
    fn next_events(
        &mut self,
        max: usize,
        timeout: Option<Duration>,
    ) -> PlatformResult<Vec<RawWatchEvent>>;

    /// A waker for this watch.
    ///
    /// Cloned `Arc`s refer to the same watch, and the value stays usable after
    /// the watch is dropped.
    fn waker(&self) -> Arc<dyn WatchWaker>;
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

    /// A watch double that never yields an event, used only to exercise the
    /// trait-object plumbing.
    struct SilentWatch;

    struct SilentWaker;

    impl WatchWaker for SilentWaker {
        fn wake(&self) {}
    }

    impl PlatformWatch for SilentWatch {
        fn next_events(
            &mut self,
            _max: usize,
            _timeout: Option<Duration>,
        ) -> PlatformResult<Vec<RawWatchEvent>> {
            Ok(Vec::new())
        }

        fn waker(&self) -> Arc<dyn WatchWaker> {
            Arc::new(SilentWaker)
        }
    }

    #[test]
    fn watch_traits_are_object_safe() {
        fn takes_watch(_: Box<dyn PlatformWatch>) {}
        fn takes_watch_ref(_: &mut dyn PlatformWatch) {}
        fn takes_waker(_: Arc<dyn WatchWaker>) {}
        fn is_send<T: Send + ?Sized>() {}
        fn is_send_sync<T: Send + Sync + ?Sized>() {}

        let _ = (takes_watch, takes_watch_ref, takes_waker);
        is_send::<dyn PlatformWatch>();
        is_send_sync::<dyn WatchWaker>();

        let mut watch: Box<dyn PlatformWatch> = Box::new(SilentWatch);
        assert_eq!(watch.next_events(4, Some(Duration::ZERO)), Ok(Vec::new()));
        let waker: Arc<dyn WatchWaker> = watch.waker();
        waker.wake();
        waker.wake();
    }

    #[test]
    fn a_platform_without_watch_reports_unsupported_watch() {
        let fs: Arc<dyn PlatformFs> = Arc::new(Minimal);
        match fs.watch(Path::new("/")) {
            Err(PlatformError::Unsupported { operation }) => assert_eq!(operation, "watch"),
            Ok(_) => panic!("the default watch must not succeed"),
            Err(other) => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[test]
    fn raw_watch_event_is_plain_data() {
        let mut names: Vec<RawWatchEvent> = vec![
            RawWatchEvent::Created { name: "a".into() },
            RawWatchEvent::Modified { name: "b".into() },
            RawWatchEvent::Removed { name: "c".into() },
            RawWatchEvent::MovedFrom {
                name: "d".into(),
                key: RenameKey(1),
            },
            RawWatchEvent::MovedTo {
                name: "e".into(),
                key: RenameKey(1),
            },
            RawWatchEvent::Overflow,
            RawWatchEvent::WatchedGone {
                reason: GoneReason::Unmounted,
            },
        ];
        let cloned = names.clone();
        assert_eq!(names, cloned);
        assert_eq!(names[3].clone(), names[3]);
        names.clear();
        assert!(names.is_empty());
    }

    #[test]
    fn gone_reasons_are_distinct_and_copy() {
        let reasons = [
            GoneReason::Deleted,
            GoneReason::Moved,
            GoneReason::Unmounted,
            GoneReason::Revoked,
        ];
        for (index, reason) in reasons.iter().enumerate() {
            assert_eq!(*reason, reasons[index]);
            assert!(!reasons[index + 1..].contains(reason), "{reason:?} repeats");
            assert!(!format!("{reason:?}").is_empty());
        }
        assert_eq!(RenameKey(7), RenameKey(7));
        assert_ne!(RenameKey(7), RenameKey(8));
    }

    /// Every new primitive has a default body that touches nothing and names
    /// itself, so a read-only double needs no code for it.
    #[test]
    fn a_platform_without_operations_reports_unsupported() {
        let fs = Minimal;
        let path = Path::new("/x");
        let link = PlatformLink {
            target: PathBuf::from("/y"),
            kind: LinkKind::Unspecified,
        };
        macro_rules! unsupported {
            ($call:expr, $name:literal) => {
                match $call {
                    Err(PlatformError::Unsupported { operation }) => {
                        assert_eq!(operation, $name)
                    }
                    Ok(_) => panic!("{} must not succeed by default", $name),
                    Err(other) => panic!("{} gave {other:?}", $name),
                }
            };
        }
        unsupported!(fs.create_dir(path), "create_dir");
        unsupported!(
            fs.rename_noreplace(path, Path::new("/y")),
            "rename_noreplace"
        );
        unsupported!(fs.open_read(path), "open_read");
        unsupported!(fs.create_new(path), "create_new");
        unsupported!(fs.read_link(path), "read_link");
        unsupported!(fs.create_symlink(&link, path), "create_symlink");
        unsupported!(fs.set_copied_meta(path, Path::new("/y")), "set_copied_meta");
        unsupported!(fs.remove_file(path), "remove_file");
        unsupported!(fs.remove_dir(path), "remove_dir");
        unsupported!(fs.trash(path), "trash");
    }

    #[test]
    fn the_default_validate_name_applies_the_portable_rules() {
        let fs = Minimal;
        assert_eq!(
            fs.validate_name(std::ffi::OsStr::new("")),
            Err(NameRule::Empty)
        );
        assert_eq!(
            fs.validate_name(std::ffi::OsStr::new("a/b")),
            Err(NameRule::Separator)
        );
        assert_eq!(fs.validate_name(std::ffi::OsStr::new("notes.txt")), Ok(()));
    }

    /// A reader and a writer that hand out scripted results, used only to
    /// prove the traits work as trait objects.
    struct ScriptReader(Vec<u8>);

    impl PlatformReader for ScriptReader {
        fn read_chunk(&mut self, buf: &mut [u8]) -> PlatformResult<usize> {
            let take = buf.len().min(self.0.len());
            buf[..take].copy_from_slice(&self.0[..take]);
            self.0.drain(..take);
            Ok(take)
        }
    }

    struct ScriptWriter(Vec<u8>);

    impl PlatformWriter for ScriptWriter {
        fn write_chunk(&mut self, bytes: &[u8]) -> PlatformResult<()> {
            self.0.extend_from_slice(bytes);
            Ok(())
        }

        fn finish(self: Box<Self>, durable: bool) -> PlatformResult<()> {
            let _ = durable;
            Ok(())
        }
    }

    #[test]
    fn reader_and_writer_are_object_safe() {
        fn takes_reader(_: Box<dyn PlatformReader>) {}
        fn takes_writer(_: Box<dyn PlatformWriter>) {}
        fn is_send<T: Send + ?Sized>() {}

        takes_reader(Box::new(ScriptReader(b"abc".to_vec())));
        takes_writer(Box::new(ScriptWriter(Vec::new())));
        is_send::<dyn PlatformReader>();
        is_send::<dyn PlatformWriter>();

        let mut reader: Box<dyn PlatformReader> = Box::new(ScriptReader(b"abcdef".to_vec()));
        let mut buf = [0u8; 4];
        assert_eq!(reader.read_chunk(&mut buf), Ok(4));
        assert_eq!(&buf, b"abcd");
        assert_eq!(reader.read_chunk(&mut buf), Ok(2));

        let mut writer: Box<dyn PlatformWriter> = Box::new(ScriptWriter(Vec::new()));
        assert_eq!(writer.write_chunk(b"xy"), Ok(()));
        assert_eq!(writer.finish(true), Ok(()));
    }

    #[test]
    fn from_io_already_exists_and_cross_device() {
        let exists = Error::from(ErrorKind::AlreadyExists);
        assert_eq!(
            PlatformError::from_io(&exists),
            PlatformError::AlreadyExists
        );
        let crosses = Error::from(ErrorKind::CrossesDevices);
        assert_eq!(PlatformError::from_io(&crosses), PlatformError::CrossDevice);
    }

    /// A non-empty directory must stay a generic I/O failure: `remove_dir` on
    /// it is a programming error in the caller, not a new platform kind.
    #[test]
    fn from_io_directory_not_empty_stays_io_other() {
        let e = Error::from(ErrorKind::DirectoryNotEmpty);
        assert_eq!(
            PlatformError::from_io(&e),
            PlatformError::Io {
                kind: IoKind::Other,
                message: e.to_string()
            }
        );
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
            PlatformError::AlreadyExists,
            PlatformError::CrossDevice,
        ];
        for e in &all {
            assert!(!e.to_string().is_empty());
        }
        assert_eq!(all[4].to_string(), "invalid path: r");
        assert_eq!(all[7].to_string(), "already exists");
        assert_eq!(all[8].to_string(), "cross-device rename");
    }

    #[test]
    fn platform_error_is_std_error() {
        fn assert_error<E: std::error::Error + Send + Sync + 'static>() {}
        assert_error::<PlatformError>();
    }
}
