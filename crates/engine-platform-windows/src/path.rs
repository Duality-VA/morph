//! Path rules for Windows spellings.
//!
//! Two rules live here, both pure functions so they can be tested without
//! touching a disk:
//!
//! - **Verbatim stripping.** `std::fs::canonicalize` returns `\\?\C:\…`. The
//!   platform strips that prefix unconditionally, so one file has one spelling
//!   and therefore one [`engine_core::EntryId`]. `std` re-adds the prefix at the
//!   syscall boundary when a path is too long, so nothing is lost by keeping the
//!   plain form inside the engine.
//! - **Drive-root detection.** A path with no parent is a volume root, which is
//!   what exempts `C:\` from the hidden-attribute rule.
//! - **Verbatim conversion.** Plain paths are rewritten to their `\\?\` form
//!   immediately before an OS call, so names Win32 would otherwise rewrite —
//!   `trail.`, `name ` (trailing space), `nul.txt` — stay reachable. The engine
//!   keeps the plain form for identity and display.
//!
//! The `.` and `..` inside a verbatim path are *literal* to the OS. Nothing here
//! folds them, and [`to_verbatim`] refuses to convert a path that still
//! contains `..`, because the conversion would change what it means.

use std::borrow::Cow;
use std::ffi::{OsStr, OsString};
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};

/// `value` as a NUL-terminated UTF-16 buffer, the form every `…W` Win32 call
/// takes.
///
/// The terminator is added exactly once, and an `OsStr` cannot hold an interior
/// NUL to end the string early. The caller keeps the buffer in a local for as
/// long as the call runs; [`crate::ffi_ops`] and [`crate::volumes`] are the only
/// users.
pub(crate) fn wide_nul(value: &OsStr) -> Vec<u16> {
    let mut wide: Vec<u16> = value.encode_wide().collect();
    wide.push(0);
    wide
}

/// Removes a `\\?\C:\…` verbatim prefix.
///
/// The strip is unconditional. An earlier version kept the prefix when the plain
/// form exceeded `MAX_PATH`, which gave one file two identities: `list` derived
/// the id from `canonical(folder) + name` while `stat` canonicalised the whole
/// path, so a short folder holding a long file produced two different ids. The
/// prefix is a syscall detail, not part of an entry's identity.
///
/// Returns the input unchanged when it has no verbatim disk prefix: UNC and
/// volume-GUID forms have no plain equivalent, and inventing one would change
/// meaning. The result is never relative: a verbatim disk path is rewritten as
/// `C:\…`, not `<current dir>\…`.
pub(crate) fn strip_verbatim(path: PathBuf) -> PathBuf {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return path;
    };
    let Prefix::VerbatimDisk(drive) = prefix.kind() else {
        return path;
    };

    let tail: PathBuf = components.collect();
    let mut plain = PathBuf::from(format!("{}:\\", drive as char));
    plain.push(&tail);
    plain
}

