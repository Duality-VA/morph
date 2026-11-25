//! Filename rules and "keep both" conflict naming.
//!
//! Two jobs live here:
//!
//! - [`portable_rules`] refuses the names every platform rejects, so a
//!   platform's own rules only add to it.
//! - [`split_name`] and [`conflict_name`] build the numbered variants a copy
//!   or move tries when its top-level name is taken. Both work on the native
//!   name, so a non-UTF-8 Unix name keeps its bytes and no lossy conversion
//!   ever reaches the disk.

use std::ffi::{OsStr, OsString};

use engine_core::NameRule;

use crate::spi::{PlatformError, PlatformResult};

/// The rules every platform agrees on, checked in this order:
/// `Empty`, `DotOrDotDot`, `Nul`, `Separator`.
///
/// The function makes no syscall, never panics, and is deterministic. A name
/// that breaks several rules reports the first one in that order.
pub fn portable_rules(name: &OsStr) -> std::result::Result<(), NameRule> {
    let bytes = name.as_encoded_bytes();
    if bytes.is_empty() {
        return Err(NameRule::Empty);
    }
    if name == OsStr::new(".") || name == OsStr::new("..") {
        return Err(NameRule::DotOrDotDot);
    }
    if bytes.contains(&0) {
        return Err(NameRule::Nul);
    }
    if bytes.contains(&b'/') {
        return Err(NameRule::Separator);
    }
    Ok(())
}

/// Why [`keep_both`] stopped.
///
/// The caller turns `InvalidName` into `EngineError::InvalidName` and
/// `Platform` through its usual mapping, after deciding whether a top-level
/// failure is an Item failure or a skip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeepBothFailure {
    /// A conflict name broke a rule, or the stem could not be shortened far
    /// enough. Carries the rejected name and the first broken rule.
    InvalidName {
        /// The rejected name, lossy for the message only.
        name: String,
        /// The first rule it broke.
        reason: NameRule,
    },
    /// The creating call failed with something other than `AlreadyExists`.
    Platform(PlatformError),
}

/// Runs the "keep both" loop: try the original name, then `(1)`, `(2)`, ...
/// through `(9999)`, letting `create` decide.
///
/// `create` receives each candidate name and must perform the platform's
/// creating call on `destination/candidate`. Only
/// [`PlatformError::AlreadyExists`] advances to the next candidate; every
/// other platform error stops the loop.
///
/// Candidates above `n == 0` are checked with `validate`, and a name that is
/// still [`NameRule::TooLong`] has its stem shortened one character (or one
/// native unit when the stem is not valid Unicode) until it fits or the stem
/// is empty. The original name is not validated: it already exists on disk, so
/// refusing it would make copying a valid source fail at the destination.
pub fn keep_both<T>(
    name: &OsStr,
    is_dir: bool,
    validate: impl Fn(&OsStr) -> std::result::Result<(), NameRule>,
    mut create: impl FnMut(&OsStr) -> PlatformResult<T>,
) -> std::result::Result<T, KeepBothFailure> {
    for n in 0..=9999u32 {
        let candidate = if n == 0 {
            name.to_os_string()
        } else {
            let mut candidate = conflict_name(name, n, is_dir);
            let mut trim = 1;
            while validate(&candidate) == Err(NameRule::TooLong) {
                let shorter = conflict_name_trimmed(name, n, is_dir, trim);
                if shorter == candidate {
                    // The stem is empty; nothing more can be removed.
                    break;
                }
                candidate = shorter;
                trim += 1;
            }
            if let Err(reason) = validate(&candidate) {
                return Err(KeepBothFailure::InvalidName {
                    name: candidate.to_string_lossy().into_owned(),
                    reason,
                });
            }
            candidate
        };

        match create(&candidate) {
            Ok(value) => return Ok(value),
            Err(PlatformError::AlreadyExists) => continue,
            Err(other) => return Err(KeepBothFailure::Platform(other)),
        }
    }
    Err(KeepBothFailure::Platform(PlatformError::AlreadyExists))
}

/// The `n`-th "keep both" variant of `name`, with `n >= 1`.
///
/// A directory never has an extension. Otherwise the suffix goes before the
/// last extension: `report.pdf` becomes `report (1).pdf` and
/// `archive.tar.gz` becomes `archive.tar (1).gz`. A leading dot is part of the
/// stem, so `.bashrc` becomes `.bashrc (1)`.
pub fn conflict_name(name: &OsStr, n: u32, is_dir: bool) -> OsString {
    conflict_name_trimmed(name, n, is_dir, 0)
}

/// [`conflict_name`] with `trim` units removed from the end of the stem.
///
/// The loop in [`keep_both`] raises `trim` one at a time until the name fits a
/// platform's length limit.
fn conflict_name_trimmed(name: &OsStr, n: u32, is_dir: bool, trim: usize) -> OsString {
    let (stem, ext) = split_name(name, is_dir);
    let stem = shorten(&stem, trim);
    let mut candidate = stem;
    candidate.push(" (");
    candidate.push(n.to_string());
    candidate.push(")");
    candidate.push(ext);
    candidate
}

