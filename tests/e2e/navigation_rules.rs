//! Navigation, breadcrumbs, typed paths, Places and startup (task 6.5).
//!
//! Requirements 2.2, 2.3, 4.5, 4.6, 4.7, 4.9, 5.3, 5.4, 5.5, 6.2, 6.4.

use engine_core::{EngineError, Root, RootId, RootKind};
use engine_fs_local::spi::PlatformRoot;
use engine_fs_local::testing::FakePlatform;
use morph::message::{Lifecycle, Msg, Reply};
use view_host::FrameMessage;
use view_host::frame::toolbar::ToolbarControl;

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path};

/// Home is the startup Location when a Home root exists (Requirement 2.2).
#[test]
fn startup_opens_home() {
    let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
    driver.boot();

    let home = fake_path("home");
    assert_eq!(driver.state().location.as_ref(), Some(&home));
    assert_eq!(
        driver
            .state()
            .frame
            .pane
            .location
            .as_ref()
            .map(|location| location.path.display_string()),
        Some(home.display())
    );
    assert_eq!(
        driver.state().places.first().map(|(place, _)| place.kind),
        Some(view_host::PlaceKind::Home),
        "the Places keep the engine order"
    );
    assert!(driver.state().frame.home.is_some());
}

/// With no Home root the first other root wins (Requirement 2.3).
#[test]
fn startup_falls_back_to_the_first_root_without_home() {
    let platform = FakePlatform::builder()
        .dir("home")
        .add_root("home", None, RootKind::Filesystem)
        .build();
    let mut driver = HeadlessDriver::over_platform(platform, Vec::new()).expect("a driver");
    driver.boot();

    assert_eq!(
        driver.state().location.as_ref(),
        Some(&fake_path("home")),
        "the first root is the only one"
    );
    assert!(
        driver.state().frame.home.is_none(),
        "no Home root means no home location"
    );
}

/// When Home cannot be listed, the first other root wins (Requirement 2.3).
#[test]
fn startup_falls_back_when_listing_home_fails() {
    let platform = FakePlatform::builder()
        .dir("other")
        .platform_root(PlatformRoot {
            path: FakePlatform::path("gone"),
            label: None,
            kind: RootKind::Home,
        })
        .add_root("other", None, RootKind::Drive)
        .build();
    let mut driver = HeadlessDriver::over_platform(platform, Vec::new()).expect("a driver");
    driver.boot();

    assert_eq!(
        driver.state().location.as_ref(),
        Some(&fake_path("other")),
        "the fallback root opened"
    );
}

/// A target equal to the Location is a Refresh: no `Navigated`, no History
/// change (Requirement 4.6).
#[test]
fn the_same_location_is_a_refresh_without_navigated() {
    let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
    driver.boot();

    let home = fake_path("home");
    let frame_location = driver.state().frame.pane.location.clone();
    assert!(!driver.state().history.can_go_back());
    assert!(!driver.state().frame.pane.history.can_go_back());

    let lists_before = driver
        .vfs_log()
        .calls()
        .iter()
        .filter(|call| call.method == "list")
        .count();
    open_path(&mut driver, &home);
    let lists_after = driver
        .vfs_log()
        .calls()
        .iter()
        .filter(|call| call.method == "list")
        .count();

    assert!(lists_after > lists_before, "the Location was listed again");
    assert!(
        !driver.state().history.can_go_back(),
        "a same-location refresh must not push History"
    );
    assert!(!driver.state().frame.pane.history.can_go_back());
    assert_eq!(driver.state().frame.pane.location, frame_location);
}

/// The frame's Back and Forward controls follow the Shell's stacks
/// (Requirement 4.9).
#[test]
fn can_go_back_and_forward_follow_the_shell_stacks() {
    let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
    driver.boot();

    let home = fake_path("home");
    let docs = fake_path("home/docs");
    open_path(&mut driver, &docs);

    assert_eq!(
        driver.state().frame.pane.history.can_go_back(),
        driver.state().history.can_go_back()
    );
    assert!(driver.state().history.can_go_back());

    driver.send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Back)));
    assert_eq!(driver.state().location.as_ref(), Some(&home));
    assert_eq!(
        driver.state().frame.pane.history.can_go_back(),
        driver.state().history.can_go_back()
    );
    assert_eq!(
        driver.state().frame.pane.history.can_go_forward(),
        driver.state().history.can_go_forward()
    );
    assert!(driver.state().history.can_go_forward());

    driver.send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Forward)));
    assert_eq!(driver.state().location.as_ref(), Some(&docs));
    assert_eq!(
        driver.state().frame.pane.history.can_go_forward(),
        driver.state().history.can_go_forward()
    );
}

/// Breadcrumbs and Up navigate to an ancestor (Requirements 4.4, 5.1).
#[test]
fn a_breadcrumb_and_up_reach_the_ancestor() {
    let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
    driver.boot();

    let home = fake_path("home");
    let docs = fake_path("home/docs");
    open_path(&mut driver, &docs);

    // Home is at depth 1 on this platform's display path, docs at depth 2.
    driver.send(Msg::Frame(FrameMessage::CrumbPressed { depth: 1 }));
    assert_eq!(driver.state().location.as_ref(), Some(&home));

    open_path(&mut driver, &docs);
    driver.send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Up)));
    assert_eq!(driver.state().location.as_ref(), Some(&home));
}

