//! Requirements 16.1–16.6, 18.5, 18.7, 18.8: running failures, panics, and
//! runtimes without a timer.
//!
//! Every wait has a deadline. A test that needs a runtime without
//! `enable_time` builds one explicitly, so nothing here can depend on
//! `tokio::time` inside the watch pipeline.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use engine_core::{
    ChangeEvent, EngineError, EntryKind, IoKind, ListOptions, ProviderId, Vfs, VfsPath,
    WatchOptions,
};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::spi::{
    DirCursor, PlatformEntry, PlatformError, PlatformFs, PlatformMeta, PlatformRead,
    PlatformResult, PlatformRoot, PlatformWatch, RawWatchEvent, WatchWaker,
};
use engine_fs_local::testing::{FakePlatform, FixtureChange, GatedPlatform};

/// Five seconds, the bound the requirements use for "within 5 s".
const LIMIT: Duration = Duration::from_secs(5);

fn vpath(path: &str) -> VfsPath {
    VfsPath::new(ProviderId::new("local"), FakePlatform::path(path))
        .unwrap_or_else(|err| panic!("fixture path rejected: {err}"))
}

fn dir_meta() -> PlatformMeta {
    PlatformMeta {
        kind: EntryKind::Directory,
        size: None,
        modified: None,
        created: None,
        accessed: None,
        readonly: false,
        hidden: false,
        link_target: None,
        details: Default::default(),
        on_disk_name: None,
    }
}

fn file_meta() -> PlatformMeta {
    PlatformMeta {
        kind: EntryKind::File,
        size: Some(1),
        ..dir_meta()
    }
}

/// Runs `body` on its own thread and fails if it does not finish within
/// [`LIMIT`], so a hang is a test failure rather than a stuck run.
fn with_deadline<T: Send + 'static>(what: &str, body: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(body());
    });
    rx.recv_timeout(LIMIT)
        .unwrap_or_else(|_| panic!("{what} did not finish within {LIMIT:?}"))
}

/// A waker that does nothing.
struct NoopWaker;

impl WatchWaker for NoopWaker {
    fn wake(&self) {}
}

// ---------------------------------------------------------------------------
// A platform whose watch yields one event and then fails.
// ---------------------------------------------------------------------------

/// A watch that fails, either at once or after one event had time to flush.
struct FailAfterOne {
    emitted: bool,
    /// `None` fails on the second call; `Some(t)` fails only after `t`.
    fail_after: Option<Instant>,
}

impl PlatformWatch for FailAfterOne {
    fn next_events(
        &mut self,
        _max: usize,
        _timeout: Option<Duration>,
    ) -> PlatformResult<Vec<RawWatchEvent>> {
        if !self.emitted {
            self.emitted = true;
            return Ok(vec![RawWatchEvent::Created {
                name: "a.txt".into(),
            }]);
        }
        if self.fail_after.is_some_and(|at| Instant::now() < at) {
            // Give the pump time to flush the queued event to the consumer
            // before the error arrives.
            std::thread::sleep(Duration::from_millis(20));
            return Ok(Vec::new());
        }
        Err(PlatformError::Io {
            kind: IoKind::Other,
            message: "the backend died".to_owned(),
        })
    }

    fn waker(&self) -> Arc<dyn WatchWaker> {
        Arc::new(NoopWaker)
    }
}

/// A platform whose `lstat` answers for any path, with a failing watch.
struct FailingPlatform {
    /// When set, the watch yields one event first and fails later.
    delay_failure: bool,
}

impl PlatformFs for FailingPlatform {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        Ok(Vec::new())
    }

    fn open_dir(&self, _path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        Ok(Box::new(EmptyCursor))
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        if path.file_name() == Some(std::ffi::OsStr::new("watched")) {
            Ok(dir_meta())
        } else {
            Ok(file_meta())
        }
    }

    fn read_at(&self, _path: &Path, _offset: u64, _max: u64) -> PlatformResult<PlatformRead> {
        Err(PlatformError::NotFound)
    }

    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
        Ok(path.to_path_buf())
    }

    fn watch(&self, _dir: &Path) -> PlatformResult<Box<dyn PlatformWatch>> {
        Ok(Box::new(FailAfterOne {
            emitted: !self.delay_failure,
            fail_after: self
                .delay_failure
                .then(|| Instant::now() + Duration::from_millis(300)),
        }))
    }
}

