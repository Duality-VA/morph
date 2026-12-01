//! [`LinuxPlatform`], the [`PlatformFs`] implementation over the real Linux
//! filesystem.

use std::fs::{self, File, FileType};
use std::io::ErrorKind;
use std::os::unix::fs::{FileExt, FileTypeExt};
use std::path::{Path, PathBuf};

use engine_core::IoKind;
use engine_fs_local::spi::{
    DirCursor, PlatformError, PlatformFs, PlatformLink, PlatformMeta, PlatformRead, PlatformReader,
    PlatformResult, PlatformRoot, PlatformWatch, PlatformWriter,
};

use crate::cursor::LinuxDirCursor;
use crate::meta::meta_from;
use crate::ops;
use crate::roots;
use crate::watch::LinuxWatch;

/// The Linux implementation of [`PlatformFs`].
///
/// Stateless: every call goes straight to the operating system, so one value
/// can be shared by any number of `LocalFs` instances and threads.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinuxPlatform;

impl LinuxPlatform {
    /// A platform over the real filesystem of this process.
    pub const fn new() -> Self {
        Self
    }
}

/// Linux's limit on one path string, including the terminating NUL.
pub(crate) const PATH_MAX: usize = 4096;

/// Rejects a path that cannot fit in the kernel's `PATH_MAX` before a syscall.
///
/// `realpath` may return `ENOENT` for a long path whose first missing component
/// is reached before the length check, so relying on the syscall alone gives
/// `NotFound` for some calls and `InvalidPath` for others. The explicit check
/// makes `stat`, `list` and `read` agree.
pub(crate) fn reject_overlong(path: &Path) -> PlatformResult<()> {
    let len = path.as_os_str().len();
    if len >= PATH_MAX {
        return Err(PlatformError::InvalidPath {
            reason: format!("path is {len} bytes; Linux PATH_MAX is {PATH_MAX} bytes"),
        });
    }
    Ok(())
}

impl PlatformFs for LinuxPlatform {
    /// The home directory, `/`, and the useful mounts from
    /// `/proc/self/mountinfo`, in that order.
    ///
    /// Always `Ok`: a missing `/proc` only means mount discovery is skipped,
    /// and the home root and `/` are always computable.
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        let home = roots::usable_home();
        // Read as bytes, not text: the kernel leaves non-UTF-8 bytes raw in a
        // mount point, and reading as text would drop every mount.
        let mountinfo = fs::read("/proc/self/mountinfo").ok();
        Ok(roots::assemble_roots(
            home,
            mountinfo.as_deref().map(roots::parse_mountinfo),
        ))
    }

    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        reject_overlong(path)?;
        // `read_dir` follows a final symlink to a directory, which the SPI
        // requires: opening a directory is navigation. A regular file gives
        // `ENOTDIR` and therefore `NotDirectory`.
        let entries = fs::read_dir(path).map_err(|err| PlatformError::from_io(&err))?;
        Ok(Box::new(LinuxDirCursor::new(path.to_path_buf(), entries)))
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        reject_overlong(path)?;
        // `symlink_metadata` reports the link itself, never its target, so a
        // final-component symlink stays a symlink.
        let md = fs::symlink_metadata(path).map_err(|err| PlatformError::from_io(&err))?;
        Ok(meta_from(&md, path.file_name(), path))
    }

    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead> {
        reject_overlong(path)?;
        read_bounds(path, offset, max_bytes)
    }

    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
        reject_overlong(path)?;
        // `realpath` always returns an absolute path; a missing path or a
        // dangling symlink gives `NotFound`.
        fs::canonicalize(path).map_err(|err| PlatformError::from_io(&err))
    }

    /// Opens one inotify watch on `path`.
    ///
    /// A directory on a mount whose type is a network filesystem is refused
    /// with `Unsupported { operation: "watch.network_filesystem" }` before any
    /// descriptor is created, because inotify on such a mount would silently
    /// miss changes made by other machines. An unreadable mountinfo does not
    /// block the watch. Each call creates its own inotify instance and eventfd,
    /// so the platform stays stateless.
    fn watch(&self, path: &Path) -> PlatformResult<Box<dyn PlatformWatch>> {
        // Like every other path-taking syscall, so `watch` agrees with `stat`,
        // `list` and `read` instead of relying on the `ENAMETOOLONG` mapping.
        reject_overlong(path)?;
        // Read as bytes, like `roots` does: a mount point may hold bytes that
        // are not valid UTF-8.
        if let Ok(mountinfo) = fs::read("/proc/self/mountinfo") {
            refuse_network_mount(&mountinfo, path)?;
        }
        Ok(Box::new(LinuxWatch::open(path)?))
    }

    /// The portable rules, then Linux's 255-byte limit.
    fn validate_name(&self, name: &std::ffi::OsStr) -> Result<(), engine_core::NameRule> {
        crate::names::validate_name(name)
    }

    fn create_dir(&self, path: &Path) -> PlatformResult<()> {
        ops::create_dir(path)
    }

    fn disk_space(&self, path: &Path) -> PlatformResult<engine_fs_local::spi::PlatformDiskSpace> {
        ops::disk_space(path)
    }

    fn rename_noreplace(&self, from: &Path, to: &Path) -> PlatformResult<()> {
        ops::rename_noreplace(from, to)
    }

    fn open_read(&self, path: &Path) -> PlatformResult<Box<dyn PlatformReader>> {
        ops::open_read(path)
    }

    fn create_new(&self, path: &Path) -> PlatformResult<Box<dyn PlatformWriter>> {
        ops::create_new(path)
    }

    fn replace_file(&self, temp: &Path, target: &Path) -> PlatformResult<()> {
        ops::replace_file(temp, target)
    }

    fn read_link(&self, path: &Path) -> PlatformResult<PlatformLink> {
        ops::read_link(path)
    }

    fn create_symlink(&self, link: &PlatformLink, path: &Path) -> PlatformResult<()> {
        ops::create_symlink(link, path)
    }

    fn set_copied_meta(&self, source: &Path, copy: &Path) -> PlatformResult<()> {
        ops::set_copied_meta(source, copy)
    }

    fn remove_file(&self, path: &Path) -> PlatformResult<()> {
        ops::remove_file(path)
    }

    fn remove_dir(&self, path: &Path) -> PlatformResult<()> {
        ops::remove_dir(path)
    }

    /// Moves one entry to the freedesktop.org Trash.
    ///
    /// Removable media, a network share, and another device with no
    /// per-volume trash are refused with `Unsupported { operation: "trash" }`
    /// without calling the `trash` crate; `trash.rs` holds the flow.
    fn trash(&self, path: &Path) -> PlatformResult<()> {
        crate::trash::trash(path)
    }

    fn restore_from_trash(&self, path: &Path) -> PlatformResult<()> {
        crate::trash::restore(path)
    }
}

