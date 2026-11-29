//! Actions and diagnostics (task 11.3).
//!
//! Requirements 10.3, 12.5, 12.7, 12.10, 12.11, 12.12, 12.13.

use std::collections::BTreeMap;

use morph::message::Msg;
use plugin_host::Severity;
use view_host::view_area::ViewAreaMessage;
use view_host::view_area::model::ViewAreaState;
use view_host::{FrameMessage, ViewChoiceId};
use view_model::action::{Action, ActionKey, ActionValue};

use crate::support::driver::HeadlessDriver;
use crate::support::fixtures;

/// A Shell with the two-views Fixture_Plugin and its first Definition on
/// screen.
fn driver() -> HeadlessDriver {
    let mut driver =
        HeadlessDriver::with_plugins(vec![fixtures::two_views_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());
    driver
}

/// The plugin id of the loaded fixture.
fn plugin_id(driver: &HeadlessDriver) -> plugin_host::PluginId {
    driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime reached the state")
        .plugins()
        .first()
        .expect("the fixture plugin loaded")
        .id
        .clone()
}

fn active(driver: &HeadlessDriver) -> Option<String> {
    driver
        .state()
        .active_view
        .as_ref()
        .map(|address| address.as_str().to_owned())
}

/// An `Info` diagnostic adds nothing to the Issue_Count (Requirement 10.3,
/// PD-10).
#[test]
fn an_info_diagnostic_adds_nothing_to_the_count() {
    let mut driver = driver();
    driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime")
        .record_runtime_diagnostic(Severity::Info, "the user plugin directory is missing");

    // A Location_API call recomputes the count (Requirement 12.5).
    driver.send(Msg::Frame(FrameMessage::FilterChanged(String::new())));

    assert_eq!(driver.state().frame.plugin_issues, 0);
}

/// `OpenDiagnostics` fills the drawer (Requirement 12.12), and a new
/// diagnostic refreshes it while it is open (Requirement 12.13).
#[test]
fn open_diagnostics_fills_the_drawer_and_new_rows_refresh_it() {
    let mut driver = driver();
    let plugin = driver.state().plugin.as_ref().expect("the runtime");
    plugin.record_runtime_diagnostic(Severity::Warning, "first problem");

    driver.send(Msg::Frame(FrameMessage::OpenDiagnostics));

    assert!(driver.state().frame.diagnostics.open);
    assert_eq!(driver.state().frame.plugin_issues, 1);
    let rows: Vec<String> = driver
        .state()
        .frame
        .diagnostics
        .rows()
        .iter()
        .map(|row| row.message.clone())
        .collect();
    assert!(
        rows.iter().any(|message| message == "first problem"),
        "the drawer was populated: {rows:?}"
    );

    driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime")
        .record_runtime_diagnostic(Severity::Warning, "second problem");
    driver.send(Msg::Frame(FrameMessage::FilterChanged(String::new())));

    assert_eq!(driver.state().frame.plugin_issues, 2);
    let rows: Vec<String> = driver
        .state()
        .frame
        .diagnostics
        .rows()
        .iter()
        .map(|row| row.message.clone())
        .collect();
    assert!(
        rows.iter().any(|message| message == "second problem"),
        "the open drawer followed the new diagnostic: {rows:?}"
    );
}

/// An unknown `host.*` action is dropped with the host's diagnostic and
/// nothing else changes (Requirement 12.10).
#[test]
fn an_unknown_host_action_is_dropped_with_the_hosts_diagnostic() {
    let mut driver = driver();
    let generation = driver.state().view_area.generation();
    let before_active = active(&driver);
    let before_location = driver.state().location.clone();

    // The fixture's button carries `{ type = "host.bogus" }`; it is the
    // column's first child, so its pre-order index is 1.
    driver.send(Msg::ViewArea(ViewAreaMessage::Pressed {
        generation,
        node: 1,
    }));

    assert_eq!(active(&driver), before_active);
    assert_eq!(driver.state().location, before_location);
    assert_eq!(driver.state().frame.plugin_issues, 1);

    let id = plugin_id(&driver);
    let diagnostics = driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime")
        .diagnostics(&id)
        .expect("the plugin's diagnostics");
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("host.bogus")),
        "the host filed its own diagnostic: {diagnostics:?}"
    );
}

/// A `deliver_action` error files a Warning and leaves the state otherwise
/// unchanged (Requirement 12.11).
#[test]
fn a_deliver_action_error_files_a_warning() {
    let mut driver = driver();

    // The fragile view renders once, then a re-render raises: the instance is
    // failed while its last rendered Definition is still the active one.
    driver.send(Msg::Frame(FrameMessage::ViewChosen(ViewChoiceId::new(
        "two-views.fragile",
    ))));
    driver.wait_until(|state| state.template.is_some());
    driver.send(Msg::Frame(FrameMessage::FilterChanged(String::new())));
    driver.wait_until(|state| {
        matches!(
            state.view_area.state(&state.frame),
            ViewAreaState::ViewFailed(_)
        )
    });

    let action = Action::new(BTreeMap::from([(
        ActionKey::Name("type".to_owned()),
        ActionValue::String("fixture.act".to_owned()),
    )]))
    .expect("an action with a type");

    let location = driver.state().location.clone();
    let commands = morph::update::deliver_action(driver.state_mut(), action);
    driver.run_commands(commands);

    assert_eq!(driver.state().location, location, "nothing else changed");
    let rows = driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime")
        .runtime_diagnostics();
    assert!(
        rows.iter().any(|diagnostic| diagnostic
            .message
            .contains("The action could not be delivered")),
        "the failure was filed as a runtime Warning: {rows:?}"
    );
    assert_eq!(
        rows.last().map(|diagnostic| diagnostic.severity),
        Some(Severity::Warning)
    );
}

/// `UseDefaultExplorer` with no such view changes nothing (Requirement 12.7).#[test]
fn use_default_explorer_without_such_a_view_changes_nothing() {
    let mut driver = driver();
    let before_active = active(&driver);
    let before_views = driver.state().frame.pane.views.clone();

    driver.send(Msg::ViewArea(ViewAreaMessage::UseDefaultExplorer));

    assert_eq!(active(&driver), before_active);
    assert_eq!(driver.state().frame.pane.views, before_views);
}