/// Rewrites an absolute disk or UNC path into its verbatim (`\\?\`) form.
///
/// Win32 interprets a *plain* path before the filesystem ever sees it: trailing
/// dots and spaces are stripped, and a final component such as `NUL` or
/// `nul.txt` names a device rather than a file. Names with those shapes exist on
/// NTFS — WSL, Git, and Cygwin create them — so the only way to reach them is
/// the verbatim namespace, which disables both rules. The engine keeps plain
/// paths for identity and display; this conversion happens at the syscall edge.
///
/// - `C:\dir\trail.` → `\\?\C:\dir\trail.`
/// - `\\server\share\dir` → `\\?\UNC\server\share\dir`
/// - An already-verbatim, device-namespace (`\\.\`), or volume-GUID path is
///   returned unchanged: it is already what the OS needs, and inventing a
///   rewrite would change its meaning.
/// - A relative or drive-relative path (`C:foo`) is returned unchanged: a
///   verbatim prefix requires an absolute path.
/// - A path that still contains `..` is returned unchanged. That component is
///   literal in the verbatim namespace, so converting would point at a
///   different entry. `VfsPath` normalises it before the platform is called;
///   the guard protects a direct caller. (`Path` folds `.` away when it parses
///   components, so no `CurDir` reaches the loop.)
///
/// The conversion is component-based, so forward slashes are rewritten to
/// backslashes and a trailing separator is dropped. Neither changes which entry
/// the path names.
pub(crate) fn to_verbatim(path: &Path) -> Cow<'_, Path> {
    if !path.is_absolute() {
        return Cow::Borrowed(path);
    }

    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return Cow::Borrowed(path);
    };

    let mut verbatim = match prefix.kind() {
        Prefix::Disk(drive) => PathBuf::from(format!(r"\\?\{}:\", drive as char)),
        Prefix::UNC(server, share) => {
            let mut head = OsString::from(r"\\?\UNC\");
            head.push(server);
            head.push("\\");
            head.push(share);
            head.push("\\");
            PathBuf::from(head)
        }
        _ => return Cow::Borrowed(path),
    };

    for component in components {
        match component {
            // The verbatim head already ends in a separator.
            Component::RootDir => {}
            Component::Normal(part) => verbatim.push(part),
            Component::CurDir | Component::ParentDir | Component::Prefix(_) => {
                return Cow::Borrowed(path);
            }
        }
    }

    Cow::Owned(verbatim)
}

/// Whether a path is a volume root, such as `C:\`.
///
/// A root has no final name, which is what exempts it from the hidden-attribute
/// rule: NTFS marks every volume root `HIDDEN | SYSTEM`.
pub(crate) fn is_volume_root(path: &Path) -> bool {
    path.parent().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn strips_verbatim_disk_prefix() {
        assert_eq!(
            strip_verbatim(p(r"\\?\C:\Users\varad")),
            p(r"C:\Users\varad")
        );
    }

    #[test]
    fn strips_to_a_drive_root() {
        assert_eq!(strip_verbatim(p(r"\\?\D:\")), p(r"D:\"));
    }

    #[test]
    fn leaves_an_ordinary_path_alone() {
        assert_eq!(strip_verbatim(p(r"C:\Users")), p(r"C:\Users"));
    }

    #[test]
    fn leaves_a_verbatim_unc_path_alone() {
        // No plain equivalent exists, and inventing one would change meaning.
        let unc = p(r"\\?\UNC\server\share\dir");
        assert_eq!(strip_verbatim(unc.clone()), unc);
    }

    #[test]
    fn strips_a_path_longer_than_max_path() {
        // The reason this rule exists: a long folder must not give its file a
        // second identity. `std` re-adds the prefix at the syscall.
        let long_tail = "a".repeat(400);
        let verbatim = PathBuf::from(format!(r"\\?\C:\{long_tail}"));
        assert_eq!(
            strip_verbatim(verbatim.clone()),
            PathBuf::from(format!(r"C:\{long_tail}")),
            "the prefix is a syscall detail, not part of identity"
        );
    }

    #[test]
    fn volume_roots_have_no_parent() {
        assert!(is_volume_root(Path::new(r"C:\")));
        assert!(!is_volume_root(Path::new(r"C:\Users")));
    }

    #[test]
    fn wide_nul_ends_the_string_exactly_once() {
        assert_eq!(
            wide_nul(OsStr::new(r"C:\trail.")),
            vec![
                u16::from(b'C'),
                u16::from(b':'),
                u16::from(b'\\'),
                u16::from(b't'),
                u16::from(b'r'),
                u16::from(b'a'),
                u16::from(b'i'),
                u16::from(b'l'),
                u16::from(b'.'),
                0,
            ]
        );
        assert_eq!(wide_nul(OsStr::new("")), vec![0]);
    }

    #[test]
    fn converts_a_disk_path_to_verbatim() {
        assert_eq!(
            to_verbatim(Path::new(r"C:\Users\varad\trail.")).as_ref(),
            Path::new(r"\\?\C:\Users\varad\trail.")
        );
    }

    #[test]
    fn converts_a_drive_root_to_verbatim() {
        assert_eq!(
            to_verbatim(Path::new(r"D:\")).as_ref(),
            Path::new(r"\\?\D:\")
        );
    }

    #[test]
    fn converts_a_unc_path_to_verbatim_unc() {
        assert_eq!(
            to_verbatim(Path::new(r"\\server\share\dir\nul.txt")).as_ref(),
            Path::new(r"\\?\UNC\server\share\dir\nul.txt")
        );
    }

    #[test]
    fn leaves_an_already_verbatim_path_alone() {
        for path in [
            r"\\?\C:\Users\varad",
            r"\\?\UNC\server\share\dir",
            r"\\.\C:\Users\varad",
        ] {
            let original = Path::new(path);
            let converted = to_verbatim(original);
            assert!(
                matches!(converted, Cow::Borrowed(_)),
                "{path} was rewritten to {:?}",
                converted.as_ref()
            );
            assert_eq!(converted.as_ref(), original);
        }
    }

    #[test]
    fn leaves_relative_and_drive_relative_paths_alone() {
        // A verbatim prefix requires an absolute path; `C:foo` is resolved
        // against process state, so it must keep plain-path semantics.
        for path in ["Users\\varad", r"C:foo", r"..\up"] {
            let original = Path::new(path);
            assert_eq!(to_verbatim(original).as_ref(), original);
        }
    }

    #[test]
    fn refuses_to_make_dotdot_literal() {
        // `Path` folds `.` away when it parses components, but `..` survives,
        // and inside `\\?\` it names a literal directory instead of the parent.
        let original = Path::new(r"C:\a\..\b");
        assert!(
            matches!(to_verbatim(original), Cow::Borrowed(_)),
            "converting would change which entry the path names"
        );
    }

    #[test]
    fn conversion_and_strip_round_trip() {
        for path in [
            r"C:\Users\varad",
            r"C:\Users\varad\trail.",
            r"C:\dir\name ",
            r"C:\dir\nul.txt",
            r"C:\",
        ] {
            let plain = PathBuf::from(path);
            let verbatim = to_verbatim(&plain).into_owned();
            assert_eq!(
                strip_verbatim(verbatim.clone()),
                plain,
                "{path} round trip through {verbatim:?}"
            );
        }
    }

    proptest! {
        /// Converting an absolute disk path produces an absolute verbatim path
        /// with the same components, never produces a relative path, and never
        /// double-prefixes.
        #[test]
        fn verbatim_conversion_round_trips(
            components in prop::collection::vec(
                prop::sample::select(vec![
                    "a", "name ", "trail.", "nul.txt", "naïve", "d1", "d2",
                ]),
                0..12,
            ),
        ) {
            let mut plain = PathBuf::from(r"C:\");
            for component in &components {
                plain.push(component);
            }

            let verbatim = to_verbatim(&plain).into_owned();

            prop_assert!(verbatim.is_absolute(), "conversion produced a relative path");
            prop_assert_eq!(strip_verbatim(verbatim.clone()), plain.clone());

            // Re-converting the verbatim form must be a no-op: a second prefix
            // would name a different path.
            let again = to_verbatim(&verbatim);
            prop_assert!(matches!(again, Cow::Borrowed(_)), "double-prefixed: {:?}", again.as_ref());
            prop_assert_eq!(again.as_ref(), verbatim.as_path());
        }
    }

    proptest! {
        /// Stripping a verbatim disk path always yields an absolute path with
        /// the same tail, and re-prefixing it gives back the original — for
        /// short tails and for tails beyond `MAX_PATH` alike.
        #[test]
        fn stripping_round_trips(
            components in prop::collection::vec("[a-z]{1,20}", 0..16),
            long_component in prop::option::of("[a-z]{200,300}"),
        ) {
            let mut original = PathBuf::from(r"\\?\C:\");
            let mut plain = PathBuf::from(r"C:\");
            for component in &components {
                original.push(component);
                plain.push(component);
            }
            if let Some(component) = &long_component {
                original.push(component);
                plain.push(component);
            }

            let stripped = strip_verbatim(original.clone());

            prop_assert!(stripped.is_absolute(), "stripping produced a relative path");
            prop_assert_eq!(&stripped, &plain);
            prop_assert_eq!(PathBuf::from(format!(r"\\?\{}", stripped.display())), original);
        }
    }
}
