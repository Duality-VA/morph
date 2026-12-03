//! Host-owned selection (design "Selection").
//!
//! The Shell is the only owner of the Selection. Every `host.select` action and
//! every `TemplateOutput::Selection` is a proposal: it goes to
//! `Runtime::set_selection`, and the Shell adopts the ids of the
//! `SelectionChanged` the host returns, because only the host knows which ids
//! name a live entry of the Location or of an expanded folder
//! (Requirements 15.1, 15.2, 15.13).

use engine_core::EntryId;
use plugin_host::{LocationEvent, SessionId as HostSessionId};
use view_host::{HostUpdate, SelectionSummary};
use view_model::action::SessionId as ViewSessionId;
use view_model::selection::{self as model, Selection};

use crate::command::Command;
use crate::state::AppState;
use crate::update::apply_host_update;
use crate::update::tree;
use crate::update::views;

/// Adopts the ids one `SelectionChanged` event kept (Requirements 15.2,
/// 15.3).
///
/// The anchor and the focus are kept when their ids survive, because the
/// template needs both to draw its range gestures (Requirement 15.13).
pub fn adopted(state: &mut AppState, ids: Vec<HostSessionId>) -> Vec<Command> {
    let kept: Vec<ViewSessionId> = ids.into_iter().map(ViewSessionId::from).collect();
    let in_kept = |id: &ViewSessionId| kept.contains(id);
    let anchor = state.selection.anchor().filter(|id| in_kept(id)).cloned();
    let focus = state.selection.focus().filter(|id| in_kept(id)).cloned();
    let next = Selection::from_parts(kept, anchor, focus);
    set_selection(state, next)
}

/// Applies a Selection the Shell computed itself, such as Select All
/// (Requirements 15.7, 15.8).
///
/// The ids go to the host first, so the plugin's `data.selection` and the
/// template draw the same set (Requirement 15.3). The anchor and the focus of
/// `next` are kept when their ids survive the host's own pruning.
pub fn apply(state: &mut AppState, next: Selection) -> Vec<Command> {
    let proposed: Vec<HostSessionId> = next
        .ids()
        .iter()
        .map(|id| HostSessionId::from(id.clone()))
        .collect();
    let Some(kept) = push_to_host(state, &proposed) else {
        return Vec::new();
    };

    let kept: Vec<ViewSessionId> = kept.into_iter().map(ViewSessionId::from).collect();
    let in_kept = |id: &ViewSessionId| kept.contains(id);
    let anchor = next.anchor().filter(|id| in_kept(id)).cloned();
    let focus = next.focus().filter(|id| in_kept(id)).cloned();
    set_selection(state, Selection::from_parts(kept, anchor, focus))
}

/// Takes the entry with session id `key` out of the Selection, as the view's
/// own click would, so the view and the assistant's context stay one set.
pub fn deselect(state: &mut AppState, key: &str) -> Vec<Command> {
    let kept: Vec<ViewSessionId> = state
        .selection
        .ids()
        .iter()
        .filter(|id| id.as_str() != key)
        .cloned()
        .collect();
    if kept.len() == state.selection.len() {
        return Vec::new();
    }
    let anchor = state
        .selection
        .anchor()
        .filter(|id| kept.contains(id))
        .cloned();
    let focus = state
        .selection
        .focus()
        .filter(|id| kept.contains(id))
        .cloned();
    apply(state, Selection::from_parts(kept, anchor, focus))
}

/// Adopts a proposal a Template_Output carried (Requirement 15.1).
pub fn proposed(state: &mut AppState, proposed: &Selection) -> Vec<Command> {
    apply(state, proposed.clone())
}

/// Selects every row of the Display_Order, or every visible entry when no
/// template is open (Requirements 15.7, 15.8).
pub fn select_all(state: &mut AppState) -> Vec<Command> {
    let next = match state.template.as_ref() {
        Some(template) => model::select_all(&state.selection, &template.display().entry_ids),
        None => Selection::from_parts(
            state.store.entries().iter().map(|entry| entry.id.clone()),
            None,
            None,
        ),
    };
    apply(state, next)
}

