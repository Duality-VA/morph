//! Linux Trash: the freedesktop.org Trash through the `trash` crate.
//!
//! [`trash`] follows the flow of design §8.3 and calls `trash::delete` only
//! after the checks that come before it:
//!
//! 1. the path exists, and is not a root (a root has no parent to take the
//!    entry's device from);
//! 2. the mount it lives on is not removable media and not a network share,
//!    read from `/proc/self/mountinfo` ([`roots::mount_kind`]);
//! 3. when the entry is on another device than the home trash, that mount has
//!    a per-volume trash ([`per_volume_trash_usable`]).
//!
//! The checks exist because of what the crate does without them: it copies a
//! cross-device entry into the home trash, which is slow, cannot be cancelled,
//! and reports no progress (Requirement 18.4). The decision itself is the pure
//! [`trash_plan`]; the probes around it are thin.
//!
//! An unreadable mount table skips both mount checks rather than refusing
//! every Trash on a system without `/proc`; the crate then uses its own mount
//! detection. Errors are mapped by [`platform_error`], so no `trash` type
//! crosses the SPI.

use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use engine_core::IoKind;
use engine_fs_local::spi::{PlatformError, PlatformResult};

use crate::platform::reject_overlong;
use crate::roots::{self, MountKind};

/// The sticky bit of a directory, which marks an administrator trash.
const STICKY: u32 = 0o1000;

/// The permission bits of a per-volume trash the engine creates for itself.
const PRIVATE_TRASH_MODE: u32 = 0o700;

/// The message for a path that is the root of its filesystem.
const ROOT_REASON: &str = "cannot move a root to the Trash";

/// The message for a name the `trash` crate cannot carry.
const NAME_REASON: &str = "this name cannot be passed to the Trash";

/// The `WIN32` facility of a Windows `HRESULT`, `0x8007_xxxx`.
const WIN32_FACILITY: u32 = 0x8007_0000;

/// Moves one entry to the freedesktop.org Trash.
///
/// Refuses with [`PlatformError::Unsupported`] and operation `trash` where no
/// restorable trash can hold the entry: removable media, a network share, or
/// another device with no per-volume trash. A link is trashed as the link,
/// never as its target.
pub(crate) fn trash(path: &Path) -> PlatformResult<()> {
    reject_overlong(path)?;

    // `lstat`, not `stat`: a link is trashed as itself, and a dangling link is
    // still an entry that exists. Checked here rather than left to the crate,
    // which reports a missing path as `CouldNotAccess` — the mapping table
    // turns that into `PermissionDenied`, but the SPI requires `NotFound`.
    fs::symlink_metadata(path).map_err(|err| PlatformError::from_io(&err))?;

    // The device of an entry is its directory's, which is also right for a
    // bind-mounted file. A root has no parent to ask; the crate refuses it
    // too, with the same error.
    let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    else {
        return Err(platform_error(trash::Error::TargetedRoot));
    };

    // Read as bytes, like `roots` and `watch`: a mount point may hold bytes
    // that are not valid UTF-8. `None` when `/proc` is unreadable.
    let mountinfo = fs::read("/proc/self/mountinfo").ok();
    let mount = match mountinfo.as_deref() {
        Some(bytes) => roots::mount_kind(bytes, path),
        None => MountKind::Filesystem,
    };

    let home_trash = home_trash().ok_or_else(unsupported)?;
    let item_dev = device_of(parent)?;
    let home_dev = nearest_existing_device(&home_trash).ok_or_else(unsupported)?;

    // Probed only where the decision could use it: `per_volume_trash_usable`
    // may create `.Trash-<uid>`, and a same-device Trash must not leave one
    // behind on a mount it never uses.
    let per_volume_usable = if item_dev == home_dev {
        None
    } else {
        mountinfo
            .as_deref()
            .and_then(|bytes| roots::mount_point_of(bytes, path))
            .map(|topdir| per_volume_trash_usable(&topdir, current_uid()))
    };

    match trash_plan(item_dev, home_dev, mount, per_volume_usable) {
        TrashPlan::Refused => Err(unsupported()),
        TrashPlan::HomeTrash | TrashPlan::PerVolumeTrash | TrashPlan::CrateDecides => {
            trash::delete(path).map_err(platform_error)
        }
    }
}

