//! Uri_Actions and Open_With_Actions through the Shell (Requirements 37, 49).
//!
//! The UI dialog tasks consume the decisions; these tests pin the backend
//! decision, the confirmation memory and the single-argument launch.

use std::sync::Arc;

use plugin_host::SessionId as HostSessionId;
use view_model::action::Role;

use crate::support::driver::HeadlessDriver;
use crate::support::launcher::FakeRoleEnv;
use crate::support::{fake_path, fixtures, host_id, open_path};

fn permission_driver() -> HeadlessDriver {
    let mut driver = HeadlessDriver::over_platform(
        HeadlessDriver::fixture_platform(),
        vec![fixtures::permissions_root()],
    )
    .expect("a driver");
    driver.boot();
    open_path(&mut driver, &fake_path("home"));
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

#[test]
fn a_refused_uri_records_a_diagnostic_and_opens_nothing() {
    let mut driver = permission_driver();
    let opener = driver.use_recording_opener();
    let plugin = plugin(&driver);
    let decision =
        morph::update::opener::uri_requested(driver.state_mut(), &plugin, "javascript:alert(1)");
    let morph::update::opener::UriDecision::Refused(commands) = decision else {
        panic!("a javascript URI was not refused");
    };
    driver.run_commands(commands);
    assert!(opener.uris().is_empty());
    let diagnostics = driver
        .state()
        .plugin
        .as_ref()
        .expect("runtime")
        .diagnostics(&plugin)
        .expect("diagnostics");
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("action.open_uri:")),
        "{diagnostics:?}"
    );
}

#[test]
fn the_first_allowed_uri_asks_and_the_second_of_the_same_scheme_opens_directly() {
    let mut driver = permission_driver();
    let opener = driver.use_recording_opener();
    let plugin = plugin(&driver);
    let first = morph::update::opener::uri_requested(
        driver.state_mut(),
        &plugin,
        "https://example.org/games/x",
    );
    let morph::update::opener::UriDecision::Confirm { uri, .. } = first else {
        panic!("the first URI did not ask");
    };
    assert!(opener.uris().is_empty());
    let commands = morph::update::opener::confirm_uri(driver.state_mut(), &plugin, uri, true);
    driver.run_commands(commands);
    assert_eq!(opener.uris(), ["https://example.org/games/x"]);

    let second = morph::update::opener::uri_requested(
        driver.state_mut(),
        &plugin,
        "https://example.org/other",
    );
    let morph::update::opener::UriDecision::Open(commands) = second else {
        panic!("the second URI asked again");
    };
    driver.run_commands(commands);
    assert_eq!(opener.uris().len(), 2);
}

#[test]
fn a_cancelled_confirmation_opens_nothing() {
    let mut driver = permission_driver();
    let opener = driver.use_recording_opener();
    let plugin = plugin(&driver);
    let first =
        morph::update::opener::uri_requested(driver.state_mut(), &plugin, "https://example.org/x");
    let morph::update::opener::UriDecision::Confirm { uri, .. } = first else {
        panic!("the first URI did not ask");
    };
    let commands = morph::update::opener::confirm_uri(driver.state_mut(), &plugin, uri, false);
    driver.run_commands(commands);
    assert!(opener.uris().is_empty());
}

#[test]
fn open_with_asks_once_and_starts_the_editor_with_one_argument() {
    let mut driver = permission_driver();
    let launcher = driver.use_recording_launcher();
    let env = Arc::new(FakeRoleEnv::linux(Some("/usr/bin/zed")).with_file("/usr/bin/zed"));
    driver.use_role_env(env);
    let plugin = plugin(&driver);
    let id: HostSessionId = host_id(&driver, "notes.txt").expect("the entry id");
    let path = driver
        .state()
        .plugin
        .as_ref()
        .expect("runtime")
        .resolve_id(&id)
        .expect("the resolved entry")
        .path;
    let first =
        morph::update::opener::open_with_requested(driver.state_mut(), &plugin, &id, Role::Editor);
    let morph::update::opener::OpenWithDecision::Confirm { display, .. } = first else {
        panic!("the first Open_With press did not ask");
    };
    assert_eq!(display, "zed");
    assert!(launcher.calls().is_empty());

    // Cancel starts nothing.
    let commands = morph::update::opener::confirm_open_with(
        driver.state_mut(),
        &plugin,
        &id,
        Role::Editor,
        false,
    );
    driver.run_commands(commands);
    assert!(launcher.calls().is_empty());

    let commands = morph::update::opener::confirm_open_with(
        driver.state_mut(),
        &plugin,
        &id,
        Role::Editor,
        true,
    );
    driver.run_commands(commands);
    assert_eq!(launcher.calls().len(), 1);
    assert_eq!(
        launcher.calls()[0].0,
        std::path::PathBuf::from("/usr/bin/zed")
    );
    assert_eq!(launcher.calls()[0].1, path.as_path().as_os_str());

    // The next press of the same plugin and Role starts at once.
    let second =
        morph::update::opener::open_with_requested(driver.state_mut(), &plugin, &id, Role::Editor);
    let morph::update::opener::OpenWithDecision::Open(commands) = second else {
        panic!("the second Open_With press asked again");
    };
    driver.run_commands(commands);
    assert_eq!(launcher.calls().len(), 2);
}

#[test]
fn open_with_without_an_application_reports_no_app() {
    let mut driver = permission_driver();
    let launcher = driver.use_recording_launcher();
    driver.use_role_env(Arc::new(FakeRoleEnv::linux(None)));
    let plugin = plugin(&driver);
    let id: HostSessionId = host_id(&driver, "notes.txt").expect("the entry id");
    let decision =
        morph::update::opener::open_with_requested(driver.state_mut(), &plugin, &id, Role::Editor);
    assert!(matches!(
        decision,
        morph::update::opener::OpenWithDecision::NoApp
    ));
    assert!(launcher.calls().is_empty());
}

#[test]
fn a_uri_reply_error_raises_a_warning() {
    let mut driver = permission_driver();
    let opener = driver.use_recording_opener();
    opener.fail();
    let plugin = plugin(&driver);
    let first =
        morph::update::opener::uri_requested(driver.state_mut(), &plugin, "https://example.org/x");
    let morph::update::opener::UriDecision::Confirm { uri, .. } = first else {
        panic!("the first URI did not ask");
    };
    let commands = morph::update::opener::confirm_uri(driver.state_mut(), &plugin, uri, true);
    driver.run_commands(commands);
    assert!(opener.uris().is_empty());
    // The notification is part of the frame state after the reply.
    assert!(
        driver
            .state()
            .frame
            .notifications
            .iter()
            .any(|notification| notification.spec.text.contains("could not be opened")),
        "{:?}",
        driver.state().frame.notifications
    );
}
