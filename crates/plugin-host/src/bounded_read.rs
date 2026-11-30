//! Bounded filesystem reads for plugin discovery and loading.
//!
//! Why this file exists: a hung network share must not keep `Runtime::start`,
//! or a plugin worker, waiting forever. Every Rust-side read that discovery and
//! loading perform runs on a short-lived helper thread and the caller waits
//! with a deadline (OD4, PD-3). A read that misses its deadline is abandoned:
//! its thread stays blocked until the kernel returns, which is the accepted
//! cost of bounding a call that cannot be cancelled.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

/// The limit for one read: the `fs.*` budget of plugin.md 14 (PD-3).
pub(crate) const LIMIT: Duration = Duration::from_secs(2);

/// Why a bounded read produced no value.
#[derive(Debug)]
pub(crate) enum ReadError {
    /// The read itself failed.
    Io(io::Error),
    /// The read did not finish within the limit.
    Timeout,
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "{error}"),
            Self::Timeout => write!(formatter, "timeout after {LIMIT:?}"),
        }
    }
}

/// One directory entry, with the result of inspecting it.
#[derive(Debug)]
pub(crate) struct DirEntryInfo {
    /// The entry's full path.
    pub(crate) path: PathBuf,
    /// Whether it is a directory, as `metadata()` reports.
    pub(crate) is_dir: io::Result<bool>,
}

/// The limit in force, which tests may lower.
fn limit() -> Duration {
    #[cfg(feature = "test-hooks")]
    if let Some(limit) = test_hooks::limit() {
        return limit;
    }
    LIMIT
}

/// Runs `work` on a helper thread and waits at most [`limit`] for it.
pub(crate) fn run<T, F>(work: F) -> Result<T, ReadError>
where
    T: Send + 'static,
    F: FnOnce() -> io::Result<T> + Send + 'static,
{
    let (sender, receiver) = mpsc::sync_channel(1);
    std::thread::Builder::new()
        .name("morph-bounded-read".to_owned())
        .spawn(move || {
            // A caller that timed out has gone; the result is simply dropped.
            let _ = sender.send(work());
        })
        .map_err(ReadError::Io)?;
    match receiver.recv_timeout(limit()) {
        Ok(result) => result.map_err(ReadError::Io),
        Err(mpsc::RecvTimeoutError::Timeout) => Err(ReadError::Timeout),
        Err(mpsc::RecvTimeoutError::Disconnected) => {
            Err(ReadError::Io(io::Error::other("the read thread panicked")))
        }
    }
}

/// Runs one read of `path`, honouring the test hook that fakes a hung read.
fn bounded<T, F>(path: &Path, work: F) -> Result<T, ReadError>
where
    T: Send + 'static,
    F: FnOnce() -> io::Result<T> + Send + 'static,
{
    #[cfg(not(feature = "test-hooks"))]
    let _ = path;
    #[cfg(feature = "test-hooks")]
    let delay = test_hooks::delay_for(path);
    run(move || {
        #[cfg(feature = "test-hooks")]
        if let Some(delay) = delay {
            test_hooks::note_started();
            std::thread::sleep(delay);
        }
        work()
    })
}

/// `std::fs::read_dir` plus one `metadata` per entry, bounded as one read.
pub(crate) fn list_dir(path: &Path) -> Result<Vec<DirEntryInfo>, ReadError> {
    let dir = path.to_owned();
    bounded(path, move || {
        let mut entries = Vec::new();
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            let entry_path = entry.path();
            let is_dir = entry.metadata().map(|metadata| metadata.is_dir());
            entries.push(DirEntryInfo {
                path: entry_path,
                is_dir,
            });
        }
        Ok(entries)
    })
}

/// `std::fs::read_to_string`, bounded.
pub(crate) fn read_to_string(path: &Path) -> Result<String, ReadError> {
    let target = path.to_owned();
    bounded(path, move || fs::read_to_string(&target))
}

/// `std::fs::read`, bounded.
pub(crate) fn read(path: &Path) -> Result<Vec<u8>, ReadError> {
    let target = path.to_owned();
    bounded(path, move || fs::read(&target))
}

/// `std::fs::metadata`, bounded.
pub(crate) fn metadata(path: &Path) -> Result<fs::Metadata, ReadError> {
    let target = path.to_owned();
    bounded(path, move || fs::metadata(&target))
}

/// `std::fs::canonicalize`, bounded.
pub(crate) fn canonicalize(path: &Path) -> Result<PathBuf, ReadError> {
    let target = path.to_owned();
    bounded(path, move || fs::canonicalize(&target))
}

/// Whether `path` names a regular file, bounded.
///
/// A missing path answers `false`, like [`std::path::Path::is_file`]; only a
/// real inspection failure is an error.
pub(crate) fn is_file(path: &Path) -> Result<bool, ReadError> {
    let target = path.to_owned();
    bounded(path, move || match fs::metadata(&target) {
        Ok(metadata) => Ok(metadata.is_file()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    })
}

/// Fault injection for the hung-read tests. Never enabled in normal builds.
#[cfg(feature = "test-hooks")]
pub mod test_hooks {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    static HANG: Mutex<Option<(PathBuf, Duration)>> = Mutex::new(None);
    static LIMIT: Mutex<Option<Duration>> = Mutex::new(None);
    static HANGS_STARTED: AtomicUsize = AtomicUsize::new(0);

    /// Makes every bounded read of `path` block for `delay` before it starts.
    pub fn hang_on(path: &Path, delay: Duration) {
        *HANG
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((path.to_owned(), delay));
    }

    /// Lowers the per-read limit for the rest of the process.
    pub fn set_limit(limit: Duration) {
        *LIMIT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(limit);
    }

    /// Clears both overrides and the count.
    pub fn reset() {
        *HANG
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        *LIMIT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        HANGS_STARTED.store(0, Ordering::SeqCst);
    }

    /// How many faked hung reads have started since the last [`reset`].
    ///
    /// A teardown test waits for this to pass zero, so it knows its worker is
    /// inside the read before the budget starts. Sleeping a fixed interval
    /// instead raced the worker and made the Windows run intermittent.
    pub fn hangs_started() -> usize {
        HANGS_STARTED.load(Ordering::SeqCst)
    }

    /// Counts one faked hung read, from the read thread itself.
    pub(crate) fn note_started() {
        HANGS_STARTED.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn delay_for(path: &Path) -> Option<Duration> {
        HANG.lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_ref()
            .and_then(|(hung, delay)| (hung == path).then_some(*delay))
    }

    pub(crate) fn limit() -> Option<Duration> {
        *LIMIT
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
