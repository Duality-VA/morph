//! Path rules for Windows spellings.
//!
//! Two rules live here, both pure functions so they can be tested without
//! touching a disk:
//!
//! - **Verbatim stripping.** `std::fs::canonicalize` returns `\\?\C:\…`. The
//!   platform strips that prefix when the remaining path is a valid ordinary
//!   path within `MAX_PATH`, and keeps it otherwise. Stripping keeps an entry's
//!   identity equal to the drive root that `roots()` reports, and keeps error
//!   messages readable.
//! - **Drive-root detection.** A path with no parent is a volume root, which is
//!   what exempts `C:\` from the hidden-attribute rule.
//!
//! The `.` and `..` inside a verbatim path are *literal* to the OS. Nothing here
//! folds them.

use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf, Prefix};

/// The classic Windows path limit, in UTF-16 units including the terminating NUL.
const MAX_PATH: usize = 260;

/// Length of a path in UTF-16 units, which is the unit `MAX_PATH` counts in.
fn wide_len(path: &OsStr) -> usize {
    path.encode_wide().count()
}

/// Removes a `\\?\C:\…` verbatim prefix when the plain form still fits.
///
/// Returns the input unchanged when:
///
/// - it has no verbatim disk prefix (UNC and volume-GUID forms keep theirs,
///   because they have no plain equivalent);
/// - stripping would push the path outside `MAX_PATH`, where the prefix is the
///   thing that makes the path usable.
///
/// The result is never relative: a verbatim disk path is rewritten as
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

    if wide_len(plain.as_os_str()) <= MAX_PATH {
        plain
    } else {
        path
    }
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
    fn keeps_the_prefix_when_the_plain_form_would_be_too_long() {
        let long_tail = "a".repeat(MAX_PATH);
        let verbatim = PathBuf::from(format!(r"\\?\C:\{long_tail}"));
        assert_eq!(
            strip_verbatim(verbatim.clone()),
            verbatim,
            "a path over MAX_PATH needs the prefix"
        );
    }

    #[test]
    fn volume_roots_have_no_parent() {
        assert!(is_volume_root(Path::new(r"C:\")));
        assert!(!is_volume_root(Path::new(r"C:\Users")));
    }

    proptest! {
        /// Stripping a short verbatim disk path always yields an absolute path
        /// with the same tail, and re-prefixing it gives back the original.
        #[test]
        fn stripping_round_trips(components in prop::collection::vec("[a-z]{1,8}", 0..4)) {
            let mut original = PathBuf::from(r"\\?\C:\");
            let mut plain = PathBuf::from(r"C:\");
            for component in &components {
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
