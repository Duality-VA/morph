//! A recording Opener the e2e suite installs instead of the real one
//! (Requirement 22).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use engine_core::VfsPath;
use morph::opener_impl::{OpenError, Opener};

/// Records every path it is asked to open, and can fail on demand.
#[derive(Debug, Default)]
pub struct RecordingOpener {
    opened: Mutex<Vec<String>>,
    uris: Mutex<Vec<String>>,
    fail: AtomicBool,
}

impl RecordingOpener {
    /// The paths opened so far, in order.
    #[must_use]
    pub fn opened(&self) -> Vec<String> {
        self.opened
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// The URIs opened so far, in order.
    #[must_use]
    pub fn uris(&self) -> Vec<String> {
        self.uris
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Makes every later `open` fail.
    pub fn fail(&self) {
        self.fail.store(true, Ordering::SeqCst);
    }
}

impl Opener for RecordingOpener {
    fn open(&self, path: &VfsPath) -> Result<(), OpenError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(OpenError::new("no application is registered"));
        }
        self.opened
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(path.display());
        Ok(())
    }

    fn open_uri(&self, uri: &morph::uri::CheckedUri) -> Result<(), OpenError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(OpenError::new("no handler is registered"));
        }
        self.uris
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(uri.as_str().to_owned());
        Ok(())
    }
}
