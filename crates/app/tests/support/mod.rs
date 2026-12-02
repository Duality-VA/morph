//! Test support: materialise the committed `projects-src` fixture.
//!
//! The Node script does the same copy for a person. The tests do it here so
//! `make test` needs neither Node nor git.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, UNIX_EPOCH};

use async_trait::async_trait;
use engine_core::{
    DirectoryPage, Entry, FileReadResult, ListOptions, ProviderId, ReadOptions, Result, Root, Vfs,
    VfsPath, WatchHandle, WatchOptions,
};
use tempfile::TempDir;

/// A `Vfs` that records how long its calls took, so a budget measurement can
/// subtract the time the host pauses the Lua deadline for.
pub struct TimedVfs {
    inner: Arc<dyn Vfs>,
    /// Nanoseconds spent inside Vfs calls.
    pub nanos: Arc<AtomicU64>,
}

impl TimedVfs {
    #[must_use]
    pub fn new(inner: Arc<dyn Vfs>) -> Self {
        Self {
            inner,
            nanos: Arc::new(AtomicU64::new(0)),
        }
    }

    fn record(&self, start: Instant) {
        self.nanos
            .fetch_add(start.elapsed().as_nanos() as u64, Ordering::SeqCst);
    }
}

#[async_trait]
impl Vfs for TimedVfs {
    fn provider_id(&self) -> &ProviderId {
        self.inner.provider_id()
    }

    async fn roots(&self) -> Result<Vec<Root>> {
        let start = Instant::now();
        let result = self.inner.roots().await;
        self.record(start);
        result
    }

    async fn list(&self, path: &VfsPath, options: ListOptions) -> Result<DirectoryPage> {
        let start = Instant::now();
        let result = self.inner.list(path, options).await;
        self.record(start);
        result
    }

    async fn stat(&self, path: &VfsPath) -> Result<Entry> {
        let start = Instant::now();
        let result = self.inner.stat(path).await;
        self.record(start);
        result
    }

    async fn read(&self, path: &VfsPath, options: ReadOptions) -> Result<FileReadResult> {
        let start = Instant::now();
        let result = self.inner.read(path, options).await;
        self.record(start);
        result
    }

    async fn watch(&self, path: &VfsPath, options: WatchOptions) -> Result<WatchHandle> {
        self.inner.watch(path, options).await
    }
}

/// Copies `projects-src` into a fresh temporary folder, renames every
/// `dot-git` back to `.git` and restores the recorded modified times.
///
/// # Panics
///
/// Panics when the fixture is missing or a copy fails.
#[must_use]
pub fn materialise_projects(source: &Path) -> TempDir {
    let target = TempDir::new().expect("a temporary projects folder");
    copy(source, target.path());
    let mtimes = fs::read_to_string(source.join("mtimes.json")).expect("mtimes.json");
    let mtimes: BTreeMap<String, i64> = serde_json::from_str(&mtimes).expect("valid mtimes");
    for (relative, millis) in mtimes {
        let path = target.path().join(relative);
        let time = UNIX_EPOCH + Duration::from_millis(millis.unsigned_abs());
        fs::File::options()
            .write(true)
            .open(&path)
            .expect("a recorded file")
            .set_modified(time)
            .expect("set a modified time");
    }
    target
}

/// Copies a tree, renaming every `dot-git` path component back to `.git`.
pub fn copy_tree(source: &Path, target: &Path) {
    copy(source, target);
}

fn copy(source: &Path, target: &Path) {
    fs::create_dir_all(target).expect("a target folder");
    for entry in fs::read_dir(source).expect("a fixture folder") {
        let entry = entry.expect("an entry");
        let name = entry.file_name();
        let to = target.join(if name == "dot-git" {
            std::ffi::OsString::from(".git")
        } else {
            name
        });
        if entry.file_type().expect("a file type").is_dir() {
            copy(&entry.path(), &to);
        } else {
            fs::copy(entry.path(), to).expect("copy a fixture file");
        }
    }
}

/// The repository fixture folder.
#[must_use]
pub fn projects_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/demo/projects-src")
}
