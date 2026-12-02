//! Conversion from platform metadata and roots to engine DTOs.

use std::ffi::OsStr;
use std::time::{SystemTime, UNIX_EPOCH};

// engine-core DTOs and the opaque path and id types.
use engine_core::{Entry, EntryId, EntryKind, Root, RootId, Timestamp, VfsPath};

use crate::spi::{PlatformMeta, PlatformRoot};

/// Converts a [`SystemTime`] to signed Unix epoch milliseconds.
///
/// The result is the signed distance from [`UNIX_EPOCH`], truncated toward
/// zero to whole milliseconds. Times before the epoch are negative. A time
/// whose millisecond count does not fit in an `i64` returns `None`.
pub(crate) fn system_time_to_millis(time: SystemTime) -> Option<i64> {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_millis()).ok(),
        Err(err) => {
            let before = i128::try_from(err.duration().as_millis()).ok()?;
            i64::try_from(-before).ok()
        }
    }
}

/// Converts an optional platform timestamp to an engine [`Timestamp`].
fn timestamp(time: Option<SystemTime>) -> Option<Timestamp> {
    // `Timestamp::from_millis`.
    time.and_then(system_time_to_millis)
        .map(Timestamp::from_millis)
}

/// Builds an engine [`Entry`] from platform metadata.
///
/// - `path` and `id` are supplied by the caller; this function never derives
///   either, so display strings cannot leak into identity.
/// - `name` is the entry's native name. `display_name` is its lossy UTF-8
///   form. For a provider root, pass the root path's own `OsStr` so the
///   display name is the path's display string.
/// - `size` is kept only when `meta.kind` is `File`.
/// - `symlink_target` is the lossy display of `meta.link_target`, kept only
///   when `meta.kind` is `Symlink`.
/// - Each timestamp becomes signed Unix milliseconds, or `None` when absent or
///   out of range (see [`system_time_to_millis`]).
pub(crate) fn entry_from_meta(
    // `VfsPath`, `EntryId`, and `Entry`.
    path: VfsPath,
    id: EntryId,
    name: &OsStr,
    meta: PlatformMeta,
) -> Entry {
    // `EntryKind`.
    let is_file = meta.kind == EntryKind::File;
    let is_symlink = meta.kind == EntryKind::Symlink;

    Entry {
        id,
        path,
        display_name: name.to_string_lossy().into_owned(),
        kind: meta.kind,
        size: if is_file { meta.size } else { None },
        modified_at: timestamp(meta.modified),
        created_at: timestamp(meta.created),
        accessed_at: timestamp(meta.accessed),
        readonly: meta.readonly,
        hidden: meta.hidden,
        symlink_target: if is_symlink {
            meta.link_target.map(|target| target.display().to_string())
        } else {
            None
        },
        details: meta.details,
    }
}

/// Builds an engine [`Root`] from a platform root.
///
/// The caller builds `path` (a [`VfsPath`] in this provider's scope, which can
/// fail for a non-absolute platform path) and `id` (derived from that path),
/// so this function cannot fail. `display_name` is the platform label, or the
/// path's display string when the platform gave none. `kind` is copied.
pub(crate) fn root_from_platform(root: PlatformRoot, id: RootId, path: VfsPath) -> Root {
    // `Root`, `RootId`, and `RootKind`.
    let display_name = root.label.unwrap_or_else(|| path.display());
    Root {
        id,
        display_name,
        path,
        kind: root.kind,
    }
}

#[cfg(test)]
mod proptests {
    use super::*;
    use proptest::prelude::*;
    use std::time::Duration;

    /// Whole-millisecond magnitudes: small, near the `i64` bounds, and any
    /// `u64`, so both the in-range and out-of-range branches are exercised.
    fn magnitude_millis() -> impl Strategy<Value = u64> {
        let max = i64::MAX as u64;
        prop_oneof![
            0..=1_000_000_000_000_u64,
            (max - 1000)..=(max + 1000),
            any::<u64>(),
        ]
    }

