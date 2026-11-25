//! Root discovery: the home directory, `/`, and useful mounts.
//!
//! [`assemble_roots`] is a pure function over a home candidate and a parsed
//! mount list, so ordering and fallback rules are testable without touching
//! `/proc`. [`parse_mountinfo`] turns the bytes of `/proc/self/mountinfo` into
//! roots, taking the format described in `proc_pid_mountinfo(5)`.

use std::collections::HashSet;
use std::ffi::OsString;
use std::os::unix::ffi::OsStringExt;
use std::path::{Path, PathBuf};

use engine_core::RootKind;
use engine_fs_local::spi::PlatformRoot;

/// Filesystem types that never make a useful browsing root.
///
/// Everything outside the location allowlist and the network set is skipped
/// too, so this set matters mainly for a pseudo filesystem mounted somewhere
/// that would otherwise qualify, such as a `tmpfs` at `/mnt/ram`.
const PSEUDO_FS: &[&str] = &[
    "proc",
    "sysfs",
    "devtmpfs",
    "devpts",
    "tmpfs",
    "ramfs",
    "cgroup",
    "cgroup2",
    "securityfs",
    "debugfs",
    "tracefs",
    "configfs",
    "pstore",
    "bpf",
    "mqueue",
    "hugetlbfs",
    "fusectl",
    "binfmt_misc",
    "autofs",
    "efivarfs",
    "selinuxfs",
    "nsfs",
    "rpc_pipefs",
    "squashfs",
    "overlay",
];

/// Filesystem types that are network shares wherever they are mounted.
const NETWORK_FS: &[&str] = &["nfs", "nfs4", "cifs", "smb3", "fuse.sshfs"];

/// Directories whose *descendants* are removable media.
const REMOVABLE_PARENTS: &[&str] = &["/media", "/run/media"];

/// Directory whose *descendants* are mounted drives.
const DRIVE_PARENT: &str = "/mnt";

/// How the mount a path lives on is classified for Trash.
///
/// Only the three kinds the Trash rules distinguish: a network share and
/// removable media have no trash worth offering, and everything else is an
/// ordinary local filesystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MountKind {
    /// An ordinary filesystem.
    Filesystem,
    /// Removable media: a mount strictly below `/media` or `/run/media`.
    Removable,
    /// A network share, wherever it is mounted.
    Network,
}

/// One parsed mountinfo line, before classification.
struct MountLine {
    /// The decoded mount point.
    mount_point: PathBuf,
    /// The filesystem type, kept as bytes because it is compared, never shown.
    fs_type: Vec<u8>,
}

/// The home directory, when it is usable as a root.
///
/// `std::env::home_dir` returns `$HOME` as is — including an empty string,
/// which shows up under `sudo`, cron, and restricted shells — and falls back
/// to the password database only when `$HOME` is unset. The value is kept only
/// when it is absolute and names an existing directory: a relative root would
/// be a platform bug for `LocalFs`, and a home that no longer exists is worse
/// than no home root.
pub(crate) fn usable_home() -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    if !home.is_absolute() {
        return None;
    }
    let is_dir = std::fs::metadata(&home).is_ok_and(|md| md.is_dir());
    is_dir.then_some(home)
}

/// Orders and de-duplicates the roots: home, then `/`, then the mounts.
///
/// `mounts` is `None` when `/proc/self/mountinfo` could not be read, which
/// leaves the home root (if any) and `/`. `home` is included only when it is
/// absolute; callers pass [`usable_home`]'s result, and the property tests
/// pass arbitrary values. A root whose path equals an earlier root's path is
/// dropped, so the first occurrence keeps its kind and label — that handles a
/// home directory that is itself a mount, stacked mounts, and the root mount
/// line for `/`.
pub(crate) fn assemble_roots(
    home: Option<PathBuf>,
    mounts: Option<Vec<PlatformRoot>>,
) -> Vec<PlatformRoot> {
    let home = home.filter(|path| path.is_absolute());
    let mut roots: Vec<PlatformRoot> = Vec::new();
    if let Some(path) = home {
        roots.push(PlatformRoot {
            path,
            label: Some("Home".to_owned()),
            kind: RootKind::Home,
        });
    }
    // `Path` equality ignores a trailing separator, so `/` and `/` collapse.
    roots.push(PlatformRoot {
        path: PathBuf::from("/"),
        label: None,
        kind: RootKind::Filesystem,
    });
    if let Some(mounts) = mounts {
        roots.extend(mounts);
    }

    let mut seen = HashSet::new();
    roots.retain(|root| root.path.is_absolute() && seen.insert(root.path.clone()));
    roots
}

