//! The boundary test: the Frame works with no Default_Explorer
//! (Requirement 25).
//!
//! The tests run through the same app wiring as the product (the
//! `HeadlessDriver`), with only the Plugin_Roots changed through
//! `Startup.plugin_dirs`. The roots are built in temporary directories, so the
//! Repository_Root's `plugins/default-explorer/` is never touched (25.6).

use std::path::PathBuf;

use morph::message::Msg;
use morph::state::AppState;
use tempfile::TempDir;
use view_host::FrameMessage;
use view_host::frame::toolbar::ToolbarControl;
use view_host::view_area::model::ViewAreaState;

use crate::support::demo;
use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path};

/// A temporary Plugin_Root holding a copy of `plugins/notes` and no
/// Default_Explorer (Requirement 25.6).
struct NotesOnlyRoot {
    /// The root itself, held so the driver's `plugin_dirs` outlive it.
    root: PathBuf,
    /// The temporary directory the root lives in.
    _directory: TempDir,
}

impl NotesOnlyRoot {
    fn build() -> Self {
        let directory = TempDir::new().expect("a temporary plugin root");
        let notes = directory.path().join("notes");
        demo::copy_dir(&demo::repo_plugins().join("notes"), &notes)
            .expect("the notes plugin copies into the temporary root");
        Self {
            root: directory.path().to_path_buf(),
            _directory: directory,
        }
    }
}

/// Whether the view area shows "No views available for this folder".
fn shows_no_views(state: &AppState) -> bool {
    matches!(
        state.view_area.state(&state.frame),
        ViewAreaState::NoViews { .. }
    )
}

/// Waits until the open Location has no offered view.
fn wait_for_no_views(driver: &mut HeadlessDriver) {
    driver.wait_until(shows_no_views);
}

/// With the Notes_Plugin loaded but not the Default_Explorer, the
/// Mixed_Fixture has no view (Requirement 25.1).
#[test]
fn without_the_default_explorer_the_mixed_fixture_shows_no_views() {
    let root = NotesOnlyRoot::build();
    let mut driver = HeadlessDriver::over_platform(demo::demo_platform(), vec![root.root.clone()])
        .expect("a driver");

    driver.boot();
    let ids: Vec<String> = driver
        .state()
        .plugin
        .as_ref()
        .expect("the plugin runtime started")
        .plugins()
        .into_iter()
        .map(|plugin| plugin.id.as_str().to_owned())
        .collect();
    assert_eq!(
        ids,
        ["notes"],
        "Notes is loaded and the Default_Explorer is not"
    );
    open_path(&mut driver, &fake_path("home/mixed"));
    wait_for_no_views(&mut driver);

    assert!(
        driver.state().active_view.is_none(),
        "no view is active, because notes.cards scores 0 on the Mixed_Fixture"
    );
    assert!(
        driver.state().offered.is_empty(),
        "no view is offered for the Mixed_Fixture"
    );
}

/// One empty temporary Plugin_Root shows "No views available" in every
/// Location (Requirement 25.2).
#[test]
fn an_empty_plugin_root_shows_no_views_in_every_location() {
    let empty = TempDir::new().expect("a temporary empty plugin root");
    let mut driver =
        HeadlessDriver::over_platform(demo::demo_platform(), vec![empty.path().to_path_buf()])
            .expect("a driver");

    driver.boot();
    wait_for_no_views(&mut driver);
    assert_eq!(
        driver.state().location.as_ref().map(|path| path.display()),
        Some(fake_path("home").display()),
        "startup opened Home, which has no view"
    );

    for relative in ["home/mixed", "home/notes", "home"] {
        open_path(&mut driver, &fake_path(relative));
        wait_for_no_views(&mut driver);
        assert!(
            driver.state().active_view.is_none(),
            "{relative}: no view is active"
        );
        assert!(
            driver.state().offered.is_empty(),
            "{relative}: no view is offered"
        );
    }
}

