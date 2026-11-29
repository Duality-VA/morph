//! Deleted-Location recovery (task 7.3).
//!
//! Requirements 7.1, 7.2, 7.3, 7.4.

use std::path::PathBuf;

use engine_fs_local::testing::{FakePlatform, FixtureChange};

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path};

/// A deleted Location moves to its parent, names the folder and records a new
/// History entry (Requirements 7.1 to 7.4).
#[test]
fn a_deleted_location_moves_to_the_parent() {
    let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
    driver.boot();

    let home = fake_path("home");
    let docs = fake_path("home/docs");
    open_path(&mut driver, &docs);
    assert!(driver.state().history.can_go_back());

    // The folder disappears from outside: the Watch reports it, the stream
    // ends and the re-list fails with NotFound.
    driver.apply(&FixtureChange::Remove {
        path: PathBuf::from("home").join("docs"),
    });
    driver.wait_for_watch_events(1);

    assert_eq!(
        driver.state().location.as_ref(),
        Some(&home),
        "the Shell moved to the nearest existing ancestor"
    );
    assert!(
        driver.state().history.can_go_back(),
        "the move is a new History entry"
    );
    let texts: Vec<String> = driver
        .state()
        .frame
        .notifications
        .iter()
        .map(|notification| notification.spec.text.clone())
        .collect();
    assert_eq!(texts.len(), 1, "one notification: {texts:?}");
    assert!(
        texts[0].contains("docs"),
        "the notification names the folder: {texts:?}"
    );
}

/// A deeper missing chain stops at the nearest existing ancestor
/// (Requirement 7.2).
#[test]
fn a_missing_chain_moves_to_the_nearest_existing_ancestor() {
    let platform = FakePlatform::builder()
        .dir("home/a/b")
        .add_root("home", None, engine_core::RootKind::Home)
        .build();
    let mut driver = HeadlessDriver::over_platform(platform, Vec::new()).expect("a driver");
    driver.boot();

    let home = fake_path("home");
    let deep = fake_path("home/a/b");
    open_path(&mut driver, &deep);

    driver.apply(&FixtureChange::Remove {
        path: PathBuf::from("home").join("a"),
    });
    driver.wait_for_watch_events(1);

    assert_eq!(
        driver.state().location.as_ref(),
        Some(&home),
        "an ancestor above the missing chain is the target"
    );
    assert_eq!(
        driver.state().frame.notifications.iter().count(),
        1,
        "exactly one notification"
    );
}

/// A Location deleted while it is not being listed is recovered on the re-list
/// that follows the end of the Watch (Requirement 8.11).
#[test]
fn a_deleted_location_that_the_watch_ends_on_is_recovered() {
    let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
    driver.boot();

    let home = fake_path("home");
    let generated = fake_path("home/generated");
    open_path(&mut driver, &generated);

    driver.apply(&FixtureChange::Remove {
        path: PathBuf::from("home").join("generated"),
    });
    driver.wait_for_watch_events(1);

    assert_eq!(driver.state().location.as_ref(), Some(&home));
}
