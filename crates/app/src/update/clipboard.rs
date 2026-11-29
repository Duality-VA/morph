//! Morph's own Clipboard (design "Clipboard (Morph's own)").
//!
//! The Clipboard holds a mode and `VfsPath` values, never Session_Ids, because
//! a Session_Id ends with its Location_Session (Requirement 16). The system
//! clipboard is never read and never written (Requirement 16.8).

use std::collections::HashSet;

use engine_core::{OperationSummary, VfsPath};
use plugin_host::SessionId as HostSessionId;
use view_host::frame::state::ClipboardState;
use view_host::{ClipboardMode, HostUpdate};
use view_model::action::SessionId as ViewSessionId;

use crate::command::Command;
use crate::state::AppState;
use crate::update::apply_host_update;

/// Fills the Clipboard with the selected paths, mode `Copy`
/// (Requirements 16.1, 16.3).
pub fn copy(state: &mut AppState) -> Vec<Command> {
    fill(state, ClipboardMode::Copy)
}

/// Fills the Clipboard with the selected paths, mode `Cut`
/// (Requirements 16.2, 16.3).
pub fn cut(state: &mut AppState) -> Vec<Command> {
    fill(state, ClipboardMode::Cut)
}

/// Sets the mode and the resolved paths, and re-sends the state
/// (Requirements 16.3, 16.7).
fn fill(state: &mut AppState, mode: ClipboardMode) -> Vec<Command> {
    let paths = selected_paths(state);
    if paths.is_empty() {
        return Vec::new();
    }

    state.clipboard.mode = Some(mode);
    state.clipboard.paths = paths;
    // Replacing the Clipboard clears the previous dimming (Requirement 16.7).
    apply_cut(state);
    send(state)
}

/// Empties the Clipboard and clears the dimming (Requirements 16.7, 16.8).
pub fn clear(state: &mut AppState) -> Vec<Command> {
    state.clipboard.clear();
    apply_cut(state);
    apply_host_update(state, HostUpdate::Clipboard(ClipboardState::Empty))
}

/// Re-sends the Clipboard count and mode (Requirement 16.3).
pub fn send(state: &mut AppState) -> Vec<Command> {
    let update = match state.clipboard.mode {
        Some(mode) => ClipboardState::Holds {
            count: state.clipboard.paths.len() as u64,
            mode,
        },
        None => ClipboardState::Empty,
    };
    apply_host_update(state, HostUpdate::Clipboard(update))
}

/// Marks the Shell_Entry_List entries whose path is in a `Cut` Clipboard
/// (Requirement 16.4).
///
/// Called after every Shell_Entry_List change, so a re-listed entry keeps its
/// dimming and a replaced Clipboard dims nothing.
pub fn apply_cut(state: &mut AppState) {
    if state.clipboard.mode != Some(ClipboardMode::Cut) {
        state.store.set_cut(HashSet::new());
        return;
    }

    let cut: HashSet<ViewSessionId> = state
        .entries
        .location
        .iter()
        .chain(
            state
                .entries
                .children
                .iter()
                .flat_map(|(_, children)| children.iter()),
        )
        .filter(|(_, entry)| state.clipboard.paths.contains(&entry.path))
        .map(|(id, _)| ViewSessionId::from(id.clone()))
        .collect();
    state.store.set_cut(cut);
}

/// The paths of the selected entries, resolved through the host
/// (Requirements 16.1, 16.2).
fn selected_paths(state: &AppState) -> Vec<VfsPath> {
    let Some(plugin) = state.plugin.as_ref() else {
        return Vec::new();
    };
    state
        .selection
        .ids()
        .iter()
        .filter_map(|id| {
            let id = HostSessionId::from(id.clone());
            plugin.resolve(&id).map(|(path, _)| path)
        })
        .collect()
}

/// The Clipboard after a cut paste ended (Requirements 16.5, 16.6, PD-6).
///
/// A clean cut clears it; a partial or cancelled one keeps exactly the paths
/// that are not the source of a completed Item, in Clipboard order.
#[must_use]
pub fn cut_remainder(paths: &[VfsPath], summary: &OperationSummary) -> Vec<VfsPath> {
    if summary.failed == 0 && !summary.cancelled {
        return Vec::new();
    }
    paths
        .iter()
        .filter(|path| !summary.completed.iter().any(|item| &item.source == *path))
        .cloned()
        .collect()
}
