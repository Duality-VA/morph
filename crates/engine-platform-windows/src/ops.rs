//! The operation primitives of the [`PlatformFs`](engine_fs_local::spi::PlatformFs)
//! SPI: create, copy, move, and delete, one syscall each.
//!
//! Every primitive converts its path with [`to_verbatim`] immediately before the
//! call, exactly as the read path does, so a name Win32 would otherwise rewrite
//! — `trail.`, `name ` (trailing space), `nul.txt` — names the entry the engine
//! means. Errors go through [`platform_error`], which turns a sharing violation
//! into `Busy`, the two "already exists" codes into `AlreadyExists`, and a
//! cross-volume rename into `CrossDevice`.
//!
//! # Facts this module depends on
//!
//! - `std::fs::rename` replaces an existing target on Windows, so the
//!   non-replacing rename is [`ffi_ops::move_file_no_replace`].
//! - A directory symlink and a junction are both removed with `RemoveDirectoryW`
//!   — `DeleteFileW` on one fails with "access denied". The path names the link
//!   itself, so its target is never touched.
//! - A read-only file refuses the write-attributes open that setting its time
//!   needs, which is why `set_copied_meta` sets the time before the read-only
//!   bit.
//! - `DeleteFileW` refuses a read-only file with "access denied"; Rust's
//!   `std::fs::remove_file` — which this engine's delete uses — then reopens
//!   the entry with delete access and a delete disposition that *ignores*
//!   `FILE_ATTRIBUTE_READONLY`. The attribute is never cleared, and
//!   Requirement 19.2's "a delete removes a read-only file" holds on both
//!   platforms because of that retry, not because Windows ignores the bit.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::windows::fs::{FileTypeExt, MetadataExt, OpenOptionsExt};
use std::path::Path;

use engine_fs_local::spi::{
    LinkKind, PlatformError, PlatformLink, PlatformReader, PlatformResult, PlatformWriter,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_READONLY, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_WRITE_ATTRIBUTES,
};

use crate::error::platform_error;
use crate::path::to_verbatim;
use crate::{ffi_ops, volumes};

/// `IO_REPARSE_TAG_MOUNT_POINT`: a junction, which is a directory link Win32
/// creates without the symlink privilege.
///
/// `windows-sys` carries it in `Win32::System::IO`, a feature this crate does
/// not enable, and the value is fixed by the Win32 ABI.
const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;

/// The bytes available to the calling user and the total of the volume holding
/// `path`.
pub(crate) fn disk_space(path: &Path) -> PlatformResult<engine_fs_local::spi::PlatformDiskSpace> {
    ffi_ops::disk_free_space(path)
        .map(|(available, total)| engine_fs_local::spi::PlatformDiskSpace { total, available })
        .map_err(|err| platform_error(&err))
}

/// Creates one directory.
///
/// Anything already at `path` — including a dangling link — is
/// [`PlatformError::AlreadyExists`]; a missing parent is
/// [`PlatformError::NotFound`]. A parent that exists but is a file is
/// [`PlatformError::NotDirectory`]: `CreateDirectoryW` reports
/// `ERROR_PATH_NOT_FOUND` for that case too, so the parent is checked before
/// that code is turned into `NotFound`.
pub(crate) fn create_dir(path: &Path) -> PlatformResult<()> {
    let native = to_verbatim(path);
    match std::fs::create_dir(native.as_ref()) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            if file_parent(path) {
                Err(PlatformError::NotDirectory)
            } else {
                Err(platform_error(&err))
            }
        }
        Err(err) => Err(platform_error(&err)),
    }
}

/// Whether `path`'s immediate parent exists and is not a directory.
fn file_parent(path: &Path) -> bool {
    let Some(parent) = path.parent() else {
        return false;
    };
    std::fs::symlink_metadata(to_verbatim(parent).as_ref())
        .map(|meta| !meta.is_dir())
        .unwrap_or(false)
}

/// Renames `from` to `to`, never replacing an existing `to`.
///
/// `MoveFileExW` with no flags allows a case-only rename, which is what
/// Explorer and `std::fs::rename` both do, and reports a move across volumes as
/// [`PlatformError::CrossDevice`].
pub(crate) fn rename_noreplace(from: &Path, to: &Path) -> PlatformResult<()> {
    ffi_ops::move_file_no_replace(from, to).map_err(|err| platform_error(&err))
}

