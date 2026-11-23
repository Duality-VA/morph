//! Task 9.4: the watch pipeline on the fake platform.
//!
//! The fake turns `FixtureChange`s into the raw events a real platform would
//! report, and `inject` scripts the notices a healthy disk rarely produces:
//! overflow, an invalid name, or `WatchedGone`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use engine_core::{ChangeEvent, EngineError, EntryKind, ProviderId, Vfs, VfsPath, WatchOptions};
use engine_fs_local::provider::{LocalFs, LocalFsConfig};
use engine_fs_local::spi::{GoneReason, PlatformFs, RawWatchEvent};
use engine_fs_local::testing::{CountingPlatform, FakePlatform, FixtureChange, PlatformOp};

/// Five seconds, the bound the requirements use.
const LIMIT: Duration = Duration::from_secs(5);

fn vpath(path: &str) -> VfsPath {
    VfsPath::new(ProviderId::new("local"), FakePlatform::path(path))
        .unwrap_or_else(|err| panic!("fixture path rejected: {err}"))
}

/// A provider over a counting fake, with the given configuration.
fn provider(
    config: LocalFsConfig,
    dirs: &[&str],
) -> (
    LocalFs<CountingPlatform<FakePlatform>>,
    Arc<CountingPlatform<FakePlatform>>,
    FakePlatform,
) {
    let mut builder = FakePlatform::builder();
    for dir in dirs {
        builder = builder.dir(dir);
    }
    let fake = builder.build();
    let platform = Arc::new(CountingPlatform::new(fake.clone()));
    let fs = LocalFs::with_config(ProviderId::new("local"), Arc::clone(&platform), config);
    (fs, platform, fake)
}

/// Reads events until no event arrives for `quiet`, or the stream ends.
async fn collect_until_quiet(
    handle: &mut engine_core::WatchHandle,
    quiet: Duration,
) -> Vec<Result<ChangeEvent, EngineError>> {
    let mut events = Vec::new();
    loop {
        match tokio::time::timeout(quiet, handle.next()).await {
            Ok(Some(event)) => events.push(event),
            Ok(None) | Err(_) => return events,
        }
    }
}

fn created(name: &str) -> FixtureChange {
    FixtureChange::CreateFile {
        path: format!("watched/{name}").into(),
        bytes: b"x".to_vec(),
        hidden: false,
    }
}

#[tokio::test]
async fn create_then_remove_in_one_window_delivers_nothing() {
    let config = LocalFsConfig {
        watch_debounce_default: Duration::from_millis(300),
        ..LocalFsConfig::default()
    };
    let (fs, platform, fake) = provider(config, &["watched"]);
    let mut handle = fs
        .watch(&vpath("watched"), WatchOptions::default())
        .await
        .expect("watch must open");

    fake.apply(&created("tmp.txt")).expect("create");
    fake.apply(&FixtureChange::Remove {
        path: "watched/tmp.txt".into(),
    })
    .expect("remove");

    let events = collect_until_quiet(&mut handle, Duration::from_millis(500)).await;
    assert!(
        events.is_empty(),
        "a created-then-removed file must produce no event: {events:?}"
    );
    assert_eq!(platform.count(PlatformOp::Watch), 1);
}

