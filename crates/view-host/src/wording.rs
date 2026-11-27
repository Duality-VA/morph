//! Plain, user-facing sentences for engine errors and filename rules.
//!
//! Why this file exists: dialogs, notifications and the cannot-open state need
//! stable sentence-case wording that is independent of the engine's log
//! strings. No function here puts a path, an OS message or `EngineError`'s
//! `Display` text into its output: paths reach the user only as the
//! application-supplied path column of a detail line.
//!
//! This module is pure: it never allocates for [`cannot_open`] and allocates
//! only the returned sentence for the other two functions.

use engine_core::error::{EngineError, IoKind, NameRule};

use crate::frame::state::PathStyle;

/// The sentence shown when a listing failed and the folder cannot be opened.
///
/// The wording covers each `EngineError` variant and each `IoKind` of
/// `EngineError::Io`. Unknown future variants fall back to a generic sentence
/// rather than leaking diagnostic text.
pub fn cannot_open(error: &EngineError) -> &'static str {
    match error {
        EngineError::NotFound { .. } => "This folder no longer exists",
        EngineError::PermissionDenied { .. } => "You don't have permission to open this folder",
        EngineError::NotDirectory { .. } => "This is not a folder",
        EngineError::InvalidPath { .. } => "This path is not valid",
        EngineError::Unsupported { .. } => "This location can't be listed",
        EngineError::Io { kind, .. } => match kind {
            IoKind::TimedOut => "The device is not responding",
            IoKind::Busy => "This folder is in use by another program",
            IoKind::DiskFull | IoKind::ReadOnly | IoKind::Other => "The device is not ready",
            _ => "The device is not ready",
        },
        EngineError::Cancelled => "Opening this folder was cancelled",
        EngineError::Internal { .. } => "Something went wrong inside Morph",
        _ => "This folder can't be opened",
    }
}

/// A short reason for a failed or skipped item, used in detail lines and
/// dialog errors.
pub fn short_reason(error: &EngineError, style: PathStyle) -> String {
    match error {
        EngineError::NotFound { .. } => "It no longer exists".to_owned(),
        EngineError::PermissionDenied { .. } => "Permission denied".to_owned(),
        EngineError::AlreadyExists { .. } => "An item with this name already exists".to_owned(),
        EngineError::InvalidName { reason, .. } => name_rule(*reason, style),
        EngineError::DestinationInsideSource { .. } => {
            "A folder can't be copied or moved into itself".to_owned()
        }
        EngineError::NotDirectory { .. } => "It is not a folder".to_owned(),
        EngineError::IsDirectory { .. } => "It is a folder".to_owned(),
        EngineError::InvalidPath { .. } => "The path is not valid".to_owned(),
        EngineError::Unsupported { .. } => "This location doesn't support it".to_owned(),
        EngineError::Io { kind, .. } => match kind {
            IoKind::DiskFull => "The disk is full".to_owned(),
            IoKind::ReadOnly => "The location is read-only".to_owned(),
            IoKind::TimedOut => "The device is not responding".to_owned(),
            IoKind::Busy => "It is in use by another program".to_owned(),
            IoKind::Other => "A device error occurred".to_owned(),
            _ => "A device error occurred".to_owned(),
        },
        EngineError::Cancelled => "Cancelled".to_owned(),
        EngineError::Internal { .. } => "Something went wrong inside Morph".to_owned(),
        _ => "It couldn't be processed".to_owned(),
    }
}

/// The inline sentence for a refused filename.
pub fn name_rule(rule: NameRule, style: PathStyle) -> String {
    match rule {
        NameRule::Empty => "Enter a name".to_owned(),
        NameRule::DotOrDotDot => "\".\" and \"..\" can't be used as names".to_owned(),
        NameRule::Separator => match style {
            PathStyle::Unix => "Names can't contain \"/\"".to_owned(),
            PathStyle::Windows => "Names can't contain \"/\" or \"\\\"".to_owned(),
        },
        NameRule::Nul => "Names can't contain a NUL character".to_owned(),
        NameRule::ForbiddenCharacter(character) => {
            format!(
                "Names can't contain \"{}\" on Windows",
                display_character(character)
            )
        }
        NameRule::ReservedName => "This name is reserved by Windows".to_owned(),
        NameRule::TrailingDotOrSpace => {
            "Names can't end with a dot or a space on Windows".to_owned()
        }
        NameRule::TooLong => "This name is too long".to_owned(),
        _ => "This name can't be used".to_owned(),
    }
}

