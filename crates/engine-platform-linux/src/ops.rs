//! The Linux implementation of the operation primitives of the platform SPI.
//!
//! Each function is a thin adapter over one `std` or `rustix` call, and each
//! refuses a path that cannot fit in `PATH_MAX` before making that call
//! (Requirement 8.6). The [`PlatformFs`](engine_fs_local::spi::PlatformFs)
//! methods in `platform.rs` only forward here.
//!
//! The rules this module keeps:
//!
//! - **Nothing is replaced.** `create_dir` is `mkdir`, `create_new` adds
//!   `O_EXCL`, and `rename_noreplace` passes `RENAME_NOREPLACE`, so the
//!   no-overwrite rule holds at the syscall rather than in a preceding check.
//! - **A copy cannot hang or follow a link.** `open_read` opens with
//!   `O_NOFOLLOW | O_NONBLOCK` and then checks the handle, so a FIFO does not
//!   block and a link is never copied as its target.
//! - **A copy cannot gain privilege.** `set_copied_meta` masks the mode to
//!   `0o777`, which drops setuid, setgid, and sticky.

use std::fs::{self, File, FileType, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use engine_fs_local::spi::{
    LinkKind, PlatformError, PlatformLink, PlatformReader, PlatformResult, PlatformWriter,
};
use rustix::fs::{AtFlags, CWD, Mode, OFlags, RenameFlags, Timespec, Timestamps};
use rustix::io::Errno;

use crate::platform::{reject_overlong, special_name};

/// The size and available space of the filesystem holding `path` (`statvfs`).
///
/// `f_bavail`, not `f_bfree`: the blocks a non-root user may actually use.
pub(crate) fn disk_space(path: &Path) -> PlatformResult<engine_fs_local::spi::PlatformDiskSpace> {
    reject_overlong(path)?;
    let stat = rustix::fs::statvfs(path).map_err(|errno| {
        PlatformError::from_io(&std::io::Error::from_raw_os_error(errno.raw_os_error()))
    })?;
    let block = stat.f_frsize;
    Ok(engine_fs_local::spi::PlatformDiskSpace {
        total: stat.f_blocks.saturating_mul(block),
        available: stat.f_bavail.saturating_mul(block),
    })
}

/// Creates one directory.
pub(crate) fn create_dir(path: &Path) -> PlatformResult<()> {
    reject_overlong(path)?;
    // `create_dir` is `mkdir(2)`, so an entry of any kind already at `path`
    // fails with `EEXIST` and reaches the caller as `AlreadyExists`.
    fs::create_dir(path).map_err(|err| PlatformError::from_io(&err))
}

/// Renames `from` to `to`, never replacing an existing `to`.
pub(crate) fn rename_noreplace(from: &Path, to: &Path) -> PlatformResult<()> {
    reject_overlong(from)?;
    reject_overlong(to)?;
    match noreplace_outcome(rustix::fs::renameat_with(
        CWD,
        from,
        CWD,
        to,
        RenameFlags::NOREPLACE,
    )) {
        NoreplaceStep::Renamed => Ok(()),
        NoreplaceStep::Failed(error) => Err(error),
        NoreplaceStep::Fallback => rename_without_flags(from, to),
    }
}

/// Atomically replaces the directory entry at `target` with `temp`.
///
/// POSIX `rename(2)` replaces the target entry atomically and never follows a
/// link in either final component, so a link at `target` is replaced as the
/// link. Both paths are in the same directory, which the caller guarantees.
pub(crate) fn replace_file(temp: &Path, target: &Path) -> PlatformResult<()> {
    reject_overlong(temp)?;
    reject_overlong(target)?;
    rustix::fs::renameat(CWD, temp, CWD, target)
        .map_err(|errno| PlatformError::from_io(&std::io::Error::from(errno)))
}

/// What [`rename_noreplace`] does after one `renameat2` attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
enum NoreplaceStep {
    /// The rename happened.
    Renamed,
    /// The kernel or the filesystem does not know `RENAME_NOREPLACE`: retry
    /// with the `lstat` + plain `renameat` fallback.
    Fallback,
    /// The attempt failed and nothing was renamed.
    Failed(PlatformError),
}

/// Classifies the result of `renameat2` with `RENAME_NOREPLACE` (design §8.1).
///
/// Pure, so every row of the errno table is a unit test.
fn noreplace_outcome(result: Result<(), Errno>) -> NoreplaceStep {
    let errno = match result {
        Ok(()) => return NoreplaceStep::Renamed,
        Err(errno) => errno,
    };
    match errno {
        Errno::EXIST => NoreplaceStep::Failed(PlatformError::AlreadyExists),
        Errno::XDEV => NoreplaceStep::Failed(PlatformError::CrossDevice),
        // The kernel is too old or this filesystem does not implement the
        // flag. `EINVAL` is also what "a directory into its own subdirectory"
        // reports; the fallback's plain `renameat` reports that again, so the
        // fallback hides nothing.
        Errno::INVAL | Errno::NOSYS => NoreplaceStep::Fallback,
        other => NoreplaceStep::Failed(PlatformError::from_io(&std::io::Error::from(other))),
    }
}

/// The fallback rename for a filesystem without `RENAME_NOREPLACE`.
///
/// The no-overwrite rule is checked with `lstat` on the target before a plain
/// `renameat`, because `renameat2` is unavailable here. A path that is a
/// dangling link counts as taken: `lstat` reports the link itself.
///
/// # Race
///
/// Another process can create `to` between the `lstat` and the `renameat`, and
/// the `renameat` would then replace it. Only `RENAME_NOREPLACE` can close
/// that window, so on such a filesystem the guarantee is best effort. The
/// window is two syscalls wide and applies only where the flag is refused:
/// older NFS servers and some FUSE mounts. Recorded in `engine.md` §7.1.
fn rename_without_flags(from: &Path, to: &Path) -> PlatformResult<()> {
    match fs::symlink_metadata(to) {
        Ok(_) => return Err(PlatformError::AlreadyExists),
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        // The target's parent is missing, or unreadable: report that rather
        // than renaming over what may be there.
        Err(err) => return Err(PlatformError::from_io(&err)),
    }
    rustix::fs::renameat(CWD, from, CWD, to)
        .map_err(|errno| PlatformError::from_io(&std::io::Error::from(errno)))
}

/// Opens a regular file for sequential reading, never following a link.
pub(crate) fn open_read(path: &Path) -> PlatformResult<Box<dyn PlatformReader>> {
    reject_overlong(path)?;
    // `NOFOLLOW` refuses a final-component link with `ELOOP`, and `NONBLOCK`
    // keeps `open` from waiting for a writer when the path is a FIFO, so this
    // call returns even for the files a copy must refuse. The handle is
    // checked next, and the handle is what is read, so the bytes always come
    // from a regular file.
    let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let fd = rustix::fs::open(path, flags, Mode::empty()).map_err(open_error)?;
    let file = File::from(fd);
    let metadata = file
        .metadata()
        .map_err(|err| PlatformError::from_io(&err))?;
    if !metadata.is_file() {
        return Err(PlatformError::Unsupported {
            operation: format!(
                "open_read of a non-regular file ({})",
                kind_name(&metadata.file_type())
            ),
        });
    }
    Ok(Box::new(LinuxReader { file }))
}

/// Classifies a failed [`open_read`]: a final-component link is `Unsupported`.
fn open_error(errno: Errno) -> PlatformError {
    if errno == Errno::LOOP {
        return PlatformError::Unsupported {
            operation: "open_read of a link".to_owned(),
        };
    }
    PlatformError::from_io(&std::io::Error::from(errno))
}

/// A reader over one regular file.
struct LinuxReader {
    /// The open handle; dropping it closes the descriptor.
    file: File,
}

impl PlatformReader for LinuxReader {
    fn read_chunk(&mut self, buf: &mut [u8]) -> PlatformResult<usize> {
        loop {
            match self.file.read(buf) {
                Ok(read) => return Ok(read),
                // A signal arrived before any byte was read.
                Err(err) if err.kind() == ErrorKind::Interrupted => continue,
                Err(err) => return Err(PlatformError::from_io(&err)),
            }
        }
    }
}

/// Creates one new file and opens it for writing.
pub(crate) fn create_new(path: &Path) -> PlatformResult<Box<dyn PlatformWriter>> {
    reject_overlong(path)?;
    // `O_EXCL` refuses anything at `path`, including a dangling link, so a
    // copy onto a name a dangling link holds comes back as `AlreadyExists`
    // instead of writing through the link.
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|err| PlatformError::from_io(&err))?;
    Ok(Box::new(LinuxWriter { file }))
}