/// The places sidebar, path bar, toolbar and status bar keep working while the
/// view area shows "No views available" (Requirement 25.3).
#[test]
fn the_frame_keeps_working_while_no_views_are_available() {
    let empty = TempDir::new().expect("a temporary empty plugin root");
    let mut driver =
        HeadlessDriver::over_platform(demo::demo_platform(), vec![empty.path().to_path_buf()])
            .expect("a driver");

    driver.boot();
    open_path(&mut driver, &fake_path("home/mixed"));
    wait_for_no_views(&mut driver);

    // The places sidebar still holds Home.
    let places = &driver.state().frame.places;
    assert_eq!(
        places.first().map(|place| place.kind),
        Some(view_host::PlaceKind::Home),
        "the places sidebar keeps Home"
    );
    assert_eq!(
        places.len(),
        driver.state().places.len(),
        "the Frame and the Shell list the same Places"
    );

    // The path bar opens on the open Location.
    driver.send(Msg::Frame(FrameMessage::PathBarBlankPressed));
    let edit = driver
        .state()
        .frame
        .pane
        .path_edit
        .as_ref()
        .expect("the path bar opens for editing");
    assert_eq!(
        Some(edit.text.clone()),
        driver
            .state()
            .frame
            .pane
            .location
            .as_ref()
            .map(|location| location.path.display_string()),
        "the path bar shows the open Location"
    );

    // The toolbar still refreshes the listing.
    let location = driver.state().location.clone();
    let before = driver.state().listing_epoch;
    driver.send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Refresh)));
    assert_eq!(
        driver.state().location,
        location,
        "Refresh keeps the Location"
    );
    assert!(
        driver.state().listing_epoch > before,
        "Refresh started a new listing"
    );

    // The status bar's count still equals the visible entries.
    assert_eq!(
        driver.state().frame.pane.listing.item_count,
        driver.state().store.entries().len() as u64,
        "the status bar count equals the visible entries"
    );
    assert!(
        !driver.state().store.entries().is_empty(),
        "the Mixed_Fixture was listed even with no view"
    );
}

/// Navigation to another folder, Back, Forward and Up all complete while no
/// view is available (Requirement 25.4).
#[test]
fn navigation_completes_while_no_views_are_available() {
    let empty = TempDir::new().expect("a temporary empty plugin root");
    let mut driver =
        HeadlessDriver::over_platform(demo::demo_platform(), vec![empty.path().to_path_buf()])
            .expect("a driver");

    let home = fake_path("home");
    let mixed = fake_path("home/mixed");
    let notes = fake_path("home/notes");

    driver.boot();
    assert_eq!(driver.state().location.as_ref(), Some(&home));

    open_path(&mut driver, &mixed);
    wait_for_no_views(&mut driver);
    assert_eq!(driver.state().location.as_ref(), Some(&mixed));

    open_path(&mut driver, &notes);
    wait_for_no_views(&mut driver);
    assert_eq!(driver.state().location.as_ref(), Some(&notes));

    driver.send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Back)));
    assert_eq!(driver.state().location.as_ref(), Some(&mixed));

    driver.send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Forward)));
    assert_eq!(driver.state().location.as_ref(), Some(&notes));

    driver.send(Msg::Frame(FrameMessage::Toolbar(ToolbarControl::Up)));
    assert_eq!(driver.state().location.as_ref(), Some(&home));
}

/// The boundary test leaves the Repository_Root's plugins in place
/// (Requirement 25.6).
#[test]
fn the_boundary_test_leaves_the_repository_plugins_in_place() {
    let root = NotesOnlyRoot::build();

    assert!(
        root.root.starts_with(std::env::temp_dir()),
        "the Plugin_Root is temporary: {}",
        root.root.display()
    );
    assert_ne!(
        root.root,
        demo::repo_plugins(),
        "the Plugin_Root is not the Repository_Root's plugins directory"
    );
    assert!(
        root.root.join("notes").join("plugin.toml").is_file(),
        "the temporary root holds the copied notes plugin"
    );
    assert!(
        !root.root.join("default-explorer").exists(),
        "the temporary root holds no Default_Explorer"
    );

    for plugin in ["default-explorer", "notes"] {
        let directory = demo::repo_plugins().join(plugin);
        assert!(
            directory.is_dir(),
            "{} is still in the repository",
            directory.display()
        );
        assert!(
            directory.join("plugin.toml").is_file(),
            "{} still has its manifest",
            directory.display()
        );
    }

    // Running a boundary test over the temporary root leaves the repository
    // plugins in the same place.
    let mut driver = HeadlessDriver::over_platform(demo::demo_platform(), vec![root.root.clone()])
        .expect("a driver");
    driver.boot();
    open_path(&mut driver, &fake_path("home/mixed"));
    wait_for_no_views(&mut driver);

    for plugin in ["default-explorer", "notes"] {
        assert!(
            demo::repo_plugins()
                .join(plugin)
                .join("plugin.toml")
                .is_file(),
            "{} is still in the repository after the boundary test",
            demo::repo_plugins().join(plugin).display()
        );
    }
}
