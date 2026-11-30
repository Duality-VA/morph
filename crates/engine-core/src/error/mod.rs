//! The engine's error taxonomy.
//!
//! Errors are typed and stable so callers can match on them. Plugins and the UI
//! must never parse an error string to decide what happened.

use std::fmt;

use crate::path::VfsPath;

/// Convenience alias for results produced by the engine.
pub type Result<T> = std::result::Result<T, EngineError>;

/// The classified cause of an [`EngineError::Io`] failure.
///
/// The operating system reports far more error codes than the engine exposes;
/// a provider maps the ones that change what a caller should do into these
/// kinds and lumps the rest into [`IoKind::Other`]. Without this, every I/O
/// failure would be a string, and "disk is full" would be indistinguishable
/// from "the device went away".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum IoKind {
    /// The volume has no space left.
    DiskFull,
    /// The volume is mounted read-only.
    ReadOnly,
    /// The request exceeded a timeout.
    TimedOut,
    /// The resource is locked or in use by another process.
    Busy,
    /// A classified failure with no more specific kind.
    Other,
}

impl fmt::Display for IoKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let label = match self {
            Self::DiskFull => "disk full",
            Self::ReadOnly => "read-only",
            Self::TimedOut => "timed out",
            Self::Busy => "busy",
            Self::Other => "other",
        };
        f.write_str(label)
    }
}

/// Why a name was refused by a platform's filename rules.
///
/// The rules are checked in the order the variants are declared: `Empty`,
/// `DotOrDotDot`, `Nul`, `Separator`, `ForbiddenCharacter`, `ReservedName`,
/// `TrailingDotOrSpace`, `TooLong`. A name that breaks several rules reports
/// the first one in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NameRule {
    /// The name has no bytes.
    Empty,
    /// The name is `.` or `..`.
    DotOrDotDot,
    /// The name contains a path separator.
    Separator,
    /// The name contains a NUL character.
    Nul,
    /// The name contains a character the platform forbids.
    ForbiddenCharacter(char),
    /// The name is reserved by Windows.
    ReservedName,
    /// The name ends in a dot or a space.
    TrailingDotOrSpace,
    /// The name is longer than the platform allows.
    TooLong,
}

impl fmt::Display for NameRule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("a name can't be empty"),
            Self::DotOrDotDot => f.write_str("\".\" and \"..\" are reserved"),
            Self::Separator => f.write_str("names can't contain a path separator"),
            Self::Nul => f.write_str("names can't contain a NUL character"),
            Self::ForbiddenCharacter(c) if c.is_control() => {
                write!(f, "names can't contain 'U+{:04X}'", *c as u32)
            }
            Self::ForbiddenCharacter(c) => write!(f, "names can't contain '{c}'"),
            Self::ReservedName => f.write_str("this name is reserved by Windows"),
            Self::TrailingDotOrSpace => f.write_str("names can't end with a dot or a space"),
            Self::TooLong => f.write_str("the name is too long"),
        }
    }
}