/// Whether `dir` lives on a network filesystem, judging by `mountinfo`.
///
/// Pure: it takes the contents of `/proc/self/mountinfo` and a directory and
/// touches no file. The mount whose mount point is the longest whole-component
/// prefix of `dir` decides, so a local mount nested under a network mount is
/// local and `/mnt/nfsdata` is not below `/mnt/nfs`. Unparseable lines are
/// skipped. When no line matches, the answer is `false`: the watch opens as if
/// the filesystem were local.
pub(crate) fn is_network_mount(mountinfo: &[u8], dir: &Path) -> bool {
    mount_line_for(&parse_mount_lines(mountinfo), dir)
        .is_some_and(|line| matches_any(&line.fs_type, NETWORK_FS))
}

/// Classifies the mount `path` lives on, judging by `mountinfo`.
///
/// Pure, like [`is_network_mount`]: the longest whole-component mount prefix
/// decides, so a local filesystem mounted below a network share is local. An
/// empty or unreadable table classifies nothing, and the answer is
/// [`MountKind::Filesystem`] — the caller skips a refusal rather than
/// refusing every path on a system without `/proc`.
pub(crate) fn mount_kind(mountinfo: &[u8], path: &Path) -> MountKind {
    let lines = parse_mount_lines(mountinfo);
    let Some(line) = mount_line_for(&lines, path) else {
        return MountKind::Filesystem;
    };
    if matches_any(&line.fs_type, NETWORK_FS) {
        MountKind::Network
    } else if REMOVABLE_PARENTS
        .iter()
        .any(|parent| is_strictly_below(&line.mount_point, parent))
    {
        MountKind::Removable
    } else {
        MountKind::Filesystem
    }
}

/// The mount point of the mount `path` lives on, judging by `mountinfo`.
///
/// The longest whole-component prefix, decoded as the kernel escapes it, or
/// `None` when the table is empty, unreadable, or names no mount above `path`.
pub(crate) fn mount_point_of(mountinfo: &[u8], path: &Path) -> Option<PathBuf> {
    let lines = parse_mount_lines(mountinfo);
    mount_line_for(&lines, path).map(|line| line.mount_point.clone())
}

/// The line whose mount point is the longest whole-component prefix of `path`.
///
/// `None` when no line covers `path`.
fn mount_line_for<'a>(lines: &'a [MountLine], path: &Path) -> Option<&'a MountLine> {
    let mut best: Option<&MountLine> = None;
    for line in lines {
        // `Path::starts_with` compares whole components, so `/mnt/nfs` is a
        // prefix of `/mnt/nfs/a` but not of `/mnt/nfsdata`.
        if !path.starts_with(&line.mount_point) {
            continue;
        }
        // `>=`, not `>`: mountinfo lists stacked mounts in mount order and the
        // visible mount is the last one. A systemd automount appears first as
        // `autofs` and then as the real `nfs4` mount on the same point, so a
        // strict `>` would keep the `autofs` placeholder and call an NFS
        // directory local.
        let longer = best.is_none_or(|best| {
            line.mount_point.components().count() >= best.mount_point.components().count()
        });
        if longer {
            best = Some(line);
        }
    }
    best
}

/// Parses the bytes of `/proc/self/mountinfo` into the roots worth offering.
///
/// The input is bytes rather than `&str` because the kernel escapes only
/// space, tab, newline, and backslash; any other byte, including a byte that
/// is not valid UTF-8, appears raw. Reading the file as text would drop every
/// mount because of one odd mount point.
///
/// A malformed line is skipped, never fatal, and the parser never panics.
pub(crate) fn parse_mountinfo(bytes: &[u8]) -> Vec<PlatformRoot> {
    parse_mount_lines(bytes)
        .iter()
        .filter_map(classify)
        .collect()
}

/// Parses every syntactically usable line, without classifying it.
fn parse_mount_lines(bytes: &[u8]) -> Vec<MountLine> {
    bytes
        .split(|&byte| byte == b'\n')
        .filter_map(parse_line)
        .collect()
}