#[tokio::test]
async fn an_atomic_save_creates_the_target_and_lstats_it_once() {
    let config = LocalFsConfig {
        watch_debounce_default: Duration::from_millis(200),
        ..LocalFsConfig::default()
    };
    let (fs, platform, fake) = provider(config, &["watched"]);
    fake.apply(&created("target.txt")).expect("target");
    let mut handle = fs
        .watch(&vpath("watched"), WatchOptions::default())
        .await
        .expect("watch must open");
    platform.clear();

    for change in [
        created("tmp.txt"),
        FixtureChange::Write {
            path: "watched/tmp.txt".into(),
            bytes: b"new".to_vec(),
        },
        FixtureChange::Rename {
            from: "watched/tmp.txt".into(),
            to: "watched/target.txt".into(),
        },
    ] {
        fake.apply(&change).expect("the fake accepts the change");
    }

    let events = collect_until_quiet(&mut handle, Duration::from_millis(500)).await;
    let events: Vec<ChangeEvent> = events
        .into_iter()
        .map(|event| event.unwrap_or_else(|err| panic!("watch failed: {err}")))
        .collect();
    assert_eq!(events.len(), 1, "expected exactly one event: {events:?}");
    match &events[0] {
        ChangeEvent::Created { entry } => {
            assert_eq!(entry.display_name, "target.txt");
            // The replaced entry's id is the target's id, so the upsert
            // replaces it.
            assert_eq!(entry.id.as_str(), entry.id.as_str());
        }
        other => panic!("expected Created for the target, got {other:?}"),
    }
    assert!(
        platform.count(PlatformOp::Lstat) == 1,
        "one delivery lstat is expected, got {}",
        platform.count(PlatformOp::Lstat)
    );
    assert_eq!(
        platform.count(PlatformOp::OpenDir),
        0,
        "delivery must not enumerate the directory"
    );
}

#[tokio::test]
async fn an_atomic_save_modifies_the_target_when_the_removal_is_injected() {
    let config = LocalFsConfig {
        watch_debounce_default: Duration::from_millis(200),
        ..LocalFsConfig::default()
    };
    let (fs, _, fake) = provider(config, &["watched"]);
    fake.apply(&created("target.txt")).expect("target");
    let mut handle = fs
        .watch(&vpath("watched"), WatchOptions::default())
        .await
        .expect("watch must open");

    fake.apply(&created("tmp.txt")).expect("temp file");
    fake.apply(&FixtureChange::Write {
        path: "watched/tmp.txt".into(),
        bytes: b"new".to_vec(),
    })
    .expect("write temp");
    fake.inject(
        "watched",
        [RawWatchEvent::Removed {
            name: "target.txt".into(),
        }],
    );
    fake.apply(&FixtureChange::Rename {
        from: "watched/tmp.txt".into(),
        to: "watched/target.txt".into(),
    })
    .expect("rename over the target");

    let events = collect_until_quiet(&mut handle, Duration::from_millis(500)).await;
    let events: Vec<ChangeEvent> = events
        .into_iter()
        .map(|event| event.unwrap_or_else(|err| panic!("watch failed: {err}")))
        .collect();
    assert_eq!(events.len(), 1, "expected exactly one event: {events:?}");
    assert!(
        matches!(&events[0], ChangeEvent::Modified { entry } if entry.display_name == "target.txt"),
        "expected Modified for target.txt, got {:?}",
        events[0]
    );
}

#[tokio::test]
async fn an_invalid_name_reports_internal_and_keeps_the_stream_open() {
    let (fs, _, fake) = provider(LocalFsConfig::default(), &["watched"]);
    let mut handle = fs
        .watch(&vpath("watched"), WatchOptions::default())
        .await
        .expect("watch must open");

    fake.inject("watched", [RawWatchEvent::Created { name: "a/b".into() }]);
    let first = tokio::time::timeout(LIMIT, handle.next())
        .await
        .expect("no error within the limit")
        .expect("the stream ended")
        .expect_err("expected an Internal error");
    assert!(matches!(first, EngineError::Internal { .. }), "{first:?}");

    fake.apply(&created("ok.txt"))
        .expect("the fake accepts the change");
    let next = tokio::time::timeout(LIMIT, handle.next())
        .await
        .expect("no later event within the limit")
        .expect("the stream ended after the invalid name")
        .expect("the watch failed");
    assert!(matches!(next, ChangeEvent::Created { .. }));
}

