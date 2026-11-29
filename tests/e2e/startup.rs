//! Plugin runtime start and the Response_Pump (task 4.3).
//!
//! Requirements 10.2, 10.3, 10.4, 10.6, 10.8, 10.10.

use plugin_host::Severity;

use morph::command::Command;
use morph::state::PluginPhase;

use crate::support::driver::HeadlessDriver;
use crate::support::fixtures;

/// A missing Plugin_Directory is information, never an error
/// (Requirement 10.3).
#[test]
fn a_missing_plugin_directory_adds_an_info_diagnostic_only() {
    let mut driver =
        HeadlessDriver::with_plugins(vec![fixtures::missing_root()]).expect("a driver");
    driver.boot();

    let plugin = driver
        .state()
        .plugin
        .as_ref()
        .expect("the Plugin_Runtime reached AppState");
    let diagnostics = plugin.runtime_diagnostics();
    let info: Vec<_> = diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.message.contains("does not exist"))
        .collect();

    assert_eq!(
        info.len(),
        1,
        "one diagnostic per missing root: {diagnostics:?}"
    );
    assert_eq!(info[0].severity, Severity::Info);
    assert_eq!(info[0].plugin, None);
    assert!(plugin.plugins().is_empty(), "no plugin was loaded");
    assert_eq!(driver.state().plugin_phase, PluginPhase::Ready);
}

/// A duplicate id keeps the first and files one diagnostic
/// (Requirement 10.4).
#[test]
fn a_duplicate_plugin_id_keeps_the_first_directory() {
    let mut driver =
        HeadlessDriver::with_plugins(vec![fixtures::first_root(), fixtures::second_root()])
            .expect("a driver");
    driver.boot();

    let plugin = driver
        .state()
        .plugin
        .as_ref()
        .expect("the Plugin_Runtime reached AppState");
    let plugins = plugin.plugins();

    assert_eq!(plugins.len(), 1, "the duplicate is not loaded twice");
    assert_eq!(plugins[0].id.as_str(), "fixture-list");
    assert_eq!(
        std::fs::canonicalize(&plugins[0].dir).expect("the plugin directory"),
        std::fs::canonicalize(fixtures::first_root().join("fixture-list")).expect("the first one")
    );

    let diagnostics = plugin.runtime_diagnostics();
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("duplicate plugin id")),
        "the duplicate is filed: {diagnostics:?}"
    );
}

/// The Runtime reaches `AppState` only through the `PluginsStarted` reply
/// (Requirements 10.2, 10.10).
#[test]
fn the_runtime_reaches_the_state_only_through_the_start_reply() {
    let mut driver = HeadlessDriver::with_plugins(vec![fixtures::first_root()]).expect("a driver");
    assert!(driver.state().plugin.is_none());
    assert_eq!(driver.state().plugin_phase, PluginPhase::NotStarted);

    let commands = morph::update::startup(driver.state_mut());
    assert!(
        matches!(commands.first(), Some(Command::StartPlugins { .. })),
        "boot starts the plugins first"
    );
    assert_eq!(
        driver.state().plugin_phase,
        PluginPhase::Starting,
        "issuing the Command does not install a runtime"
    );
    assert!(
        driver.state().plugin.is_none(),
        "starting alone must not put a runtime in the state"
    );

    let mut booted = HeadlessDriver::with_plugins(vec![fixtures::first_root()]).expect("a driver");
    booted.boot();
    assert!(booted.state().plugin.is_some());
    assert_eq!(booted.state().plugin_phase, PluginPhase::Ready);
}

/// Responses arrive in receive order, per plugin (Requirement 10.8).
#[test]
fn the_response_pump_delivers_every_response_in_receive_order() {
    let mut driver = HeadlessDriver::with_plugins(vec![fixtures::first_root()]).expect("a driver");
    driver.boot();

    assert!(
        driver.state().location.is_some(),
        "boot opened the Home root"
    );
    driver.wait_for_responses(2);

    let responses = driver.responses();
    assert!(
        responses.len() >= 2,
        "the plugin answered Load and the render request: {responses:?}"
    );
    assert!(responses.iter().all(|(plugin, _)| plugin == "fixture-list"));

    let sequences: Vec<u64> = responses.iter().map(|(_, seq)| *seq).collect();
    assert!(
        sequences.windows(2).all(|pair| pair[0] < pair[1]),
        "the pump reordered a plugin's responses: {sequences:?}"
    );

    // Every response was handed to `Runtime::observe`, so the plugin host is
    // still the one that consumed it.
    assert_eq!(
        driver
            .state()
            .plugin
            .as_ref()
            .map(|plugin| plugin.plugins().len()),
        Some(1)
    );
}