/// Empties the Selection (Requirement 15.9).
pub fn clear(state: &mut AppState) -> Vec<Command> {
    apply(state, Selection::default())
}

/// Replaces a renamed selected id with the Session_Id of the new entry
/// (Requirement 15.5).
///
/// `old` is the Session_Id the Projection held before the event; it is gone
/// from `Runtime::entries()` once the event has been applied.
pub fn replaced(state: &mut AppState, old: &HostSessionId, new_entry: &EntryId) {
    let old_view = ViewSessionId::from(old.clone());
    if !state.selection.contains(&old_view) {
        return;
    }
    let Some(new) = tree::host_id_for(&state.entries, new_entry) else {
        return;
    };
    let new_view = ViewSessionId::from(new);
    let ids: Vec<ViewSessionId> = state
        .selection
        .ids()
        .iter()
        .map(|id| {
            if id == &old_view {
                new_view.clone()
            } else {
                id.clone()
            }
        })
        .collect();
    let anchor = replace_one(state.selection.anchor(), &old_view, &new_view);
    let focus = replace_one(state.selection.focus(), &old_view, &new_view);
    state.selection = Selection::from_parts(ids, anchor, focus);
}

fn replace_one(
    current: Option<&ViewSessionId>,
    old: &ViewSessionId,
    new: &ViewSessionId,
) -> Option<ViewSessionId> {
    current.map(|id| if id == old { new.clone() } else { id.clone() })
}

/// Drops every selected id that is no longer live (Requirements 15.4, 15.6).
///
/// Called after the Shell_Entry_List is reloaded, so a removed entry's id and
/// the `old_id` of a rename cannot survive.
pub fn prune(state: &mut AppState) -> Vec<Command> {
    let live = tree::live_ids(&state.entries);
    let before = state.selection.clone();
    let ids: Vec<ViewSessionId> = before
        .ids()
        .iter()
        .filter(|id| live.contains(&HostSessionId::from((*id).clone())))
        .cloned()
        .collect();
    if ids.len() != before.len() {
        let anchor = before.anchor().cloned();
        let focus = before.focus().cloned();
        state.selection = Selection::from_parts(
            ids.iter().cloned(),
            anchor.filter(|id| ids.contains(id)),
            focus.filter(|id| ids.contains(id)),
        );
    }

    if state.selection != before {
        // The host pruned its own model too, but the replaced id of a rename
        // is new to it, so the Shell pushes the final set (Requirement 15.3).
        let ids: Vec<HostSessionId> = state
            .selection
            .ids()
            .iter()
            .map(|id| HostSessionId::from(id.clone()))
            .collect();
        let _ = push_to_host(state, &ids);
    }
    send_summary(state)
}

/// Empties the Selection when a Location is left (Requirement 15.6).
///
/// The host has already closed its session, so nothing is pushed to it.
pub fn cleared(state: &mut AppState) -> Vec<Command> {
    state.selection = Selection::default();
    state.selection_sent = SelectionSummary::default();
    let mut commands = crate::assistant::update::sync_context_items(state);
    commands.extend(measure_folders(state));
    commands.extend(apply_host_update(
        state,
        HostUpdate::Selection(SelectionSummary::default()),
    ));
    commands
}

/// Selects the entries whose engine id is in `ids`, once the model holds
/// them (Requirements 18.6, 18.9, 19.3).
///
/// Ids the model does not hold yet stay in `pending_select` for the next
/// rebuild, which is how a created or pasted entry is selected after the
/// re-list of a Location whose Live_State is not `Live`.
pub fn select_entry_ids(state: &mut AppState, ids: &[EntryId]) -> Vec<Command> {
    let mut held: Vec<ViewSessionId> = Vec::new();
    let mut missing: Vec<EntryId> = Vec::new();
    for id in ids {
        match tree::host_id_for(&state.entries, id) {
            Some(host) => held.push(ViewSessionId::from(host)),
            None => missing.push(id.clone()),
        }
    }
    state.pending_select = missing;
    if held.is_empty() {
        return Vec::new();
    }

    let first = held.first().cloned();
    apply(state, Selection::from_parts(held, first.clone(), first))
}

