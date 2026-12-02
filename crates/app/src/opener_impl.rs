//! The Opener: opening one resolved path in the platform's default
//! application (design "Opening files", OD1).
//!
//! The trait exists so the e2e suite can install a recording fake. The default
//! implementation calls `opener::open` with the native path of the `VfsPath`
//! that `Runtime::resolve` returned, as one OS argument and never as a shell
//! command line (Requirements 22.4, 22.5, 22.6).

use engine_core::VfsPath;

/// Why a path could not be opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenError {
    /// The platform's message, for the notification.
    message: String,
}

impl OpenError {
    /// Wraps one platform message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// The message.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

impl std::fmt::Display for OpenError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for OpenError {}

/// Opens a resolved path in its default application.
pub trait Opener: Send + Sync {
    /// Opens `path`.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError`] when the platform has no default application or
    /// the launch failed.
    fn open(&self, path: &VfsPath) -> Result<(), OpenError>;

    /// Opens one `http` or `https` URL in the default browser.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError`] when the platform has no browser or the launch
    /// failed.
    fn open_url(&self, url: &str) -> Result<(), OpenError> {
        opener::open_browser(url).map_err(|error| OpenError::new(error.to_string()))
    }

    /// Opens one checked URI with the platform's handler for its scheme.
    ///
    /// # Errors
    ///
    /// Returns [`OpenError`] when the platform has no handler or it failed.
    fn open_uri(&self, uri: &crate::uri::CheckedUri) -> Result<(), OpenError> {
        match uri.scheme() {
            crate::uri::Scheme::Http | crate::uri::Scheme::Https => {
                opener::open_browser(uri.as_str())
            }
            crate::uri::Scheme::Steam => opener::open(uri.as_str()),
        }
        .map_err(|error| OpenError::new(error.to_string()))
    }
}

/// The default implementation over the `opener` crate (OD1).
#[derive(Clone, Copy, Debug, Default)]
pub struct SystemOpener;

impl Opener for SystemOpener {
    fn open(&self, path: &VfsPath) -> Result<(), OpenError> {
        opener::open(path.as_path()).map_err(|error| OpenError::new(error.to_string()))
    }
}