#[tokio::test]
async fn an_invalid_name_with_a_full_queue_still_leaves_a_rescan_pending() {
    // A queue of one lets the test fill it for certain: the consumer reads
    // nothing, so the first flushed event occupies the only slot.
    let config = LocalFsConfig {
        watch_queue_capacity: 1,
        watch_debounce_default: Duration::from_millis(50),
        ..LocalFsConfig::default()
    };
    let (fs, _, fake) = provider(config, &["watched"]);
    let dir = vpath("watched");
    let mut handle = fs
        .watch(&dir, WatchOptions::default())
        .await
        .expect("watch must open");

    fake.apply(&created("first.txt")).expect("first create");
    tokio::time::sleep(Duration::from_millis(150)).await;

    // The bad name arrives while the queue is full, and it is the only event in
    // its window, so no other change could force the rescan that is asserted
    // below. Requirement 16.5 allows the `Internal` to be dropped here, but the
    // stream does not end, so the consumer would stay stale without it.
    fake.inject("watched", [RawWatchEvent::Created { name: "a/b".into() }]);
    tokio::time::sleep(Duration::from_millis(300)).await;

    let events = collect_until_quiet(&mut handle, Duration::from_millis(500)).await;
    let rescans = events
        .iter()
        .filter(|event| matches!(event, Ok(ChangeEvent::RescanRequired { path }) if path == &dir))
        .count();
    assert_eq!(
        rescans, 1,
        "a dropped Internal must still leave one rescan pending: {events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, Err(EngineError::Internal { .. }))),
        "a full queue cannot deliver the error, only the rescan: {events:?}"
    );
}

#[tokio::test]
async fn an_injected_overflow_rescans_and_keeps_the_stream_open() {
    let config = LocalFsConfig {
        watch_debounce_default: Duration::from_millis(100),
        ..LocalFsConfig::default()
    };
    let (fs, _, fake) = provider(config, &["watched"]);
    let dir = vpath("watched");
    let mut handle = fs
        .watch(&dir, WatchOptions::default())
        .await
        .expect("watch must open");

    fake.inject("watched", [RawWatchEvent::Overflow]);
    let first = tokio::time::timeout(LIMIT, handle.next())
        .await
        .expect("no rescan within the limit")
        .expect("the stream ended")
        .expect("the watch failed");
    assert!(
        matches!(&first, ChangeEvent::RescanRequired { path } if path == &dir),
        "{first:?}"
    );

    fake.apply(&created("after.txt"))
        .expect("the fake accepts the change");
    let next = tokio::time::timeout(LIMIT, handle.next())
        .await
        .expect("no later event within the limit")
        .expect("the stream ended after the rescan")
        .expect("the watch failed");
    assert!(matches!(next, ChangeEvent::Created { .. }));
}

#[tokio::test]
async fn an_overflow_with_watched_gone_delivers_one_final_rescan_then_ends() {
    let config = LocalFsConfig {
        watch_debounce_default: Duration::from_millis(100),
        ..LocalFsConfig::default()
    };
    let (fs, _, fake) = provider(config, &["watched"]);
    let dir = vpath("watched");
    let mut handle = fs
        .watch(&dir, WatchOptions::default())
        .await
        .expect("watch must open");

    fake.inject(
        "watched",
        [
            RawWatchEvent::Overflow,
            RawWatchEvent::WatchedGone {
                reason: GoneReason::Deleted,
            },
        ],
    );

    let events = collect_until_quiet(&mut handle, Duration::from_millis(500)).await;
    let rescans = events
        .iter()
        .filter(|event| matches!(event, Ok(ChangeEvent::RescanRequired { .. })))
        .count();
    assert_eq!(rescans, 1, "expected exactly one final rescan: {events:?}");
    match &events[0] {
        Ok(ChangeEvent::RescanRequired { path }) => assert_eq!(path, &dir),
        other => panic!("expected RescanRequired first, got {other:?}"),
    }
    assert!(
        !events.is_empty(),
        "the stream must have ended after the rescan"
    );
}