/// Applies the ids a pending selection is still waiting for.
pub fn resolve_pending(state: &mut AppState) -> Vec<Command> {
    if state.pending_select.is_empty() {
        return Vec::new();
    }
    let ids = std::mem::take(&mut state.pending_select);
    select_entry_ids(state, &ids)
}

/// Applies a proposal and refreshes the template and the status bar.
fn set_selection(state: &mut AppState, next: Selection) -> Vec<Command> {
    state.selection = next;
    let mut commands = send_summary(state);
    commands.extend(views::refresh_template(state));
    commands
}

/// Sends the Selection to the host and returns the ids it kept
/// (Requirement 15.2).
fn push_to_host(state: &mut AppState, ids: &[HostSessionId]) -> Option<Vec<HostSessionId>> {
    let plugin = state.plugin.as_mut()?;
    let events = plugin.set_selection(ids).ok()?;
    Some(
        events
            .into_iter()
            .find_map(|event| match event {
                LocationEvent::SelectionChanged { ids, .. } => Some(ids),
                _ => None,
            })
            .unwrap_or_else(|| ids.to_vec()),
    )
}

/// Sends a `Selection` Host_Update when the summary changed
/// (Requirement 15.11).
pub fn send_summary(state: &mut AppState) -> Vec<Command> {
    // The assistant's list of selected entries follows every change, even one
    // that leaves the counts as they were (swapping one file for another).
    let mut commands = crate::assistant::update::sync_context_items(state);
    commands.extend(measure_folders(state));
    let summary = summary(state);
    if summary == state.selection_sent {
        return commands;
    }
    state.selection_sent = summary;
    commands.extend(apply_host_update(state, HostUpdate::Selection(summary)));
    commands
}

/// Starts measuring the selected folders when the set of folders changed.
///
/// The counts alone cannot tell: picking a different folder keeps the
/// summary equal, so the folder paths themselves are compared.
fn measure_folders(state: &mut AppState) -> Vec<Command> {
    let folders: Vec<engine_core::VfsPath> = selected_entries(state)
        .filter(|entry| entry.kind == engine_core::EntryKind::Directory)
        .map(|entry| entry.path.clone())
        .collect();
    if folders == state.measured_folders {
        return Vec::new();
    }
    state.measured_folders.clone_from(&folders);
    // Moving the generation on stops any walk that is still running.
    let generation = state
        .folder_size_generation
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
        + 1;
    if folders.is_empty() {
        return apply_host_update(state, HostUpdate::FolderSize(None));
    }
    let mut commands = apply_host_update(
        state,
        HostUpdate::FolderSize(Some(view_host::frame::state::FolderSize::Measuring(0))),
    );
    commands.push(Command::MeasureFolders {
        generation,
        current: std::sync::Arc::clone(&state.folder_size_generation),
        paths: folders,
    });
    commands
}

/// Applies a folder-size report, unless a newer walk has replaced it.
pub fn folder_size_measured(
    state: &mut AppState,
    generation: u64,
    size: view_host::frame::state::FolderSize,
) -> Vec<Command> {
    if generation
        != state
            .folder_size_generation
            .load(std::sync::atomic::Ordering::SeqCst)
    {
        return Vec::new();
    }
    apply_host_update(state, HostUpdate::FolderSize(Some(size)))
}

/// The selected entries of the Location and of every expanded folder.
fn selected_entries(state: &AppState) -> impl Iterator<Item = &engine_core::Entry> {
    let selected = &state.selection;
    state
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
        .filter(|(id, _)| selected.contains(&ViewSessionId::from(id.clone())))
        .map(|(_, entry)| entry)
}

