//! The assistant's top-level error taxonomy.
//!
//! Errors that belong to a narrower concern get their own type later:
//! `ProviderError`, `ToolError`, `PermissionError`, `KeyStoreError` and
//! `StoreError`. [`AssistantError`] covers the failures that span a request or
//! a runtime lifecycle, so callers never have to inspect a string.

use std::result;

/// Convenience alias for results produced by the assistant host.
pub type Result<T> = result::Result<T, AssistantError>;

/// A failure of the assistant runtime or of a request it cannot accept.
///
/// The variant set is `#[non_exhaustive]`: this type crosses into the Shell, so
/// a new case must be an additive change rather than a breaking one for every
/// downstream `match`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AssistantError {
    /// The caller supplied a value the assistant cannot use.
    #[error("invalid assistant input: {message}")]
    InvalidInput {
        /// A short, user-safe explanation of what was wrong.
        message: String,
    },
    /// The runtime is no longer accepting requests.
    #[error("the assistant is not running")]
    NotRunning,
    /// A turn or request was cancelled before it finished.
    #[error("the request was cancelled")]
    Cancelled,
}

impl AssistantError {
    /// Build an [`AssistantError::InvalidInput`] from a displayable message.
    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::InvalidInput {
            message: message.into(),
        }
    }
}
