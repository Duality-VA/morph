//! Win32 volume enumeration, and the only module allowed to contain `unsafe`.
//!
//! `std` covers everything this crate needs except drive discovery: it has
//! attribute bits, `seek_read`, automatic `\\?\` prefixing for long paths, and
//! it reports junctions as symlinks. Three calls have no `std` equivalent:
//!
//! - `GetLogicalDrives` — which drive letters exist
//! - `GetDriveTypeW` — fixed, removable, CD-ROM, remote, unknown
//! - `GetVolumeInformationW` — the volume label
//!
//! Everything here is wrapped in safe functions so no `unsafe` leaks outward,
//! and every block carries a `// SAFETY:` comment explaining the invariant that
//! makes it sound.

#![allow(unsafe_code)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use engine_core::RootKind;
use engine_fs_local::spi::PlatformRoot;
use windows_sys::Win32::Storage::FileSystem::{
    GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
// The drive-type constants live in WindowsProgramming while the enumeration
// functions live in Storage::FileSystem; windows-sys splits them by header.
use windows_sys::Win32::System::WindowsProgramming::{
    DRIVE_CDROM, DRIVE_FIXED, DRIVE_REMOTE, DRIVE_REMOVABLE,
};

/// Longest volume label Windows allows, plus the terminator.
const VOLUME_LABEL_MAX: usize = 261;

/// Maps a `GetDriveTypeW` result to a [`RootKind`], or `None` when the drive
/// should not be offered as a root.
///
/// `DRIVE_NO_ROOT_DIR` and `DRIVE_UNKNOWN` are skipped: a drive letter that
/// exists but has no mounted volume is not a place a user can browse.
/// `DRIVE_RAMDISK` is skipped for the same reason a temporary filesystem is not
/// a root on the Linux side: it is not a place the user's files live.
pub(crate) fn drive_kind(drive_type: u32) -> Option<RootKind> {
    match drive_type {
        DRIVE_FIXED => Some(RootKind::Drive),
        DRIVE_REMOVABLE | DRIVE_CDROM => Some(RootKind::Removable),
        DRIVE_REMOTE => Some(RootKind::Network),
        _ => None,
    }
}

/// `"C:\\"` as a NUL-terminated UTF-16 buffer.
fn drive_root_wide(letter: u8) -> [u16; 4] {
    [letter as u16, b':' as u16, b'\\' as u16, 0]
}

/// The drive-letter bitmask the OS reports.
fn logical_drives() -> u32 {
    // SAFETY: `GetLogicalDrives` takes no arguments and writes nothing. A zero
    // return means "no drives, or the call failed"; both are treated as none.
    unsafe { GetLogicalDrives() }
}

/// The kind of a mounted drive, or `None` when it is not a browsable root.
fn drive_type(letter: u8) -> u32 {
    let root = drive_root_wide(letter);
    // SAFETY: `root` is a NUL-terminated wide string that outlives the call, and
    // the function only reads it.
    unsafe { GetDriveTypeW(root.as_ptr()) }
}

/// The volume label, or `None` when the drive has none or cannot be queried.
///
/// Callers pass only fixed and removable drives: a disconnected network share
/// can stall this call for seconds, and `roots()` must stay responsive.
fn volume_label(letter: u8) -> Option<String> {
    let root = drive_root_wide(letter);
    let mut buffer = [0u16; VOLUME_LABEL_MAX];

    // SAFETY: `root` is NUL-terminated and outlives the call; `buffer` is a
    // writable slice whose length is passed exactly as `nvolumenamesize`; the
    // four remaining out-parameters are optional and are passed as null.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            0,
        )
    };
    if ok == 0 {
        // An empty card reader, a drive without a disc, or an unsupported
        // filesystem: the drive is still listed, just without a label.
        return None;
    }

    let len = buffer
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(buffer.len());
    if len == 0 {
        return None;
    }
    let label = OsString::from_wide(&buffer[..len])
        .to_string_lossy()
        .into_owned();
    if label.trim().is_empty() {
        None
    } else {
        Some(label)
    }
}

/// Every mounted drive that is worth offering as a root, in drive-letter order.
///
/// Skips drive letters with no root directory and unknown types. Never queries a
/// network share for a label.
pub(crate) fn drive_roots() -> Vec<PlatformRoot> {
    let mask = logical_drives();
    if mask == 0 {
        return Vec::new();
    }

    let mut roots = Vec::new();
    for index in 0..26u32 {
        if mask & (1 << index) == 0 {
            continue;
        }
        let letter = b'A' + u8::try_from(index).unwrap_or(0);

        let Some(kind) = drive_kind(drive_type(letter)) else {
            continue;
        };

        let label = match kind {
            RootKind::Drive | RootKind::Removable => volume_label(letter),
            // A disconnected share can stall for seconds; the root is still
            // offered, just without a label.
            _ => None,
        };

        roots.push(PlatformRoot {
            path: PathBuf::from(format!("{}:\\", letter as char)),
            label,
            kind,
        });
    }
    roots
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_drives_are_drives() {
        assert_eq!(drive_kind(DRIVE_FIXED), Some(RootKind::Drive));
    }

    #[test]
    fn removable_media_and_optical_are_removable() {
        assert_eq!(drive_kind(DRIVE_REMOVABLE), Some(RootKind::Removable));
        assert_eq!(drive_kind(DRIVE_CDROM), Some(RootKind::Removable));
    }

    #[test]
    fn mapped_network_drives_are_network() {
        assert_eq!(drive_kind(DRIVE_REMOTE), Some(RootKind::Network));
    }

    #[test]
    fn unknown_and_unmounted_drive_types_are_not_roots() {
        // DRIVE_UNKNOWN = 0, DRIVE_NO_ROOT_DIR = 1, DRIVE_RAMDISK = 6.
        for drive_type in [0, 1, 6] {
            assert_eq!(drive_kind(drive_type), None, "drive type {drive_type}");
        }
    }

    #[test]
    fn drive_roots_are_absolute_and_have_a_kind() {
        let roots = drive_roots();
        assert!(!roots.is_empty(), "a Windows host always has a boot drive");
        for root in &roots {
            assert!(root.path.is_absolute(), "{:?}", root.path);
            let text = root.path.to_string_lossy();
            assert!(
                text.len() == 3 && text.ends_with(":\\"),
                "expected a drive root, got {text:?}"
            );
            assert!(matches!(
                root.kind,
                RootKind::Drive | RootKind::Removable | RootKind::Network
            ));
        }
    }

    #[test]
    fn drive_roots_are_ordered_and_unique() {
        let roots = drive_roots();
        let paths: Vec<_> = roots.iter().map(|root| root.path.clone()).collect();
        let mut sorted = paths.clone();
        sorted.sort();
        assert_eq!(paths, sorted, "drive letters come out in A-Z order");

        let unique: std::collections::HashSet<_> = paths.iter().collect();
        assert_eq!(unique.len(), paths.len());
    }
}