/// The count, files, folders and file bytes of the selected
/// Shell_Entry_List entries (Requirement 15.11).
fn summary(state: &AppState) -> SelectionSummary {
    let selected = &state.selection;
    SelectionSummary::from_entries(
        state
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
            .filter(|(id, _)| selected.contains(&ViewSessionId::from(id.clone())))
            .map(|(_, entry)| (entry.kind, entry.size)),
    )
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
    use plugin_host::RuntimeConfig;

    use super::*;

    fn path(name: &str) -> VfsPath {
        VfsPath::new(
            ProviderId::new(crate::engine::PROVIDER_ID),
            std::env::temp_dir().join(name),
        )
        .expect("an absolute path")
    }

    fn entry(name: &str) -> Entry {
        Entry {
            id: EntryId::new(name),
            path: path(name),
            display_name: name.to_owned(),
            kind: EntryKind::File,
            size: Some(1),
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        }
    }

    /// A Shell with three live ids, so `push_to_host` really reaches a
    /// Location_Session that can prune them.
    fn shell() -> AppState {
        let root = std::env::temp_dir().join("morph-selection-tests");
        let config = crate::config::ConfigDir {
            root: root.clone(),
            data_dir: root.join("data"),
            settings_file: root.join("settings.toml"),
            user_plugins: root.join("plugins"),
        };
        let mut state = AppState::new(Vec::new(), config);
        let (mut runtime, _responses) = plugin_host::Runtime::start(RuntimeConfig::default());
        let base = path("morph-selection-base");
        runtime.open_location(base.clone());
        runtime
            .add_page(DirectoryPage {
                path: base,
                entries: vec![entry("a.txt"), entry("b.txt"), entry("c.txt")],
                next_cursor: None,
            })
            .expect("a page");
        state.entries = runtime.entries().expect("the host's entries");
        state.plugin = Some(runtime);
        state
    }

    fn live_view_ids(state: &AppState) -> Vec<ViewSessionId> {
        state
            .entries
            .location
            .iter()
            .map(|(id, _)| ViewSessionId::from(id.clone()))
            .collect()
    }

    #[test]
    fn deselect_removes_the_id_and_prunes_the_anchor_and_focus() {
        let mut state = shell();
        let ids = live_view_ids(&state);
        let (a, b, c) = (&ids[0], &ids[1], &ids[2]);
        state.selection = Selection::from_parts(
            [a.clone(), b.clone(), c.clone()],
            Some(a.clone()),
            Some(b.clone()),
        );

        let _commands = deselect(&mut state, a.as_str());

        // `apply` pushes first and adopts the host's answer; without that
        // round trip the Shell would still hold the removed id.
        assert_eq!(
            state.selection.ids(),
            &BTreeSet::from([b.clone(), c.clone()])
        );
        assert_eq!(state.frame.pane.selection.count, 2);
        assert_eq!(state.selection.anchor(), None, "the deselected anchor left");
        assert_eq!(state.selection.focus(), Some(b));

        let _commands = deselect(&mut state, b.as_str());

        assert_eq!(state.selection.ids(), &BTreeSet::from([c.clone()]));
        assert_eq!(state.frame.pane.selection.count, 1);
        assert_eq!(state.selection.anchor(), None);
        assert_eq!(state.selection.focus(), None, "the deselected focus left");
    }

    #[test]
    fn deselect_of_an_unknown_key_does_nothing() {
        let mut state = shell();
        let ids = live_view_ids(&state);
        let (a, b) = (&ids[0], &ids[1]);
        state.selection =
            Selection::from_parts([a.clone(), b.clone()], Some(a.clone()), Some(b.clone()));
        let before = state.selection.clone();

        let commands = deselect(&mut state, "not-a-session");

        assert!(commands.is_empty(), "nothing changed, so nothing is sent");
        assert_eq!(state.selection, before);
    }
}
