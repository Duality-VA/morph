//! The two Win32 calls the operation primitives need that `std` cannot make.
//!
//! - `MoveFileExW` — `std::fs::rename` replaces an existing target on Windows,
//!   and no `std` call renames only when the target is free.
//! - `SetFileAttributesW` — `std` can set a file's read-only bit but not its
//!   hidden bit, and a copy keeps both.
//!
//! This file, [`crate::volumes`], and [`crate::recycle_policy`] are the only
//! ones allowed to relax the crate's `deny(unsafe_code)`, and
//! `crates/engine-core/tests/unsafe_policy.rs` lists exactly those three.
//!
//! # Why this is sound
//!
//! Each function builds a NUL-terminated UTF-16 buffer in a local that outlives
//! the call, passes only pointers into it, and retains nothing: no handle, no
//! pointer, and no borrowed OS state survives the function. The failure path
//! reads `io::Error::last_os_error()` immediately after the call, before
//! anything else can overwrite the thread's error code.

#![allow(unsafe_code)]

use std::io;
use std::path::Path;

use windows_sys::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, MoveFileExW, REPLACEFILE_IGNORE_MERGE_ERRORS, ReplaceFileW,
    SetFileAttributesW,
};

use crate::path::{to_verbatim, wide_nul};

/// Renames `from` to `to`, never replacing an existing entry.
///
/// `MoveFileExW` with no flags is the one Win32 call that renames without
/// replacing (`MOVEFILE_REPLACE_EXISTING` is left off) and refuses to copy to
/// another volume (`MOVEFILE_COPY_ALLOWED` is left off), so a cross-volume move
/// fails with `ERROR_NOT_SAME_DEVICE` and the engine can run its
/// copy-then-delete fallback. Both paths are converted to their verbatim form
/// here, immediately before the call.
///
/// Returns the OS error unchanged; the caller classifies it.
pub(crate) fn move_file_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let source = wide_nul(to_verbatim(from).as_os_str());
    let target = wide_nul(to_verbatim(to).as_os_str());

    // SAFETY: `source` and `target` are NUL-terminated wide strings that outlive
    // the call, and the flags argument is the integer `0`, so neither
    // `MOVEFILE_REPLACE_EXISTING` nor `MOVEFILE_COPY_ALLOWED` is set.
    let ok = unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), 0) };

    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// The bytes available to the calling user and the total of the volume that
/// holds `path`, as `(available, total)`.
///
/// `GetDiskFreeSpaceExW` honours per-user quotas in its first figure, which is
/// the one a write can actually use. The total-free-bytes output is not wanted
/// and is passed as `null`.
///
/// Returns the OS error unchanged; the caller classifies it.
pub(crate) fn disk_free_space(path: &Path) -> io::Result<(u64, u64)> {
    let wide = wide_nul(to_verbatim(path).as_os_str());
    let mut available: u64 = 0;
    let mut total: u64 = 0;

    // SAFETY: `wide` is a NUL-terminated wide string that outlives the call.
    // `available` and `total` are live, writable `u64` locals, and the third
    // output pointer is `null`, which the API documents as "not requested".
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut available,
            &mut total,
            std::ptr::null_mut(),
        )
    };

    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok((available, total))
    }
}

/// Atomically replaces the directory entry at `target` with `temp`.
///
/// `ReplaceFileW` swaps the two files' contents and metadata in one operation,
/// so a reader sees the target's old bytes or the replacement's bytes and never
/// a partially written file. The replacement must be on the same volume and the
/// target must already exist; the caller checks both. A link at `target` is
/// replaced as the link, because `ReplaceFileW` acts on the entry itself.
///
/// Returns the OS error unchanged; the caller classifies it.
pub(crate) fn replace_file(temp: &Path, target: &Path) -> io::Result<()> {
    let replacement = wide_nul(to_verbatim(temp).as_os_str());
    let replaced = wide_nul(to_verbatim(target).as_os_str());

    // SAFETY: `replaced` and `replacement` are NUL-terminated wide strings that
    // outlive the call. No backup name is requested (`null`), the exclude and
    // reserved pointers are `null`, and the flag only ignores merge errors that
    // would otherwise fail the replacement.
    let ok = unsafe {
        ReplaceFileW(
            replaced.as_ptr(),
            replacement.as_ptr(),
            std::ptr::null(),
            REPLACEFILE_IGNORE_MERGE_ERRORS,
            std::ptr::null(),
            std::ptr::null(),
        )
    };

    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Sets `path`'s `FILE_ATTRIBUTE_*` bits to `attributes`.
///
/// The call replaces the whole attribute set, so `attributes` has to carry
/// every bit the entry should end up with, not only the ones that change. The
/// path is converted to its verbatim form here, immediately before the call.
///
/// Returns the OS error unchanged; the caller classifies it.
pub(crate) fn set_attributes(path: &Path, attributes: u32) -> io::Result<()> {
    let native = wide_nul(to_verbatim(path).as_os_str());

    // SAFETY: `native` is a NUL-terminated wide string that outlives the call,
    // and `attributes` is a plain integer bit set the call only reads.
    let ok = unsafe { SetFileAttributesW(native.as_ptr(), attributes) };

    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