/// Opens one regular file for sequential reading.
///
/// The reparse-point flag makes the open see the link itself instead of its
/// target, so a link is refused here rather than read through. The share mode is
/// the one `File::open` uses, the same as `read_at`. Anything that is not a
/// regular file is [`PlatformError::Unsupported`]: a copy skips it, and reading
/// a device is never what the caller meant.
pub(crate) fn open_read(path: &Path) -> PlatformResult<Box<dyn PlatformReader>> {
    let native = to_verbatim(path);
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(native.as_ref())
        .map_err(|err| platform_error(&err))?;

    let kind = file
        .metadata()
        .map_err(|err| platform_error(&err))?
        .file_type();
    // `is_symlink` comes first: `std` reports a reparse point with a name
    // surrogate tag as a symlink, and `is_file` is false for it.
    if kind.is_symlink() {
        return Err(PlatformError::Unsupported {
            operation: "open_read of a link".to_owned(),
        });
    }
    if !kind.is_file() {
        return Err(PlatformError::Unsupported {
            operation: "open_read of a non-regular file".to_owned(),
        });
    }

    Ok(Box::new(FileReader { file }))
}

/// Creates and opens a new file for writing.
///
/// `CREATE_NEW` fails with [`PlatformError::AlreadyExists`] when anything,
/// including a dangling link, is in the way, so the engine never overwrites.
pub(crate) fn create_new(path: &Path) -> PlatformResult<Box<dyn PlatformWriter>> {
    let native = to_verbatim(path);
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(native.as_ref())
        .map_err(|err| {
            // Windows reports an existing directory as ERROR_ACCESS_DENIED, so
            // an existing entry has to be recognised by asking the filesystem
            // rather than by the error code alone. `CreateNew` promises to
            // refuse an existing entry with `AlreadyExists`
            // (Requirement 25.4).
            if err.kind() == std::io::ErrorKind::AlreadyExists
                || std::fs::symlink_metadata(native.as_ref()).is_ok()
            {
                PlatformError::AlreadyExists
            } else {
                platform_error(&err)
            }
        })?;
    Ok(Box::new(FileWriter { file }))
}

/// Atomically replaces the directory entry at `target` with `temp`.
///
/// `ReplaceFileW` needs both names to exist and to be on the same volume; the
/// engine's write path checks the target with `lstat` and creates the
/// temporary as a sibling, so both hold before this is called.
pub(crate) fn replace_file(temp: &Path, target: &Path) -> PlatformResult<()> {
    ffi_ops::replace_file(temp, target).map_err(|err| platform_error(&err))
}

/// Reads a link without following it.
///
/// The kind comes from the reparse tag, because the tag is the only thing that
/// separates a junction from a directory symlink: both are reparse points and
/// both report as symlinks to `std`. `read_link` has already failed for a path
/// that is not a link, so the file-type fallback describes a link.
pub(crate) fn read_link(path: &Path) -> PlatformResult<PlatformLink> {
    let native = to_verbatim(path);
    let target = std::fs::read_link(native.as_ref()).map_err(|err| platform_error(&err))?;

    let kind = if volumes::reparse_tag(path) == Some(IO_REPARSE_TAG_MOUNT_POINT) {
        LinkKind::Junction
    } else {
        let meta =
            std::fs::symlink_metadata(native.as_ref()).map_err(|err| platform_error(&err))?;
        if meta.file_type().is_symlink_dir() {
            LinkKind::Directory
        } else {
            LinkKind::File
        }
    };

    Ok(PlatformLink { target, kind })
}

/// Creates a link at `path` with `link`'s target and kind.
///
/// A junction is not recreated by a copy — it is reported as unsupported — so
/// there is no third branch here. Creating a symbolic link without
/// `SeCreateSymbolicLinkPrivilege` reports
/// [`PlatformError::PermissionDenied`] through the OS error mapping.
pub(crate) fn create_symlink(link: &PlatformLink, path: &Path) -> PlatformResult<()> {
    let native = to_verbatim(path);
    match link.kind {
        LinkKind::Directory => std::os::windows::fs::symlink_dir(&link.target, native.as_ref()),
        LinkKind::File | LinkKind::Unspecified => {
            std::os::windows::fs::symlink_file(&link.target, native.as_ref())
        }
        LinkKind::Junction => {
            return Err(PlatformError::Unsupported {
                operation: "create_symlink.junction".to_owned(),
            });
        }
    }
    .map_err(|err| platform_error(&err))
}

