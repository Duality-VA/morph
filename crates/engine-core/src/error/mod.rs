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
        ];

        for (error, expected) in cases {
            let rendered = error.to_string();
            assert!(
                rendered.contains(expected),
                "expected {rendered:?} to contain {expected:?}"
            );
        }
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
