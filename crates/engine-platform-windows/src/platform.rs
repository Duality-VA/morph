//! `WindowsPlatform`: the [`PlatformFs`] implementation for NTFS and Win32
//! volumes.
//!
//! The implementation is built one responsibility at a time; see the story's
//! implementation plan. Until a method lands it returns
//! [`PlatformError::Unsupported`], so `LocalFs` reports a typed error instead
//! of panicking.

use std::path::{Path, PathBuf};

use engine_fs_local::spi::{
    DirCursor, PlatformError, PlatformFs, PlatformMeta, PlatformRead, PlatformResult, PlatformRoot,
};

/// The Windows filesystem platform.
///
/// Holds no state yet. The final shape will carry nothing that cannot be shared
/// across threads: `PlatformFs` requires `Send + Sync + 'static`.
#[derive(Debug, Default, Clone, Copy)]
pub struct WindowsPlatform;

impl WindowsPlatform {
    /// Creates a platform handle.
    ///
    /// Cheap and infallible: no handles are opened until a method is called, so
    /// constructing this during application start cannot fail or block.
    pub fn new() -> Self {
        Self
    }
}

/// A typed "not implemented yet" error, so a half-built platform degrades into
/// an error rather than a panic.
fn not_implemented(operation: &str) -> PlatformError {
    PlatformError::Unsupported {
        operation: format!("engine-platform-windows: {operation} is not implemented yet"),
    }
}

impl PlatformFs for WindowsPlatform {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        Err(not_implemented("roots"))
    }

    fn open_dir(&self, _path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        Err(not_implemented("open_dir"))
    }

    fn lstat(&self, _path: &Path) -> PlatformResult<PlatformMeta> {
        Err(not_implemented("lstat"))
    }

    fn read_at(&self, _path: &Path, _offset: u64, _max_bytes: u64) -> PlatformResult<PlatformRead> {
        Err(not_implemented("read_at"))
    }

    fn canonicalize(&self, _path: &Path) -> PlatformResult<PathBuf> {
        Err(not_implemented("canonicalize"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync + 'static>() {}
        assert_send_sync::<WindowsPlatform>();
    }

    #[test]
    fn unimplemented_methods_return_unsupported_rather_than_panicking() {
        let platform = WindowsPlatform::new();
        let error = platform.roots().expect_err("roots is not implemented yet");
        assert!(
            matches!(error, PlatformError::Unsupported { .. }),
            "got {error:?}"
        );
    }
}