/// One printable character, or its `U+00XX` form for a control character.
fn display_character(character: char) -> String {
    if character.is_control() {
        format!("U+{:04X}", u32::from(character))
    } else {
        character.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::dto::ProviderId;
    use engine_core::path::VfsPath;

    fn path() -> VfsPath {
        // A host-specific absolute path: `/secret/place` is relative on Windows.
        VfsPath::new(ProviderId::new("local"), std::env::temp_dir()).expect("absolute path")
    }

    fn every_error() -> Vec<EngineError> {
        let kinds = [
            IoKind::DiskFull,
            IoKind::ReadOnly,
            IoKind::TimedOut,
            IoKind::Busy,
            IoKind::Other,
        ];

        let mut errors = vec![
            EngineError::NotFound { path: path() },
            EngineError::PermissionDenied { path: path() },
            EngineError::NotDirectory { path: path() },
            EngineError::IsDirectory { path: path() },
            EngineError::InvalidPath {
                path: "/secret/place".to_owned(),
                reason: "a reason".to_owned(),
            },
            EngineError::unsupported("watch"),
            EngineError::Cancelled,
            EngineError::Internal {
                message: "a diagnostic".to_owned(),
            },
            EngineError::AlreadyExists { path: path() },
            EngineError::InvalidName {
                name: "con".to_owned(),
                reason: NameRule::ReservedName,
            },
            EngineError::DestinationInsideSource {
                source_dir: path(),
                destination: path(),
            },
        ];

        for kind in kinds {
            errors.push(EngineError::Io {
                kind,
                message: "a diagnostic".to_owned(),
            });
        }

        errors
    }

    fn every_rule() -> Vec<NameRule> {
        vec![
            NameRule::Empty,
            NameRule::DotOrDotDot,
            NameRule::Separator,
            NameRule::Nul,
            NameRule::ForbiddenCharacter(':'),
            NameRule::ForbiddenCharacter('\u{0007}'),
            NameRule::ReservedName,
            NameRule::TrailingDotOrSpace,
            NameRule::TooLong,
        ]
    }

    #[test]
    fn cannot_open_matches_every_row_of_the_table() {
        let cases = [
            (
                EngineError::NotFound { path: path() },
                "This folder no longer exists",
            ),
            (
                EngineError::PermissionDenied { path: path() },
                "You don't have permission to open this folder",
            ),
            (
                EngineError::NotDirectory { path: path() },
                "This is not a folder",
            ),
            (
                EngineError::invalid_path("x", "y"),
                "This path is not valid",
            ),
            (
                EngineError::unsupported("watch"),
                "This location can't be listed",
            ),
            (
                EngineError::io(IoKind::TimedOut, "m"),
                "The device is not responding",
            ),
            (
                EngineError::io(IoKind::Busy, "m"),
                "This folder is in use by another program",
            ),
            (
                EngineError::io(IoKind::DiskFull, "m"),
                "The device is not ready",
            ),
            (
                EngineError::io(IoKind::ReadOnly, "m"),
                "The device is not ready",
            ),
            (
                EngineError::io(IoKind::Other, "m"),
                "The device is not ready",
            ),
            (EngineError::Cancelled, "Opening this folder was cancelled"),
            (
                EngineError::Internal {
                    message: "m".to_owned(),
                },
                "Something went wrong inside Morph",
            ),
            (
                EngineError::AlreadyExists { path: path() },
                "This folder can't be opened",
            ),
            (
                EngineError::IsDirectory { path: path() },
                "This folder can't be opened",
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(cannot_open(&error), expected, "{error}");
        }
    }

    #[test]
    fn cannot_open_is_total_and_leaks_no_text() {
        for error in every_error() {
            let message = cannot_open(&error);
            assert!(!message.is_empty());
            assert!(!message.contains("/secret/place"), "{message}");
            assert!(!message.contains("a diagnostic"), "{message}");
            assert!(!message.contains("a reason"), "{message}");
        }
    }

    #[test]
    fn short_reason_matches_every_row_of_the_table() {
        let style = PathStyle::Unix;
        let cases = [
            (
                EngineError::NotFound { path: path() },
                "It no longer exists",
            ),
            (
                EngineError::PermissionDenied { path: path() },
                "Permission denied",
            ),
            (
                EngineError::AlreadyExists { path: path() },
                "An item with this name already exists",
            ),
            (
                EngineError::DestinationInsideSource {
                    source_dir: path(),
                    destination: path(),
                },
                "A folder can't be copied or moved into itself",
            ),
            (
                EngineError::NotDirectory { path: path() },
                "It is not a folder",
            ),
            (EngineError::IsDirectory { path: path() }, "It is a folder"),
            (EngineError::invalid_path("x", "y"), "The path is not valid"),
            (
                EngineError::unsupported("watch"),
                "This location doesn't support it",
            ),
            (EngineError::io(IoKind::DiskFull, "m"), "The disk is full"),
            (
                EngineError::io(IoKind::ReadOnly, "m"),
                "The location is read-only",
            ),
            (
                EngineError::io(IoKind::TimedOut, "m"),
                "The device is not responding",
            ),
            (
                EngineError::io(IoKind::Busy, "m"),
                "It is in use by another program",
            ),
            (
                EngineError::io(IoKind::Other, "m"),
                "A device error occurred",
            ),
            (EngineError::Cancelled, "Cancelled"),
            (
                EngineError::Internal {
                    message: "m".to_owned(),
                },
                "Something went wrong inside Morph",
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(short_reason(&error, style), expected, "{error}");
        }
    }

    #[test]
    fn short_reason_is_total_and_leaks_no_text() {
        for style in [PathStyle::Unix, PathStyle::Windows] {
            for error in every_error() {
                let reason = short_reason(&error, style);
                assert!(!reason.is_empty());
                assert!(!reason.contains("/secret/place"), "{reason}");
                assert!(!reason.contains("a diagnostic"), "{reason}");
                assert!(!reason.contains("a reason"), "{reason}");
            }
        }
    }

    #[test]
    fn name_rule_matches_every_row_on_both_styles() {
        let expected_unix = [
            (NameRule::Empty, "Enter a name"),
            (
                NameRule::DotOrDotDot,
                "\".\" and \"..\" can't be used as names",
            ),
            (NameRule::Separator, "Names can't contain \"/\""),
            (NameRule::Nul, "Names can't contain a NUL character"),
            (
                NameRule::ForbiddenCharacter(':'),
                "Names can't contain \":\" on Windows",
            ),
            (
                NameRule::ForbiddenCharacter('\u{0007}'),
                "Names can't contain \"U+0007\" on Windows",
            ),
            (NameRule::ReservedName, "This name is reserved by Windows"),
            (
                NameRule::TrailingDotOrSpace,
                "Names can't end with a dot or a space on Windows",
            ),
            (NameRule::TooLong, "This name is too long"),
        ];

        for (rule, expected) in expected_unix {
            assert_eq!(name_rule(rule, PathStyle::Unix), expected, "{rule:?}");
        }
        assert_eq!(
            name_rule(NameRule::Separator, PathStyle::Windows),
            "Names can't contain \"/\" or \"\\\""
        );
    }

    #[test]
    fn name_rule_is_non_empty_for_every_rule() {
        for style in [PathStyle::Unix, PathStyle::Windows] {
            for rule in every_rule() {
                assert!(!name_rule(rule, style).is_empty());
            }
        }
    }

    // Feature: view-primitives, Property 15: Wording is total and path-free
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn wording_is_total_and_path_free(
            variant in 0usize..14,
            character in proptest::prelude::any::<char>(),
        ) {
            let error = match variant {
                0 => EngineError::NotFound { path: path() },
                1 => EngineError::PermissionDenied { path: path() },
                2 => EngineError::NotDirectory { path: path() },
                3 => EngineError::IsDirectory { path: path() },
                4 => EngineError::invalid_path("/secret/place", "a reason"),
                5 => EngineError::unsupported("watch"),
                6 => EngineError::io(IoKind::TimedOut, "a diagnostic"),
                7 => EngineError::io(IoKind::Busy, "a diagnostic"),
                8 => EngineError::io(IoKind::DiskFull, "a diagnostic"),
                9 => EngineError::Cancelled,
                10 => EngineError::Internal { message: "a diagnostic".to_owned() },
                11 => EngineError::AlreadyExists { path: path() },
                12 => EngineError::InvalidName { name: "n".to_owned(), reason: NameRule::TooLong },
                _ => EngineError::DestinationInsideSource { source_dir: path(), destination: path() },
            };

            let cannot = cannot_open(&error);
            let short = short_reason(&error, PathStyle::Windows);
            proptest::prop_assert!(!cannot.is_empty());
            proptest::prop_assert!(!short.is_empty());
            proptest::prop_assert!(!cannot.contains("/secret/place"));
            proptest::prop_assert!(!short.contains("/secret/place"));
            proptest::prop_assert!(!cannot.contains("a diagnostic"));
            proptest::prop_assert!(!short.contains("a diagnostic"));

            let message = name_rule(NameRule::ForbiddenCharacter(character), PathStyle::Windows);
            let expected = if character.is_control() {
                format!("U+{:04X}", u32::from(character))
            } else {
                character.to_string()
            };
            proptest::prop_assert!(!message.is_empty());
            proptest::prop_assert!(message.contains(&expected));
        }
    }
}