/// Parses one line: field 5 is the mount point, and the filesystem type is the
/// field after the lone `-` separator at index 6 or later.
fn parse_line(line: &[u8]) -> Option<MountLine> {
    // Empty fields cannot occur in a kernel-written line, but tolerating them
    // keeps a hand-edited or truncated line from shifting every field.
    let fields: Vec<&[u8]> = line
        .split(|&byte| byte == b' ')
        .filter(|field| !field.is_empty())
        .collect();
    let mount_point = *fields.get(4)?;
    let separator = fields
        .iter()
        .enumerate()
        .skip(6)
        .find(|(_, field)| **field == b"-")
        .map(|(index, _)| index)?;
    let fs_type = *fields.get(separator + 1)?;

    Some(MountLine {
        mount_point: PathBuf::from(OsString::from_vec(decode_mount_escapes(mount_point))),
        fs_type: fs_type.to_vec(),
    })
}

/// Classifies a parsed line, or returns `None` when it is not worth offering.
///
/// First match wins: pseudo filesystems are dropped, network filesystems are
/// `Network` wherever they are mounted, and location decides the rest.
fn classify(line: &MountLine) -> Option<PlatformRoot> {
    // A mount point is always absolute in the kernel's output; a relative one
    // would become a platform bug in `LocalFs`.
    if !line.mount_point.is_absolute() {
        return None;
    }
    if matches_any(&line.fs_type, PSEUDO_FS) {
        return None;
    }
    let kind = if matches_any(&line.fs_type, NETWORK_FS) {
        RootKind::Network
    } else if REMOVABLE_PARENTS
        .iter()
        .any(|parent| is_strictly_below(&line.mount_point, parent))
    {
        RootKind::Removable
    } else if is_strictly_below(&line.mount_point, DRIVE_PARENT) {
        RootKind::Drive
    } else {
        return None;
    };
    Some(PlatformRoot {
        path: line.mount_point.clone(),
        label: line
            .mount_point
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
        kind,
    })
}

/// Whether `fs_type` names one of `set`.
fn matches_any(fs_type: &[u8], set: &[&str]) -> bool {
    set.iter().any(|name| name.as_bytes() == fs_type)
}

/// Whether `path` is below `parent` by whole components.
///
/// `/mnt` itself and `/mntx` are not below `/mnt`; `/mnt/data` is.
fn is_strictly_below(path: &Path, parent: &str) -> bool {
    path.starts_with(parent) && path != Path::new(parent)
}

/// Decodes the kernel's escaping of space, tab, newline, and backslash.
///
/// A backslash followed by exactly three octal digits whose value fits in a
/// byte becomes that byte. Any other backslash is kept unchanged, so a lone
/// trailing backslash or an escape for a value above 255 survives verbatim.
pub(crate) fn decode_mount_escapes(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            let digits = bytes.get(index + 1..).unwrap_or_default();
            if let Some(decoded) = octal_byte(digits) {
                out.push(decoded);
                index += 4;
                continue;
            }
        }
        out.push(bytes[index]);
        index += 1;
    }
    out
}