/// A writer over one file this crate created.
struct LinuxWriter {
    /// The open handle; dropping it closes the descriptor and keeps the bytes
    /// written.
    file: File,
}

impl PlatformWriter for LinuxWriter {
    fn write_chunk(&mut self, bytes: &[u8]) -> PlatformResult<()> {
        self.file
            .write_all(bytes)
            .map_err(|err| PlatformError::from_io(&err))
    }

    fn finish(self: Box<Self>, durable: bool) -> PlatformResult<()> {
        if durable {
            // `sync_all` is `fsync(2)`: the bytes reach stable storage, not
            // only the page cache. Closing without it keeps them across a
            // process exit but not across a power cut.
            self.file
                .sync_all()
                .map_err(|err| PlatformError::from_io(&err))?;
        }
        Ok(())
    }
}

/// Reads a link's target without following it.
pub(crate) fn read_link(path: &Path) -> PlatformResult<PlatformLink> {
    reject_overlong(path)?;
    let target = fs::read_link(path).map_err(|err| PlatformError::from_io(&err))?;
    Ok(PlatformLink {
        target,
        // Linux has one link kind.
        kind: LinkKind::Unspecified,
    })
}

/// Creates a link at `path` pointing at `link`'s target.
pub(crate) fn create_symlink(link: &PlatformLink, path: &Path) -> PlatformResult<()> {
    // The target is not resolved, but a target too long for `PATH_MAX` could
    // never name anything, so it is refused here like every other path.
    reject_overlong(&link.target)?;
    reject_overlong(path)?;
    // `symlink(2)` stores the target bytes unchanged, relative targets
    // included, and fails with `EEXIST` when anything is already at `path`.
    // `link.kind` needs no branch: Linux has one kind of link.
    std::os::unix::fs::symlink(&link.target, path).map_err(|err| PlatformError::from_io(&err))
}