/// Everything that can go wrong in the engine's data layer.
///
/// Marked `#[non_exhaustive]`: this type crosses the plugin boundary, so a new
/// variant must be an additive change rather than a breaking one for every
/// downstream `match`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum EngineError {
    /// The path does not exist.
    #[error("path not found: {path}")]
    NotFound {
        /// The path that was not found.
        path: VfsPath,
    },
    /// The caller is not allowed to touch the path.
    #[error("permission denied: {path}")]
    PermissionDenied {
        /// The path that was denied.
        path: VfsPath,
    },
    /// The input could not be turned into a usable path.
    ///
    /// This variant deliberately holds a `String` rather than a [`VfsPath`]:
    /// it is the variant that reports inputs that failed to *become* a
    /// `VfsPath`, so no valid handle exists to carry. Construct it through
    /// [`EngineError::invalid_path`].
    #[error("invalid path {path}: {reason}")]
    InvalidPath {
        /// Lossy representation of the rejected input.
        path: String,
        /// Why it was rejected.
        reason: String,
    },
    /// A directory operation targeted a file.
    #[error("not a directory: {path}")]
    NotDirectory {
        /// The offending path.
        path: VfsPath,
    },
    /// A file operation targeted a directory.
    #[error("is a directory: {path}")]
    IsDirectory {
        /// The offending path.
        path: VfsPath,
    },
    /// The provider cannot perform this operation.
    #[error("unsupported operation: {operation}")]
    Unsupported {
        /// Name of the operation.
        operation: String,
    },
    /// A classified platform failure.
    #[error("io error ({kind}): {message}")]
    Io {
        /// What kind of failure the provider classified it as.
        kind: IoKind,
        /// Diagnostic message; never a raw platform error type.
        message: String,
    },
    /// The request was abandoned before it finished.
    ///
    /// `LocalFs` produces this when runtime shutdown cancels the blocking task
    /// behind a call. A caller that drops its own future simply stops waiting
    /// and does not receive this variant.
    #[error("cancelled")]
    Cancelled,
    /// A contract violation inside the engine.
    #[error("internal error: {message}")]
    Internal {
        /// What went wrong.
        message: String,
    },
    /// Something already exists at a path a creating call targeted.
    #[error("already exists: {path}")]
    AlreadyExists {
        /// The taken path.
        path: VfsPath,
    },
    /// A name broke the platform's filename rules.
    #[error("invalid name {name:?}: {reason}")]
    InvalidName {
        /// The rejected name, as the caller supplied it.
        name: String,
        /// The first rule it broke.
        reason: NameRule,
    },
    /// A copy or move would place a directory inside itself.
    ///
    /// The first field is `source_dir` rather than `source` because
    /// `thiserror` treats any field named `source` as the error's cause and
    /// requires it to implement [`std::error::Error`], which [`VfsPath`] does
    /// not. It is always a directory, because only a directory can contain
    /// the destination.
    #[error("cannot copy or move {source_dir} into {destination}, which is inside it")]
    DestinationInsideSource {
        /// The source directory that contains the destination.
        source_dir: VfsPath,
        /// The destination that lies inside it.
        destination: VfsPath,
    },
    /// An operation refused input larger than its configured limit.
    ///
    /// The domain-neutral shape lets file writes, reads and future bounded
    /// operations share one stable code without inventing a variant each.
    #[error("{operation} refused: {actual} bytes exceeds the {limit}-byte limit")]
    TooLarge {
        /// Name of the operation that refused the input.
        operation: String,
        /// The configured maximum in bytes.
        limit: u64,
        /// The size of the input the caller supplied.
        actual: u64,
    },
}

impl EngineError {
    /// Builds an [`EngineError::InvalidPath`] from a rejected input.
    pub fn invalid_path(path: impl fmt::Display, reason: impl Into<String>) -> Self {
        Self::InvalidPath {
            path: path.to_string(),
            reason: reason.into(),
        }
    }

    /// Builds an [`EngineError::Unsupported`] for an operation a provider lacks.
    pub fn unsupported(operation: impl Into<String>) -> Self {
        Self::Unsupported {
            operation: operation.into(),
        }
    }

    /// Builds an [`EngineError::Io`] with a classified kind.
    pub fn io(kind: IoKind, message: impl Into<String>) -> Self {
        Self::Io {
            kind,
            message: message.into(),
        }
    }

    /// The stable code for this variant: its name.
    ///
    /// This is the value the plugin boundary promises: codes are the
    /// `EngineError` variant names, so a plugin never parses a message.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound { .. } => "NotFound",
            Self::PermissionDenied { .. } => "PermissionDenied",
            Self::InvalidPath { .. } => "InvalidPath",
            Self::NotDirectory { .. } => "NotDirectory",
            Self::IsDirectory { .. } => "IsDirectory",
            Self::Unsupported { .. } => "Unsupported",
            Self::Io { .. } => "Io",
            Self::Cancelled => "Cancelled",
            Self::Internal { .. } => "Internal",
            Self::AlreadyExists { .. } => "AlreadyExists",
            Self::InvalidName { .. } => "InvalidName",
            Self::DestinationInsideSource { .. } => "DestinationInsideSource",
            Self::TooLarge { .. } => "TooLarge",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dto::ProviderId;

    fn path() -> VfsPath {
        VfsPath::new(ProviderId::new("local"), std::env::temp_dir()).unwrap()
    }

