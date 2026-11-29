//! Scenario: a folder without permission shows the cannot-open state with Back
//! enabled (task 22.10, Requirement 26.11).
//!
//! The real-directory variant is skipped with a reason: the Fake_Provider can
//! deny a folder on demand, but a test process cannot deny itself access to its
//! own temporary directory without changing ACLs or running as another user.

use engine_core::RootKind;
use engine_fs_local::testing::FakePlatform;
use view_host::view_area::model::ViewAreaState;

use crate::support::driver::HeadlessDriver;
use crate::support::open_path;

/// The Fake_Provider with one folder that refuses to open.
fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("home")
        .dir("home/docs")
        .dir("home/locked")
        .file("home/locked/secret.txt", b"secret")
        .deny("home/locked")
        .add_root("home", None, RootKind::Home)
        .build()
}

#[test]
fn a_folder_without_permission_shows_the_cannot_open_state() {
    let mut driver = HeadlessDriver::over_platform(platform(), Vec::new()).expect("a driver");
    driver.boot();

    let locked = crate::support::fake_path("home/locked");
    open_path(&mut driver, &locked);

    assert_eq!(
        driver.state().location.as_ref(),
        Some(&locked),
        "the Location stays the folder that failed"
    );
    assert!(
        matches!(
            driver.state().view_area.state(&driver.state().frame),
            ViewAreaState::CannotOpen { .. }
        ),
        "the view shows the cannot-open state: {:?}",
        driver.state().view_area.state(&driver.state().frame)
    );
    assert!(
        driver.state().history.can_go_back() && driver.state().frame.pane.history.can_go_back(),
        "Back stays enabled at the cannot-open state"
    );
    assert!(
        driver.state().frame.notifications.is_empty(),
        "a failed open raises no notification"
    );
    driver.assert_vfs_idle_on_driving_thread();
}

/// The real-directory variant is skipped with its reason (Requirement 26.14).
#[test]
fn the_real_directory_variant_is_skipped_with_a_reason() {
    println!(
        "skipped (real): an ordinary test process cannot deny itself access to \
         its own temporary directory, so the real-directory variant has no \
         folder without permission"
    );
}