/// Copies the times and permission bits a copy keeps from `source` to `copy`.
pub(crate) fn set_copied_meta(source: &Path, copy: &Path) -> PlatformResult<()> {
    reject_overlong(source)?;
    reject_overlong(copy)?;
    // `symlink_metadata` so a link's own times are copied, never its target's.
    let metadata = fs::symlink_metadata(source).map_err(|err| PlatformError::from_io(&err))?;
    let times = Timestamps {
        last_access: timespec(metadata.atime(), metadata.atime_nsec()),
        last_modification: timespec(metadata.mtime(), metadata.mtime_nsec()),
    };
    // `SYMLINK_NOFOLLOW`: `copy` is an entry the engine created, and a caller
    // that passed a link must not change the times of what it points at.
    rustix::fs::utimensat(CWD, copy, &times, AtFlags::SYMLINK_NOFOLLOW)
        .map_err(|errno| PlatformError::from_io(&std::io::Error::from(errno)))?;
    // `0o777` drops setuid, setgid, and sticky, so copying a setuid program
    // does not create another one.
    let mode = metadata.mode() & 0o777;
    fs::set_permissions(copy, fs::Permissions::from_mode(mode))
        .map_err(|err| PlatformError::from_io(&err))
}

/// One timestamp as rustix takes it: whole seconds plus nanoseconds.
fn timespec(seconds: i64, nanoseconds: i64) -> Timespec {
    // `Nsecs` is 64-bit in the Linux backend rustix selects here; the cast
    // keeps the function compiling where it is `c_long`.
    Timespec {
        tv_sec: seconds,
        tv_nsec: nanoseconds as _,
    }
}

/// Removes one file, special file, or link of any kind.
pub(crate) fn remove_file(path: &Path) -> PlatformResult<()> {
    reject_overlong(path)?;
    // `unlink(2)` removes the directory entry, never what a link points at.
    fs::remove_file(path).map_err(|err| PlatformError::from_io(&err))
}

/// Removes one empty directory.
pub(crate) fn remove_dir(path: &Path) -> PlatformResult<()> {
    reject_overlong(path)?;
    // `rmdir(2)`: a non-empty directory fails with `ENOTEMPTY`, which
    // `from_io` keeps as `Io { Other }`.
    fs::remove_dir(path).map_err(|err| PlatformError::from_io(&err))
}

