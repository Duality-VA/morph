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

use engine_core::RootKind;

// The drive-type constants live in WindowsProgramming while the enumeration
// functions live in Storage::FileSystem; windows-sys splits them by header.
use windows_sys::Win32::System::WindowsProgramming::{
    DRIVE_CDROM, DRIVE_FIXED, DRIVE_REMOTE, DRIVE_REMOVABLE,
};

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
}