/// What [`trash`] does with one entry, decided from the probes around it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TrashPlan {
    /// Move the entry into the home trash: it is on the home trash's device,
    /// so the crate renames it instead of copying across devices.
    HomeTrash,
    /// Move the entry into the per-volume trash of its mount, which
    /// [`per_volume_trash_usable`] has just found or created.
    PerVolumeTrash,
    /// The entry is on another device and the mount table names no mount
    /// point for it, so no per-volume trash can be checked; the crate's own
    /// mount detection decides (design §8.3).
    CrateDecides,
    /// No restorable trash can hold the entry: `Unsupported` with operation
    /// `trash`, and the crate is not called.
    Refused,
}

/// The Trash decision for one entry (design §8.3), pure.
///
/// `per_volume_usable` is [`per_volume_trash_usable`]'s answer for the entry's
/// mount point, or `None` when it was not probed. Every combination of the
/// four inputs is unit-tested.
fn trash_plan(
    item_dev: u64,
    home_dev: u64,
    mount: MountKind,
    per_volume_usable: Option<bool>,
) -> TrashPlan {
    // Requirement 18.3: removable media and network shares have no trash this
    // engine can promise to restore from, on any device.
    if matches!(mount, MountKind::Removable | MountKind::Network) {
        return TrashPlan::Refused;
    }
    if item_dev == home_dev {
        return TrashPlan::HomeTrash;
    }
    // Requirement 18.4: without a per-volume trash the crate would copy the
    // entry into the home trash across devices.
    match per_volume_usable {
        Some(true) => TrashPlan::PerVolumeTrash,
        Some(false) => TrashPlan::Refused,
        None => TrashPlan::CrateDecides,
    }
}

/// The refusal for an entry no restorable trash can hold.
fn unsupported() -> PlatformError {
    PlatformError::Unsupported {
        operation: "trash".to_owned(),
    }
}

/// The user's home trash: `$XDG_DATA_HOME/Trash`, else
/// `$HOME/.local/share/Trash`.
///
/// Only an absolute value is used. A relative `XDG_DATA_HOME` would put the
/// trash below the process working directory, and the device compared here
/// would be the wrong one; the fallback is the same one the freedesktop.org
/// Trash specification names. Neither variable absolute gives `None`, which
/// the caller reports as `Unsupported`.
fn home_trash() -> Option<PathBuf> {
    if let Some(data_home) = absolute_env_path("XDG_DATA_HOME") {
        return Some(data_home.join("Trash"));
    }
    absolute_env_path("HOME").map(|home| home.join(".local/share/Trash"))
}

/// The path in environment variable `name`, when it is set and absolute.
fn absolute_env_path(name: &str) -> Option<PathBuf> {
    let value = PathBuf::from(std::env::var_os(name)?);
    (!value.as_os_str().is_empty() && value.is_absolute()).then_some(value)
}

/// The device of `path`, which must exist.
fn device_of(path: &Path) -> PlatformResult<u64> {
    fs::symlink_metadata(path)
        .map(|metadata| metadata.dev())
        .map_err(|err| PlatformError::from_io(&err))
}

/// The device of `path`, or of its nearest existing ancestor.
///
/// The home trash usually does not exist yet, so the walk up to an existing
/// directory is what names its filesystem. Links are followed: a data home
/// that is a link lives on its target's device.
fn nearest_existing_device(path: &Path) -> Option<u64> {
    let mut candidate = Some(path);
    while let Some(current) = candidate {
        if let Ok(metadata) = fs::metadata(current) {
            return Some(metadata.dev());
        }
        candidate = current.parent();
    }
    None
}

/// Whether the mount at `topdir` has a per-volume trash for `uid`.
///
/// `true` for the freedesktop.org "administrator" trash — a sticky `.Trash`
/// directory that is not a link, holding a directory for this user — or for
/// `.Trash-<uid>`, which is created (mode [`PRIVATE_TRASH_MODE`]) when it does
/// not exist. Every check is an `lstat`, so a link is never trusted. This is
/// the check that keeps a cross-device Trash from becoming a copy into the
/// home trash (Requirement 18.4), and it matches what the `trash` crate looks
/// for: it also prefers `.Trash/<uid>` and falls back to `.Trash-<uid>`.
fn per_volume_trash_usable(topdir: &Path, uid: u32) -> bool {
    let admin = topdir.join(".Trash");
    if is_sticky_directory(&admin) {
        let users = admin.join(uid.to_string());
        return fs::symlink_metadata(&users).is_ok_and(|metadata| metadata.is_dir());
    }

    let ours = topdir.join(format!(".Trash-{uid}"));
    match fs::symlink_metadata(&ours) {
        Ok(metadata) => metadata.is_dir(),
        Err(err) if err.kind() == ErrorKind::NotFound => fs::DirBuilder::new()
            .mode(PRIVATE_TRASH_MODE)
            .create(&ours)
            .is_ok(),
        Err(_) => false,
    }
}