/// A watch that fails on its first call.
const FAIL_IMMEDIATELY: FailingPlatform = FailingPlatform {
    delay_failure: false,
};

/// A watch that yields one event, waits for it to flush, then fails.
const FAIL_AFTER_ONE: FailingPlatform = FailingPlatform {
    delay_failure: true,
};

struct EmptyCursor;

impl DirCursor for EmptyCursor {
    fn next_batch(&mut self, _max: usize) -> PlatformResult<Vec<PlatformEntry>> {
        Ok(Vec::new())
    }
}

// ---------------------------------------------------------------------------
// A platform whose first watch panics and whose later watches work.
// ---------------------------------------------------------------------------

/// A watch that panics on its first call.
struct PanicWatch;

impl PlatformWatch for PanicWatch {
    fn next_events(
        &mut self,
        _max: usize,
        _timeout: Option<Duration>,
    ) -> PlatformResult<Vec<RawWatchEvent>> {
        panic!("the double panicked on purpose");
    }

    fn waker(&self) -> Arc<dyn WatchWaker> {
        Arc::new(NoopWaker)
    }
}

/// Wraps a fake platform: the first `watch` panics, every later one works.
struct FirstWatchPanics {
    fake: FakePlatform,
    first: AtomicBool,
}

impl PlatformFs for FirstWatchPanics {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        self.fake.roots()
    }

    fn open_dir(&self, path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        self.fake.open_dir(path)
    }

    fn lstat(&self, path: &Path) -> PlatformResult<PlatformMeta> {
        self.fake.lstat(path)
    }

    fn read_at(&self, path: &Path, offset: u64, max_bytes: u64) -> PlatformResult<PlatformRead> {
        self.fake.read_at(path, offset, max_bytes)
    }

    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
        self.fake.canonicalize(path)
    }

    fn watch(&self, dir: &Path) -> PlatformResult<Box<dyn PlatformWatch>> {
        if self.first.swap(false, Ordering::SeqCst) {
            Ok(Box::new(PanicWatch))
        } else {
            self.fake.watch(dir)
        }
    }
}

// ---------------------------------------------------------------------------
// Runtime without `enable_time`
// ---------------------------------------------------------------------------

/// A runtime built without `enable_time` cannot answer `tokio::time`, so the
/// watch pipeline must not need it.
#[test]
fn a_watch_works_on_a_runtime_without_a_timer() {
    with_deadline("a watch on a runtime without a timer", || {
        let fake = FakePlatform::builder().dir("watched").build();
        let platform = Arc::new(fake.clone());
        let fs = LocalFs::new(ProviderId::new("local"), platform);
        let dir = vpath("watched");

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime without a timer");
        runtime.block_on(async {
            let mut handle = fs
                .watch(&dir, WatchOptions::default())
                .await
                .expect("watch must open");
            let change = FixtureChange::CreateFile {
                path: "watched/a.txt".into(),
                bytes: b"a".to_vec(),
                hidden: false,
            };
            fake.apply(&change).expect("the fake accepts the change");
            let event = handle
                .next()
                .await
                .expect("no event")
                .expect("watch failed");
            assert!(matches!(event, ChangeEvent::Created { .. }));
            handle.close();
        });
    });
}

/// Dropping the runtime does not wait for the watch thread.
#[test]
fn dropping_the_runtime_with_a_handle_open_is_bounded() {
    with_deadline("dropping a runtime with an open watch", || {
        let fake = FakePlatform::builder().dir("watched").build();
        let platform = Arc::new(fake);
        let fs = LocalFs::new(ProviderId::new("local"), platform);
        let dir = vpath("watched");

        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime without a timer");
        let mut handle = runtime
            .block_on(async { fs.watch(&dir, WatchOptions::default()).await })
            .expect("watch must open");
        let started = Instant::now();
        drop(runtime);
        assert!(
            started.elapsed() < LIMIT,
            "dropping the runtime took {:?}",
            started.elapsed()
        );
        handle.close();
    });
}

/// `close()` on a runtime without a timer does not panic.
#[test]
fn close_works_on_a_runtime_without_a_timer() {
    with_deadline("close on a runtime without a timer", || {
        let fake = FakePlatform::builder().dir("watched").build();
        let fs = LocalFs::new(ProviderId::new("local"), Arc::new(fake));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime without a timer");
        runtime.block_on(async {
            let mut handle = fs
                .watch(&vpath("watched"), WatchOptions::default())
                .await
                .expect("watch must open");
            handle.close();
            handle.close();
        });
    });
}