/// The name of a file type in an `Unsupported` message.
fn kind_name(file_type: &FileType) -> &'static str {
    if file_type.is_dir() {
        "directory"
    } else {
        special_name(file_type)
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;
    use std::path::PathBuf;
    use std::sync::mpsc;
    use std::time::Duration;

    use tempfile::TempDir;

    #[test]
    fn disk_space_of_a_real_folder_never_reports_more_free_than_total() {
        let dir = TempDir::new().expect("a temp dir");
        let space = super::disk_space(dir.path()).expect("statvfs on a temp dir");
        assert!(space.total > 0);
        assert!(space.available <= space.total);
    }

    #[test]
    fn disk_space_of_a_missing_path_is_not_found() {
        let dir = TempDir::new().expect("a temp dir");
        let missing = dir.path().join("gone");
        assert!(matches!(
            super::disk_space(&missing),
            Err(engine_fs_local::spi::PlatformError::NotFound)
        ));
    }

    #[test]
    fn disk_space_of_a_file_path_reports_its_volume() {
        let dir = TempDir::new().expect("a temp dir");
        let file = dir.path().join("file.txt");
        fs::write(&file, b"x").expect("test setup: write the file");

        // `statvfs` takes any path on a volume, not only its root. The total
        // must match the parent's; the available figure can change between
        // the two calls on a busy machine, so it is bounded, not compared.
        let from_file = disk_space(&file).expect("statvfs on a regular file");
        let from_dir = disk_space(dir.path()).expect("statvfs on its parent");
        assert!(from_file.total > 0);
        assert!(from_file.available <= from_file.total);
        assert_eq!(from_file.total, from_dir.total);
    }

    use super::*;
    use crate::platform::PATH_MAX;

    /// A temporary directory, removed on drop.
    fn temp() -> TempDir {
        TempDir::new().expect("test setup: temp dir")
    }

    /// A FIFO at `path`.
    fn make_fifo(path: &Path) {
        rustix::fs::mknodat(
            CWD,
            path,
            rustix::fs::FileType::Fifo,
            Mode::from_bits_truncate(0o644),
            0,
        )
        .unwrap_or_else(|err| panic!("test setup: cannot create FIFO: {err}"));
    }

    /// A path longer than `PATH_MAX`, with the same parent as `dir`.
    fn overlong(dir: &TempDir) -> PathBuf {
        let name = "a".repeat(PATH_MAX);
        let path = dir.path().join(name);
        assert!(path.as_os_str().len() >= PATH_MAX, "the path is too short");
        path
    }

    #[test]
    fn noreplace_outcome_covers_every_row_of_the_table() {
        assert_eq!(noreplace_outcome(Ok(())), NoreplaceStep::Renamed);
        assert_eq!(
            noreplace_outcome(Err(Errno::EXIST)),
            NoreplaceStep::Failed(PlatformError::AlreadyExists)
        );
        assert_eq!(
            noreplace_outcome(Err(Errno::XDEV)),
            NoreplaceStep::Failed(PlatformError::CrossDevice)
        );
        assert_eq!(
            noreplace_outcome(Err(Errno::INVAL)),
            NoreplaceStep::Fallback
        );
        assert_eq!(
            noreplace_outcome(Err(Errno::NOSYS)),
            NoreplaceStep::Fallback
        );
        // Every other errno goes through `from_io`, so the classification
        // stays the one every other method uses.
        assert_eq!(
            noreplace_outcome(Err(Errno::NOENT)),
            NoreplaceStep::Failed(PlatformError::NotFound)
        );
        assert_eq!(
            noreplace_outcome(Err(Errno::PERM)),
            NoreplaceStep::Failed(PlatformError::PermissionDenied)
        );
    }

    #[test]
    fn create_dir_refuses_an_existing_name() {
        let dir = temp();
        let path = dir.path().join("one");
        create_dir(&path).expect("an empty name is free");
        assert!(path.is_dir());
        assert_eq!(create_dir(&path).err(), Some(PlatformError::AlreadyExists));

        // A file in the way is refused the same way.
        let file = dir.path().join("file");
        fs::write(&file, b"x").expect("test setup: write");
        assert_eq!(create_dir(&file).err(), Some(PlatformError::AlreadyExists));
    }

    #[test]
    fn rename_noreplace_renames_and_never_replaces() {
        let dir = temp();
        let from = dir.path().join("from");
        let to = dir.path().join("to");
        fs::write(&from, b"from").expect("test setup: write");
        fs::write(&to, b"to").expect("test setup: write");

        assert_eq!(
            rename_noreplace(&from, &to).err(),
            Some(PlatformError::AlreadyExists)
        );
        assert!(from.exists(), "the source must stay in place");
        assert_eq!(fs::read(&to).expect("test setup: read"), b"to");

        fs::remove_file(&to).expect("test setup: remove");
        rename_noreplace(&from, &to).expect("the target name is free");
        assert!(!from.exists());
        assert_eq!(fs::read(&to).expect("test setup: read"), b"from");
    }

    #[test]
    fn the_fallback_refuses_a_taken_target() {
        let dir = temp();
        let from = dir.path().join("from");
        let to = dir.path().join("to");
        fs::write(&from, b"from").expect("test setup: write");
        fs::write(&to, b"to").expect("test setup: write");
        assert_eq!(
            rename_without_flags(&from, &to).err(),
            Some(PlatformError::AlreadyExists)
        );

        // A dangling link is taken too: `lstat` sees the link.
        let link = dir.path().join("dangling");
        symlink(dir.path().join("missing"), &link).expect("test setup: symlink");
        assert_eq!(
            rename_without_flags(&from, &link).err(),
            Some(PlatformError::AlreadyExists)
        );

        let free = dir.path().join("free");
        rename_without_flags(&from, &free).expect("the target name is free");
        assert!(free.exists());
    }

    #[test]
    fn open_read_of_a_fifo_is_unsupported_without_blocking() {
        let dir = temp();
        let fifo = dir.path().join("fifo");
        make_fifo(&fifo);

        // A helper thread, so a regression that drops `NONBLOCK` shows up as a
        // failed assertion instead of a hung test binary.
        let (tx, rx) = mpsc::channel();
        let path = fifo.clone();
        std::thread::spawn(move || {
            let _ = tx.send(open_read(&path).map(|_reader| ()));
        });
        let outcome = rx
            .recv_timeout(Duration::from_secs(1))
            .expect("open_read of a FIFO must return within a second");
        match outcome {
            Err(PlatformError::Unsupported { operation }) => {
                assert!(
                    operation.contains("fifo"),
                    "unexpected message: {operation}"
                );
            }
            Err(other) => panic!("expected Unsupported, got {other:?}"),
            Ok(()) => panic!("expected Unsupported, got a reader"),
        }
    }

    #[test]
    fn open_read_of_a_link_is_unsupported() {
        let dir = temp();
        let target = dir.path().join("target");
        fs::write(&target, b"x").expect("test setup: write");
        let link = dir.path().join("link");
        symlink(&target, &link).expect("test setup: symlink");

        assert_eq!(
            open_read(&link).map(|_reader| ()),
            Err(PlatformError::Unsupported {
                operation: "open_read of a link".to_owned()
            })
        );
    }

    #[test]
    fn open_read_of_a_directory_is_unsupported() {
        let dir = temp();
        let sub = dir.path().join("sub");
        fs::create_dir(&sub).expect("test setup: create dir");
        match open_read(&sub).map(|_reader| ()) {
            Err(PlatformError::Unsupported { operation }) => {
                assert!(
                    operation.contains("directory"),
                    "unexpected message: {operation}"
                );
            }
            other => panic!("expected Unsupported, got {other:?}"),
        }
    }

    #[test]
    fn open_read_returns_the_file_bytes() {
        let dir = temp();
        let path = dir.path().join("file");
        fs::write(&path, b"abc").expect("test setup: write");
        let mut reader = open_read(&path).expect("a regular file opens");
        let mut buf = [0u8; 8];
        assert_eq!(reader.read_chunk(&mut buf).expect("first read"), 3);
        assert_eq!(&buf[..3], b"abc");
        assert_eq!(reader.read_chunk(&mut buf).expect("end of file"), 0);
    }

    #[test]
    fn create_new_refuses_a_dangling_link() {
        let dir = temp();
        let link = dir.path().join("dangling");
        symlink(dir.path().join("missing"), &link).expect("test setup: symlink");
        assert_eq!(
            create_new(&link).map(|_writer| ()),
            Err(PlatformError::AlreadyExists)
        );
        assert!(
            fs::symlink_metadata(&link).is_ok(),
            "the link must be untouched"
        );
    }

    #[test]
    fn a_writer_keeps_what_it_wrote() {
        let dir = temp();
        let path = dir.path().join("file");
        let mut writer = create_new(&path).expect("the name is free");
        writer.write_chunk(b"abc").expect("write");
        writer.finish(true).expect("durable finish");
        assert_eq!(fs::read(&path).expect("read back"), b"abc");
    }

    #[test]
    fn set_copied_meta_keeps_the_mode_bits_and_drops_setuid() {
        let dir = temp();
        let source = dir.path().join("source");
        fs::write(&source, b"x").expect("test setup: write");
        fs::set_permissions(&source, fs::Permissions::from_mode(0o4755))
            .expect("test setup: set mode");
        let copy = dir.path().join("copy");
        fs::write(&copy, b"x").expect("test setup: write");

        set_copied_meta(&source, &copy).expect("metadata copies");

        let copied = fs::symlink_metadata(&copy).expect("test setup: stat the copy");
        assert_eq!(copied.mode() & 0o7777, 0o755, "setuid must be dropped");

        let original = fs::symlink_metadata(&source).expect("test setup: stat the source");
        assert_eq!(
            original.mode() & 0o7777,
            0o4755,
            "the source must not change"
        );
        assert_eq!(copied.mtime(), original.mtime());
        assert_eq!(copied.mtime_nsec(), original.mtime_nsec());
    }

    #[test]
    fn read_link_and_create_symlink_keep_the_target_bytes() {
        let dir = temp();
        let path = dir.path().join("link");
        let link = PlatformLink {
            target: PathBuf::from("../relative/target"),
            kind: LinkKind::Unspecified,
        };
        create_symlink(&link, &path).expect("the name is free");
        assert_eq!(read_link(&path).expect("read the link"), link);
        // The target does not exist, so this proves the link itself is read.
        assert_eq!(
            create_symlink(&link, &path).err(),
            Some(PlatformError::AlreadyExists)
        );
    }

    #[test]
    fn remove_primitives_remove_one_entry() {
        let dir = temp();
        let file = dir.path().join("file");
        fs::write(&file, b"x").expect("test setup: write");
        remove_file(&file).expect("remove a file");
        assert!(!file.exists());

        let sub = dir.path().join("sub");
        create_dir(&sub).expect("create a directory");
        fs::write(sub.join("child"), b"x").expect("test setup: write");
        // A non-empty directory is an I/O failure, never a partial removal.
        assert!(matches!(
            remove_dir(&sub),
            Err(PlatformError::Io {
                kind: engine_core::IoKind::Other,
                ..
            })
        ));
        assert!(sub.is_dir());
        fs::remove_file(sub.join("child")).expect("test setup: remove");
        remove_dir(&sub).expect("remove an empty directory");
        assert!(!sub.exists());
    }

    #[test]
    fn every_primitive_rejects_an_overlong_path() {
        let dir = temp();
        let long = overlong(&dir);
        let normal = dir.path().join("normal");
        let link = PlatformLink {
            target: PathBuf::from("target"),
            kind: LinkKind::Unspecified,
        };
        let cases: [(&str, PlatformResult<()>); 12] = [
            ("create_dir", create_dir(&long)),
            ("rename_noreplace from", rename_noreplace(&long, &normal)),
            ("rename_noreplace to", rename_noreplace(&normal, &long)),
            ("open_read", open_read(&long).map(|_reader| ())),
            ("create_new", create_new(&long).map(|_writer| ())),
            ("read_link", read_link(&long).map(|_link| ())),
            ("create_symlink path", create_symlink(&link, &long)),
            (
                "create_symlink target",
                create_symlink(
                    &PlatformLink {
                        target: long.clone(),
                        kind: LinkKind::Unspecified,
                    },
                    &normal,
                ),
            ),
            ("set_copied_meta source", set_copied_meta(&long, &normal)),
            ("set_copied_meta copy", set_copied_meta(&normal, &long)),
            ("remove_file", remove_file(&long)),
            ("remove_dir", remove_dir(&long)),
        ];
        for (name, result) in cases {
            assert!(
                matches!(result, Err(PlatformError::InvalidPath { .. })),
                "{name} accepted an overlong path: {result:?}"
            );
        }
    }
}