/// Typed paths: empty, invalid, a `stat` error and a non-folder each carry
/// their reason and stay put (Requirements 5.3, 5.4, 5.5).
#[test]
fn typed_paths_are_rejected_with_the_right_reason() {
    let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
    driver.boot();
    let home = fake_path("home");

    let error = |driver: &HeadlessDriver| {
        driver
            .state()
            .frame
            .pane
            .path_edit
            .as_ref()
            .and_then(|edit| edit.error.clone())
    };

    // Empty after trimming.
    submit(&mut driver, "   ");
    assert_eq!(error(&driver).as_deref(), Some("Enter a path"));
    assert_eq!(driver.state().location.as_ref(), Some(&home));

    // A relative path cannot become a `VfsPath` without a Location to resolve
    // against, which is the only way the build fails with `InvalidPath`.
    driver.state_mut().location = None;
    submit(&mut driver, "relative/folder");
    assert_eq!(error(&driver).as_deref(), Some("This path is not valid"));
    assert!(driver.state().location.is_none());

    // A `stat` error.
    submit(&mut driver, &fake_path("home/not-there").display());
    assert_eq!(
        error(&driver).as_deref(),
        Some("This folder no longer exists")
    );
    assert!(driver.state().location.is_none());

    // An entry that is not a folder.
    submit(&mut driver, &fake_path("home/notes.txt").display());
    assert_eq!(error(&driver).as_deref(), Some("not a folder"));
    assert!(driver.state().location.is_none());
}

/// Types `text` into the path bar and submits it.
fn submit(driver: &mut HeadlessDriver, text: &str) {
    if driver.state().frame.pane.path_edit.is_none() {
        driver.send(Msg::Frame(FrameMessage::PathBarBlankPressed));
    }
    driver.send(Msg::Frame(FrameMessage::PathEditChanged(text.to_owned())));
    driver.send(Msg::Frame(FrameMessage::PathEditSubmitted));
}

/// Places are re-sent on focus only when the result differs, and a failure
/// keeps them (Requirements 6.2, 6.4).
#[test]
fn focus_re_reads_the_places_only_when_they_change() {
    let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
    driver.boot();
    let home = fake_path("home");

    // A sentinel proves the update was not re-sent when nothing changed.
    let sentinel = view_host::Place::from_parts(
        view_host::PlaceKind::Network,
        view_host::LocationPath {
            style: view_host::LocationPath::host_style(),
            root: "sentinel".to_owned(),
            segments: Vec::new(),
        },
        "Sentinel",
    );
    driver.state_mut().frame.places.push(sentinel.clone());
    driver.send(Msg::Lifecycle(Lifecycle::Focused));
    assert!(
        driver.state().frame.places.contains(&sentinel),
        "an unchanged roots() result must not be re-sent"
    );

    // A different result is sent.
    let roots = vec![
        Root {
            id: RootId::new("home"),
            display_name: "Home".to_owned(),
            path: home.clone(),
            kind: RootKind::Home,
        },
        Root {
            id: RootId::new("other"),
            display_name: "Other".to_owned(),
            path: fake_path("home/generated"),
            kind: RootKind::Drive,
        },
    ];
    driver.send(Msg::Reply(Reply::Roots(Ok(roots))));
    assert_eq!(driver.state().frame.places.len(), 2);
    assert!(!driver.state().frame.places.contains(&sentinel));

    // A failure keeps the last Places and raises a notification.
    driver.send(Msg::Reply(Reply::Roots(Err(EngineError::NotFound {
        path: home.clone(),
    }))));
    assert_eq!(driver.state().frame.places.len(), 2);
    assert!(!driver.state().frame.notifications.is_empty());
    assert_eq!(driver.state().frame.places, places_of(&driver));
}

/// The frame's Places rebuilt from `AppState`, for the failure comparison.
fn places_of(driver: &HeadlessDriver) -> Vec<view_host::Place> {
    driver
        .state()
        .places
        .iter()
        .map(|(place, _)| place.clone())
        .collect()
}

/// A rejection keeps the edited text in the path bar (Requirement 5.5).
#[test]
fn the_path_editor_keeps_the_text_on_rejection() {
    let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
    driver.boot();

    submit(&mut driver, "   ");

    let edit = driver
        .state()
        .frame
        .pane
        .path_edit
        .as_ref()
        .expect("still editing");
    assert_eq!(edit.text, "   ");
    assert_eq!(edit.error.as_deref(), Some("Enter a path"));
}

/// An unknown Place index changes nothing (Requirement 6.3).
#[test]
fn an_out_of_range_place_changes_nothing() {
    let mut driver = HeadlessDriver::with_plugins(Vec::new()).expect("a driver");
    driver.boot();
    let before = driver.state().location.clone();

    driver.send(Msg::Frame(FrameMessage::PlacePressed { index: 99 }));

    assert_eq!(driver.state().location, before);
}
