//! Task 4.3, Requirement 23.4: the decorators forward a watch, record it once,
//! and count its release.
//!
//! The provider is built over `GatedPlatform<CountingPlatform<FakePlatform>>`,
//! one file is created with `FakePlatform::apply`, and the case asserts the
//! event, the recorded call, and both decorator counters.

use std::sync::Arc;
use std::time::Duration;

use engine_core::{ChangeEvent, ProviderId, Vfs, VfsPath, WatchOptions};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::testing::{
    CountingPlatform, FakePlatform, FixtureChange, GatedPlatform, PlatformOp,
};

/// How long any of these tests waits before failing.
const LIMIT: Duration = Duration::from_secs(5);

fn vpath(path: &str) -> VfsPath {
    VfsPath::new(ProviderId::new("local"), FakePlatform::path(path))
        .unwrap_or_else(|err| panic!("fixture path rejected: {err}"))
}

#[tokio::test]
async fn decorators_forward_watch() {
    let fake = FakePlatform::builder().dir("watched").build();
    let observer = Arc::new(GatedPlatform::new(CountingPlatform::new(fake.clone())));
    let fs = LocalFs::new(ProviderId::new("local"), Arc::clone(&observer));
    let dir = vpath("watched");

    let mut handle = fs
        .watch(&dir, WatchOptions::default())
        .await
        .expect("watch must open");

    let change = FixtureChange::CreateFile {
        path: "watched/new.txt".into(),
        bytes: b"new".to_vec(),
        hidden: false,
    };
    fake.apply(&change).expect("the fake accepts the change");

    let event = tokio::time::timeout(LIMIT, handle.next())
        .await
        .expect("no event within the limit")
        .expect("the stream ended before the event")
        .expect("the watch failed");
    match event {
        ChangeEvent::Created { entry } => assert_eq!(entry.display_name, "new.txt"),
        other => panic!("expected Created, got {other:?}"),
    }

    assert_eq!(
        observer.inner().count(PlatformOp::Watch),
        1,
        "the counting decorator must record exactly one watch call"
    );
    assert_eq!(
        observer.inner().paths(PlatformOp::Watch),
        [FakePlatform::path("watched")],
        "the recorded path must be the one the provider passed"
    );
    assert_eq!(observer.watches_opened(), 1);

    handle.close();
    let deadline = tokio::time::Instant::now() + LIMIT;
    while observer.watch_drops() == 0 {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the platform watch was not dropped within {LIMIT:?}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(observer.watch_drops(), 1);
}
