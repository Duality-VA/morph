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
//! - `FindFirstFileW` — a final component's stored spelling and reparse tag,
//!   without following the entry (the engine needs both for links and their
//!   identity)
//! - `GetVolumePathNameW` — the mount point of the volume that holds a path
//! - `SetThreadErrorMode` — suppresses the critical-error dialog an empty drive
//!   can raise during a volume-label query
//!
//! Everything here is wrapped in safe functions so no `unsafe` leaks outward,
//! and every block carries a `// SAFETY:` comment explaining the invariant that
//! makes it sound.

#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf, Prefix};

use engine_core::RootKind;
use engine_fs_local::spi::PlatformRoot;
use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_REPARSE_POINT, FindClose, FindFirstFileW, GetDriveTypeW, GetLogicalDrives,
    GetVolumeInformationW, GetVolumePathNameW, WIN32_FIND_DATAW,
};
use windows_sys::Win32::System::Diagnostics::Debug::{
    GetThreadErrorMode, SEM_FAILCRITICALERRORS, SetThreadErrorMode,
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

/// The three Win32 queries drive enumeration needs, behind a seam.
///
/// The seam exists so the decision logic — which letters are roots, and which
/// ones may be asked for a label — is testable without an empty card reader on
/// the test machine.
trait VolumeSource {
    /// Which drive letters exist.
    fn logical_drives(&self) -> u32;
    /// The `GetDriveTypeW` value for `letter`.
    fn drive_type(&self, letter: u8) -> u32;
    /// The volume label, or `None` when there is none or the query fails.
    fn volume_label(&self, letter: u8) -> Option<String>;
}

/// The real Win32 implementation of [`VolumeSource`].
struct Win32Volumes;

impl VolumeSource for Win32Volumes {
    fn logical_drives(&self) -> u32 {
        // SAFETY: `GetLogicalDrives` takes no arguments and writes nothing. A
        // zero return means "no drives, or the call failed"; both are treated
        // as none.
        unsafe { GetLogicalDrives() }
    }

    fn drive_type(&self, letter: u8) -> u32 {
        let root = drive_root_wide(letter);
        // SAFETY: `root` is a NUL-terminated wide string that outlives the
        // call, and the function only reads it.
        unsafe { GetDriveTypeW(root.as_ptr()) }
    }

    fn volume_label(&self, letter: u8) -> Option<String> {
        // Empty removable media can make `GetVolumeInformationW` report a
        // critical error, which Win32 answers with a modal "There is no disk in
        // the drive" dialog on this thread. Suppress that for the call; if the
        // mode cannot be set, make no query at all — a label is optional, a
        // dialog is not.
        let _guard = NoCriticalErrors::enter()?;

        let root = drive_root_wide(letter);
        let mut buffer = [0u16; VOLUME_LABEL_MAX];

        // SAFETY: `root` is NUL-terminated and outlives the call; `buffer` is a
        // writable slice whose length is passed exactly as `nvolumenamesize`;
        // the four remaining out-parameters are optional and are passed as
        // null.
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
}

/// Suppresses critical-error dialogs on the current thread for its lifetime.
///
/// `GetVolumeInformationW` is the one call that can raise a system dialog when
/// media is absent. `SEM_FAILCRITICALERRORS` makes the call fail instead, so
/// `roots()` cannot freeze behind a prompt.
struct NoCriticalErrors {
    previous: u32,
}

impl NoCriticalErrors {
    /// Enters the mode, returning `None` when the OS refused and nothing was
    /// changed.
    fn enter() -> Option<Self> {
        // SAFETY: `GetThreadErrorMode` takes no arguments and writes nothing.
        let current = unsafe { GetThreadErrorMode() };
        let mut previous = 0u32;
        // SAFETY: `previous` is a valid out-parameter and the call writes only
        // through it.
        let ok = unsafe { SetThreadErrorMode(current | SEM_FAILCRITICALERRORS, &mut previous) };
        (ok != 0).then_some(Self { previous })
    }
}

impl Drop for NoCriticalErrors {
    fn drop(&mut self) {
        // SAFETY: `previous` came from a successful `SetThreadErrorMode`, and
        // the out-parameter is optional and passed as null.
        unsafe {
            SetThreadErrorMode(self.previous, std::ptr::null_mut());
        }
    }
}

/// The characters the find API reads as wildcards.
///
/// `*` and `?` are the documented ones; `<`, `>` and `"` are legacy DOS
/// wildcards. NTFS can store all of them through the POSIX namespace, though
/// Windows itself will not create a link with one. A name containing any of them
/// gets no claim rather than risking a match against a different entry.
const FIND_WILDCARDS: &[u8] = b"*?<>\"";

/// Whether a name contains a character the find API would read as a wildcard.
fn is_find_pattern(name: &OsStr) -> bool {
    name.encode_wide()
        .any(|unit| FIND_WILDCARDS.iter().any(|c| unit == u16::from(*c)))
}

/// `WIN32_FIND_DATAW` for `path`, read without following the entry.
///
/// `FindFirstFileW` on an exact path reports the entry itself, so for a link it
/// describes the link and never its target. The path is converted to its
/// verbatim form first, so a name Win32 would otherwise rewrite is expressed
/// exactly.
///
/// Returns `None` when the call fails or when the final component contains a
/// wildcard character, which the find API would read as a pattern.
fn find_data(path: &Path) -> Option<WIN32_FIND_DATAW> {
    let native = crate::path::to_verbatim(path);
    if is_find_pattern(native.file_name()?) {
        return None;
    }

    let pattern = crate::path::wide_nul(native.as_os_str());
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

    Some(data)
}

/// The final component as stored on disk, read without following the entry.
///
/// `FindFirstFileW` on an exact path returns `cFileName`: the spelling NTFS
/// stored, case included. It reports the entry itself, so for a link this is
/// the link's own name, never its target's.
///
/// Returns `None` when the call fails or when the final component contains a
/// wildcard character. The caller then makes no claim, and the engine falls
/// back to the spelling it was given.
pub(crate) fn on_disk_name(path: &Path) -> Option<OsString> {
    let data = find_data(path)?;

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

/// The reparse tag of `path`, read without following the entry.
///
/// `FindFirstFileW` returns the tag in `dwReserved0`, and only when the entry
/// carries `FILE_ATTRIBUTE_REPARSE_POINT`; the field means nothing for any other
/// entry, so a plain file or directory has no tag and reports `None`. The tag
/// is what separates a junction from a directory symlink: both are reparse
/// points and both report as symlinks to `std`.
///
/// Returns `None` when the entry has no reparse point or when the call fails.
pub(crate) fn reparse_tag(path: &Path) -> Option<u32> {
    let data = find_data(path)?;
    (data.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0).then_some(data.dwReserved0)
}

/// Why the volume that holds `path` is offered as a root, or `None` when it is
/// not a volume a user can browse.
///
/// The volume is found with `GetVolumePathNameW` first, so a volume mounted in a
/// folder is classified by its own drive type rather than by the drive letter of
/// the folder that holds its mount point. A UNC path names a share rather than a
/// local volume, so it is [`RootKind::Network`] without a call: no drive-type
/// query could answer it, and the query would touch the network.
///
/// Returns `None` when the path names no mounted volume or when the volume is a
/// type [`drive_kind`] skips (unknown, no root directory, RAM disk).
//
// The Windows Trash implementation is this function's production caller (spec
// task 11); until it lands, only the unit tests below call it.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn volume_kind(path: &Path) -> Option<RootKind> {
    // `MAX_PATH` plus the terminator, the size `GetVolumePathNameW` documents
    // for a plain path.
    const VOLUME_PATH_MAX: usize = 261;
    // Room for the answer about a verbatim path, which may exceed `MAX_PATH`.
    const VOLUME_PATH_EXTENDED: usize = 32_768;
    // `ERROR_FILENAME_EXCED_RANGE`: the buffer was too small for the answer.
    const ERROR_FILENAME_EXCED_RANGE: i32 = 206;

    // `\\server\share` and `\\?\UNC\server\share` name a share, and
    // `\\.\` and `\\?\C:\` name a device or a local volume; only the two
    // UNC forms skip the query.
    if matches!(
        path.components().next(),
        Some(Component::Prefix(prefix))
            if matches!(
                prefix.kind(),
                Prefix::UNC(..) | Prefix::VerbatimUNC(..)
            )
    ) {
        return Some(RootKind::Network);
    }

    let native = crate::path::to_verbatim(path);
    let wide = crate::path::wide_nul(native.as_os_str());

    // `GetVolumePathNameW` returns the deepest path prefix that is a mount
    // point, so `C:\mnt\data\file.txt` answers `C:\mnt\data\` when that
    // folder is a volume mount point and `C:\` otherwise. A buffer too small
    // for the answer fails with `ERROR_FILENAME_EXCED_RANGE` rather than
    // truncating it, so the second attempt is the long-path answer.
    for capacity in [VOLUME_PATH_MAX, VOLUME_PATH_EXTENDED] {
        let mut mount_point = vec![0u16; capacity];
        // SAFETY: `wide` is NUL-terminated and outlives the call; `mount_point`
        // is a writable slice whose length is passed exactly as
        // `cchbufferlength`, so the call writes at most that many units.
        let ok =
            unsafe { GetVolumePathNameW(wide.as_ptr(), mount_point.as_mut_ptr(), capacity as u32) };
        if ok == 0 {
            if std::io::Error::last_os_error().raw_os_error() != Some(ERROR_FILENAME_EXCED_RANGE) {
                return None;
            }
            continue;
        }

        // `GetVolumePathNameW` answers in the namespace it was asked in, so a
        // verbatim path answers `\\?\C:\`, which `GetDriveTypeW` does not
        // accept. The plain spelling is what it wants; a prefix
        // `strip_verbatim` cannot strip (UNC, a volume GUID) names the volume
        // directly and is passed on unchanged.
        let end = mount_point
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(mount_point.len());
        let mount =
            crate::path::strip_verbatim(PathBuf::from(OsString::from_wide(&mount_point[..end])));
        let mount_wide = crate::path::wide_nul(mount.as_os_str());

        // SAFETY: `mount_wide` is NUL-terminated and outlives the call, and the
        // function only reads it.
        let drive_type = unsafe { GetDriveTypeW(mount_wide.as_ptr()) };
        return drive_kind(drive_type);
    }
    None
}

/// Every mounted drive that is worth offering as a root, in drive-letter order.
///
/// Skips drive letters with no root directory and unknown types. Fixed and
/// removable drives are asked for a label; optical and network drives are not.
pub(crate) fn drive_roots() -> Vec<PlatformRoot> {
    drive_roots_from(&Win32Volumes)
}

/// The decision logic, separated from the Win32 calls for testing.
fn drive_roots_from(source: &impl VolumeSource) -> Vec<PlatformRoot> {
    let mask = source.logical_drives();
    if mask == 0 {
        return Vec::new();
    }

    let mut roots = Vec::new();
    for index in 0..26u32 {
        if mask & (1 << index) == 0 {
            continue;
        }
        let letter = b'A' + u8::try_from(index).unwrap_or(0);

        let drive_type = source.drive_type(letter);
        let Some(kind) = drive_kind(drive_type) else {
            continue;
        };

        // A fixed volume is always present. A USB stick is present even when it
        // is empty, and the critical-error guard already prevents a dialog, so
        // its label is safe to query. Optical media can be absent; a network
        // share can be disconnected. Both are offered without a label.
        let label = if kind == RootKind::Drive
            || (kind == RootKind::Removable && drive_type != DRIVE_CDROM)
        {
            source.volume_label(letter)
        } else {
            None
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

    use std::cell::RefCell;

    /// A scripted [`VolumeSource`], so the label policy is testable without
    /// removable or optical hardware.
    struct FakeVolumes {
        mask: u32,
        types: Vec<(u8, u32)>,
        labels: Vec<(u8, String)>,
        label_calls: RefCell<Vec<u8>>,
    }

    impl FakeVolumes {
        fn new(letters: &[u8], types: &[(u8, u32)]) -> Self {
            Self {
                mask: letters
                    .iter()
                    .fold(0, |mask, letter| mask | (1 << (letter - b'A'))),
                types: types.to_vec(),
                labels: Vec::new(),
                label_calls: RefCell::new(Vec::new()),
            }
        }

        fn with_label(mut self, letter: u8, label: &str) -> Self {
            self.labels.push((letter, label.to_owned()));
            self
        }
    }

    impl VolumeSource for FakeVolumes {
        fn logical_drives(&self) -> u32 {
            self.mask
        }

        fn drive_type(&self, letter: u8) -> u32 {
            self.types
                .iter()
                .find(|(known, _)| *known == letter)
                .map_or(0, |(_, drive_type)| *drive_type)
        }

        fn volume_label(&self, letter: u8) -> Option<String> {
            self.label_calls.borrow_mut().push(letter);
            self.labels
                .iter()
                .find(|(known, _)| *known == letter)
                .map(|(_, label)| label.clone())
        }
    }

    #[test]
    fn labels_are_queried_for_fixed_and_removable_drives() {
        let fake = FakeVolumes::new(
            b"CDEZ",
            &[
                (b'C', DRIVE_FIXED),
                (b'D', DRIVE_REMOVABLE),
                (b'E', DRIVE_CDROM),
                (b'Z', DRIVE_REMOTE),
            ],
        )
        .with_label(b'C', "System")
        .with_label(b'D', "USB")
        .with_label(b'E', "Install")
        .with_label(b'Z', "Share");

        let roots = drive_roots_from(&fake);
        let find = |letter: u8| {
            roots
                .iter()
                .find(|root| root.path == Path::new(&format!("{}:\\", letter as char)))
                .unwrap_or_else(|| panic!("{}: is missing", letter as char))
        };

        assert_eq!(find(b'C').kind, RootKind::Drive);
        assert_eq!(find(b'C').label.as_deref(), Some("System"));
        assert_eq!(find(b'D').kind, RootKind::Removable);
        assert_eq!(
            find(b'D').label.as_deref(),
            Some("USB"),
            "removable media is queried under the critical-error guard"
        );
        assert_eq!(find(b'E').kind, RootKind::Removable);
        assert_eq!(
            find(b'E').label,
            None,
            "optical media must not be queried: it can be empty"
        );
        assert_eq!(find(b'Z').kind, RootKind::Network);
        assert_eq!(find(b'Z').label, None);

        assert_eq!(
            *fake.label_calls.borrow(),
            vec![b'C', b'D'],
            "fixed and removable drives are asked for a label; optical and network are not"
        );
    }

    #[test]
    fn a_fixed_label_failure_still_lists_the_drive() {
        let fake = FakeVolumes::new(b"C", &[(b'C', DRIVE_FIXED)]);
        let roots = drive_roots_from(&fake);
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].kind, RootKind::Drive);
        assert_eq!(roots[0].label, None);
    }

    #[test]
    fn letters_without_a_mounted_volume_are_skipped() {
        let fake = FakeVolumes::new(
            b"CG",
            // DRIVE_NO_ROOT_DIR for G: a letter exists but names no volume.
            &[(b'C', DRIVE_FIXED), (b'G', 1)],
        );
        let roots = drive_roots_from(&fake);
        assert_eq!(roots.len(), 1);
        assert_eq!(roots[0].path, PathBuf::from(r"C:\"));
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

    #[test]
    fn reparse_tag_of_a_plain_entry_is_none() {
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("plain.txt");
        std::fs::write(&file, b"x").expect("write");

        // `dwReserved0` means nothing without a reparse point, so the field
        // must not be reported as a tag.
        assert_eq!(reparse_tag(&file), None);
        assert_eq!(reparse_tag(dir.path()), None);
        assert_eq!(reparse_tag(&dir.path().join("absent.txt")), None);
    }

    #[test]
    fn volume_kind_of_the_system_drive_is_a_drive() {
        let kind = volume_kind(Path::new(r"C:\")).expect("C: is a mounted volume");
        assert_eq!(kind, RootKind::Drive);
    }

    #[test]
    fn volume_kind_of_a_folder_is_its_volumes_kind() {
        let dir = tempfile::tempdir().expect("temp dir");
        let kind = volume_kind(dir.path()).expect("the temp dir sits on a mounted volume");
        assert!(
            matches!(kind, RootKind::Drive | RootKind::Removable),
            "a local temp dir is on a local volume, got {kind:?}"
        );
    }

    #[test]
    fn volume_kind_of_a_unc_path_is_network_without_a_call() {
        // No drive-type query could answer a share, and asking one would touch
        // the network; the answer is immediate and offline.
        for path in [
            Path::new(r"\\server\share\dir"),
            Path::new(r"\\?\UNC\server\share\dir"),
        ] {
            assert_eq!(volume_kind(path), Some(RootKind::Network), "{path:?}");
        }
    }

    #[test]
    fn volume_kind_does_not_read_a_device_path_as_a_share() {
        // `\\?\C:\` carries a prefix but names the local volume, so it is
        // classified by drive type rather than as a network share.
        assert_eq!(volume_kind(Path::new(r"\\?\C:\")), Some(RootKind::Drive));
        // `\\.\C:\` is the device namespace: never a share, whatever the
        // drive-type query makes of it.
        assert_ne!(volume_kind(Path::new(r"\\.\C:\")), Some(RootKind::Network));
    }
}