    proptest! {
        // Property P5: Timestamp conversion
        // **Validates: Requirements 9.6, 9.7**
        #[test]
        fn system_time_converts_to_signed_millis_truncated_toward_zero(
            before_epoch in any::<bool>(),
            millis in magnitude_millis(),
            sub_milli_nanos in 0..1_000_000_u32,
        ) {
            // The offset is `millis` whole ms plus a sub-ms remainder that
            // truncation must discard in both directions.
            let offset = Duration::from_millis(millis) + Duration::new(0, sub_milli_nanos);
            let time = if before_epoch {
                UNIX_EPOCH.checked_sub(offset)
            } else {
                UNIX_EPOCH.checked_add(offset)
            };
            // Skip times the platform cannot represent.
            prop_assume!(time.is_some());
            let time = time.unwrap();

            let signed = if before_epoch {
                -i128::from(millis)
            } else {
                i128::from(millis)
            };
            let expected = i64::try_from(signed).ok();

            prop_assert_eq!(system_time_to_millis(time), expected);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::{ProviderId, RootKind};
    use std::path::PathBuf;
    use std::time::Duration;

    fn provider() -> ProviderId {
        ProviderId::new("local")
    }

    fn base() -> VfsPath {
        VfsPath::new(provider(), std::env::temp_dir()).expect("temp dir is absolute")
    }

    fn at(secs: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(secs)
    }

    fn meta(kind: EntryKind) -> PlatformMeta {
        PlatformMeta {
            kind,
            size: None,
            modified: None,
            created: None,
            accessed: None,
            readonly: false,
            hidden: false,
            link_target: None,
            details: Default::default(),
            on_disk_name: None,
        }
    }

    fn convert(name: &str, meta: PlatformMeta) -> Entry {
        let path = base().join(name).expect("name joins");
        let id = EntryId::new(format!("id-{name}"));
        entry_from_meta(path, id, OsStr::new(name), meta)
    }

    // ---- system_time_to_millis ----

    #[test]
    fn epoch_is_zero() {
        assert_eq!(system_time_to_millis(UNIX_EPOCH), Some(0));
    }

    #[test]
    fn post_epoch_truncates_to_whole_milliseconds() {
        let t = UNIX_EPOCH + Duration::new(1, 999_999);
        assert_eq!(system_time_to_millis(t), Some(1000));
        let t = UNIX_EPOCH + Duration::from_millis(1_700_000_000_123);
        assert_eq!(system_time_to_millis(t), Some(1_700_000_000_123));
    }

    #[test]
    fn pre_epoch_is_negative() {
        let t = UNIX_EPOCH - Duration::from_millis(1500);
        assert_eq!(system_time_to_millis(t), Some(-1500));
        let t = UNIX_EPOCH - Duration::from_secs(86_400);
        assert_eq!(system_time_to_millis(t), Some(-86_400_000));
    }

    #[test]
    fn pre_epoch_truncates_toward_zero() {
        let t = UNIX_EPOCH - Duration::new(0, 999_999);
        assert_eq!(system_time_to_millis(t), Some(0));
        let t = UNIX_EPOCH - Duration::new(1, 500_000);
        assert_eq!(system_time_to_millis(t), Some(-1000));
    }

    #[test]
    fn i64_millisecond_bounds_convert_and_one_past_is_none() {
        // Some platforms (Windows) cannot represent times this far out. The
        // checks run only where the `SystemTime` itself exists.
        let max = i64::MAX as u64;
        if let Some(t) = UNIX_EPOCH.checked_add(Duration::from_millis(max)) {
            assert_eq!(system_time_to_millis(t), Some(i64::MAX));
        }
        if let Some(t) = UNIX_EPOCH.checked_add(Duration::from_millis(max + 1)) {
            assert_eq!(system_time_to_millis(t), None);
        }
        let min_magnitude = i64::MIN.unsigned_abs();
        if let Some(t) = UNIX_EPOCH.checked_sub(Duration::from_millis(min_magnitude)) {
            assert_eq!(system_time_to_millis(t), Some(i64::MIN));
        }
        if let Some(t) = UNIX_EPOCH.checked_sub(Duration::from_millis(min_magnitude + 1)) {
            assert_eq!(system_time_to_millis(t), None);
        }
    }

    // ---- entry_from_meta: size ----

    #[test]
    fn size_is_kept_for_a_file() {
        let entry = convert(
            "f.txt",
            PlatformMeta {
                size: Some(42),
                ..meta(EntryKind::File)
            },
        );
        assert_eq!(entry.size, Some(42));
    }

    #[test]
    fn size_is_none_for_a_file_without_one() {
        assert_eq!(convert("f.txt", meta(EntryKind::File)).size, None);
    }

    #[test]
    fn size_is_dropped_for_every_non_file_kind() {
        for kind in [EntryKind::Directory, EntryKind::Symlink, EntryKind::Other] {
            let entry = convert(
                "x",
                PlatformMeta {
                    size: Some(4096),
                    ..meta(kind)
                },
            );
            assert_eq!(entry.size, None, "{kind:?}");
        }
    }

    // ---- entry_from_meta: symlink_target ----

    #[test]
    fn symlink_target_is_kept_for_a_symlink() {
        let entry = convert(
            "link",
            PlatformMeta {
                link_target: Some(PathBuf::from("../target/file.txt")),
                details: Default::default(),
                ..meta(EntryKind::Symlink)
            },
        );
        assert_eq!(entry.kind, EntryKind::Symlink);
        assert_eq!(entry.symlink_target.as_deref(), Some("../target/file.txt"));
    }

    #[test]
    fn symlink_target_is_none_for_a_symlink_without_one() {
        let entry = convert("link", meta(EntryKind::Symlink));
        assert_eq!(entry.symlink_target, None);
    }

    #[test]
    fn symlink_target_is_dropped_for_every_non_symlink_kind() {
        for kind in [EntryKind::File, EntryKind::Directory, EntryKind::Other] {
            let entry = convert(
                "x",
                PlatformMeta {
                    link_target: Some(PathBuf::from("somewhere")),
                    details: Default::default(),
                    ..meta(kind)
                },
            );
            assert_eq!(entry.symlink_target, None, "{kind:?}");
        }
    }

    #[cfg(unix)]
    #[test]
    fn symlink_target_is_lossy_for_non_utf8() {
        use std::os::unix::ffi::OsStrExt;
        let entry = convert(
            "link",
            PlatformMeta {
                link_target: Some(PathBuf::from(OsStr::from_bytes(b"t\xffx"))),
                details: Default::default(),
                ..meta(EntryKind::Symlink)
            },
        );
        assert_eq!(entry.symlink_target.as_deref(), Some("t\u{fffd}x"));
    }

    // ---- entry_from_meta: timestamps ----

    #[test]
    fn timestamps_are_none_when_absent() {
        let entry = convert("f", meta(EntryKind::File));
        assert_eq!(entry.modified_at, None);
        assert_eq!(entry.created_at, None);
        assert_eq!(entry.accessed_at, None);
    }

    #[test]
    fn each_timestamp_converts_independently() {
        let entry = convert(
            "f",
            PlatformMeta {
                modified: Some(at(3)),
                created: Some(UNIX_EPOCH - Duration::from_secs(2)),
                accessed: Some(at(10)),
                ..meta(EntryKind::File)
            },
        );
        assert_eq!(entry.modified_at, Some(Timestamp::from_millis(3000)));
        assert_eq!(entry.created_at, Some(Timestamp::from_millis(-2000)));
        assert_eq!(entry.accessed_at, Some(Timestamp::from_millis(10_000)));

        let only_created = convert(
            "f",
            PlatformMeta {
                created: Some(at(1)),
                ..meta(EntryKind::File)
            },
        );
        assert_eq!(only_created.modified_at, None);
        assert_eq!(only_created.created_at, Some(Timestamp::from_millis(1000)));
        assert_eq!(only_created.accessed_at, None);
    }

    #[test]
    fn out_of_range_timestamp_becomes_none_without_affecting_others() {
        let Some(far) = UNIX_EPOCH.checked_add(Duration::from_millis(i64::MAX as u64 + 1)) else {
            return; // this platform cannot represent such a time
        };
        let entry = convert(
            "f",
            PlatformMeta {
                modified: Some(far),
                created: Some(at(1)),
                ..meta(EntryKind::File)
            },
        );
        assert_eq!(entry.modified_at, None);
        assert_eq!(entry.created_at, Some(Timestamp::from_millis(1000)));
    }

    // ---- entry_from_meta: display_name, flags, passthrough ----

    #[test]
    fn display_name_is_the_name() {
        assert_eq!(
            convert("report.txt", meta(EntryKind::File)).display_name,
            "report.txt"
        );
    }

    #[cfg(unix)]
    #[test]
    fn display_name_is_lossy_but_path_keeps_native_bytes() {
        use std::os::unix::ffi::OsStrExt;
        let name = OsStr::from_bytes(b"bad\xffname");
        let path = base().join(name).expect("name joins");
        let entry = entry_from_meta(
            path.clone(),
            EntryId::new("id"),
            name,
            meta(EntryKind::File),
        );
        assert_eq!(entry.display_name, "bad\u{fffd}name");
        assert_eq!(entry.path, path);
        assert_eq!(entry.path.as_path().file_name(), Some(name));
    }

    #[test]
    fn readonly_hidden_kind_id_and_path_are_copied() {
        for (readonly, hidden) in [(false, false), (true, false), (false, true), (true, true)] {
            let entry = convert(
                "d",
                PlatformMeta {
                    readonly,
                    hidden,
                    ..meta(EntryKind::Directory)
                },
            );
            assert_eq!(entry.readonly, readonly);
            assert_eq!(entry.hidden, hidden);
            assert_eq!(entry.kind, EntryKind::Directory);
            assert_eq!(entry.id, EntryId::new("id-d"));
            assert_eq!(entry.path, base().join("d").unwrap());
        }
    }

    // ---- root_from_platform ----

    fn platform_root(label: Option<&str>, kind: RootKind) -> PlatformRoot {
        PlatformRoot {
            path: std::env::temp_dir(),
            label: label.map(str::to_owned),
            kind,
        }
    }

    #[test]
    fn root_uses_the_label_when_present() {
        let root = root_from_platform(
            platform_root(Some("Data"), RootKind::Drive),
            RootId::new("root-1"),
            base(),
        );
        assert_eq!(root.display_name, "Data");
        assert_eq!(root.kind, RootKind::Drive);
        assert_eq!(root.id, RootId::new("root-1"));
        assert_eq!(root.path, base());
    }

    #[test]
    fn root_falls_back_to_the_path_display_without_a_label() {
        let root = root_from_platform(
            platform_root(None, RootKind::Home),
            RootId::new("root-2"),
            base(),
        );
        assert_eq!(root.display_name, base().display());
        assert_eq!(root.kind, RootKind::Home);
    }
}