    /// Every variant renders without panicking and names what went wrong.
    /// These strings reach logs and the UI, so they are part of the contract.
    #[test]
    fn every_variant_renders_a_useful_message() {
        let cases: Vec<(EngineError, &str)> = vec![
            (EngineError::NotFound { path: path() }, "path not found: "),
            (
                EngineError::PermissionDenied { path: path() },
                "permission denied: ",
            ),
            (
                EngineError::invalid_path("a/../..", "escapes the base"),
                "invalid path a/../..: escapes the base",
            ),
            (
                EngineError::NotDirectory { path: path() },
                "not a directory: ",
            ),
            (
                EngineError::IsDirectory { path: path() },
                "is a directory: ",
            ),
            (
                EngineError::unsupported("watch"),
                "unsupported operation: watch",
            ),
            (
                EngineError::io(IoKind::DiskFull, "no space left"),
                "io error (disk full): no space left",
            ),
            (EngineError::Cancelled, "cancelled"),
            (
                EngineError::Internal {
                    message: "bad state".into(),
                },
                "internal error: bad state",
            ),
            (
                EngineError::AlreadyExists { path: path() },
                "already exists: ",
            ),
            (
                EngineError::InvalidName {
                    name: "con".into(),
                    reason: NameRule::ReservedName,
                },
                "invalid name \"con\": this name is reserved by Windows",
            ),
            (
                EngineError::DestinationInsideSource {
                    source_dir: path(),
                    destination: path(),
                },
                "which is inside it",
            ),
            (
                EngineError::TooLarge {
                    operation: "write_file".into(),
                    limit: 1024,
                    actual: 2048,
                },
                "write_file refused: 2048 bytes exceeds the 1024-byte limit",
            ),
        ];

        for (error, expected) in cases {
            let rendered = error.to_string();
            assert!(
                rendered.contains(expected),
                "expected {rendered:?} to contain {expected:?}"
            );
        }
    }

    /// Every `NameRule` message is a sentence the rename dialog can show.
    #[test]
    fn name_rules_render_their_message() {
        let cases = [
            (NameRule::Empty, "a name can't be empty"),
            (NameRule::DotOrDotDot, "\".\" and \"..\" are reserved"),
            (NameRule::Separator, "names can't contain a path separator"),
            (NameRule::Nul, "names can't contain a NUL character"),
            (NameRule::ForbiddenCharacter('?'), "names can't contain '?'"),
            (
                NameRule::ForbiddenCharacter('\u{1f}'),
                "names can't contain 'U+001F'",
            ),
            (NameRule::ReservedName, "this name is reserved by Windows"),
            (
                NameRule::TrailingDotOrSpace,
                "names can't end with a dot or a space",
            ),
            (NameRule::TooLong, "the name is too long"),
        ];
        for (rule, expected) in cases {
            assert_eq!(rule.to_string(), expected);
        }
    }

    /// `code()` is the stable value plugins match on, so every variant needs
    /// its own. The list is written out by hand so a new variant is a
    /// deliberate edit here.
    #[test]
    fn every_variant_has_a_distinct_code() {
        let variants: Vec<EngineError> = vec![
            EngineError::NotFound { path: path() },
            EngineError::PermissionDenied { path: path() },
            EngineError::invalid_path("x", "r"),
            EngineError::NotDirectory { path: path() },
            EngineError::IsDirectory { path: path() },
            EngineError::unsupported("op"),
            EngineError::io(IoKind::Other, "m"),
            EngineError::Cancelled,
            EngineError::Internal {
                message: "m".into(),
            },
            EngineError::AlreadyExists { path: path() },
            EngineError::InvalidName {
                name: "n".into(),
                reason: NameRule::Empty,
            },
            EngineError::DestinationInsideSource {
                source_dir: path(),
                destination: path(),
            },
            EngineError::TooLarge {
                operation: "write_file".into(),
                limit: 1,
                actual: 2,
            },
        ];
        let codes: Vec<&str> = variants.iter().map(EngineError::code).collect();
        for (index, code) in codes.iter().enumerate() {
            assert!(!code.is_empty());
            assert!(
                !codes[index + 1..].contains(code),
                "duplicate code {code:?}"
            );
        }
        assert_eq!(codes.len(), 13);
    }

    #[test]
    fn io_kinds_are_distinguishable_without_parsing_messages() {
        let full = EngineError::io(IoKind::DiskFull, "same message");
        let busy = EngineError::io(IoKind::Busy, "same message");

        assert_ne!(full, busy);
        match full {
            EngineError::Io { kind, .. } => assert_eq!(kind, IoKind::DiskFull),
            other => panic!("expected Io, got {other:?}"),
        }
    }
}