/// Whether `path` is a directory with the sticky bit, and not a link.
fn is_sticky_directory(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .is_ok_and(|metadata| metadata.is_dir() && metadata.permissions().mode() & STICKY != 0)
}

/// The caller's user ID, which names the per-volume trash.
fn current_uid() -> u32 {
    rustix::process::getuid().as_raw()
}

/// Puts the newest Trash item that came from `path` back at `path`.
///
/// The `trash` crate lists every item of the home trash and of the per-volume
/// trashes; the one whose recorded original path is `path` is restored.
/// `restore_all` refuses to replace an entry, so a file already at `path`
/// stays and the call is `AlreadyExists`.
pub(crate) fn restore(path: &Path) -> PlatformResult<()> {
    reject_overlong(path)?;
    let items = trash::os_limited::list().map_err(platform_error)?;
    let newest = newest_from(items, path).ok_or(PlatformError::NotFound)?;
    trash::os_limited::restore_all([newest]).map_err(|error| match error {
        trash::Error::RestoreCollision { .. } => PlatformError::AlreadyExists,
        other => platform_error(other),
    })
}

/// The newest listed item whose recorded original path is `path`.
///
/// `trash::os_limited::list` returns items in no particular order, so the
/// deletion time is the only ordering (design §8.3).
fn newest_from(items: Vec<trash::TrashItem>, path: &Path) -> Option<trash::TrashItem> {
    items
        .into_iter()
        .filter(|item| item.original_path() == path)
        .max_by_key(|item| item.time_deleted)
}

/// Maps a `trash` error to the SPI's error type (design §8.3 table).
fn platform_error(error: trash::Error) -> PlatformError {
    match error {
        trash::Error::FileSystem { source, .. } => PlatformError::from_io(&source),
        trash::Error::Os { code, description } => shell_error(code, description),
        // Existence was checked just before the call, so an unreadable or
        // vanished entry is a permission answer, not a missing one.
        trash::Error::CouldNotAccess { .. } => PlatformError::PermissionDenied,
        trash::Error::CanonicalizePath { .. } => PlatformError::NotFound,
        trash::Error::TargetedRoot => PlatformError::InvalidPath {
            reason: ROOT_REASON.to_owned(),
        },
        trash::Error::ConvertOsString { .. } => PlatformError::InvalidPath {
            reason: NAME_REASON.to_owned(),
        },
        trash::Error::Unknown { description } => PlatformError::Io {
            kind: IoKind::Other,
            message: description,
        },
        // The table's `_` row: variants this engine's features cannot produce
        // and any the crate adds later.
        other => PlatformError::Io {
            kind: IoKind::Other,
            message: other.to_string(),
        },
    }
}

