//! Requirements 26.9, 17.1–17.5, 17.11, 27.3, 27.8: closing and dropping a
//! watch.
//!
//! The platform is `GatedPlatform<FakePlatform>`, so `watch_drops()` proves the
//! OS watch was released. Every counter is polled to a 5 s deadline; no test
//! decides from a single check.

use std::sync::Arc;
use std::time::{Duration, Instant};

use engine_core::{ChangeEvent, ProviderId, Vfs, VfsPath, WatchOptions};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::testing::{FakePlatform, FixtureChange, GatedPlatform};

/// Five seconds, the release bound of Requirement 17.5.
const RELEASE_LIMIT: Duration = Duration::from_secs(5);

/// One second, ten times the 100 ms contract bound of Requirement 17.1.
#[allow(clippy::duration_subsec)]
const CLOSE_LIMIT: Duration = Duration::from_secs(1);

fn vpath(path: &str) -> VfsPath {
    VfsPath::new(ProviderId::new("local"), FakePlatform::path(path))
        .unwrap_or_else(|err| panic!("fixture path rejected: {err}"))
}

/// A provider over a fake directory of the given name, plus the fake itself.
fn provider(
    dir: &str,
) -> (
    LocalFs<GatedPlatform<FakePlatform>>,
    Arc<GatedPlatform<FakePlatform>>,
    FakePlatform,
    VfsPath,
) {
    let fake = FakePlatform::builder().dir(dir).build();
    let platform = Arc::new(GatedPlatform::new(fake.clone()));
    let fs = LocalFs::new(ProviderId::new("local"), Arc::clone(&platform));
    (fs, platform, fake, vpath(dir))
}

/// Polls `condition` to a deadline, failing with `what` when it never holds.
async fn wait_until(mut condition: impl FnMut() -> bool, what: &str) {
    let deadline = Instant::now() + RELEASE_LIMIT;
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "{what} did not happen within {RELEASE_LIMIT:?}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn closing_twice_is_harmless_and_drops_the_watch_once() {
    let (fs, platform, _, dir) = provider("watched");
    let mut handle = fs
        .watch(&dir, WatchOptions::default())
        .await
        .expect("watch must open");
    assert_eq!(platform.watches_opened(), 1);

    handle.close();
    handle.close();
    assert!(platform.watch_drops() <= 1, "a watch was dropped twice");

    wait_until(|| platform.watch_drops() == 1, "the platform watch's drop").await;
    assert_eq!(platform.watch_drops(), 1);
    assert_eq!(platform.watches_opened(), 1);
}

#[tokio::test]
async fn next_after_close_is_none_even_with_events_queued() {
    let (fs, platform, fake, dir) = provider("watched");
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
    let first = tokio::time::timeout(RELEASE_LIMIT, handle.next())
        .await
        .expect("no event")
        .expect("the stream ended")
        .expect("the watch failed");
    assert!(matches!(first, ChangeEvent::Created { .. }));

    fake.apply(&change).expect("the fake accepts the change");
    // Give the watch thread time to queue the second event, then close.
    tokio::time::sleep(Duration::from_millis(50)).await;
    handle.close();
    assert!(
        tokio::time::timeout(CLOSE_LIMIT, handle.next())
            .await
            .expect("next() after close() waited")
            .is_none()
    );
    wait_until(|| platform.watch_drops() == 1, "the platform watch's drop").await;
}

#[tokio::test]
async fn close_returns_while_the_thread_is_waiting_in_next_events() {
    let (fs, platform, _, dir) = provider("watched");
    let mut handle = fs
        .watch(&dir, WatchOptions::default())
        .await
        .expect("watch must open");

    // Let the watch thread reach its first `next_events` wait.
    tokio::time::sleep(Duration::from_millis(100)).await;

    let started = Instant::now();
    handle.close();
    let elapsed = started.elapsed();
    assert!(
        elapsed < CLOSE_LIMIT,
        "close() took {elapsed:?}, more than {CLOSE_LIMIT:?}"
    );
    wait_until(|| platform.watch_drops() == 1, "the platform watch's drop").await;
}

#[tokio::test]
async fn dropping_a_handle_releases_the_platform_watch() {
    let (fs, platform, _, dir) = provider("watched");
    let handle = fs
        .watch(&dir, WatchOptions::default())
        .await
        .expect("watch must open");
    assert_eq!(platform.watches_opened(), 1);

    drop(handle);
    wait_until(|| platform.watch_drops() == 1, "the platform watch's drop").await;
    assert_eq!(platform.watch_drops(), 1);
}

#[tokio::test]
async fn a_dropped_handle_reports_nothing_afterwards() {
    let (fs, platform, fake, dir) = provider("watched");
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
    let _ = tokio::time::timeout(RELEASE_LIMIT, handle.next())
        .await
        .expect("no event")
        .expect("the stream ended")
        .expect("the watch failed");

    drop(handle);
    wait_until(|| platform.watch_drops() == 1, "the platform watch's drop").await;
    // A second change must not resurrect anything: the writer end is gone.
    fake.apply(&change).expect("the fake accepts the change");
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(platform.watch_drops(), 1);
}