/// Splits a name into its stem and its last extension, dot included.
///
/// A directory never has an extension. Otherwise the extension starts at the
/// **last** `.` whose index is greater than 0 and that is not the last
/// character, so `report.pdf` and `archive.tar.gz` split at their last dot,
/// `.bashrc` has no extension, and `notes.` keeps its dot in the stem.
pub fn split_name(name: &OsStr, is_dir: bool) -> (OsString, OsString) {
    if is_dir {
        return (name.to_os_string(), OsString::new());
    }
    split_native(name)
}

#[cfg(unix)]
fn split_native(name: &OsStr) -> (OsString, OsString) {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let bytes = name.as_bytes();
    let split = bytes
        .iter()
        .enumerate()
        .filter(|&(index, &byte)| byte == b'.' && index > 0 && index + 1 < bytes.len())
        .map(|(index, _)| index)
        .next_back();
    match split {
        Some(index) => (
            OsString::from_vec(bytes[..index].to_vec()),
            OsString::from_vec(bytes[index..].to_vec()),
        ),
        None => (name.to_os_string(), OsString::new()),
    }
}

#[cfg(windows)]
fn split_native(name: &OsStr) -> (OsString, OsString) {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    let units: Vec<u16> = name.encode_wide().collect();
    let split = units
        .iter()
        .enumerate()
        .filter(|&(index, &unit)| unit == u16::from(b'.') && index > 0 && index + 1 < units.len())
        .map(|(index, _)| index)
        .next_back();
    match split {
        Some(index) => (
            OsString::from_wide(&units[..index]),
            OsString::from_wide(&units[index..]),
        ),
        None => (name.to_os_string(), OsString::new()),
    }
}

/// Removes `trim` characters from the end of `stem`.
///
/// A stem that is valid UTF-8 loses whole characters, so a shortened name
/// never ends in half a sequence; a stem that is not loses one byte (Unix) or
/// one UTF-16 unit (Windows), and a surrogate pair is always removed together.
#[cfg(unix)]
fn shorten(stem: &OsStr, trim: usize) -> OsString {
    use std::os::unix::ffi::{OsStrExt, OsStringExt};

    let bytes = stem.as_bytes();
    let mut end = bytes.len();
    if trim == 0 {
        return stem.to_os_string();
    }
    let text = std::str::from_utf8(bytes).ok();
    for _ in 0..trim {
        if end == 0 {
            break;
        }
        end = match text {
            Some(text) => text
                .get(..end)
                .and_then(|prefix| prefix.char_indices().next_back())
                .map_or(0, |(index, _)| index),
            None => end - 1,
        };
    }
    OsString::from_vec(bytes[..end].to_vec())
}

#[cfg(windows)]
fn shorten(stem: &OsStr, trim: usize) -> OsString {
    use std::os::windows::ffi::{OsStrExt, OsStringExt};

    let units: Vec<u16> = stem.encode_wide().collect();
    let mut end = units.len();
    for _ in 0..trim {
        if end == 0 {
            break;
        }
        let low_surrogate = end >= 2
            && (0xDC00..=0xDFFF).contains(&units[end - 1])
            && (0xD800..=0xDBFF).contains(&units[end - 2]);
        end = if low_surrogate { end - 2 } else { end - 1 };
    }
    OsString::from_wide(&units[..end])
}

/// Names helpers exposed for the crate's integration tests.
#[cfg(feature = "testing")]
#[allow(unused_imports)]
pub mod test_support {
    pub use super::{KeepBothFailure, conflict_name, keep_both, split_name};
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(name: &str) -> std::result::Result<(), NameRule> {
        portable_rules(OsStr::new(name))
    }

    #[test]
    fn portable_rules_report_the_first_broken_rule() {
        assert_eq!(p(""), Err(NameRule::Empty));
        assert_eq!(p("."), Err(NameRule::DotOrDotDot));
        assert_eq!(p(".."), Err(NameRule::DotOrDotDot));
        assert_eq!(p("a\0b"), Err(NameRule::Nul));
        assert_eq!(p("a\0/b"), Err(NameRule::Nul));
        assert_eq!(p("a/b"), Err(NameRule::Separator));
        assert_eq!(p("a\\b"), Ok(()));
        assert_eq!(p("trailing space "), Ok(()));
        assert_eq!(p(".bashrc"), Ok(()));
        assert_eq!(p("naive"), Ok(()));
        assert_eq!(p("a.b"), Ok(()));
    }

    #[test]
    fn directory_names_never_have_an_extension() {
        let (stem, ext) = split_name(OsStr::new("photos.2026"), true);
        assert_eq!(stem, OsStr::new("photos.2026"));
        assert_eq!(ext, OsString::new());
    }

