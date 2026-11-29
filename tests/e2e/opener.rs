//! Opener tests (task 17.2).
//!
//! Requirements 12.8, 12.9, 22.1, 22.2, 22.3, 22.5, 22.8.

use engine_core::RootKind;
use engine_fs_local::testing::FakePlatform;
use morph::message::Msg;
use plugin_host::SessionId as HostSessionId;
use view_model::action::{Action, SessionId as StoreSessionId};

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, fixtures, host_id};

fn driver() -> HeadlessDriver {
    let platform = FakePlatform::builder()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .dir("home/docs")
        .file("home/docs/report.pdf", b"%PDF-1.4")
        .add_root("home", None, RootKind::Home)
        .build();
    let mut driver =
        HeadlessDriver::over_platform(platform, vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.active_instance.is_some());
    driver
}

/// Opens the entry with this display name through the real action path.
fn open(driver: &mut HeadlessDriver, name: &str) {
    let id = host_id(driver, name).unwrap_or_else(|| panic!("no entry named {name}"));
    let commands =
        morph::update::deliver_action(driver.state_mut(), Action::open(StoreSessionId::from(id)));
    driver.run_commands(commands);
}

/// A file reaches the fake with the path `Runtime::resolve` returned
/// (Requirements 22.1, 22.5).
#[test]
fn a_file_reaches_the_opener_with_the_resolved_path() {
    let mut driver = driver();
    let opener = driver.use_recording_opener();

    open(&mut driver, "notes.txt");

    let expected = driver
        .state()
        .entries
        .location
        .iter()
        .find(|(_, entry)| entry.display_name == "notes.txt")
        .map(|(_, entry)| entry.path.display())
        .expect("the entry is listed");
    assert_eq!(opener.opened(), vec![expected]);
}

/// A folder navigates instead of opening (Requirement 22.2).
#[test]
fn a_folder_navigates() {
    let mut driver = driver();
    let opener = driver.use_recording_opener();

    open(&mut driver, "docs");

    assert_eq!(driver.state().location, Some(fake_path("home/docs")));
    assert!(
        opener.opened().is_empty(),
        "a folder is not handed to the Opener"
    );
}

/// An Opener failure raises a danger notification and leaves the state
/// otherwise unchanged (Requirement 22.3).
#[test]
fn an_opener_failure_raises_a_notification() {
    let mut driver = driver();
    let opener = driver.use_recording_opener();
    opener.fail();
    let before = driver.state().location.clone();

    open(&mut driver, "notes.txt");

    assert_eq!(driver.state().location, before);
    let notifications: Vec<String> = driver
        .state()
        .frame
        .notifications
        .iter()
        .map(|item| item.spec.text.clone())
        .collect();
    assert!(
        notifications
            .iter()
            .any(|text| text.contains("could not be opened")),
        "{notifications:?}"
    );
}

/// A stale Session_Id files a Warning and opens nothing
/// (Requirements 12.9, 22.8).
#[test]
fn a_stale_id_files_a_warning() {
    let mut driver = driver();
    let opener = driver.use_recording_opener();

    let commands =
        morph::update::opener::requested(driver.state_mut(), &HostSessionId::new("not-a-live-id"));
    driver.run_commands(commands);

    assert!(opener.opened().is_empty());
    let rows = driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime")
        .runtime_diagnostics();
    assert!(
        rows.iter()
            .any(|diagnostic| diagnostic.message.contains("no longer in the list")),
        "{rows:?}"
    );
}

/// `OpenPluginDirectory` hands the user plugin directory to the Opener
/// (Requirement 12.8).
///
/// The Config_Directory is created lazily, so the user plugin directory is
/// normally absent on a fresh install: the Shell must create it instead of
/// failing to open a path that does not exist.
#[test]
fn the_plugin_directory_reaches_the_opener() {
    let mut driver = driver();
    let opener = driver.use_recording_opener();
    let expected = driver.state().config_dir.user_plugins.clone();
    assert!(
        !expected.exists(),
        "the temporary Config_Directory has no plugin directory yet"
    );

    let commands = morph::update::opener::open_plugin_directory(driver.state_mut());
    driver.run_commands(commands);

    assert!(
        expected.is_dir(),
        "the plugin directory was created before it was opened"
    );
    assert_eq!(
        opener.opened(),
        vec![expected.display().to_string()],
        "the created directory is what the Opener received"
    );
}

/// An Opener failure on the plugin directory raises a notification that names
/// it, instead of the generic file wording (Requirement 12.8).
#[test]
fn a_plugin_directory_failure_raises_a_named_notification() {
    let mut driver = driver();
    let opener = driver.use_recording_opener();
    opener.fail();

    let commands = morph::update::opener::open_plugin_directory(driver.state_mut());
    driver.run_commands(commands);

    let notifications: Vec<String> = driver
        .state()
        .frame
        .notifications
        .iter()
        .map(|item| item.spec.text.clone())
        .collect();
    assert!(
        notifications
            .iter()
            .any(|text| text.contains("plugin directory could not be opened")),
        "{notifications:?}"
    );
}

/// The request route is wired: the view area's plugin-directory control asks
/// the Shell, which reaches the Opener.
#[test]
fn the_plugin_directory_request_is_routed() {
    let mut driver = driver();
    let opener = driver.use_recording_opener();

    driver.send(Msg::ViewArea(
        view_host::view_area::ViewAreaMessage::OpenPluginDirectory,
    ));

    assert_eq!(opener.opened().len(), 1);
}
