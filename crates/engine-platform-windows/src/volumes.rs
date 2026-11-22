//! Win32 calls that `std` cannot make, and the only module allowed to contain
//! `unsafe`.
//!
//! `std` covers everything else this crate needs: it has attribute bits,
//! `seek_read`, automatic `\\?\` prefixing for long paths, and it reports
//! junctions as symlinks. These calls have no `std` equivalent:
//!
//! - `GetLogicalDrives` — which drive letters exist
//! - `GetDriveTypeW` — fixed, removable, CD-ROM, remote, unknown
//! - `GetVolumeInformationW` — the volume label
//! - `FindFirstFileW` — a final component's stored spelling, without following
//!   the entry (the engine needs it for a link's identity)
//!
//! Everything here is wrapped in safe functions so no `unsafe` leaks outward,
//! and every block carries a `// SAFETY:` comment explaining the invariant that
//! makes it sound.

#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

use engine_core::RootKind;
use engine_fs_local::spi::PlatformRoot;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    FindClose, FindFirstFileW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    WIN32_FIND_DATAW,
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

/// Whether a name contains a character the find API would read as a wildcard.
///
/// NTFS can store `*` and `?` through the POSIX namespace, but Windows itself
/// will not create a link with one. Such a name is left without a claim rather
/// than risk matching a different entry.
fn is_find_pattern(name: &OsStr) -> bool {
    name.encode_wide()
        .any(|unit| unit == u16::from(b'*') || unit == u16::from(b'?'))
}

/// The final component as stored on disk, read without following the entry.
///
/// `FindFirstFileW` on an exact path returns `cFileName`: the spelling NTFS
/// stored, case included. It reports the entry itself, so for a link this is
/// the link's own name, never its target's. The path is converted to verbatim
/// form first, so names Win32 would otherwise rewrite are expressed exactly.
///
/// Returns `None` when the call fails or when the final component contains a
/// wildcard character. The caller then makes no claim, and the engine falls
/// back to the spelling it was given.
pub(crate) fn on_disk_name(path: &Path) -> Option<OsString> {
    let native = crate::path::to_verbatim(path);
    if is_find_pattern(native.file_name()?) {
        return None;
    }

    let mut pattern: Vec<u16> = native.as_os_str().encode_wide().collect();
    pattern.push(0);
    // SAFETY: every field of `WIN32_FIND_DATAW` is an integer or an array of
    // integers, so an all-zero value is valid.
    let mut data = unsafe { std::mem::zeroed::<WIN32_FIND_DATAW>() };

    // SAFETY: `pattern` is NUL-terminated and outlives the call; `data` is a
    // valid, writable `WIN32_FIND_DATAW`.
    let found = unsafe { FindFirstFileW(pattern.as_ptr(), &mut data) };
    if found == INVALID_HANDLE_VALUE {
        return None;
    }
    // SAFETY: `found` is a live search handle returned by `FindFirstFileW` and
    // this function owns it, so it must be closed exactly once.
    let _ = unsafe { FindClose(found) };

    let len = data
        .cFileName
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(data.cFileName.len());
    if len == 0 {
        return None;
    }
    Some(OsString::from_wide(&data.cFileName[..len]))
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

    #[test]
    fn on_disk_name_reports_the_stored_spelling() {
        let dir = tempfile::tempdir().expect("temp dir");
        let stored = dir.path().join("Named.TXT");
        std::fs::write(&stored, b"x").expect("write");

        let typed = dir.path().join("named.txt");
        assert_eq!(
            on_disk_name(&typed).as_deref(),
            Some(OsStr::new("Named.TXT")),
            "the find API returns what NTFS stored, not what was typed"
        );
    }

    #[test]
    fn on_disk_name_reaches_a_name_win32_rewrites() {
        let dir = tempfile::tempdir().expect("temp dir");
        let odd = dir.path().join("trail.");
        let verbatim = crate::path::to_verbatim(&odd).into_owned();
        std::fs::write(&verbatim, b"x").expect("create the trailing-dot name");

        assert_eq!(
            on_disk_name(&odd).as_deref(),
            Some(OsStr::new("trail.")),
            "the verbatim conversion and the name lookup must agree"
        );
    }

    #[test]
    fn on_disk_name_makes_no_claim_for_a_wildcard_name() {
        // `FindFirstFileW` reads `*` and `?` as a pattern, so a name containing
        // one gets no claim rather than a possible wrong entry.
        assert_eq!(on_disk_name(Path::new(r"C:\no\such\entry*")), None);
        assert_eq!(on_disk_name(Path::new(r"C:\no\such\entry?")), None);
    }
}
