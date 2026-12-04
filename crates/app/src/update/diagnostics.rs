//! The plugin issue count, the Diagnostics drawer and the recovery requests
//! (design "Render and diagnostics").

use std::time::UNIX_EPOCH;

use plugin_host::{Diagnostic, Severity};
use view_host::HostUpdate;
use view_host::frame::diagnostics::DiagnosticRow;
use view_host::frame::state::PluginRef;

use crate::command::Command;
use crate::state::AppState;
use crate::update::{apply_host_update, views};

/// The ID of the shipped default explorer (Requirement 12.7).
const DEFAULT_EXPLORER: &str = "default-explorer";

/// Recomputes the Issue_Count and refreshes an open drawer
/// (Requirements 12.5, 12.13).
pub fn refresh(state: &mut AppState) -> Vec<Command> {
    // The drawer is the frame's; the shell mirrors it so a refresh knows
    // whether rows must be re-sent.
    state.diagnostics_open = state.frame.diagnostics.open;
    if state.plugin.is_none() {
        return Vec::new();
    }

    let set = diagnostic_set(state);
    let issues = set
        .iter()
        .filter(|diagnostic| matches!(diagnostic.severity, Severity::Warning | Severity::Error))
        .count() as u32;

    let mut commands = Vec::new();
    if issues != state.issues_sent {
        state.issues_sent = issues;
        commands.extend(apply_host_update(state, HostUpdate::Issues(issues)));
    }

    if state.diagnostics_open {
        let rows = rows(state, &set);
        if !same_rows(&rows, state.frame.diagnostics.rows()) {
            commands.extend(apply_host_update(state, HostUpdate::Diagnostics(rows)));
        }
    }
    commands
}

/// Fills the drawer the Frame just opened (Requirement 12.12).
pub fn open(state: &mut AppState) -> Vec<Command> {
    state.diagnostics_open = true;
    let set = diagnostic_set(state);
    let rows = rows(state, &set);
    let mut commands = apply_host_update(state, HostUpdate::Diagnostics(rows));
    // The count is recomputed with the rows, so an Info-only drawer still
    // reports zero issues (Requirement 12.5).
    commands.extend(refresh(state));
    commands
}

/// Forgets every recorded diagnostic and refreshes the open drawer.
pub fn clear(state: &mut AppState) -> Vec<Command> {
    if let Some(plugin) = state.plugin.as_ref() {
        plugin.clear_diagnostics();
    }
    refresh(state)
}

/// Retries one plugin by its opaque id (Requirement 12.6).
pub fn retry_plugin(state: &mut AppState, plugin_ref: &PluginRef) -> Vec<Command> {
    let Some(plugin) = state.plugin.as_mut() else {
        return Vec::new();
    };
    let Some(id) = plugin
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin_ref.as_str())
        .map(|info| info.id)
    else {
        return Vec::new();
    };

    let result = plugin.reload(&id);
    match result {
        Ok(_) => diagnostics_refresh(state),
        Err(error) => {
            if let Some(plugin) = state.plugin.as_ref() {
                plugin.record_runtime_diagnostic(
                    Severity::Warning,
                    format!("The plugin {id} could not be retried: {error}"),
                );
            }
            diagnostics_refresh(state)
        }
    }
}

/// Activates the default explorer when it is offered (Requirement 12.7).
pub fn use_default_explorer(state: &mut AppState) -> Vec<Command> {
    let address = state
        .offered
        .iter()
        .filter(|offered| offered.address.plugin().as_str() == DEFAULT_EXPLORER)
        .fold(
            None::<&plugin_host::OfferedView>,
            |best, offered| match best {
                Some(current) if current.score >= offered.score => Some(current),
                _ => Some(offered),
            },
        )
        .map(|offered| offered.address.clone());

    match address {
        Some(address) => views::choose_address(state, &address),
        None => Vec::new(),
    }
}

/// The Diagnostic_Set: the runtime ring plus every plugin's ring.
fn diagnostic_set(state: &AppState) -> Vec<Diagnostic> {
    let Some(plugin) = state.plugin.as_ref() else {
        return Vec::new();
    };
    let mut set = plugin.runtime_diagnostics();
    for info in plugin.plugins() {
        if let Ok(mut diagnostics) = plugin.diagnostics(&info.id) {
            set.append(&mut diagnostics);
        }
    }
    let user_root = state.config_dir.user_plugins.display().to_string();
    // A development build deliberately names the folder next to the
    // executable, and a user plugin that repeats a built-in id is ignored by
    // discovery. Neither is actionable, so neither belongs in the drawer.
    set.retain(|diagnostic| !expected_startup_noise(diagnostic, &user_root));
    set
}

fn expected_startup_noise(diagnostic: &Diagnostic, user_root: &str) -> bool {
    match diagnostic.severity {
        Severity::Info => {
            diagnostic.message.starts_with("plugin root ")
                && diagnostic.message.ends_with(" does not exist; skipping it")
        }
        Severity::Warning => {
            diagnostic.message.starts_with("duplicate plugin id ")
                && diagnostic.message.contains(user_root)
        }
        Severity::Error => false,
    }
}

/// One row per diagnostic, newest first, in the order the panel keeps
/// (Requirement 12.12).
fn rows(state: &AppState, set: &[Diagnostic]) -> Vec<DiagnosticRow> {
    let plugins = state
        .plugin
        .as_ref()
        .map(plugin_host::Runtime::plugins)
        .unwrap_or_default();

    let mut rows: Vec<DiagnosticRow> = set
        .iter()
        .map(|diagnostic| {
            let label = diagnostic.plugin.as_ref().map_or_else(String::new, |id| {
                plugins.iter().find(|info| &info.id == id).map_or_else(
                    || id.as_str().to_owned(),
                    |info| info.manifest.name().to_owned(),
                )
            });
            DiagnosticRow {
                plugin: diagnostic
                    .plugin
                    .as_ref()
                    .map(|id| PluginRef::new(id.as_str())),
                plugin_label: label,
                view: diagnostic.view.clone(),
                phase: diagnostic.phase.map(|phase| format!("{phase:?}")),
                message: diagnostic.message.clone(),
                time_ms: diagnostic
                    .time
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |elapsed| elapsed.as_millis() as i64),
            }
        })
        .collect();

    // The panel reverses then stable-sorts by descending time; match it so an
    // unchanged set compares equal to the rows it already holds.
    rows.reverse();
    rows.sort_by_key(|row| std::cmp::Reverse(row.time_ms));
    rows
}

/// Whether two row lists hold the same rows, whatever their tie order.
fn same_rows(left: &[DiagnosticRow], right: &[DiagnosticRow]) -> bool {
    if left.len() != right.len() {
        return false;
    }
    let key = |row: &DiagnosticRow| {
        (
            row.time_ms,
            row.message.clone(),
            row.plugin_label.clone(),
            row.view.clone(),
            row.phase.clone(),
        )
    };
    let mut left: Vec<_> = left.iter().map(key).collect();
    let mut right: Vec<_> = right.iter().map(key).collect();
    left.sort();
    right.sort();
    left == right
}

/// Recomputes the count without letting the caller hold a plugin borrow.
fn diagnostics_refresh(state: &mut AppState) -> Vec<Command> {
    refresh(state)
}
