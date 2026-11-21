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
//!
//! The `.` and `..` inside a verbatim path are *literal* to the OS. Nothing here
//! folds them.

use std::path::{Component, Path, PathBuf, Prefix};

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
