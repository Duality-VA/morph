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

use crate::meta::to_platform_meta;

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

    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        // `read_dir` follows a directory symlink, which is the intended
        // behaviour: opening a directory is navigation. A file yields
        // `NotADirectory` from the OS and maps to `PlatformError::NotDirectory`.
        let entries = std::fs::read_dir(path).map_err(|err| PlatformError::from_io(&err))?;
        Ok(Box::new(crate::cursor::WindowsDirCursor::new(entries)))
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        // `symlink_metadata` is the Windows equivalent of `lstat`: it reports the
        // reparse point itself rather than its target.
        let meta = std::fs::symlink_metadata(path).map_err(|err| PlatformError::from_io(&err))?;
        Ok(to_platform_meta(path, &meta))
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

    #[test]
    fn lstat_reports_a_directory() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let meta = platform.lstat(dir.path()).expect("lstat of a directory");
        assert_eq!(meta.kind, engine_core::EntryKind::Directory);
        assert_eq!(meta.size, None);
    }

    #[test]
    fn lstat_of_a_missing_path_is_not_found() {
        let platform = WindowsPlatform::new();
        let missing = std::path::Path::new(r"C:\__morph_absent__\nope.txt");
        let error = platform.lstat(missing).expect_err("path does not exist");
        assert_eq!(error, PlatformError::NotFound);
    }

    #[test]
    fn open_dir_lists_a_real_directory() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        std::fs::write(dir.path().join("one.txt"), b"x").expect("write");

        let mut cursor = platform.open_dir(dir.path()).expect("open_dir");
        let batch = cursor.next_batch(10).expect("first batch");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].name, "one.txt");
    }

    #[test]
    fn open_dir_of_a_file_is_not_directory() {
        let platform = WindowsPlatform::new();
        let dir = tempfile::tempdir().expect("temp dir");
        let file = dir.path().join("file.txt");
        std::fs::write(&file, b"x").expect("write");

        let error = platform
            .open_dir(&file)
            .err()
            .expect("a file is not a directory");
        assert_eq!(error, PlatformError::NotDirectory);
    }

    #[test]
    fn open_dir_of_a_missing_path_is_not_found() {
        let platform = WindowsPlatform::new();
        let error = platform
            .open_dir(std::path::Path::new(r"C:\__morph_absent__"))
            .err()
            .expect("path does not exist");
        assert_eq!(error, PlatformError::NotFound);
    }
}
