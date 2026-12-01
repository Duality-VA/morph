//! `WindowsPlatform`: the [`PlatformFs`] implementation for NTFS and Win32
//! volumes.
//!
//! Drive and profile discovery, directory enumeration, metadata, bounded reads,
//! path resolution, watching, and the create/copy/move/delete primitives — the
//! last of which [`crate::ops`] implements — and nothing else. Everything
//! portable — paging, hidden filtering, scope checks, identity, async dispatch,
//! merging, and timing — lives in `engine-fs-local`.

use std::ffi::OsStr;
use std::fs::File;
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};

use engine_fs_local::spi::{
    DirCursor, PlatformError, PlatformFs, PlatformLink, PlatformMeta, PlatformRead, PlatformReader,
    PlatformResult, PlatformRoot, PlatformWatch, PlatformWriter,
};

use crate::cursor::WindowsDirCursor;
use crate::error::platform_error;
use crate::meta::to_platform_meta;
use crate::ops;
use crate::path::{strip_verbatim, to_verbatim};
use crate::trash;
use crate::watch::WindowsWatch;

/// Upper bound on one `read_at` allocation.
///
/// `LocalFs` clamps a caller's request to its own maximum (16 MiB), and the
/// platform is only ever asked for at most that. The cap exists so a direct
/// caller cannot ask the platform for a gigabyte through one call.
const MAX_READ_BYTES: u64 = 64 * 1024 * 1024;

/// The Windows filesystem platform.
///
/// Holds no state: no handles are opened until a method is called, so
/// constructing it during application start cannot fail or block.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsPlatform;

impl WindowsPlatform {
    /// Creates a platform handle.
    ///
    /// Cheap and infallible: no handles are opened until a method is called.
    pub fn new() -> Self {
        Self
    }
}

/// The user's profile directory, offered first so a new session starts
/// somewhere meaningful.
///
/// `USERPROFILE` is not trusted blindly: `LocalFs::roots` rejects a single
/// non-absolute root by failing the whole call, so one odd variable would empty
/// the sidebar and hide every drive with it. Split from the environment read so
/// the rule is unit-testable.
fn home_root_from(profile: Option<std::ffi::OsString>) -> Option<PlatformRoot> {
    let home = profile.filter(|value| !value.is_empty())?;
    let path = PathBuf::from(home);
    if !path.is_absolute() {
        return None;
    }
    Some(PlatformRoot {
        path,
        // EFL falls back to the path when no label is supplied.
        label: None,
        kind: engine_core::RootKind::Home,
    })
}

/// The user's profile directory as offered by `USERPROFILE`.
fn home_root() -> Option<PlatformRoot> {
    home_root_from(std::env::var_os("USERPROFILE"))
}