/// Decodes three octal digits into a byte, when they are exactly three, all
/// octal, and their value fits in a byte.
fn octal_byte(rest: &[u8]) -> Option<u8> {
    let digits = rest.get(..3)?;
    let mut value: u16 = 0;
    for &digit in digits {
        if !(b'0'..=b'7').contains(&digit) {
            return None;
        }
        value = value * 8 + u16::from(digit - b'0');
    }
    u8::try_from(value).ok()
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    use proptest::prelude::*;

    use super::*;

    fn root(path: &str, kind: RootKind, label: Option<&str>) -> PlatformRoot {
        PlatformRoot {
            path: PathBuf::from(path),
            label: label.map(str::to_owned),
            kind,
        }
    }

    /// A desktop: pseudo filesystems everywhere, a USB stick, and a data disk.
    const DESKTOP: &str = "\
22 1 0:21 / /proc rw,nosuid,nodev,noexec,relatime shared:4 - proc proc rw
23 1 0:22 / /sys rw,nosuid,nodev,noexec,relatime shared:5 - sysfs sysfs rw
24 1 0:23 / /dev rw,nosuid shared:6 - devtmpfs udev rw
25 1 0:24 / /run/user/1000 g rw,nosuid,nodev shared:7 - tmpfs tmpfs rw
26 25 254:0 / / rw,relatime shared:1 - ext4 /dev/nvme0n1p2 rw
27 26 8:17 / /run/media/ann/USB\\040STICK rw,nosuid,nodev,relatime shared:120 - vfat /dev/sdb1 rw
28 26 8:18 / /mnt/data rw,relatime shared:130 - ext4 /dev/sdc1 rw
";

    /// A server: two network shares, one of each kind of location.
    const SERVER: &str = "\
92 23 0:59 / /mnt/backup rw,relatime shared:400 - nfs4 10.0.0.5:/export rw
93 23 0:60 / /media/share rw,relatime shared:401 - cifs //srv/share rw
";

    /// A container: overlay root, a tmpfs bind inside `/mnt`, and `squashfs`
    /// mounts from snap packages.
    const CONTAINER: &str = "\
120 90 0:55 / / rw,relatime - overlay overlay rw,lowerdir=/a,upperdir=/b
121 120 0:56 / /mnt/shared rw,relatime - tmpfs tmpfs rw
122 120 0:57 / /media/loop rw,relatime - squashfs /dev/loop0 ro
";

    #[test]
    fn desktop_mounts_are_removable_and_drives_only() {
        assert_eq!(
            parse_mountinfo(DESKTOP.as_bytes()),
            [
                root(
                    "/run/media/ann/USB STICK",
                    RootKind::Removable,
                    Some("USB STICK")
                ),
                root("/mnt/data", RootKind::Drive, Some("data")),
            ]
        );
    }

    #[test]
    fn network_shares_win_over_their_location() {
        assert_eq!(
            parse_mountinfo(SERVER.as_bytes()),
            [
                root("/mnt/backup", RootKind::Network, Some("backup")),
                root("/media/share", RootKind::Network, Some("share")),
            ]
        );
    }

    #[test]
    fn container_pseudo_filesystems_are_skipped() {
        assert!(parse_mountinfo(CONTAINER.as_bytes()).is_empty());
    }

    // Requirement 26.6: the pure mount lookup used by `watch`.

    #[test]
    fn the_longest_whole_component_prefix_decides_a_network_mount() {
        // `/mnt/nfs` is a network mount with a local mount nested under it, and
        // `/mnt/nfsdata` merely shares a name prefix with it.
        let mountinfo = b"\
10 1 0:1 / / rw - ext4 /dev/sda1 rw\n\
11 10 0:2 / /mnt/nfs rw - nfs4 10.0.0.5:/export rw\n\
12 11 0:3 / /mnt/nfs/local rw - ext4 /dev/sdb1 rw\n";

        assert!(is_network_mount(mountinfo, Path::new("/mnt/nfs")));
        assert!(is_network_mount(mountinfo, Path::new("/mnt/nfs/deep/dir")));
        // Nested local mount: the longest prefix wins.
        assert!(!is_network_mount(mountinfo, Path::new("/mnt/nfs/local")));
        assert!(!is_network_mount(
            mountinfo,
            Path::new("/mnt/nfs/local/below")
        ));
        // Not a component prefix.
        assert!(!is_network_mount(mountinfo, Path::new("/mnt/nfsdata")));
        assert!(!is_network_mount(mountinfo, Path::new("/home/user")));
    }

    #[test]
    fn a_stacked_mount_uses_the_visible_mount_not_the_automount() {
        // A systemd automount (`x-systemd.automount`) is listed first as
        // `autofs`, then as the `nfs4` mount stacked on the same point. The
        // visible mount is the last one.
        let mountinfo = b"\
30 1 0:1 / / rw - ext4 /dev/sda1 rw\n\
31 30 0:40 / /mnt/share rw - autofs systemd-1 rw\n\
32 31 0:41 / /mnt/share rw - nfs4 10.0.0.7:/export rw\n";

        assert!(is_network_mount(mountinfo, Path::new("/mnt/share")));
        assert!(is_network_mount(mountinfo, Path::new("/mnt/share/file")));
        assert!(!is_network_mount(mountinfo, Path::new("/mnt")));
    }

    #[test]
    fn a_mount_point_with_an_escaped_space_is_decoded_before_comparison() {
        let mountinfo = b"\
20 1 0:1 / / rw - ext4 /dev/sda1 rw\n\
21 20 0:2 / /mnt/Network\\040Share rw - cifs //srv/share rw\n";
        assert!(is_network_mount(
            mountinfo,
            Path::new("/mnt/Network Share/file.txt")
        ));
        assert!(!is_network_mount(mountinfo, Path::new("/mnt/NetworkShare")));
    }

    #[test]
    fn unreadable_or_empty_mountinfo_is_local() {
        assert!(!is_network_mount(b"", Path::new("/mnt/nfs")));
        assert!(!is_network_mount(
            b"not a mount line\n",
            Path::new("/mnt/nfs")
        ));
    }

    // Requirement 18.3: the mount lookup the Trash refusal uses.

    /// A root, a USB stick, a network share with a local disk mounted
    /// inside it, a second removable mount, and a network share below
    /// `/media`.
    const TRASH_TABLE: &str = "\
10 1 0:1 / / rw,relatime shared:1 - ext4 /dev/sda1 rw
11 10 0:2 / /media/ann/USB\\040STICK rw,relatime shared:2 - vfat /dev/sdb1 rw
12 10 0:3 / /mnt/nfs rw,relatime shared:3 - nfs4 10.0.0.5:/export rw
13 12 0:4 / /mnt/nfs/local rw,relatime shared:4 - ext4 /dev/sdc1 rw
14 10 0:5 / /run/media/ann/STICK rw,relatime shared:5 - vfat /dev/sdd1 rw
15 10 0:6 / /media/share rw,relatime shared:6 - cifs //srv/share rw
";

    #[test]
    fn mount_kind_names_removable_media_and_network_shares() {
        let table = TRASH_TABLE.as_bytes();
        let kind = |path: &str| mount_kind(table, Path::new(path));

        assert_eq!(kind("/home/ann/notes.txt"), MountKind::Filesystem);
        assert_eq!(
            kind("/media/ann/USB STICK/report.pdf"),
            MountKind::Removable
        );
        assert_eq!(kind("/run/media/ann/STICK"), MountKind::Removable);
        assert_eq!(kind("/mnt/nfs/file.txt"), MountKind::Network);
        assert_eq!(kind("/mnt/nfs"), MountKind::Network);

        // The longest prefix wins: a local disk mounted inside a network
        // share is local.
        assert_eq!(kind("/mnt/nfs/local/file.txt"), MountKind::Filesystem);

        // Location decides only for a filesystem that is not a share, and
        // `/media` itself and `/mediax` are not below `/media`.
        assert_eq!(kind("/media/share/file.txt"), MountKind::Network);
        assert_eq!(kind("/media"), MountKind::Filesystem);
        assert_eq!(kind("/mediax/file.txt"), MountKind::Filesystem);
    }

    #[test]
    fn mount_kind_without_a_usable_table_is_a_filesystem() {
        for table in [
            &b""[..],
            b"not a mount line\n",
            b"1 2 3 4 5\n",
            &b"\xff\xfe\x00garbage"[..],
        ] {
            assert_eq!(
                mount_kind(table, Path::new("/mnt/nfs/x")),
                MountKind::Filesystem
            );
        }
    }

    #[test]
    fn mount_kind_matches_mount_points_byte_for_byte() {
        // The kernel escapes the space in the mount point; the path handed in
        // is a real path, so its space is a space.
        let escaped = b"\
20 1 0:1 / / rw - ext4 /dev/sda1 rw\n\
21 20 0:2 / /media/Removable\\040Disk rw - vfat /dev/sdb1 rw\n";
        assert_eq!(
            mount_kind(escaped, Path::new("/media/Removable Disk/x")),
            MountKind::Removable
        );
        assert_eq!(
            mount_kind(escaped, Path::new("/media/RemovableDisk/x")),
            MountKind::Filesystem
        );

        // A mount point holding a byte that is not valid UTF-8 is compared as
        // bytes, never through a lossy conversion.
        let mut table = b"30 1 0:1 / / rw - ext4 /dev/sda1 rw\n31 30 0:2 / /media/usb".to_vec();
        table.push(0xff);
        table.extend_from_slice(b" rw - vfat /dev/sdb1 rw\n");
        let mount_point = OsString::from_vec(b"/media/usb\xff".to_vec());
        let below = Path::new(OsStr::from_bytes(b"/media/usb\xff/x.txt"));
        assert_eq!(mount_kind(&table, below), MountKind::Removable);
        assert_eq!(
            mount_point_of(&table, below),
            Some(PathBuf::from(mount_point))
        );
    }

    #[test]
    fn mount_point_of_returns_the_longest_whole_component_prefix() {
        let table = TRASH_TABLE.as_bytes();
        let point = |path: &str| mount_point_of(table, Path::new(path));

        assert_eq!(
            point("/mnt/nfs/local/file.txt"),
            Some("/mnt/nfs/local".into())
        );
        assert_eq!(point("/mnt/nfs/file.txt"), Some("/mnt/nfs".into()));
        assert_eq!(
            point("/media/ann/USB STICK"),
            Some("/media/ann/USB STICK".into())
        );
        // Nothing is below `/mediax`, so the root mount is the best match.
        assert_eq!(point("/mediax/file.txt"), Some("/".into()));
        // An unreadable or empty table names no mount point at all.
        assert_eq!(mount_point_of(b"", Path::new("/mnt/x")), None);
        assert_eq!(mount_point_of(b"garbage\n", Path::new("/mnt/x")), None);
    }
    #[test]
    fn escaped_space_decodes_in_the_mount_point() {
        let line = b"36 35 98:0 / /media/usb\\040disk rw - vfat /dev/sdb1 rw\n";
        assert_eq!(
            parse_mountinfo(line),
            [root(
                "/media/usb disk",
                RootKind::Removable,
                Some("usb disk")
            )]
        );
    }

    #[test]
    fn non_utf8_mount_point_survives() {
        let mut line = b"36 35 98:0 / /media/usb".to_vec();
        line.push(0xff);
        line.extend_from_slice(b" rw - ext4 /dev/sdd1 rw\n");

        let roots = parse_mountinfo(&line);
        assert_eq!(roots.len(), 1);
        assert_eq!(
            roots[0].path,
            PathBuf::from(OsString::from_vec(b"/media/usb\xff".to_vec()))
        );
        assert_eq!(roots[0].label.as_deref(), Some("usb\u{FFFD}"));
    }

    #[test]
    fn the_parent_directory_itself_and_siblings_are_skipped() {
        let line =
            |mount_point: &str| format!("36 35 98:0 / {mount_point} rw - ext4 /dev/sdd1 rw\n");
        for mount_point in ["/mnt", "/mntx", "/media", "/run/media", "/", "/home/ann"] {
            assert!(
                parse_mountinfo(line(mount_point).as_bytes()).is_empty(),
                "{mount_point} must not be a root"
            );
        }
        assert_eq!(
            parse_mountinfo(line("/run/media/ann/stick").as_bytes()),
            [root(
                "/run/media/ann/stick",
                RootKind::Removable,
                Some("stick")
            )]
        );
    }

    #[test]
    fn garbage_and_truncated_lines_are_skipped() {
        let garbage: &[&[u8]] = &[
            b"",
            b"\n\n\n",
            b"1 2 3 4\n",          // fewer than five fields
            b"1 2 3 4 5\n",        // no separator
            b"1 2 3 4 5 rw - \n",  // nothing after the separator
            b"- - - - - /mnt/x\n", // separator too early
            b"\xff\xfe\x00garbage",
            b"36 35 98:0 / /mnt/x rw - \n",
        ];
        for line in garbage {
            assert!(
                parse_mountinfo(line).is_empty(),
                "{line:?} must not produce a root"
            );
        }
    }

    #[test]
    fn escaped_values_that_do_not_fit_a_byte_stay_literal() {
        assert_eq!(decode_mount_escapes(b"a\\777b"), b"a\\777b");
        assert_eq!(decode_mount_escapes(b"a\\040b"), b"a b");
        assert_eq!(decode_mount_escapes(b"a\\04"), b"a\\04");
        assert_eq!(decode_mount_escapes(b"a\\"), b"a\\");
        assert_eq!(decode_mount_escapes(b"\\134\\011\\012"), b"\\\t\n");
    }

    #[test]
    fn home_comes_first_then_the_filesystem_root_then_mounts() {
        let mounts = vec![root("/mnt/data", RootKind::Drive, Some("data"))];
        assert_eq!(
            assemble_roots(Some(PathBuf::from("/home/ann")), Some(mounts.clone())),
            [
                root("/home/ann", RootKind::Home, Some("Home")),
                root("/", RootKind::Filesystem, None),
                root("/mnt/data", RootKind::Drive, Some("data")),
            ]
        );
        assert_eq!(
            assemble_roots(None, Some(mounts)),
            [
                root("/", RootKind::Filesystem, None),
                root("/mnt/data", RootKind::Drive, Some("data")),
            ]
        );
    }

    #[test]
    fn an_unusable_home_is_omitted() {
        for home in [
            None,
            Some(PathBuf::new()),
            Some(PathBuf::from("home/ann")),
            Some(PathBuf::from("./home")),
        ] {
            assert_eq!(
                assemble_roots(home, None),
                [root("/", RootKind::Filesystem, None)]
            );
        }
    }

    #[test]
    fn without_mountinfo_the_result_is_home_and_root() {
        assert_eq!(
            assemble_roots(Some(PathBuf::from("/home/ann")), None),
            [
                root("/home/ann", RootKind::Home, Some("Home")),
                root("/", RootKind::Filesystem, None),
            ]
        );
    }

    #[test]
    fn duplicates_keep_the_first_occurrence_kind_and_label() {
        // A home directory that is itself mounted, and a mount line for `/`.
        let mounts = vec![
            root("/home/ann", RootKind::Drive, Some("ann")),
            root("/", RootKind::Filesystem, None),
            root("/mnt/data", RootKind::Drive, Some("data")),
            root("/mnt/data", RootKind::Drive, Some("again")),
        ];
        assert_eq!(
            assemble_roots(Some(PathBuf::from("/home/ann")), Some(mounts)),
            [
                root("/home/ann", RootKind::Home, Some("Home")),
                root("/", RootKind::Filesystem, None),
                root("/mnt/data", RootKind::Drive, Some("data")),
            ]
        );
    }

    #[test]
    fn non_absolute_mounts_are_dropped() {
        let mounts = vec![root("mnt/data", RootKind::Drive, Some("data"))];
        assert_eq!(
            assemble_roots(None, Some(mounts)),
            [root("/", RootKind::Filesystem, None)]
        );
    }

    // ---------------------------------------------------------------------
    // P1: mountinfo totality
    // ---------------------------------------------------------------------

    /// Arbitrary bytes, plus shapes that stress the field scanner: lone `-`
    /// fields, trailing backslashes, and long runs of separators.
    fn mountinfo_bytes() -> impl Strategy<Value = Vec<u8>> {
        prop_oneof![
            prop::collection::vec(any::<u8>(), 0..400),
            prop::collection::vec(
                prop_oneof![
                    Just(b'-'),
                    Just(b' '),
                    Just(b'\n'),
                    Just(b'\\'),
                    Just(b'0'),
                    Just(b'/'),
                    Just(b'm'),
                    0u8..=255,
                ],
                0..400
            ),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]

        /// P1: parsing never panics, and every root is absolute with one of
        /// the three mount kinds.
        #[test]
        fn p1_mountinfo_parsing_is_total(bytes in mountinfo_bytes()) {
            for root in parse_mountinfo(&bytes) {
                prop_assert!(root.path.is_absolute(), "{:?}", root.path);
                prop_assert!(matches!(
                    root.kind,
                    RootKind::Removable | RootKind::Drive | RootKind::Network
                ));
            }
        }

        /// P2: the kernel's escaping round-trips.
        #[test]
        fn p2_escape_decoding_round_trips(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
            prop_assert_eq!(decode_mount_escapes(&kernel_mangle(&bytes)), bytes);
        }

        /// P3: a well-formed line produces a root exactly when the
        /// classification table says so, with the kind it names.
        #[test]
        fn p3_classification_matches_the_table(line in generated_line()) {
            let roots = parse_mountinfo(&line.bytes);
            match line.expected {
                Some(kind) => {
                    prop_assert_eq!(roots.len(), 1, "{:?}", String::from_utf8_lossy(&line.bytes));
                    prop_assert_eq!(roots[0].kind, kind);
                    prop_assert_eq!(&roots[0].path, &line.mount_point);
                    let expected_label = line
                        .mount_point
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned());
                    prop_assert_eq!(roots[0].label.as_deref(), expected_label.as_deref());
                }
                None => prop_assert!(roots.is_empty(), "{:?}", String::from_utf8_lossy(&line.bytes)),
            }
        }

        /// P4: assembly returns `/` once, home first exactly when it is
        /// absolute, no duplicate paths, first-occurrence order, absolute
        /// paths only.
        #[test]
        fn p4_root_assembly_holds(
            home in home_strategy(),
            mounts in mount_strategy(),
        ) {
            let home_is_absolute = home.as_ref().is_some_and(|home| home.is_absolute());
            let roots = assemble_roots(home.clone(), Some(mounts.clone()));

            let mut expected: Vec<PlatformRoot> = Vec::new();
            if let Some(home) = home.filter(|home| home.is_absolute()) {
                expected.push(PlatformRoot {
                    path: home,
                    label: Some("Home".to_owned()),
                    kind: RootKind::Home,
                });
            }
            expected.push(PlatformRoot {
                path: PathBuf::from("/"),
                label: None,
                kind: RootKind::Filesystem,
            });
            expected.extend(mounts.into_iter().filter(|root| root.path.is_absolute()));
            let mut seen = HashSet::new();
            expected.retain(|root| seen.insert(root.path.clone()));

            prop_assert_eq!(&roots, &expected);
            prop_assert_eq!(
                roots.iter().filter(|root| root.path == Path::new("/")).count(),
                1
            );
            prop_assert_eq!(
                roots.first().is_some_and(|root| root.kind == RootKind::Home),
                home_is_absolute
            );
            prop_assert!(roots.iter().all(|root| root.path.is_absolute()));

            let mut paths = HashSet::new();
            for root in &roots {
                prop_assert!(paths.insert(root.path.clone()), "duplicate {:?}", root.path);
            }
        }
    }

    /// One well-formed mountinfo line, with the outcome the classification
    /// table gives for it.
    #[derive(Debug)]
    struct GeneratedLine {
        bytes: Vec<u8>,
        mount_point: PathBuf,
        expected: Option<RootKind>,
    }

    /// Well-formed lines: a mount point below `/media`, `/run/media`, `/mnt`,
    /// a home-like path, or elsewhere; an fs type from the pseudo, network, or
    /// ordinary set; and 0-3 optional tags.
    fn generated_line() -> impl Strategy<Value = GeneratedLine> {
        let mount_point = prop_oneof![
            "[a-z]{1,4}".prop_map(|name| format!("/media/{name}")),
            "[a-z]{1,4}".prop_map(|name| format!("/run/media/{name}")),
            "[a-z]{1,4}".prop_map(|name| format!("/mnt/{name}")),
            "[a-z]{1,4}".prop_map(|name| format!("/home/{name}")),
            Just("/".to_owned()),
        ];
        let fs_type = prop_oneof![
            prop::sample::select(PSEUDO_FS.to_vec()),
            prop::sample::select(NETWORK_FS.to_vec()),
            prop::sample::select(vec!["ext4", "vfat", "xfs", "btrfs"]),
        ];
        (mount_point, fs_type, 0usize..=3).prop_map(|(mount_point, fs_type, tags)| {
            let mut bytes = format!("36 35 98:0 / {mount_point} rw").into_bytes();
            for tag in 0..tags {
                bytes.extend_from_slice(format!(" shared:{tag}").as_bytes());
            }
            bytes.extend_from_slice(format!(" - {fs_type} /dev/root rw\n").as_bytes());

            // Compute the outcome from the table, independently of the
            // parser: pseudo first, then network, then location.
            let path = PathBuf::from(&mount_point);
            let expected = if PSEUDO_FS.contains(&fs_type) {
                None
            } else if NETWORK_FS.contains(&fs_type) {
                Some(RootKind::Network)
            } else if mount_point.starts_with("/media/") || mount_point.starts_with("/run/media/") {
                Some(RootKind::Removable)
            } else if mount_point.starts_with("/mnt/") {
                Some(RootKind::Drive)
            } else {
                None
            };
            GeneratedLine {
                bytes,
                mount_point: path,
                expected,
            }
        })
    }

    /// Escapes bytes the way the kernel writes a mount point.
    fn kernel_mangle(bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len());
        for &byte in bytes {
            match byte {
                b' ' => out.extend_from_slice(b"\\040"),
                b'\t' => out.extend_from_slice(b"\\011"),
                b'\n' => out.extend_from_slice(b"\\012"),
                b'\\' => out.extend_from_slice(b"\\134"),
                other => out.push(other),
            }
        }
        out
    }

    /// Absent, empty, relative, and absolute home values.
    fn home_strategy() -> impl Strategy<Value = Option<PathBuf>> {
        prop_oneof![
            Just(None),
            Just(Some(PathBuf::new())),
            Just(Some(PathBuf::from("relative/home"))),
            Just(Some(PathBuf::from("/home/ann"))),
            "[a-z]{1,6}".prop_map(|name| Some(PathBuf::from(format!("/home/{name}")))),
        ]
    }

    /// Mount lists with deliberate duplicate paths, including `/`.
    fn mount_strategy() -> impl Strategy<Value = Vec<PlatformRoot>> {
        let path = prop_oneof![
            Just(PathBuf::from("/")),
            Just(PathBuf::from("/home/ann")),
            Just(PathBuf::from("relative")),
            "[a-z]{1,4}".prop_map(|name| PathBuf::from(format!("/media/{name}"))),
            "[a-z]{1,4}".prop_map(|name| PathBuf::from(format!("/mnt/{name}"))),
        ];
        let kind = prop_oneof![
            Just(RootKind::Filesystem),
            Just(RootKind::Drive),
            Just(RootKind::Removable),
            Just(RootKind::Network),
            Just(RootKind::Home),
        ];
        prop::collection::vec((path, kind), 0..8).prop_map(|entries| {
            entries
                .into_iter()
                .map(|(path, kind)| PlatformRoot {
                    path,
                    label: None,
                    kind,
                })
                .collect()
        })
    }
}