/// Applies the metadata a copy keeps: the modified time, then the read-only and
/// hidden bits.
///
/// The times come first. A read-only file refuses the write-attributes open that
/// a time change needs, so setting the read-only bit first would leave the copy
/// with the current time and no way to fix it. The copy's other attribute bits
/// are preserved: `SetFileAttributesW` replaces the whole set, and dropping
/// `FILE_ATTRIBUTE_DIRECTORY` or an archive bit would change what the entry is.
pub(crate) fn set_copied_meta(source: &Path, copy: &Path) -> PlatformResult<()> {
    let source_native = to_verbatim(source);
    let copy_native = to_verbatim(copy);
    let source_meta =
        std::fs::symlink_metadata(source_native.as_ref()).map_err(|err| platform_error(&err))?;
    let copy_meta =
        std::fs::symlink_metadata(copy_native.as_ref()).map_err(|err| platform_error(&err))?;

    if let Ok(modified) = source_meta.modified() {
        let file = OpenOptions::new()
            .access_mode(FILE_WRITE_ATTRIBUTES)
            // So a directory opens: without it, a folder is "access denied".
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
            .open(copy_native.as_ref())
            .map_err(|err| platform_error(&err))?;
        file.set_modified(modified)
            .map_err(|err| platform_error(&err))?;
        // Dropping the handle before the attribute pass keeps the two calls
        // independent: the attribute change is a separate open inside Win32.
    }

    let kept = FILE_ATTRIBUTE_READONLY | FILE_ATTRIBUTE_HIDDEN;
    let attributes = (copy_meta.file_attributes() & !kept) | (source_meta.file_attributes() & kept);
    ffi_ops::set_attributes(copy, attributes).map_err(|err| platform_error(&err))
}

/// Removes one file, special file, or link of any kind, never its target.
///
/// A directory symlink or a junction is removed with `RemoveDirectoryW`;
/// `DeleteFileW` refuses it with "access denied". Any other entry is removed
/// with `std::fs::remove_file`: on a read-only file `DeleteFileW` fails with
/// "access denied" and `std` retries with a delete disposition that ignores
/// `FILE_ATTRIBUTE_READONLY`, so the bit is never cleared. The path names the
/// link itself, so nothing under its target is touched.
pub(crate) fn remove_file(path: &Path) -> PlatformResult<()> {
    let native = to_verbatim(path);
    let meta = std::fs::symlink_metadata(native.as_ref()).map_err(|err| platform_error(&err))?;

    if meta.file_type().is_symlink_dir() {
        std::fs::remove_dir(native.as_ref()).map_err(|err| platform_error(&err))
    } else {
        std::fs::remove_file(native.as_ref()).map_err(|err| platform_error(&err))
    }
}

/// Removes one empty directory.
///
/// A non-empty directory fails with the OS error through
/// [`PlatformError::from_io`], which the engine's post-order delete never
/// provokes.
pub(crate) fn remove_dir(path: &Path) -> PlatformResult<()> {
    let native = to_verbatim(path);
    std::fs::remove_dir(native.as_ref()).map_err(|err| platform_error(&err))
}

/// A reader that owns one open file handle.
struct FileReader {
    file: File,
}

impl PlatformReader for FileReader {
    fn read_chunk(&mut self, buf: &mut [u8]) -> PlatformResult<usize> {
        loop {
            match self.file.read(buf) {
                Ok(read) => return Ok(read),
                // A retry keeps the contract "only `Ok(0)` is end of file" for
                // the one error kind that means "call again".
                Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(platform_error(&err)),
            }
        }
    }
}

/// A writer that owns one open file handle.
struct FileWriter {
    file: File,
}

impl PlatformWriter for FileWriter {
    fn write_chunk(&mut self, bytes: &[u8]) -> PlatformResult<()> {
        self.file
            .write_all(bytes)
            .map_err(|err| platform_error(&err))
    }

    fn finish(self: Box<Self>, durable: bool) -> PlatformResult<()> {
        if durable {
            // `FlushFileBuffers`: the data is on stable storage before the
            // engine deletes the source of a cross-volume move.
            self.file.sync_all().map_err(|err| platform_error(&err))?;
        }
        // Dropping `self` closes the handle.
        Ok(())
    }
}
