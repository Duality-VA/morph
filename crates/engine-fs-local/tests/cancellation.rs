//! Dropping an in-flight `stat`, `read` or `roots` future must return at once.
//!
//! The blocking task is allowed to finish in the background: its closure owns an
//! `Arc` of the platform and its inputs, so it cannot touch the dropped future.
//! A `Parking_Platform` holds the task until the test releases it, which makes
//! the difference between "returned" and "waited" observable.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use engine_core::{EntryKind, ListOptions, ProviderId, ReadOptions, RootKind, Vfs, VfsPath};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::spi::{
    DirCursor, PlatformError, PlatformFs, PlatformMeta, PlatformRead, PlatformResult, PlatformRoot,
};
use engine_fs_local::testing::FakePlatform;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ParkOn {
    Lstat,
    ReadAt,
    Roots,
}

/// A platform that blocks the first call of one operation until released.
struct ParkingPlatform {
    park_on: ParkOn,
    release: Mutex<mpsc::Receiver<()>>,
    done: Mutex<Option<mpsc::Sender<()>>>,
    calls: AtomicUsize,
}

impl ParkingPlatform {
    fn new(park_on: ParkOn) -> (Arc<Self>, mpsc::Sender<()>, mpsc::Receiver<()>) {
        let (release_tx, release_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        (
            Arc::new(Self {
                park_on,
                release: Mutex::new(release_rx),
                done: Mutex::new(Some(done_tx)),
                calls: AtomicUsize::new(0),
            }),
            release_tx,
            done_rx,
        )
    }

    fn park(&self, on: ParkOn) {
        if self.park_on != on {
            return;
        }
        if self.calls.fetch_add(1, Ordering::SeqCst) != 0 {
            return;
        }
        // The test always sends the release; a closed sender would mean the
        // test failed before it could release, which the completion wait reports.
        let _ = self.release.lock().expect("release lock").recv();
        if let Some(done) = self.done.lock().expect("done lock").take() {
            let _ = done.send(());
        }
    }
}

impl PlatformFs for ParkingPlatform {
    fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
        self.park(ParkOn::Roots);
        Ok(vec![PlatformRoot {
            path: if cfg!(windows) {
                PathBuf::from(r"C:\")
            } else {
                PathBuf::from("/")
            },
            label: None,
            kind: RootKind::Filesystem,
        }])
    }

    fn open_dir(&self, _path: &Path) -> PlatformResult<Box<dyn DirCursor>> {
        Err(PlatformError::Unsupported {
            operation: "open_dir".to_owned(),
        })
    }

    fn lstat(&self, _path: &Path) -> PlatformResult<PlatformMeta> {
        self.park(ParkOn::Lstat);
        Ok(PlatformMeta {
            kind: EntryKind::File,
            size: Some(1),
            modified: None,
            created: None,
            accessed: None,
            readonly: false,
            hidden: false,
            link_target: None,
            details: Default::default(),
            on_disk_name: None,
        })
    }

    fn read_at(&self, _path: &Path, _offset: u64, _max: u64) -> PlatformResult<PlatformRead> {
        self.park(ParkOn::ReadAt);
        Ok(PlatformRead {
            bytes: b"x".to_vec(),
            file_size: 1,
        })
    }

    fn canonicalize(&self, path: &Path) -> PlatformResult<PathBuf> {
        Ok(path.to_path_buf())
    }
}

fn local() -> ProviderId {
    ProviderId::new("local")
}

/// An absolute path on both platforms; the platform is fake, so it need not exist.
fn parked_path() -> &'static str {
    if cfg!(windows) {
        r"C:\parked"
    } else {
        "/parked"
    }
}

fn vpath(path: &str) -> VfsPath {
    VfsPath::new(local(), path).expect("test path must be absolute")
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("runtime")
}

/// Polls `future` once while the runtime context is current.
fn poll_once<F: Future>(future: &mut Pin<Box<F>>) -> Poll<F::Output> {
    future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
}

#[test]
fn dropping_an_in_flight_stat_returns_immediately() {
    let (platform, release, done) = ParkingPlatform::new(ParkOn::Lstat);
    let fs = LocalFs::new(local(), platform);
    let rt = runtime();
    let path = vpath(parked_path());
    let mut future = Box::pin(fs.stat(&path));

    let started = Instant::now();
    let polled = rt.block_on(async { poll_once(&mut future) });
    assert!(
        matches!(polled, Poll::Pending),
        "stat finished before parking"
    );
    drop(future);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "dropping the future waited for the blocking task"
    );

    release.send(()).expect("release the blocking task");
    done.recv_timeout(Duration::from_secs(5))
        .expect("the blocking task completes");
    let second = rt.block_on(fs.stat(&path)).expect("a later stat succeeds");
    assert_eq!(second.kind, EntryKind::File);
}

#[test]
fn dropping_an_in_flight_read_returns_immediately() {
    let (platform, release, done) = ParkingPlatform::new(ParkOn::ReadAt);
    let fs = LocalFs::new(local(), platform);
    let rt = runtime();
    let path = vpath(parked_path());
    let options = ReadOptions {
        offset: 0,
        max_bytes: 1,
    };
    let mut future = Box::pin(fs.read(&path, options));

    let started = Instant::now();
    let polled = rt.block_on(async { poll_once(&mut future) });
    assert!(
        matches!(polled, Poll::Pending),
        "read finished before parking"
    );
    drop(future);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "dropping the future waited for the blocking task"
    );

    release.send(()).expect("release the blocking task");
    done.recv_timeout(Duration::from_secs(5))
        .expect("the blocking task completes");
    let second = rt
        .block_on(fs.read(&path, options))
        .expect("a later read succeeds");
    assert_eq!(second.bytes, b"x");
}

#[test]
fn dropping_an_in_flight_roots_returns_immediately() {
    let (platform, release, done) = ParkingPlatform::new(ParkOn::Roots);
    let fs = LocalFs::new(local(), platform);
    let rt = runtime();
    let mut future = Box::pin(fs.roots());

    let started = Instant::now();
    let polled = rt.block_on(async { poll_once(&mut future) });
    assert!(
        matches!(polled, Poll::Pending),
        "roots finished before parking"
    );
    drop(future);
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "dropping the future waited for the blocking task"
    );

    release.send(()).expect("release the blocking task");
    done.recv_timeout(Duration::from_secs(5))
        .expect("the blocking task completes");
    let second = rt.block_on(fs.roots()).expect("a later roots succeeds");
    assert_eq!(second.len(), 1);
}

#[tokio::test]
async fn a_dropped_request_leaves_a_listing_cursor_usable() {
    let platform = FakePlatform::builder()
        .dir("d")
        .files("d", [("a.txt", false), ("b.txt", false), ("c.txt", false)])
        .build();
    let fs = LocalFs::new(local(), Arc::new(platform));
    let dir = VfsPath::new(local(), FakePlatform::path("d")).expect("fake path");
    let options = || ListOptions {
        include_hidden: false,
        follow_symlinks: false,
        cursor: None,
        limit: Some(1),
    };

    let first = fs.list(&dir, options()).await.expect("first page");
    let cursor = first.next_cursor.expect("more pages");
    let file = VfsPath::new(local(), FakePlatform::path("d/a.txt")).expect("fake path");
    drop(fs.stat(&file));

    let mut next_options = options();
    next_options.cursor = Some(cursor);
    let next = fs.list(&dir, next_options).await.expect("second page");
    assert_eq!(next.entries.len(), 1);
}