/// Refuses a directory whose mount is a network filesystem (D15).
///
/// Split from [`LinuxPlatform::watch`] so the refusal can be tested with a
/// synthetic mount table; inotify on an NFS mount silently never sees another
/// machine's changes, which is worse than an `Unsupported` error.
fn refuse_network_mount(mountinfo: &[u8], path: &Path) -> PlatformResult<()> {
    if roots::is_network_mount(mountinfo, path) {
        return Err(PlatformError::Unsupported {
            operation: "watch.network_filesystem".to_owned(),
        });
    }
    Ok(())
}

/// A bounded positional read, following symlinks.
fn read_bounds(path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead> {
    // `metadata` follows symlinks, so a missing path and a broken symlink are
    // both `NotFound`.
    let md = fs::metadata(path).map_err(|err| PlatformError::from_io(&err))?;
    // The type check comes before `open`, deliberately: opening a FIFO for
    // reading blocks until a writer appears, and reading `/dev/zero` never
    // ends. Refusing here means a blocking thread cannot hang, and the check
    // also holds for `max_bytes == 0`.
    if md.is_dir() {
        return Err(PlatformError::IsDirectory);
    }
    if !md.is_file() {
        return Err(not_regular(&md.file_type()));
    }

    let file = File::open(path).map_err(|err| PlatformError::from_io(&err))?;
    // Check the open handle as well: the path could have been replaced between
    // the check above and this `open`. The handle is what is read, so the
    // bytes always come from a regular file. This does not close the whole
    // race: if a FIFO replaced the file, `open` itself blocks before this check
    // runs. Closing that needs `O_NONBLOCK`, which `std` cannot express without
    // a `libc` constant (design decision 5). The window is two syscalls wide
    // and blocks one blocking thread, never the UI.
    let handle = file
        .metadata()
        .map_err(|err| PlatformError::from_io(&err))?;
    if !handle.is_file() {
        return Err(not_regular(&handle.file_type()));
    }
    let file_size = handle.len();

    if max_bytes == 0 || offset >= file_size {
        // This is also the path for `offset = u64::MAX`: `pread` takes a
        // signed `off_t`, so a huge offset would otherwise return `EINVAL`.
        return Ok(PlatformRead {
            bytes: Vec::new(),
            file_size,
        });
    }

    // `offset < file_size`, so the subtraction neither underflows nor exceeds
    // the file size.
    let wanted = max_bytes.min(file_size - offset);
    let wanted = usize::try_from(wanted).map_err(|_| allocation_failed())?;
    let mut bytes: Vec<u8> = Vec::new();
    // A failed reservation is an `Io` error carrying `IoKind::Other`, never an
    // abort. `LocalFs` already clamps reads to 16 MiB, so this guards direct
    // SPI callers.
    bytes
        .try_reserve_exact(wanted)
        .map_err(|_| allocation_failed())?;
    bytes.resize(wanted, 0);

    let mut filled = 0usize;
    while filled < wanted {
        // Cannot overflow because `offset + wanted <= file_size`, but the
        // checked form keeps the arithmetic panic-free.
        let at = u64::try_from(filled)
            .ok()
            .and_then(|filled| offset.checked_add(filled));
        let Some(at) = at else {
            return Err(PlatformError::Io {
                kind: IoKind::Other,
                message: "read offset overflowed".to_owned(),
            });
        };
        match file.read_at(&mut bytes[filled..], at) {
            // The file shrank since its size was read.
            Ok(0) => break,
            Ok(read) => filled += read,
            Err(err) if err.kind() == ErrorKind::Interrupted => continue,
            Err(err) => return Err(PlatformError::from_io(&err)),
        }
    }
    bytes.truncate(filled);
    Ok(PlatformRead { bytes, file_size })
}

/// The error for a path that is neither a regular file nor a directory.
///
/// The message names the type so a view can show it without a second call.
fn not_regular(file_type: &FileType) -> PlatformError {
    PlatformError::Unsupported {
        operation: format!("read of a non-regular file ({})", special_name(file_type)),
    }
}

/// The Linux name of a special file type.
pub(crate) fn special_name(file_type: &FileType) -> &'static str {
    if file_type.is_fifo() {
        "fifo"
    } else if file_type.is_socket() {
        "socket"
    } else if file_type.is_block_device() {
        "block device"
    } else if file_type.is_char_device() {
        "char device"
    } else {
        "unknown special file"
    }
}