    #[test]
    fn a_file_extension_starts_at_the_last_qualifying_dot() {
        let cases = [
            ("report.pdf", "report", ".pdf"),
            (".bashrc", ".bashrc", ""),
            ("archive.tar.gz", "archive.tar", ".gz"),
            ("notes.", "notes.", ""),
            ("noext", "noext", ""),
        ];
        for (name, stem, ext) in cases {
            let (got_stem, got_ext) = split_name(OsStr::new(name), false);
            assert_eq!(got_stem, OsStr::new(stem), "{name}");
            assert_eq!(got_ext, OsStr::new(ext), "{name}");
        }
    }

    #[test]
    fn conflict_names_insert_before_the_last_extension() {
        assert_eq!(
            conflict_name(OsStr::new("report.pdf"), 1, false),
            OsStr::new("report (1).pdf")
        );
        assert_eq!(
            conflict_name(OsStr::new("report.pdf"), 2, false),
            OsStr::new("report (2).pdf")
        );
        assert_eq!(
            conflict_name(OsStr::new("archive.tar.gz"), 1, false),
            OsStr::new("archive.tar (1).gz")
        );
        assert_eq!(
            conflict_name(OsStr::new(".bashrc"), 1, false),
            OsStr::new(".bashrc (1)")
        );
        assert_eq!(
            conflict_name(OsStr::new("photos"), 1, true),
            OsStr::new("photos (1)")
        );
    }

    #[test]
    fn keep_both_tries_numbered_names_until_one_is_created() {
        let mut tried = Vec::new();
        let created = keep_both(
            OsStr::new("report.pdf"),
            false,
            portable_rules,
            |candidate| {
                tried.push(candidate.to_os_string());
                if tried.len() < 3 {
                    Err(PlatformError::AlreadyExists)
                } else {
                    Ok(candidate.to_os_string())
                }
            },
        );
        assert_eq!(
            created,
            Ok(OsStr::new("report (2).pdf").to_os_string()),
            "{tried:?}"
        );
        assert_eq!(
            tried,
            [
                OsStr::new("report.pdf").to_os_string(),
                OsStr::new("report (1).pdf").to_os_string(),
                OsStr::new("report (2).pdf").to_os_string(),
            ]
        );
    }

    #[test]
    fn keep_both_stops_at_the_first_platform_failure() {
        let got = keep_both(OsStr::new("a.txt"), false, portable_rules, |_| {
            Err::<(), _>(PlatformError::PermissionDenied)
        });
        assert_eq!(
            got,
            Err(KeepBothFailure::Platform(PlatformError::PermissionDenied))
        );
    }

    /// A 255-byte limit: the stem loses characters until the name fits, and
    /// what is left is still valid UTF-8.
    #[test]
    fn keep_both_shortens_a_too_long_stem_on_a_character_boundary() {
        let stem = "e".repeat(250) + "\u{e9}\u{e9}";
        let name = format!("{stem}.txt");
        let limit = |candidate: &OsStr| {
            if candidate.as_encoded_bytes().len() > 255 {
                Err(NameRule::TooLong)
            } else {
                portable_rules(candidate)
            }
        };
        let got = keep_both(OsStr::new(&name), false, limit, |candidate| {
            if candidate == OsStr::new(&name) {
                Err(PlatformError::AlreadyExists)
            } else {
                Ok(candidate.to_os_string())
            }
        });
        let chosen = match got {
            Ok(chosen) => chosen,
            Err(e) => panic!("expected a name, got {e:?}"),
        };
        let text = chosen
            .to_str()
            .expect("the shortened name must be valid UTF-8");
        assert!(chosen.as_encoded_bytes().len() <= 255, "{}", chosen.len());
        assert!(text.ends_with(" (1).txt"), "{text}");
        assert!(!text.contains("\u{fffd}"));
    }

    #[cfg(unix)]
    #[test]
    fn a_non_utf8_stem_keeps_its_bytes() {
        use std::os::unix::ffi::{OsStrExt, OsStringExt};

        let name = OsStr::from_bytes(b"bad\xffreport.txt");
        let variant = conflict_name(name, 1, false);
        assert_eq!(variant.as_bytes(), b"bad\xffreport (1).txt");

        // Shortening a non-Unicode stem removes one byte at a time.
        let got = keep_both(
            name,
            false,
            |_| Ok(()),
            |candidate| Ok(candidate.to_os_string()),
        );
        assert_eq!(got, Ok(OsString::from_vec(b"bad\xffreport.txt".to_vec())));
    }

    #[test]
    fn conflict_names_are_never_taken_from_the_original() {
        // The loop never returns the original name for n >= 1.
        let original = OsStr::new("x");
        for n in 1..=3 {
            assert_ne!(conflict_name(original, n, false), original.to_os_string());
        }
    }
}
