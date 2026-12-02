//! The confirmation dialogs, the no-application notification and the row
//! buttons through the Update_Function (tasks 6.16 to 6.19).
//!
//! The recording Opener and Launcher stand in for the platform, so every test
//! can say exactly what was started.

use std::sync::Arc;

use morph::message::Msg;
use plugin_host::SessionId as HostSessionId;
use view_host::FrameMessage;
use view_host::frame::dialog::{Dialog, DialogMessage};
use view_host::template::TemplateMessage;
use view_model::action::Role;

use crate::support::driver::HeadlessDriver;
use crate::support::launcher::FakeRoleEnv;
use crate::support::{fake_path, fixtures, host_id, open_path, store_id};

fn driver() -> HeadlessDriver {
    let mut driver = HeadlessDriver::over_platform(
        HeadlessDriver::fixture_platform(),
        vec![fixtures::buttons_root()],
    )
    .expect("a driver");
    driver.boot();
    open_path(&mut driver, &fake_path("home"));
    driver.wait_until(|state| state.template.is_some());
    driver
}

fn plugin(driver: &HeadlessDriver) -> plugin_host::PluginId {
    driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime")
        .plugins()
        .first()
        .expect("a plugin")
        .id
        .clone()
}

fn dialog_answer(driver: &mut HeadlessDriver, message: DialogMessage) {
    driver.send(Msg::Frame(FrameMessage::Dialog(message)));
}

fn status_note(driver: &HeadlessDriver) -> Option<String> {
    driver
        .state()
        .frame
        .status_note
        .as_ref()
        .map(|note| note.text.clone())
}

// ---- Links (6.16) ----

#[test]
fn the_first_link_press_shows_the_dialog_cancel_opens_nothing_and_open_opens_once() {
    let mut driver = driver();
    let opener = driver.use_recording_opener();
    let plugin = plugin(&driver);

    let commands = morph::update::opener::uri_event(
        driver.state_mut(),
        &plugin,
        "https://example.org/games/x",
    );
    driver.run_commands(commands);
    assert!(
        matches!(driver.state().frame.dialog, Some(Dialog::OpenUri(_))),
        "the first press asks"
    );
    assert!(opener.uris().is_empty());

    dialog_answer(&mut driver, DialogMessage::Cancel);
    assert!(driver.state().frame.dialog.is_none());
    assert!(opener.uris().is_empty(), "cancel opens nothing");

    let commands = morph::update::opener::uri_event(
        driver.state_mut(),
        &plugin,
        "https://example.org/games/x",
    );
    driver.run_commands(commands);
    dialog_answer(&mut driver, DialogMessage::Submit);
    assert!(driver.state().frame.dialog.is_none(), "the dialog closed");
    assert_eq!(opener.uris(), ["https://example.org/games/x"]);
    assert_eq!(
        status_note(&driver).as_deref(),
        Some("Opening https://example.org/games/x")
    );

    // The same plugin and scheme no longer asks.
    let commands =
        morph::update::opener::uri_event(driver.state_mut(), &plugin, "https://example.org/other");
    driver.run_commands(commands);
    assert!(driver.state().frame.dialog.is_none());
    assert_eq!(opener.uris().len(), 2);
}

#[test]
fn a_refused_link_raises_a_notification_and_no_dialog() {
    let mut driver = driver();
    let opener = driver.use_recording_opener();
    let plugin = plugin(&driver);
    let commands =
        morph::update::opener::uri_event(driver.state_mut(), &plugin, "javascript:alert(1)");
    driver.run_commands(commands);
    assert!(driver.state().frame.dialog.is_none());
    assert!(opener.uris().is_empty());
    assert!(
        driver
            .state()
            .frame
            .notifications
            .iter()
            .any(|notice| notice.spec.text.contains("tried to open a link")),
        "the refusal is shown"
    );
}

#[test]
fn a_failed_link_open_raises_a_warning() {
    let mut driver = driver();
    let opener = driver.use_recording_opener();
    opener.fail();
    let plugin = plugin(&driver);
    let commands =
        morph::update::opener::uri_event(driver.state_mut(), &plugin, "https://example.org/x");
    driver.run_commands(commands);
    dialog_answer(&mut driver, DialogMessage::Submit);
    assert!(
        driver
            .state()
            .frame
            .notifications
            .iter()
            .any(|notice| notice.spec.text.contains("could not be opened")),
        "the failure is shown"
    );
}

// ---- Open_With (6.18) ----

fn entry(driver: &HeadlessDriver, name: &str) -> HostSessionId {
    host_id(driver, name).expect("the entry id")
}

