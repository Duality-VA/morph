//! Directory enumeration over [`std::fs::ReadDir`].

use std::fs;
use std::path::PathBuf;

use engine_fs_local::spi::{DirCursor, PlatformEntry, PlatformError, PlatformResult};

use crate::meta::meta_from;

/// A [`DirCursor`] over one open Linux directory.
///
/// Holds the only OS handle that may leave the crate — owned by whatever
/// `LocalFs` listing is paging — and releases it when dropped.
pub(crate) struct LinuxDirCursor {
    /// The directory being read, needed only to read symlink targets.
    dir: PathBuf,
    /// The open directory stream. [`fs::ReadDir`] never yields `.` or `..`,
    /// so the cursor needs no filtering of its own.
    entries: fs::ReadDir,
    /// Set once the stream ended, so later calls stay empty.
    exhausted: bool,
}

impl LinuxDirCursor {
    /// A cursor over an already-open stream. `dir` is the path the stream was
    /// opened from.
    pub(crate) fn new(dir: PathBuf, entries: fs::ReadDir) -> Self {
        Self {
            dir,
            entries,
            exhausted: false,
        }
    }
}

impl DirCursor for LinuxDirCursor {
    fn next_batch(&mut self, max: usize) -> PlatformResult<Vec<PlatformEntry>> {
        // An empty vector means exhaustion in the SPI, so a zero-sized request
        // can only be answered by ending the enumeration. `LocalFs` never asks
        // for zero (it clamps a batch to at least one).
        if self.exhausted || max == 0 {
            self.exhausted = true;
            return Ok(Vec::new());
        }

        let mut batch = Vec::new();
        while batch.len() < max {
            match self.entries.next() {
                None => {
                    self.exhausted = true;
                    break;
                }
                Some(Err(err)) => return Err(PlatformError::from_io(&err)),
                Some(Ok(entry)) => {
                    // Native bytes, never a lossy conversion.
                    let name = entry.file_name();
                    // `DirEntry::metadata` stats the name relative to the open
                    // directory and does not follow a symlink. When it fails
                    // (the entry vanished), report no metadata: `LocalFs` then
                    // makes its own `lstat`, which reports or skips the entry
                    // with context.
                    let meta = entry
                        .metadata()
                        .ok()
                        .map(|md| meta_from(&md, Some(&name), &self.dir.join(&name)));
                    batch.push(PlatformEntry { name, meta });
                }
            }
        }
        Ok(batch)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;
    use std::ffi::{OsStr, OsString};
    use std::fs::{self, File};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use tempfile::TempDir;

    use super::*;
    use engine_core::EntryKind;

    /// A temporary directory that holds `names` as empty files.
    fn dir_with(names: &[&str]) -> TempDir {
        let dir = TempDir::new().expect("test setup: temp dir");
        for name in names {
            File::create(dir.path().join(name)).expect("test setup: create file");
        }
        dir
    }

    fn cursor(path: &Path) -> LinuxDirCursor {
        LinuxDirCursor::new(
            path.to_path_buf(),
            fs::read_dir(path).expect("test setup: read_dir"),
        )
    }

    fn names(batch: &[PlatformEntry]) -> BTreeSet<OsString> {
        batch.iter().map(|entry| entry.name.clone()).collect()
    }

    #[test]
    fn batches_never_exceed_the_requested_maximum() {
        let dir = dir_with(&["a", "b", "c", "d", "e", "f", "g"]);
        for max in [1, 3, 7] {
            let mut cursor = cursor(dir.path());
            let mut total = 0;
            loop {
                let batch = cursor.next_batch(max).expect("next_batch");
                assert!(batch.len() <= max, "batch larger than {max}");
                if batch.is_empty() {
                    break;
                }
                total += batch.len();
            }
            assert_eq!(total, 7, "max {max}");
        }
    }

    #[test]
    fn exhaustion_is_sticky() {
        let dir = dir_with(&["a"]);
        let mut cursor = cursor(dir.path());
        assert_eq!(cursor.next_batch(8).expect("next_batch").len(), 1);
        assert!(cursor.next_batch(8).expect("next_batch").is_empty());
        // A zero request after exhaustion also stays empty.
        assert!(cursor.next_batch(0).expect("next_batch").is_empty());
        assert!(cursor.next_batch(8).expect("next_batch").is_empty());
    }

    #[test]
    fn zero_returns_empty_and_exhausts() {
        let dir = dir_with(&["a", "b"]);
        let mut cursor = cursor(dir.path());
        assert!(cursor.next_batch(0).expect("next_batch").is_empty());
        // Two entries existed, so an empty answer can only mean exhaustion.
        assert!(cursor.next_batch(8).expect("next_batch").is_empty());
    }

    #[test]
    fn names_are_native_and_metadata_is_filled() {
        let dir = dir_with(&["a.txt", ".hidden"]);
        let mut cursor = cursor(dir.path());
        let batch = cursor.next_batch(8).expect("next_batch");
        assert_eq!(
            names(&batch),
            BTreeSet::from([OsString::from("a.txt"), OsString::from(".hidden"),])
        );
        for entry in &batch {
            let meta = entry
                .meta
                .as_ref()
                .expect("metadata filled for every entry");
            assert_eq!(meta.kind, EntryKind::File);
            assert_eq!(meta.hidden, entry.name.as_bytes().starts_with(b"."));
        }
    }

    #[test]
    fn non_utf8_names_are_kept_byte_for_byte() {
        let dir = TempDir::new().expect("test setup: temp dir");
        let name = OsStr::from_bytes(b"bad\xffname");
        File::create(dir.path().join(name)).expect("test setup: create file");

        let batch = cursor(dir.path()).next_batch(8).expect("next_batch");
        assert_eq!(batch.len(), 1);
        assert_eq!(batch[0].name.as_bytes(), b"bad\xffname");
    }

    #[test]
    fn symlink_metadata_is_not_followed() {
        let dir = TempDir::new().expect("test setup: temp dir");
        let target = dir.path().join("target.txt");
        fs::write(&target, b"x").expect("test setup: write");
        std::os::unix::fs::symlink(&target, dir.path().join("link")).expect("test setup: symlink");

        let batch = cursor(dir.path()).next_batch(8).expect("next_batch");
        let link = batch
            .iter()
            .find(|entry| entry.name == OsStr::new("link"))
            .expect("link listed");
        let meta = link.meta.as_ref().expect("metadata filled");
        assert_eq!(meta.kind, EntryKind::Symlink);
        assert_eq!(meta.link_target, Some(PathBuf::from(&target)));
    }

    #[test]
    fn dropping_a_cursor_releases_the_stream_without_panicking() {
        let dir = dir_with(&["a"]);
        let mut cursor = cursor(dir.path());
        // Partially consume, then drop mid-stream.
        let _ = cursor.next_batch(1).expect("next_batch");
        drop(cursor);
    }
}