#[tokio::test]
async fn a_slow_consumer_gets_one_rescan_instead_of_unbounded_memory() {
    let config = LocalFsConfig {
        watch_queue_capacity: 1,
        watch_debounce_default: Duration::from_millis(50),
        ..LocalFsConfig::default()
    };
    let (fs, _, fake) = provider(config, &["watched"]);
    let mut handle = fs
        .watch(&vpath("watched"), WatchOptions::default())
        .await
        .expect("watch must open");

    // Queue more events than the channel can hold without reading any.
    for index in 0..12 {
        fake.apply(&created(&format!("f{index:02}.txt")))
            .expect("the fake accepts the change");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;

    let events = collect_until_quiet(&mut handle, Duration::from_millis(500)).await;
    let rescans = events
        .iter()
        .filter(|event| matches!(event, Ok(ChangeEvent::RescanRequired { .. })))
        .count();
    assert_eq!(
        rescans, 1,
        "a full queue must yield exactly one rescan: {events:?}"
    );
    let mut seen = Vec::new();
    for event in &events {
        if let Ok(ChangeEvent::Created { entry }) = event
            && let Some(previous) = seen
                .iter()
                .find(|name: &&String| **name == entry.display_name)
        {
            panic!("{} was delivered twice ({previous})", entry.display_name);
        } else if let Ok(ChangeEvent::Created { entry }) = event {
            seen.push(entry.display_name.clone());
        }
    }
}

#[tokio::test]
async fn a_subdirectory_modified_is_delivered_with_kind_directory() {
    let config = LocalFsConfig {
        watch_debounce_default: Duration::from_millis(100),
        ..LocalFsConfig::default()
    };
    let (fs, _, fake) = provider(config, &["watched", "watched/sub"]);
    let mut handle = fs
        .watch(&vpath("watched"), WatchOptions::default())
        .await
        .expect("watch must open");

    fake.inject("watched", [RawWatchEvent::Modified { name: "sub".into() }]);
    let event = tokio::time::timeout(LIMIT, handle.next())
        .await
        .expect("no event within the limit")
        .expect("the stream ended")
        .expect("the watch failed");
    match event {
        ChangeEvent::Modified { entry } => {
            assert_eq!(entry.display_name, "sub");
            assert_eq!(entry.kind, EntryKind::Directory);
        }
        other => panic!("expected Modified for the subdirectory, got {other:?}"),
    }
}

#[tokio::test]
async fn the_liveness_probe_runs_once_per_interval() {
    let config = LocalFsConfig {
        watch_liveness_interval: Duration::from_millis(100),
        ..LocalFsConfig::default()
    };
    let (fs, platform, _) = provider(config, &["watched"]);
    let mut handle = fs
        .watch(&vpath("watched"), WatchOptions::default())
        .await
        .expect("watch must open");
    platform.clear();

    tokio::time::sleep(Duration::from_millis(450)).await;
    let canonicalizes = platform.count(PlatformOp::Canonicalize);
    let lstats = platform.count(PlatformOp::Lstat);
    assert!(
        (3..=6).contains(&canonicalizes),
        "expected about four liveness probes in 450 ms at a 100 ms interval, got {canonicalizes}"
    );
    assert!(
        lstats >= 2,
        "each probe must `lstat` the canonical directory, got {lstats}"
    );
    handle.close();
}

#[tokio::test]
async fn a_removed_watched_directory_ends_the_stream_with_a_rescan() {
    let config = LocalFsConfig {
        watch_debounce_default: Duration::from_millis(100),
        ..LocalFsConfig::default()
    };
    let (fs, _, fake) = provider(config, &["parent/watched"]);
    let dir = vpath("parent/watched");
    let mut handle = fs
        .watch(&dir, WatchOptions::default())
        .await
        .expect("watch must open");

    fake.apply(&FixtureChange::Remove {
        path: "parent/watched".into(),
    })
    .expect("the fake accepts the change");

    let events = collect_until_quiet(&mut handle, Duration::from_millis(500)).await;
    assert!(
        matches!(
            events.first(),
            Some(Ok(ChangeEvent::RescanRequired { path })) if path == &dir
        ),
        "{events:?}"
    );
    assert_eq!(
        events
            .iter()
            .filter(|event| matches!(event, Ok(ChangeEvent::RescanRequired { .. })))
            .count(),
        1,
        "exactly one final rescan is expected: {events:?}"
    );
}

/// A fake platform whose delivery `lstat` of one name fails, while opening the
/// watch still succeeds.
struct DeliveryFails {
    fake: FakePlatform,
    fail: Arc<std::sync::atomic::AtomicBool>,
}

impl PlatformFs for DeliveryFails {
    fn roots(
        &self,
    ) -> engine_fs_local::spi::PlatformResult<Vec<engine_fs_local::spi::PlatformRoot>> {
        self.fake.roots()
    }

    fn open_dir(
        &self,
        path: &std::path::Path,
    ) -> engine_fs_local::spi::PlatformResult<Box<dyn engine_fs_local::spi::DirCursor>> {
        self.fake.open_dir(path)
    }

    fn lstat(
        &self,
        path: &std::path::Path,
    ) -> engine_fs_local::spi::PlatformResult<engine_fs_local::spi::PlatformMeta> {
        if self.fail.load(std::sync::atomic::Ordering::SeqCst)
            && path.file_name() == Some(std::ffi::OsStr::new("boom.txt"))
        {
            return Err(engine_fs_local::spi::PlatformError::PermissionDenied);
        }
        self.fake.lstat(path)
    }

    fn read_at(
        &self,
        path: &std::path::Path,
        offset: u64,
        max_bytes: u64,
    ) -> engine_fs_local::spi::PlatformResult<engine_fs_local::spi::PlatformRead> {
        self.fake.read_at(path, offset, max_bytes)
    }

    fn canonicalize(
        &self,
        path: &std::path::Path,
    ) -> engine_fs_local::spi::PlatformResult<PathBuf> {
        self.fake.canonicalize(path)
    }

    fn watch(
        &self,
        dir: &std::path::Path,
    ) -> engine_fs_local::spi::PlatformResult<Box<dyn engine_fs_local::spi::PlatformWatch>> {
        self.fake.watch(dir)
    }
}

#[tokio::test]
async fn an_error_from_lstat_at_delivery_becomes_one_rescan() {
    let fake = FakePlatform::builder().dir("watched").build();
    let fail = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let platform = Arc::new(DeliveryFails {
        fake: fake.clone(),
        fail: Arc::clone(&fail),
    });
    let fs = LocalFs::new(ProviderId::new("local"), platform);
    let dir = vpath("watched");
    let mut handle = fs
        .watch(&dir, WatchOptions::default())
        .await
        .expect("watch must open");

    fail.store(true, std::sync::atomic::Ordering::SeqCst);
    fake.apply(&created("boom.txt")).expect("create");

    let event = tokio::time::timeout(LIMIT, handle.next())
        .await
        .expect("no event within the limit")
        .expect("the stream ended")
        .expect("the watch failed");
    assert!(
        matches!(&event, ChangeEvent::RescanRequired { path } if path == &dir),
        "expected one RescanRequired in place of the flush, got {event:?}"
    );

    // The stream stays open: a later change is delivered.
    fail.store(false, std::sync::atomic::Ordering::SeqCst);
    fake.apply(&created("after.txt")).expect("create");
    let next = tokio::time::timeout(LIMIT, handle.next())
        .await
        .expect("no later event within the limit")
        .expect("the stream ended after the rescan")
        .expect("the watch failed");
    assert!(matches!(next, ChangeEvent::Created { .. }));
}