#[test]
fn open_with_asks_once_per_plugin_and_role_then_starts_directly() {
    let mut driver = driver();
    let launcher = driver.use_recording_launcher();
    driver.use_role_env(Arc::new(
        FakeRoleEnv::linux(None).with_path("zed", "/usr/bin/zed"),
    ));
    let plugin = plugin(&driver);
    let notes = entry(&driver, "notes.txt");

    let commands =
        morph::update::opener::open_with_event(driver.state_mut(), &plugin, &notes, Role::Editor);
    driver.run_commands(commands);
    assert!(matches!(
        driver.state().frame.dialog,
        Some(Dialog::OpenWith(_))
    ));
    assert!(launcher.calls().is_empty());

    dialog_answer(&mut driver, DialogMessage::Cancel);
    assert!(launcher.calls().is_empty(), "cancel starts nothing");

    let commands =
        morph::update::opener::open_with_event(driver.state_mut(), &plugin, &notes, Role::Editor);
    driver.run_commands(commands);
    dialog_answer(&mut driver, DialogMessage::Submit);
    assert_eq!(
        launcher.calls().len(),
        1,
        "one start after the confirmation"
    );
    assert_eq!(
        status_note(&driver).as_deref(),
        Some("Opening notes.txt in zed")
    );

    let docs = entry(&driver, "docs");
    let commands =
        morph::update::opener::open_with_event(driver.state_mut(), &plugin, &docs, Role::Editor);
    driver.run_commands(commands);
    assert!(driver.state().frame.dialog.is_none(), "no second question");
    assert_eq!(launcher.calls().len(), 2);
}

#[test]
fn no_application_shows_the_notification_with_a_settings_control_and_starts_nothing() {
    let mut driver = driver();
    let launcher = driver.use_recording_launcher();
    driver.use_role_env(Arc::new(FakeRoleEnv::linux(None)));
    let plugin = plugin(&driver);
    let notes = entry(&driver, "notes.txt");

    let commands =
        morph::update::opener::open_with_event(driver.state_mut(), &plugin, &notes, Role::Editor);
    driver.run_commands(commands);
    assert!(driver.state().frame.dialog.is_none());
    assert!(launcher.calls().is_empty());
    let notice = driver
        .state()
        .frame
        .notifications
        .iter()
        .find(|notice| notice.spec.text == "No application is configured for editor")
        .expect("the notification");
    assert_eq!(
        notice.action.as_ref().map(|action| action.label.as_str()),
        Some("Settings")
    );
}

#[test]
fn an_unsafe_path_warning_names_the_entry_and_the_application() {
    let mut driver = driver();
    let launcher = driver.use_recording_launcher();
    launcher.fail_with(morph::open_with::LaunchError::Unsafe);
    driver.use_role_env(Arc::new(
        FakeRoleEnv::linux(None).with_path("zed", "/usr/bin/zed"),
    ));
    let plugin = plugin(&driver);
    let notes = entry(&driver, "notes.txt");
    let commands =
        morph::update::opener::open_with_event(driver.state_mut(), &plugin, &notes, Role::Editor);
    driver.run_commands(commands);
    dialog_answer(&mut driver, DialogMessage::Submit);
    assert!(
        driver.state().frame.notifications.iter().any(|notice| {
            notice.spec.text
                == "Could not open notes.txt with zed: the path cannot be passed safely to a .cmd launcher"
        }),
        "{:?}",
        driver
            .state()
            .frame
            .notifications
            .iter()
            .map(|notice| notice.spec.text.clone())
            .collect::<Vec<_>>()
    );
}

// ---- The Row_Button_Column (6.17) ----

/// Pressing the button of one row delivers an Open_With_Action for that row's
/// entry only.
#[test]
fn a_row_button_opens_that_rows_entry_and_no_other() {
    let mut driver = driver();
    let launcher = driver.use_recording_launcher();
    driver.use_role_env(Arc::new(
        FakeRoleEnv::linux(None).with_path("zed", "/usr/bin/zed"),
    ));

    let docs = store_id(&driver, "docs").expect("the docs row");
    driver.send(Msg::Template(TemplateMessage::RowButton {
        column: 1,
        entry: docs.clone(),
    }));
    assert!(
        matches!(driver.state().frame.dialog, Some(Dialog::OpenWith(_))),
        "the first press asks"
    );
    dialog_answer(&mut driver, DialogMessage::Submit);

    let docs_path = driver
        .state()
        .plugin
        .as_ref()
        .expect("runtime")
        .resolve_id(&entry(&driver, "docs"))
        .expect("the docs entry")
        .path;
    let calls = launcher.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0].1, docs_path.as_path().as_os_str());

    // A second row starts without asking, with its own path.
    let notes = store_id(&driver, "notes.txt").expect("the notes row");
    driver.send(Msg::Template(TemplateMessage::RowButton {
        column: 1,
        entry: notes,
    }));
    let calls = launcher.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_ne!(calls[0].1, calls[1].1);
}

#[test]
fn a_row_button_for_a_column_that_is_not_a_button_does_nothing() {
    let mut driver = driver();
    let launcher = driver.use_recording_launcher();
    driver.use_role_env(Arc::new(
        FakeRoleEnv::linux(None).with_path("zed", "/usr/bin/zed"),
    ));
    let docs = store_id(&driver, "docs").expect("the docs row");
    driver.send(Msg::Template(TemplateMessage::RowButton {
        column: 0,
        entry: docs,
    }));
    assert!(driver.state().frame.dialog.is_none());
    assert!(launcher.calls().is_empty());
}