// ---------------------------------------------------------------------------
// Failures while running
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_failing_watch_reports_one_error_and_ends() {
    let platform = Arc::new(GatedPlatform::new(FAIL_IMMEDIATELY));
    let fs = LocalFs::new(ProviderId::new("local"), Arc::clone(&platform));
    let mut handle = fs
        .watch(&vpath("watched"), WatchOptions::default())
        .await
        .expect("watch must open");

    let first = tokio::time::timeout(LIMIT, handle.next())
        .await
        .expect("no error within the limit")
        .expect("the stream ended without an item");
    match first {
        // The open window is deliberately not flushed on a platform failure
        // (Requirement 16.1), so the first item is the error itself.
        Err(EngineError::Io { .. }) => {}
        other => panic!("expected one Io error, got {other:?}"),
    }

    assert!(
        tokio::time::timeout(LIMIT, handle.next())
            .await
            .expect("the stream did not end")
            .is_none(),
        "the stream must end after its error"
    );
    assert_eq!(
        platform.watch_drops(),
        1,
        "the platform watch must already be dropped when None arrives"
    );
}

#[tokio::test]
async fn a_full_queue_discards_the_error_and_still_ends() {
    let platform = Arc::new(GatedPlatform::new(FAIL_AFTER_ONE));
    let config = engine_fs_local::provider::LocalFsConfig {
        watch_queue_capacity: 1,
        ..engine_fs_local::provider::LocalFsConfig::default()
    };
    let fs = LocalFs::with_config(ProviderId::new("local"), Arc::clone(&platform), config);
    let mut handle = fs
        .watch(&vpath("watched"), WatchOptions::default())
        .await
        .expect("watch must open");

    // Do not read while the watch thread flushes and then fails: the single
    // queue slot holds the event, so the error cannot be placed.
    tokio::time::sleep(Duration::from_millis(500)).await;

    let first = tokio::time::timeout(LIMIT, handle.next())
        .await
        .expect("no queued event")
        .expect("the stream ended early");
    assert!(
        matches!(first, Ok(ChangeEvent::Created { .. })),
        "expected the queued Created event, got {first:?}"
    );
    assert!(
        tokio::time::timeout(LIMIT, handle.next())
            .await
            .expect("the stream did not end")
            .is_none(),
        "the discarded error must not be delivered late"
    );
}

#[tokio::test]
async fn a_panicking_watch_thread_reports_internal_and_keeps_the_provider_usable() {
    let fake = FakePlatform::builder().dir("a").dir("b").build();
    let platform = Arc::new(FirstWatchPanics {
        fake: fake.clone(),
        first: AtomicBool::new(true),
    });
    let fs = LocalFs::new(ProviderId::new("local"), Arc::clone(&platform));

    let mut panicking = fs
        .watch(&vpath("a"), WatchOptions::default())
        .await
        .expect("the first watch must open");
    let mut healthy = fs
        .watch(&vpath("b"), WatchOptions::default())
        .await
        .expect("the second watch must open");

    match tokio::time::timeout(LIMIT, panicking.next())
        .await
        .expect("no error within the limit")
        .expect("the stream ended without an item")
    {
        Err(EngineError::Internal { message }) => {
            assert!(message.contains("panicked"), "{message}");
            assert!(
                message.contains(&vpath("a").display().to_string()),
                "the message must name the watched directory: {message}"
            );
        }
        other => panic!("expected Internal, got {other:?}"),
    }
    assert!(
        tokio::time::timeout(LIMIT, panicking.next())
            .await
            .expect("the stream did not end")
            .is_none()
    );

    // Another watch on the same provider still delivers.
    fake.apply(&FixtureChange::CreateFile {
        path: "b/x.txt".into(),
        bytes: b"x".to_vec(),
        hidden: false,
    })
    .expect("the fake accepts the change");
    let event = tokio::time::timeout(LIMIT, healthy.next())
        .await
        .expect("the healthy watch delivered nothing")
        .expect("the healthy watch ended")
        .expect("the healthy watch failed");
    assert!(matches!(event, ChangeEvent::Created { .. }));

    // And a listing still works.
    let page = tokio::time::timeout(LIMIT, fs.list(&vpath("a"), ListOptions::default()))
        .await
        .expect("list did not finish")
        .expect("list failed");
    assert!(page.entries.is_empty());
}