impl PlatformFs for WindowsPlatform {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        // Home first, then drives A-Z. Only fixed drives are asked for a label,
        // so a disconnected share or an empty card reader cannot stall this
        // call or raise a system dialog.
        let mut roots = Vec::with_capacity(8);
        if let Some(home) = home_root() {
            roots.push(home);
        }
        roots.extend(crate::volumes::drive_roots());
        Ok(roots)
    }

    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        // `read_dir` follows a directory symlink, which is intended: opening a
        // directory is navigation. A file yields `NotADirectory` from the OS and
        // maps to `PlatformError::NotDirectory`.
        //
        // The verbatim form is what makes a folder named `folder.` openable:
        // Win32 would otherwise strip the trailing dot before the filesystem
        // sees it.
        let native = to_verbatim(path);
        let entries = std::fs::read_dir(native.as_ref()).map_err(|err| platform_error(&err))?;
        Ok(Box::new(WindowsDirCursor::new(entries)))
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        // `symlink_metadata` reports the reparse point itself, not its target.
        // The plain `path` is what `to_platform_meta` uses to decide whether the
        // entry is a volume root; only the syscall sees the verbatim form.
        let native = to_verbatim(path);
        let meta =
            std::fs::symlink_metadata(native.as_ref()).map_err(|err| platform_error(&err))?;
        // A link is the one entry whose stored spelling the engine cannot get
        // from `canonicalize`, so ask the find API for it directly.
        let on_disk_name = if meta.file_type().is_symlink() {
            crate::volumes::on_disk_name(path)
        } else {
            None
        };
        Ok(to_platform_meta(path, &meta, on_disk_name))
    }

    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead> {
        let native = to_verbatim(path);
        // The kind check comes first on purpose. `File::open` on a directory
        // fails with `ERROR_ACCESS_DENIED` on Windows, which would reach the UI
        // as `PermissionDenied` when the truthful answer is `IsDirectory`.
        let followed = std::fs::metadata(native.as_ref()).map_err(|err| platform_error(&err))?;
        if followed.is_dir() {
            return Err(PlatformError::IsDirectory);
        }
        if !followed.is_file() {
            return Err(PlatformError::Unsupported {
                operation: format!("read_at {}: not a regular file", path.display()),
            });
        }

        let file = File::open(native.as_ref()).map_err(|err| platform_error(&err))?;
        let file_size = file.metadata().map_err(|err| platform_error(&err))?.len();

        let want = max_bytes
            .min(file_size.saturating_sub(offset))
            .min(MAX_READ_BYTES);
        let Ok(want) = usize::try_from(want) else {
            return Err(PlatformError::Unsupported {
                operation: "read_at: requested length does not fit in memory".to_owned(),
            });
        };
        if want == 0 {
            return Ok(PlatformRead {
                bytes: Vec::new(),
                file_size,
            });
        }

        let mut buffer = vec![0u8; want];
        let mut filled = 0usize;
        while filled < want {
            let position =
                offset
                    .checked_add(filled as u64)
                    .ok_or_else(|| PlatformError::InvalidPath {
                        reason: "read offset overflowed".to_owned(),
                    })?;
            match file.seek_read(&mut buffer[filled..], position) {
                // End of file reached before `want` bytes: the file shrank or
                // the size reported above was stale. Return what exists.
                Ok(0) => break,
                Ok(read) => filled += read,
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(platform_error(&err)),
            }
        }
        buffer.truncate(filled);

        Ok(PlatformRead {
            bytes: buffer,
            file_size,
        })
    }

    /// Opens one non-recursive `ReadDirectoryChangesW` watch on `path`.
    ///
    /// The directory is opened with the share mode
    /// `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE` by `notify`, so
    /// another program can still rename or delete it while it is watched. A
    /// filesystem that cannot notify reports `Unsupported` with operation
    /// `watch.filesystem`.
    fn watch(&self, path: &Path) -> PlatformResult<Box<dyn PlatformWatch>> {
        Ok(Box::new(WindowsWatch::open(path)?))
    }

    /// The Windows filename rules: portable rules, both separators, the
    /// forbidden characters, reserved names, a trailing dot or space, and the
    /// 255-unit limit.
    fn validate_name(&self, name: &OsStr) -> Result<(), engine_core::NameRule> {
        crate::names::validate(name)
    }

    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
        // `std::fs::canonicalize` resolves symlinks and returns the verbatim
        // `\\?\` form. The plain form is preferred when it still fits, so ids
        // match the drive roots `roots()` reports.
        //
        // Canonicalising the verbatim form matters for identity: the resolved
        // name of `trail.` keeps its trailing dot, which is what `list` reports
        // for the same entry.
        let native = to_verbatim(path);
        let resolved =
            std::fs::canonicalize(native.as_ref()).map_err(|err| platform_error(&err))?;
        Ok(strip_verbatim(resolved))
    }

    /// `std::fs::create_dir` on the verbatim path; an occupied path is
    /// `AlreadyExists` through the OS error mapping.
    fn create_dir(&self, path: &Path) -> PlatformResult<()> {
        ops::create_dir(path)
    }

    /// Puts the newest Recycle Bin item that came from `path` back.
    fn restore_from_trash(&self, path: &Path) -> PlatformResult<()> {
        crate::trash::restore(path)
    }

    /// `GetDiskFreeSpaceExW`: the bytes available to the calling user and the
    /// volume's total.
    fn disk_space(&self, path: &Path) -> PlatformResult<engine_fs_local::spi::PlatformDiskSpace> {
        ops::disk_space(path)
    }

    /// `MoveFileExW` with no flags, so nothing is replaced and a move across
    /// volumes reports `CrossDevice` instead of copying.
    fn rename_noreplace(&self, from: &Path, to: &Path) -> PlatformResult<()> {
        ops::rename_noreplace(from, to)
    }

    /// A read-only handle opened on the entry itself, never through a link, and
    /// refused unless the handle is a regular file.
    fn open_read(&self, path: &Path) -> PlatformResult<Box<dyn PlatformReader>> {
        ops::open_read(path)
    }

    /// `CREATE_NEW`, so the engine cannot overwrite even a dangling link.
    fn create_new(&self, path: &Path) -> PlatformResult<Box<dyn PlatformWriter>> {
        ops::create_new(path)
    }

    /// `ReplaceFileW`, which swaps the two same-volume entries atomically.
    fn replace_file(&self, temp: &Path, target: &Path) -> PlatformResult<()> {
        ops::replace_file(temp, target)
    }

    /// The stored target plus the kind the reparse tag gives: a junction, a
    /// directory symlink, or a file symlink.
    fn read_link(&self, path: &Path) -> PlatformResult<PlatformLink> {
        ops::read_link(path)
    }

    /// A symbolic link of the requested kind. A junction is `Unsupported`: a
    /// copy of one would need `IO_REPARSE_TAG_MOUNT_POINT` creation, which the
    /// engine deliberately refuses.
    fn create_symlink(&self, link: &PlatformLink, path: &Path) -> PlatformResult<()> {
        ops::create_symlink(link, path)
    }

    /// The modified time first, then the read-only and hidden bits, keeping the
    /// copy's other attributes.
    fn set_copied_meta(&self, source: &Path, copy: &Path) -> PlatformResult<()> {
        ops::set_copied_meta(source, copy)
    }

    /// `DeleteFileW`, or `RemoveDirectoryW` for a directory link or junction, so
    /// a link is removed as itself and its target is untouched.
    fn remove_file(&self, path: &Path) -> PlatformResult<()> {
        ops::remove_file(path)
    }

    /// `RemoveDirectoryW` on the verbatim path.
    fn remove_dir(&self, path: &Path) -> PlatformResult<()> {
        ops::remove_dir(path)
    }

    /// The Recycle Bin, through [`crate::trash`]: a removable volume or a network
    /// share is refused with `Unsupported`, and the shell is handed the plain
    /// spelling of the path.
    fn trash(&self, path: &Path) -> PlatformResult<()> {
        trash::trash(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::{self, OpenOptions};
    use std::os::windows::fs::OpenOptionsExt;

    #[test]
    fn platform_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + 'static>() {}
        assert_send_sync::<WindowsPlatform>();
    }

    #[test]
    fn home_root_from_accepts_an_absolute_profile() {
        let root = home_root_from(Some(std::ffi::OsString::from(r"C:\Users\someone")))
            .expect("an absolute USERPROFILE is a usable root");
        assert_eq!(root.kind, engine_core::RootKind::Home);
        assert_eq!(root.path, PathBuf::from(r"C:\Users\someone"));
    }

    #[test]
    fn home_root_from_skips_a_relative_profile() {
        // One bad variable must not empty the sidebar: `LocalFs::roots` fails the
        // whole call for a single non-absolute root.
        assert!(
            home_root_from(Some(std::ffi::OsString::from(r"Users\someone"))).is_none(),
            "a relative USERPROFILE would fail roots() and hide every drive"
        );
    }

    #[test]
    fn home_root_from_skips_a_missing_or_empty_profile() {
        assert!(home_root_from(None).is_none());
        assert!(home_root_from(Some(std::ffi::OsString::new())).is_none());
    }

    #[test]
    fn roots_start_with_the_home_directory_then_drives() {
        let platform = WindowsPlatform::new();
        let started = std::time::Instant::now();
        let roots = platform.roots().expect("roots");
        let elapsed = started.elapsed();

        assert!(
            elapsed < std::time::Duration::from_secs(1),
            "roots() must stay responsive; took {elapsed:?}"
        );
        assert!(!roots.is_empty(), "a Windows host always has roots");

        let first = &roots[0];
        assert_eq!(first.kind, engine_core::RootKind::Home);
        assert!(first.path.is_absolute(), "{:?}", first.path);
        assert_eq!(
            first.path,
            PathBuf::from(std::env::var_os("USERPROFILE").expect("USERPROFILE"))
        );

        assert!(
            roots
                .iter()
                .any(|root| root.kind == engine_core::RootKind::Drive),
            "the boot drive must be offered"
        );
        assert!(
            roots.iter().all(|root| root.path.is_absolute()),
            "every root path must be absolute"
        );
    }

    #[test]
    fn lstat_reports_a_directory() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let meta = platform.lstat(dir.path()).expect("lstat of a directory");
        assert_eq!(meta.kind, engine_core::EntryKind::Directory);
        assert_eq!(meta.size, None);
    }

    #[test]
    fn lstat_of_a_missing_path_is_not_found() {
        let platform = WindowsPlatform::new();
        let missing = Path::new(r"C:\__morph_absent__\nope.txt");
        let error = platform.lstat(missing).expect_err("path does not exist");
        assert_eq!(error, PlatformError::NotFound);
    }

    #[test]
    fn open_dir_lists_a_real_directory() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        fs::write(dir.path().join("one.txt"), b"x").expect("write");

        let mut cursor = platform.open_dir(dir.path()).expect("open_dir");
        let batch = cursor.next_batch(10).expect("first batch");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].name, "one.txt");
    }

    #[test]
    fn open_dir_of_a_file_is_not_directory() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("file.txt");
        fs::write(&file, b"x").expect("write");

        let error = platform
            .open_dir(&file)
            .err()
            .expect("a file is not a directory");
        assert_eq!(error, PlatformError::NotDirectory);
    }

    #[test]
    fn open_dir_of_a_missing_path_is_not_found() {
        let platform = WindowsPlatform::new();
        let error = platform
            .open_dir(Path::new(r"C:\__morph_absent__"))
            .err()
            .expect("path does not exist");
        assert_eq!(error, PlatformError::NotFound);
    }

    fn eight_byte_file(dir: &Path) -> PathBuf {
        let path = dir.join("eight.bin");
        fs::write(&path, b"01234567").expect("write");
        path
    }

    #[test]
    fn read_middle_reports_the_requested_slice() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = eight_byte_file(dir.path());

        let read = platform.read_at(&path, 4, 2).expect("read");
        assert_eq!(read.bytes, b"45");
        assert_eq!(read.file_size, 8);
    }

    #[test]
    fn read_near_the_end_returns_only_what_exists() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = eight_byte_file(dir.path());

        let read = platform.read_at(&path, 6, 100).expect("read");
        assert_eq!(read.bytes, b"67");
        assert_eq!(read.file_size, 8);
    }

    #[test]
    fn read_at_the_end_is_empty_not_an_error() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = eight_byte_file(dir.path());

        let read = platform.read_at(&path, 8, 10).expect("read");
        assert!(read.bytes.is_empty());
        assert_eq!(read.file_size, 8);
    }

    #[test]
    fn read_at_an_overflowing_offset_is_empty_not_a_panic() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = eight_byte_file(dir.path());

        let read = platform.read_at(&path, u64::MAX, 10).expect("read");
        assert!(read.bytes.is_empty());
    }

    #[test]
    fn read_of_a_directory_is_is_directory() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");

        assert_eq!(
            platform.read_at(dir.path(), 0, 8).err(),
            Some(PlatformError::IsDirectory)
        );
    }

    #[test]
    fn read_of_a_missing_path_is_not_found() {
        let platform = WindowsPlatform::new();

        assert_eq!(
            platform
                .read_at(Path::new(r"C:\__morph_absent__\f"), 0, 8)
                .err(),
            Some(PlatformError::NotFound)
        );
    }

    #[test]
    fn read_of_a_file_locked_by_another_handle_is_busy() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("locked.bin");
        fs::write(&path, b"01234567").expect("write");

        // Share mode 0 means "nobody else may open this while I hold it", which
        // is what another program does to a file it is writing.
        let _holder = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&path)
            .expect("open with no sharing");

        match platform.read_at(&path, 0, 8) {
            Err(PlatformError::Io { kind, .. }) => {
                assert_eq!(kind, engine_core::IoKind::Busy);
            }
            other => panic!("expected Busy, got {other:?}"),
        }
    }

    #[test]
    fn a_reader_does_not_block_a_rename() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("before.bin");
        let moved = dir.path().join("after.bin");
        fs::write(&path, b"01234567").expect("write");

        // std opens with read/write/delete sharing, so another program can
        // rename a file Morph is previewing.
        let reader = File::open(&path).expect("open for reading");
        fs::rename(&path, &moved).expect("rename while a reader is open");
        drop(reader);
        assert!(moved.exists());
    }

    #[test]
    fn canonicalize_returns_a_plain_absolute_path() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");

        let resolved = platform.canonicalize(dir.path()).expect("canonicalize");
        assert!(resolved.is_absolute());
        assert!(
            !resolved.to_string_lossy().starts_with(r"\\?\"),
            "the plain form is preferred when it fits: {resolved:?}"
        );
    }

    #[test]
    fn canonicalize_of_a_missing_path_is_not_found() {
        let platform = WindowsPlatform::new();
        assert_eq!(
            platform
                .canonicalize(Path::new(r"C:\__morph_absent__\nope"))
                .err(),
            Some(PlatformError::NotFound)
        );
    }
}