/// Classifies a Windows shell error, which is an `HRESULT` in the `WIN32`
/// facility.
///
/// Only the codes the table names are interpreted; anything else keeps the
/// description the shell gave.
fn shell_error(code: i32, description: String) -> PlatformError {
    let io = || PlatformError::Io {
        kind: IoKind::Other,
        message: description.clone(),
    };
    // An `HRESULT` is a bit pattern, not a number: the facility and code live
    // in fixed bits of its unsigned form.
    let hresult = code.cast_unsigned();
    if hresult & 0xFFFF_0000 != WIN32_FACILITY {
        return io();
    }
    match hresult & 0xFFFF {
        2 | 3 => PlatformError::NotFound,
        5 => PlatformError::PermissionDenied,
        32 | 33 => PlatformError::Io {
            kind: IoKind::Busy,
            message: description,
        },
        _ => io(),
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsString;
    use std::os::unix::fs::symlink;

    use tempfile::TempDir;

    use super::*;

    /// A temporary directory, removed on drop.
    fn temp() -> TempDir {
        TempDir::new().expect("test setup: temp dir")
    }

    // ---------------------------------------------------------------------
    // The decision
    // ---------------------------------------------------------------------

    /// Requirements 18.3, 18.4: the plan for every combination of the four
    /// inputs, against an expectation computed from the same table.
    #[test]
    fn trash_plan_decides_every_combination() {
        let mounts = [
            MountKind::Filesystem,
            MountKind::Removable,
            MountKind::Network,
        ];
        let probes = [Some(true), Some(false), None];
        let mut seen = 0;
        for mount in mounts {
            for probe in probes {
                for same_device in [true, false] {
                    let (item_dev, home_dev) = if same_device { (7, 7) } else { (7, 8) };
                    let expected = if matches!(mount, MountKind::Removable | MountKind::Network) {
                        TrashPlan::Refused
                    } else if same_device {
                        TrashPlan::HomeTrash
                    } else {
                        match probe {
                            Some(true) => TrashPlan::PerVolumeTrash,
                            Some(false) => TrashPlan::Refused,
                            None => TrashPlan::CrateDecides,
                        }
                    };
                    assert_eq!(
                        trash_plan(item_dev, home_dev, mount, probe),
                        expected,
                        "mount {mount:?}, per-volume trash {probe:?}, same device {same_device}"
                    );
                    seen += 1;
                }
            }
        }
        assert_eq!(seen, 18, "every combination must be covered");
    }

    /// Requirement 18.3, and design §10.4: a removable or network mount is
    /// refused even when the device and the per-volume trash would allow it.
    #[test]
    fn a_removable_or_network_mount_is_refused_before_the_crate() {
        let table = b"\
10 1 0:1 / / rw - ext4 /dev/sda1 rw\n\
11 10 0:2 / /media/ann/stick rw - vfat /dev/sdb1 rw\n\
12 10 0:3 / /mnt/share rw - nfs4 10.0.0.5:/export rw\n\
13 10 0:4 / /mnt/data rw - ext4 /dev/sdc1 rw\n";

        for path in [
            Path::new("/media/ann/stick/notes.txt"),
            Path::new("/mnt/share/notes.txt"),
        ] {
            let mount = roots::mount_kind(table, path);
            assert_eq!(
                trash_plan(7, 7, mount, Some(true)),
                TrashPlan::Refused,
                "{} on the home device",
                path.display()
            );
            assert_eq!(
                trash_plan(7, 8, mount, Some(true)),
                TrashPlan::Refused,
                "{} on another device with a per-volume trash",
                path.display()
            );
        }

        // An ordinary local mount in the same table is not refused.
        let mount = roots::mount_kind(table, Path::new("/mnt/data/notes.txt"));
        assert_eq!(mount, MountKind::Filesystem);
        assert_eq!(trash_plan(7, 7, mount, None), TrashPlan::HomeTrash);
        assert_eq!(
            trash_plan(7, 8, mount, Some(true)),
            TrashPlan::PerVolumeTrash
        );
        assert_eq!(trash_plan(7, 8, mount, Some(false)), TrashPlan::Refused);
    }

    // ---------------------------------------------------------------------
    // The per-volume probe
    // ---------------------------------------------------------------------

    #[test]
    fn a_missing_per_volume_trash_is_created_for_this_user_only() {
        let dir = temp();
        assert!(per_volume_trash_usable(dir.path(), 4242));

        let trash = dir.path().join(".Trash-4242");
        let metadata = fs::symlink_metadata(&trash).expect("test setup: the trash must exist");
        assert!(metadata.is_dir());
        assert_eq!(metadata.permissions().mode() & 0o777, PRIVATE_TRASH_MODE);
        // A second call finds it and reports it usable.
        assert!(per_volume_trash_usable(dir.path(), 4242));
    }

    #[test]
    fn a_per_volume_trash_that_is_a_link_is_not_usable() {
        let dir = temp();
        let elsewhere = dir.path().join("elsewhere");
        fs::create_dir(&elsewhere).expect("test setup: target dir");
        symlink(&elsewhere, dir.path().join(".Trash-7")).expect("test setup: link");

        assert!(!per_volume_trash_usable(dir.path(), 7));
    }

    #[test]
    fn an_administrator_trash_is_used_when_it_holds_this_user() {
        let dir = temp();
        let admin = dir.path().join(".Trash");
        fs::create_dir(&admin).expect("test setup: administrator trash");
        fs::set_permissions(&admin, fs::Permissions::from_mode(0o1777))
            .expect("test setup: sticky mode");
        fs::create_dir(admin.join("7")).expect("test setup: the user's trash");

        assert!(per_volume_trash_usable(dir.path(), 7));
        // The user's trash under `.Trash` is what is used, so no `.Trash-7`
        // is created beside it.
        assert!(!dir.path().join(".Trash-7").exists());
    }

    #[test]
    fn an_administrator_trash_without_the_sticky_bit_falls_back() {
        let dir = temp();
        let admin = dir.path().join(".Trash");
        fs::create_dir(&admin).expect("test setup: administrator trash");
        fs::create_dir(admin.join("7")).expect("test setup: the user's trash");

        // No sticky bit, so the directory is not a valid administrator trash;
        // the per-volume directory is created instead.
        assert!(per_volume_trash_usable(dir.path(), 7));
        assert!(dir.path().join(".Trash-7").exists());
    }

    // ---------------------------------------------------------------------
    // The error mapping (design §8.3)
    // ---------------------------------------------------------------------

    #[test]
    fn a_filesystem_error_keeps_its_io_classification() {
        for source in [
            std::io::Error::from(ErrorKind::NotFound),
            std::io::Error::from(ErrorKind::PermissionDenied),
            std::io::Error::from_raw_os_error(28),
        ] {
            let expected = PlatformError::from_io(&source);
            let error = trash::Error::FileSystem {
                path: PathBuf::from("/x"),
                source,
            };
            assert_eq!(platform_error(error), expected);
        }
    }

    #[test]
    fn a_shell_error_is_classified_by_its_win32_code() {
        let description = "the shell said no".to_owned();
        let win32 =
            |code: u16| i32::from_ne_bytes((WIN32_FACILITY | u32::from(code)).to_ne_bytes());
        let mapped = |code: u16| {
            platform_error(trash::Error::Os {
                code: win32(code),
                description: description.clone(),
            })
        };

        assert_eq!(mapped(2), PlatformError::NotFound);
        assert_eq!(mapped(3), PlatformError::NotFound);
        assert_eq!(mapped(5), PlatformError::PermissionDenied);
        for busy in [32, 33] {
            assert_eq!(
                mapped(busy),
                PlatformError::Io {
                    kind: IoKind::Busy,
                    message: description.clone(),
                }
            );
        }
        for other in [31, 0, u16::MAX] {
            assert_eq!(
                mapped(other),
                PlatformError::Io {
                    kind: IoKind::Other,
                    message: description.clone(),
                }
            );
        }

        // A code outside the WIN32 facility is not read as one.
        assert_eq!(
            platform_error(trash::Error::Os {
                code: 2,
                description: description.clone(),
            }),
            PlatformError::Io {
                kind: IoKind::Other,
                message: description,
            }
        );
    }

    #[test]
    fn the_remaining_rows_of_the_table_map_as_written() {
        assert_eq!(
            platform_error(trash::Error::CouldNotAccess {
                target: "/x".to_owned()
            }),
            PlatformError::PermissionDenied
        );
        assert_eq!(
            platform_error(trash::Error::CanonicalizePath {
                original: PathBuf::from("/x")
            }),
            PlatformError::NotFound
        );
        assert_eq!(
            platform_error(trash::Error::TargetedRoot),
            PlatformError::InvalidPath {
                reason: "cannot move a root to the Trash".to_owned()
            }
        );
        assert_eq!(
            platform_error(trash::Error::ConvertOsString {
                original: OsString::from("odd\u{0}name")
            }),
            PlatformError::InvalidPath {
                reason: "this name cannot be passed to the Trash".to_owned()
            }
        );
        assert_eq!(
            platform_error(trash::Error::Unknown {
                description: "no home trash".to_owned()
            }),
            PlatformError::Io {
                kind: IoKind::Other,
                message: "no home trash".to_owned()
            }
        );
    }

    /// Several Trash items from one path, with distinct deletion times: only
    /// the newest is chosen, and an unrelated item is not.
    #[test]
    fn newest_from_chooses_the_latest_twin_for_the_original_path() {
        let item = |id: &str, name: &str, time_deleted| trash::TrashItem {
            id: OsString::from(id),
            name: OsString::from(name),
            original_parent: PathBuf::from("/fixture"),
            time_deleted,
        };
        let older = item("twin.txt.trashinfo", "twin.txt", 1_000);
        let newer = item("twin.txt.2.trashinfo", "twin.txt", 2_000);
        let other = item("other.txt.trashinfo", "other.txt", 3_000);

        let chosen = newest_from(
            vec![newer.clone(), other, older],
            Path::new("/fixture/twin.txt"),
        )
        .expect("two items came from the path");
        assert_eq!(chosen.id, newer.id);
        assert_eq!(chosen.time_deleted, 2_000);

        assert!(newest_from(vec![newer], Path::new("/fixture/gone.txt")).is_none());
    }

    #[test]
    fn a_missing_entry_is_not_found_before_the_mount_checks() {
        let dir = temp();
        assert_eq!(
            trash(&dir.path().join("gone.txt")),
            Err(PlatformError::NotFound)
        );
    }
}
