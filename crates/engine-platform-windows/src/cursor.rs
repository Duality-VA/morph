//! `WindowsDirCursor`: streaming enumeration over `std::fs::ReadDir`.
//!
//! The cursor is the only place an OS handle may live; dropping it releases the
//! handle. `LocalFs` owns the cursor and drops it when a listing is abandoned.
//!
//! # Obligations honoured here
//!
//! - It never yields `.` or `..`; `ReadDir` does not produce them.
//! - `next_batch` never returns more than `max` entries.
//! - Once it returns an empty vector, every later call also returns an empty
//!   vector: `ReadDir` stays `None` at the end of a directory.
//! - Dropping releases the handle, because `ReadDir` owns it.

use std::fs::ReadDir;

use engine_fs_local::spi::{DirCursor, PlatformEntry, PlatformError, PlatformResult};

use crate::error::platform_error;
use crate::meta::to_platform_meta;

/// A live directory enumeration.
///
/// Enumeration is lazy: `ReadDir` pulls one entry per call, so a folder with
/// 300,000 entries costs one batch at a time rather than one allocation.
#[derive(Debug)]
pub(crate) struct WindowsDirCursor {
    entries: ReadDir,
}

impl WindowsDirCursor {
    /// Wraps an open directory handle.
    pub(crate) fn new(entries: ReadDir) -> Self {
        Self { entries }
    }
}

impl DirCursor for WindowsDirCursor {
    fn next_batch(&mut self, max: usize) -> PlatformResult<Vec<PlatformEntry>> {
        // EFL always asks for at least one entry (`fill` clamps to `MIN_BATCH`).
        // A zero-sized batch could make progress impossible, and returning an
        // empty vector would wrongly claim the directory is exhausted.
        if max == 0 {
            return Err(PlatformError::Unsupported {
                operation: "next_batch(0): a zero-sized batch cannot make progress".to_owned(),
            });
        }

        let mut batch = Vec::new();
        while batch.len() < max {
            let Some(entry) = self.entries.next() else {
                break;
            };
            let entry = entry.map_err(|err| platform_error(&err))?;

            // `DirEntry::metadata` does not follow a symlink, and on Windows it
            // costs nothing extra: the data arrived with the directory batch.
            // The enumerated name is already the stored spelling, so a link
            // needs no extra lookup here.
            let name = entry.file_name();
            let meta = entry.metadata().ok().map(|meta| {
                let on_disk_name = meta.file_type().is_symlink().then(|| name.clone());
                to_platform_meta(&entry.path(), &meta, on_disk_name)
            });

            batch.push(PlatformEntry { name, meta });
        }
        Ok(batch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    fn cursor_for(dir: &Path) -> WindowsDirCursor {
        WindowsDirCursor::new(fs::read_dir(dir).expect("open fixture directory"))
    }

    fn names(batch: &[PlatformEntry]) -> BTreeSet<String> {
        batch
            .iter()
            .map(|entry| entry.name.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn yields_every_entry_once_with_metadata() {
        let dir = tempfile::tempdir().expect("temp dir");
        fs::write(dir.path().join("a.txt"), b"aaa").expect("write a");
        fs::write(dir.path().join("b.txt"), b"bb").expect("write b");
        fs::create_dir(dir.path().join("sub")).expect("create sub");

        let mut cursor = cursor_for(dir.path());
        let batch = cursor.next_batch(10).expect("first batch");

        assert_eq!(
            names(&batch),
            ["a.txt", "b.txt", "sub"]
                .iter()
                .map(|s| s.to_string())
                .collect::<BTreeSet<_>>()
        );
        assert!(
            batch.iter().all(|entry| entry.meta.is_some()),
            "listing must supply metadata so EFL needs no extra lstat"
        );

        let first = cursor.next_batch(10).expect("second batch");
        assert!(first.is_empty(), "the directory is exhausted");
        let again = cursor.next_batch(10).expect("third batch");
        assert!(again.is_empty(), "exhaustion is sticky");
    }

    #[test]
    fn never_returns_more_than_the_limit() {
        let dir = tempfile::tempdir().expect("temp dir");
        for i in 0..5 {
            fs::write(dir.path().join(format!("f{i}.txt")), b"x").expect("write");
        }

        let mut cursor = cursor_for(dir.path());
        let mut sizes = Vec::new();
        loop {
            let batch = cursor.next_batch(2).expect("batch");
            if batch.is_empty() {
                break;
            }
            assert!(batch.len() <= 2, "batch exceeded the limit");
            sizes.push(batch.len());
        }
        assert_eq!(sizes, vec![2, 2, 1]);
    }

    #[test]
    fn zero_limit_is_an_error_rather_than_a_false_end() {
        let dir = tempfile::tempdir().expect("temp dir");
        fs::write(dir.path().join("a.txt"), b"x").expect("write");
        let mut cursor = cursor_for(dir.path());
        assert!(matches!(
            cursor.next_batch(0),
            Err(PlatformError::Unsupported { .. })
        ));
    }
}