/// A failed buffer reservation, reported as an `Io` error rather than a panic.
fn allocation_failed() -> PlatformError {
    PlatformError::Io {
        kind: IoKind::Other,
        message: "cannot reserve the read buffer".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::net::UnixListener;
    use std::process::Command;
    use std::sync::Arc;

    use engine_core::{EntryKind, RootKind};
    use tempfile::TempDir;

    use super::*;

    /// A temporary directory, removed on drop.
    fn temp() -> TempDir {
        TempDir::new().expect("test setup: temp dir")
    }

    /// An 8-byte file and its path.
    fn eight_byte_file(dir: &TempDir) -> PathBuf {
        let path = dir.path().join("eight");
        fs::write(&path, b"12345678").expect("test setup: write");
        path
    }

    #[test]
    fn platform_is_stateless_send_and_sync() {
        fn assert_send_sync_static<T: Send + Sync + 'static>() {}
        assert_send_sync_static::<LinuxPlatform>();

        // Stateless means there is nothing to differ: the type holds no data,
        // so every value, however it was built, is the same value.
        assert_eq!(std::mem::size_of::<LinuxPlatform>(), 0);

        // `new` and `Default` both give a working platform, and it is usable
        // behind the trait object EFL holds. The generic helper keeps the
        // `Default` impl under test without a unit-struct `default()` call,
        // which clippy rejects.
        fn via_default<T: Default>() -> T {
            T::default()
        }
        for platform in [LinuxPlatform::new(), via_default()] {
            let shared: Arc<dyn PlatformFs> = Arc::new(platform);
            assert!(shared.roots().is_ok(), "roots must not fail");
        }
    }

    #[test]
    fn roots_are_absolute_and_contain_the_filesystem_root() {
        let roots = LinuxPlatform::new().roots().expect("roots must not fail");
        assert!(!roots.is_empty());
        assert!(roots.iter().all(|root| root.path.is_absolute()));
        let filesystem_roots = roots
            .iter()
            .filter(|root| root.kind == RootKind::Filesystem)
            .count();
        assert_eq!(filesystem_roots, 1);
        assert!(
            roots
                .iter()
                .any(|root| root.path == Path::new("/") && root.kind == RootKind::Filesystem)
        );
        // Pseudo filesystems are never offered.
        for pseudo in ["/proc", "/sys", "/dev"] {
            assert!(
                !roots.iter().any(|root| root.path.starts_with(pseudo)),
                "{pseudo} must not be a root: {roots:?}"
            );
        }
    }

    #[test]
    fn lstat_does_not_follow_a_final_symlink() {
        let dir = temp();
        let target = dir.path().join("target.txt");
        fs::write(&target, b"x").expect("test setup: write");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&target, &link).expect("test setup: symlink");

        let meta = LinuxPlatform::new().lstat(&link).expect("lstat");
        assert_eq!(meta.kind, EntryKind::Symlink);
        assert_eq!(meta.link_target, Some(target));
    }

    #[test]
    fn lstat_of_a_broken_symlink_succeeds() {
        let dir = temp();
        let link = dir.path().join("dangling");
        std::os::unix::fs::symlink(dir.path().join("missing"), &link).expect("test setup: symlink");

        let meta = LinuxPlatform::new().lstat(&link).expect("lstat");
        assert_eq!(meta.kind, EntryKind::Symlink);
        assert!(meta.link_target.is_some());
    }

    #[test]
    fn lstat_of_a_missing_path_is_not_found() {
        let dir = temp();
        assert_eq!(
            LinuxPlatform::new()
                .lstat(&dir.path().join("missing"))
                .err(),
            Some(PlatformError::NotFound)
        );
    }

    #[test]
    fn lstat_keeps_a_non_utf8_name_hidden_only_by_its_first_byte() {
        let dir = temp();
        let name = OsStr::from_bytes(b"bad\xffname");
        let path = dir.path().join(name);
        fs::write(&path, b"x").expect("test setup: write");

        let meta = LinuxPlatform::new().lstat(&path).expect("lstat");
        assert_eq!(meta.kind, EntryKind::File);
        assert!(!meta.hidden);
    }

    #[test]
    fn canonicalize_resolves_symlinks_and_is_absolute() {
        let dir = temp();
        let real = dir.path().join("real");
        fs::create_dir(&real).expect("test setup: create dir");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("test setup: symlink");

        let canonical = LinuxPlatform::new()
            .canonicalize(&link)
            .expect("canonicalize");
        assert!(canonical.is_absolute());
        assert_eq!(canonical, fs::canonicalize(&real).expect("realpath"));
        assert!(!canonical.ends_with("link"));
    }

    #[test]
    fn canonicalize_of_a_missing_path_or_dangling_link_is_not_found() {
        let dir = temp();
        let dangling = dir.path().join("dangling");
        std::os::unix::fs::symlink(dir.path().join("missing"), &dangling)
            .expect("test setup: symlink");
        let platform = LinuxPlatform::new();
        for path in [dir.path().join("missing"), dangling] {
            assert_eq!(
                platform.canonicalize(&path).err(),
                Some(PlatformError::NotFound)
            );
        }
    }

    #[test]
    fn open_dir_enters_a_symlinked_directory() {
        let dir = temp();
        let real = dir.path().join("real");
        fs::create_dir(&real).expect("test setup: create dir");
        fs::write(real.join("a.txt"), b"x").expect("test setup: write");
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&real, &link).expect("test setup: symlink");

        let mut cursor = LinuxPlatform::new().open_dir(&link).expect("open_dir");
        let batch = cursor.next_batch(8).expect("next_batch");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].name, OsStr::new("a.txt"));
    }

    #[test]
    fn open_dir_on_a_file_is_not_directory_and_on_a_missing_path_is_not_found() {
        let dir = temp();
        let file = dir.path().join("a.txt");
        fs::write(&file, b"x").expect("test setup: write");
        let platform = LinuxPlatform::new();
        assert_eq!(
            platform.open_dir(&file).err(),
            Some(PlatformError::NotDirectory)
        );
        assert_eq!(
            platform.open_dir(&dir.path().join("missing")).err(),
            Some(PlatformError::NotFound)
        );
    }

    #[test]
    fn read_at_returns_the_requested_slice() {
        let dir = temp();
        let path = eight_byte_file(&dir);
        let platform = LinuxPlatform::new();

        let read = platform.read_at(&path, 4, 2).expect("read_at");
        assert_eq!(read.bytes, b"56");
        assert_eq!(read.file_size, 8);

        let read = platform.read_at(&path, 6, 100).expect("read_at");
        assert_eq!(read.bytes, b"78");
        assert_eq!(read.file_size, 8);

        let read = platform.read_at(&path, 8, 1).expect("read_at");
        assert!(read.bytes.is_empty());
        assert_eq!(read.file_size, 8);
    }

    #[test]
    fn read_at_u64_max_offset_is_empty() {
        let dir = temp();
        let path = eight_byte_file(&dir);
        let read = LinuxPlatform::new()
            .read_at(&path, u64::MAX, 10)
            .expect("read_at");
        assert!(read.bytes.is_empty());
        assert_eq!(read.file_size, 8);
    }

    #[test]
    fn read_at_with_zero_bytes_probes_without_reading() {
        let dir = temp();
        let path = eight_byte_file(&dir);
        let read = LinuxPlatform::new().read_at(&path, 0, 0).expect("read_at");
        assert!(read.bytes.is_empty());
        assert_eq!(read.file_size, 8);
    }

    #[test]
    fn read_at_follows_a_symlink_to_a_file() {
        let dir = temp();
        let path = eight_byte_file(&dir);
        let link = dir.path().join("link");
        std::os::unix::fs::symlink(&path, &link).expect("test setup: symlink");

        let read = LinuxPlatform::new().read_at(&link, 0, 3).expect("read_at");
        assert_eq!(read.bytes, b"123");
    }

    #[test]
    fn read_at_on_a_directory_is_is_directory_even_for_zero_bytes() {
        let dir = temp();
        for max_bytes in [0, 8] {
            assert_eq!(
                LinuxPlatform::new().read_at(dir.path(), 0, max_bytes).err(),
                Some(PlatformError::IsDirectory)
            );
        }
    }

    #[test]
    fn read_at_on_a_missing_path_or_dangling_link_is_not_found() {
        let dir = temp();
        let dangling = dir.path().join("dangling");
        std::os::unix::fs::symlink(dir.path().join("missing"), &dangling)
            .expect("test setup: symlink");
        let platform = LinuxPlatform::new();
        for path in [dir.path().join("missing"), dangling] {
            assert_eq!(
                platform.read_at(&path, 0, 8).err(),
                Some(PlatformError::NotFound)
            );
        }
    }

    #[test]
    fn read_at_on_a_socket_is_unsupported_and_names_the_type() {
        let dir = temp();
        let path = dir.path().join("sock");
        let _listener = UnixListener::bind(&path).expect("test setup: bind socket");

        let err = LinuxPlatform::new()
            .read_at(&path, 0, 8)
            .expect_err("a socket cannot be read");
        match err {
            PlatformError::Unsupported { operation } => {
                assert!(operation.contains("socket"), "{operation}");
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[test]
    fn read_at_on_a_fifo_is_unsupported_without_opening_it() {
        let dir = temp();
        let path = dir.path().join("pipe");
        // `std` cannot create a FIFO without `unsafe` or a dependency, so use
        // coreutils, which is present on every supported host.
        let status = Command::new("mkfifo")
            .arg(&path)
            .status()
            .expect("mkfifo is required for this test");
        assert!(status.success(), "mkfifo failed: {status}");

        // If the type check were missing, this call would block on `open`
        // until a writer appeared.
        let err = LinuxPlatform::new()
            .read_at(&path, 0, 8)
            .expect_err("a FIFO cannot be read");
        match err {
            PlatformError::Unsupported { operation } => {
                assert!(operation.contains("fifo"), "{operation}");
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[test]
    fn a_network_mount_is_refused_with_its_own_operation() {
        // The mount table is synthetic: a live network mount is not required,
        // so this test cannot pass vacuously on a host without one.
        let mountinfo = b"\
40 1 0:1 / / rw - ext4 /dev/sda1 rw\n\
41 40 0:2 / /mnt/share rw - nfs4 10.0.0.7:/export rw\n";

        match refuse_network_mount(mountinfo, Path::new("/mnt/share")) {
            Err(PlatformError::Unsupported { operation }) => {
                assert_eq!(operation, "watch.network_filesystem");
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
        assert!(
            refuse_network_mount(mountinfo, Path::new("/home/user")).is_ok(),
            "a local directory must not be refused"
        );
    }

    #[test]
    fn a_name_longer_than_name_max_is_an_error_not_a_panic() {
        let dir = temp();
        let name = "x".repeat(300);
        assert!(LinuxPlatform::new().lstat(&dir.path().join(name)).is_err());
    }
}
