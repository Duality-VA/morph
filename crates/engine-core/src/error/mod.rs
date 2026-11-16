//! The engine's error taxonomy.
//!
//! Errors are typed and stable so callers can match on them. Plugins and the UI
//! must never parse an error string to decide what happened.

use crate::path::VfsPath;

/// Convenience alias for results produced by the engine.
pub type Result<T> = std::result::Result<T, EngineError>;

/// Everything that can go wrong in the engine's data layer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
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
    /// The path could not be normalised or is not usable.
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
    /// The provider cannot perform this operation yet.
    #[error("unsupported operation: {operation}")]
    Unsupported {
        /// Name of the operation.
        operation: String,
    },
    /// A classified platform failure.
    #[error("io error: {message}")]
    Io {
        /// Diagnostic message; never a raw platform error type.
        message: String,
    },
    /// The request was abandoned before it finished.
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
    pub fn invalid_path(path: impl std::fmt::Display, reason: impl Into<String>) -> Self {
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
}
