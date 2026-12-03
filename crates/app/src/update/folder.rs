//! Folder data: opening, listing and watching a Location, and leaving it
//! (design "Folder data (watch first)").
//!
//! The Plugin_Host is the single owner of the entry model. This module drives
//! its Location_API and rebuilds the `EntryStore` from `Runtime::entries()`
//! after every model change, so the shell keeps no second apply rule
//! (Requirement 8.5).

use engine_core::{ChangeEvent, DirectoryPage, EngineError, VfsPath};
use plugin_host::LocationEntries;
use view_host::template::TemplateState;
use view_host::view_area::model::ListingPhase;
use view_host::{HostUpdate, WatchState};

use crate::command::Command;
use crate::state::{AppState, ListingProgress, WatchLife};
use crate::update::navigation;
use crate::update::recovery;
use crate::update::{apply_host_update, diagnostics, handle_location_events, scrape, tree, views};
use crate::visible;

/// Opens `path`: the host session first, then the Watch, and only once the
/// Watch has returned the first page (Requirements 8.1, 8.2).
///
/// The caller has already decided to move, so this bumps `load_generation` and
/// resets the view area; stale replies of the previous Location are dropped by
/// generation.
pub fn open_location(state: &mut AppState, path: VfsPath) -> Vec<Command> {
    if state.plugin.is_none() {
        return Vec::new();
    }

    state.load_generation = state.load_generation.wrapping_add(1);
    let generation = state.load_generation;
    state.listing_epoch = state.listing_epoch.wrapping_add(1);
    state.dead.clear();
    state.location = Some(path.clone());
    // `Runtime::open_location` clears only the name filter, so the shell
    // matches it and keeps show-hidden (Requirement 9.9).
    state.filters.name.clear();
    state.watch = WatchLife::Inactive;
    state.listing = ListingProgress {
        cursor: None,
        generation,
        loading: true,
    };
    state.entries = LocationEntries::default();
    state.store.set_entries(Vec::new());
    // The instance and render on screen belonged to the previous Location, so
    // an action must not be delivered to it (Requirement 12.2).
    state.active_instance = None;
    state.active_view = None;
    // Every scraped value and template belonged to the previous Location
    // (Requirements 21.5, 11.9).
    state.fields.clear();
    views::discard_template(state);
    state.view_area.reset(state.now);
    state
        .view_area
        .set_listing(ListingPhase::Pending { since: state.now });

    if let Some(plugin) = state.plugin.as_mut() {
        let _ = plugin.open_location(path.clone());
    }

    vec![Command::OpenWatch { generation, path }]
}

/// The Commands that ask for a fresh first page of `path`.
///
/// Raising the listing epoch drops every page still in flight for the previous
/// listing, so a page read before a re-list cannot reach the model after it
/// (Requirement 8.6).
fn first_page(state: &mut AppState, generation: u64, path: VfsPath) -> Command {
    state.listing_epoch = state.listing_epoch.wrapping_add(1);
    state.dead.clear();
    state.listing = ListingProgress {
        cursor: None,
        generation,
        loading: true,
    };
    Command::ListPage {
        generation,
        epoch: state.listing_epoch,
        path,
        cursor: None,
    }
}

/// Leaves the open Location: closes the Watch, drops pending pages by
/// generation, and discards every expanded folder's children
/// (Requirements 8.6, 13.7).
pub fn leave_location(state: &mut AppState) -> Vec<Command> {
    if state.location.is_none() {
        return Vec::new();
    }

    state.load_generation = state.load_generation.wrapping_add(1);
    if let Some(plugin) = state.plugin.as_mut() {
        plugin.close_location();
    }
    state.location = None;
    state.watch = WatchLife::Inactive;
    state.listing = ListingProgress::default();
    state.thumbs.reset();
    state.thumb_warnings.clear();

    let expanded: Vec<plugin_host::SessionId> = state.expanded.iter().cloned().collect();
    for folder in expanded {
        state
            .store
            .drop_children(&view_model::action::SessionId::from(folder));
    }
    state.expanded.clear();
    state.entries = LocationEntries::default();
    state.store.set_entries(Vec::new());
    state.selection = view_model::selection::Selection::default();
    state.pending_select.clear();
    state.active_instance = None;
    state.active_view = None;
    state.pending_view_restore = None;
    // Leaving discards every stored scraped value (Requirement 21.5) and the
    // template of the old Location (Requirement 11.9).
    state.fields.clear();
    state.child_counts.reset();
    state.folder_sizes.reset();
    views::discard_template(state);

    let mut commands = apply_host_update(state, HostUpdate::Watch(WatchState::Inactive));
    commands.extend(scrape::clear(state));
    commands.extend(crate::update::selection::cleared(state));
    // The task that owns the handle sees the newer generation and closes the
    // stream, so the Shell never holds a watch handle itself.
    commands.push(Command::CloseWatch {
        generation: state.load_generation,
    });
    commands
}

/// Re-lists the Location without touching the History (Requirement 4.5).
///
/// A `RescanRequired` reaches the host first, so an entry deleted while the
/// Location sat idle cannot survive the refresh (Requirements 4.5, 8.10).
pub fn refresh(state: &mut AppState) -> Vec<Command> {
    let Some(path) = state.location.clone() else {
        return Vec::new();
    };
    if state.plugin.is_none() {
        return Vec::new();
    }

    let generation = state.load_generation;
    let mut commands = Vec::new();
    if let Some(plugin) = state.plugin.as_mut() {
        match plugin.apply_event(ChangeEvent::RescanRequired { path: path.clone() }) {
            Ok(events) => commands.extend(handle_location_events(state, events)),
            Err(error) => eprintln!("morph: the refresh could not reach the entry model: {error}"),
        }
    }

    commands.push(first_page(state, generation, path));
    commands
}

/// Applies the hidden flag and the name filter (Requirements 9.1, 9.3, 9.4).
///
/// The host applies the same Filters to the plugin's `data.entries`, and the
/// store is rebuilt from the Shell_Entry_List with no filesystem call
/// (Requirement 9.6).
pub fn show_hidden_changed(state: &mut AppState, show_hidden: bool) -> Vec<Command> {
    state.filters.show_hidden = show_hidden;
    let mut commands = rebuild_filters(state);
    commands.extend(crate::update::settings::show_hidden_changed(
        state,
        show_hidden,
    ));
    commands
}

/// Applies a new name filter (Requirement 9.3).
pub fn filter_changed(state: &mut AppState, name: String) -> Vec<Command> {
    state.filters.name = name;
    rebuild_filters(state)
}

/// Passes the Filters to the host and rebuilds the store from the
/// Shell_Entry_List (Requirements 9.1, 9.3, 9.5).
pub(crate) fn rebuild_filters(state: &mut AppState) -> Vec<Command> {
    if let Some(plugin) = state.plugin.as_mut() {
        // An error means no Location_Session is open, which is not a failure
        // here: there is nothing to filter yet.
        let _ = plugin.set_filters(state.filters.clone());
    }
    rebuild_store(state)
}

/// Replaces the Shell_Entry_List and rebuilds the store from the Visible
/// entries (Requirement 8.5).
///
/// This is the single store path: `add_page`, `apply_event`, an applied
/// `RescanRequired` listing and `add_child_page` all end here.
pub fn rebuild_store(state: &mut AppState) -> Vec<Command> {
    if !reload_entries(state) {
        return Vec::new();
    }
    rebuild_from_entries(state)
}

/// Reads the Shell_Entry_List back from the host (design D1).
///
/// Returns whether a Location_Session was open.
fn reload_entries(state: &mut AppState) -> bool {
    let entries = match state.plugin.as_ref().map(plugin_host::Runtime::entries) {
        Some(Ok(entries)) => entries,
        _ => return false,
    };
    state.entries = entries;
    // A Session_Id that is no longer live leaves no scraped value behind
    // (Requirement 21.4).
    let live = tree::live_ids(&state.entries);
    state.fields.retain(|id, _| live.contains(id));
    true
}

/// Re-reads the model and rebuilds the store, for a grant change.
pub fn refresh_current(state: &mut AppState) -> Vec<Command> {
    if state.location.is_none() {
        return Vec::new();
    }
    reload_entries(state);
    rebuild_from_entries(state)
}

/// Rebuilds the store from the Shell_Entry_List already in `AppState`.
fn rebuild_from_entries(state: &mut AppState) -> Vec<Command> {
    let wanted = state
        .template
        .as_ref()
        .is_some_and(TemplateState::reads_child_count);
    state.child_counts.set_wanted(wanted);
    state.child_counts.set_vfs_hidden(state.filters.show_hidden);
    let sizes_wanted = state
        .template
        .as_ref()
        .is_some_and(TemplateState::reads_folder_size);
    state.folder_sizes.set_wanted(sizes_wanted);
    state.folder_sizes.set_vfs_hidden(state.filters.show_hidden);
    let visible_ids = state
        .template
        .as_ref()
        .map(TemplateState::visible_entry_ids)
        .unwrap_or_default();
    let file_names = visible::resolve_file_names(state);
    let visible = visible::visible(
        &state.entries,
        &state.filters,
        &state.fields,
        &state.child_counts,
        &state.folder_sizes,
        &file_names,
    );
    state.store.set_entries(visible.location);
    for (folder, children) in visible.children {
        state.store.set_children(folder, children);
    }
    if let Some(template) = state.template.as_ref() {
        let icons = template.icons().to_vec();
        state.store.set_icons(&icons);
    }
    // Expanded folders' children live beside the location, not in it. Their
    // counts and sizes are measured too, or a tree row would stay "…" forever.
    let all: Vec<(plugin_host::SessionId, &engine_core::Entry)> = state
        .entries
        .location
        .iter()
        .chain(
            state
                .entries
                .children
                .iter()
                .flat_map(|(_, group)| group.iter()),
        )
        .map(|(id, entry)| (id.clone(), entry))
        .collect();
    let mut commands = state.child_counts.demand(&visible_ids, &all);
    commands.extend(state.folder_sizes.demand(&visible_ids, &all));
    // The Selection follows the entries: a dead id leaves it and a renamed
    // one was already replaced (Requirements 15.4, 15.5, 15.12).
    commands.extend(crate::update::selection::prune(state));
    commands.extend(crate::update::selection::resolve_pending(state));

    // A Cut Clipboard dims its entries again after every rebuild
    // (Requirement 16.4).
    crate::update::clipboard::apply_cut(state);

    commands.extend(apply_host_update(
        state,
        HostUpdate::Listing(visible.summary),
    ));
    // The template re-renders the cells the store changed (Requirements 11.8,
    // 21.2), and the drawer follows any new diagnostic (Requirement 12.5).
    commands.extend(views::refresh_template(state));
    commands.extend(diagnostics::refresh(state));
    commands.extend(crate::thumbs::refresh(state));
    commands
}

/// Drops the cached counts a watch event can change (Requirement 23.4).
fn invalidate_counts(state: &mut AppState, event: &ChangeEvent) {
    let all = |state: &AppState| -> Vec<plugin_host::SessionId> {
        let mut ids: Vec<plugin_host::SessionId> = state
            .entries
            .location
            .iter()
            .map(|(id, _)| id.clone())
            .collect();
        for (_, group) in &state.entries.children {
            ids.extend(group.iter().map(|(id, _)| id.clone()));
        }
        ids
    };
    let matching =
        |state: &AppState, target: &engine_core::EntryId| -> Vec<plugin_host::SessionId> {
            let mut ids = Vec::new();
            for (id, entry) in &state.entries.location {
                if &entry.id == target {
                    ids.push(id.clone());
                }
            }
            for (_, group) in &state.entries.children {
                for (id, entry) in group {
                    if &entry.id == target {
                        ids.push(id.clone());
                    }
                }
            }
            ids
        };
    let ids = match event {
        ChangeEvent::RescanRequired { .. } => all(state),
        ChangeEvent::Created { entry } | ChangeEvent::Modified { entry } => {
            matching(state, &entry.id)
        }
        ChangeEvent::Removed { id, .. } => matching(state, id),
        ChangeEvent::Renamed {
            old_id, new_entry, ..
        } => {
            let mut ids = matching(state, old_id);
            ids.extend(matching(state, &new_entry.id));
            ids
        }
        _ => Vec::new(),
    };
    let ids: std::collections::HashSet<plugin_host::SessionId> = ids.into_iter().collect();
    for id in ids {
        state.child_counts.invalidate(&id);
        state.folder_sizes.invalidate(&id);
    }
}

/// Stores one folder's Child_Count and starts the next queued folder.
pub fn child_counted(
    state: &mut AppState,
    generation: u64,
    id: plugin_host::SessionId,
    result: Result<view_model::value::ChildCount, EngineError>,
) -> Vec<Command> {
    let mut commands = state.child_counts.finished(id, generation, result);
    commands.extend(rebuild_from_entries(state));
    commands
}

/// Stores one folder's recursive size and starts the next queued folder.
pub fn folder_size_measured(
    state: &mut AppState,
    generation: u64,
    id: plugin_host::SessionId,
    result: Result<view_model::value::FolderSize, EngineError>,
) -> Vec<Command> {
    let mut commands = state.folder_sizes.finished(id, generation, result);
    commands.extend(rebuild_from_entries(state));
    commands
}

/// Applies one page of the Location listing (Requirement 8.2).
pub fn listed(
    state: &mut AppState,
    generation: u64,
    epoch: u64,
    result: engine_core::Result<DirectoryPage>,
) -> Vec<Command> {
    if generation != state.load_generation || epoch != state.listing_epoch {
        return Vec::new();
    }
    let Some(path) = state.location.clone() else {
        return Vec::new();
    };

    let mut page = match result {
        Ok(page) => page,
        Err(error) => return listing_failed(state, error),
    };
    // A page read before a watch event removed or renamed an entry must not
    // put it back; the host model has no tombstone (Requirement 8.14).
    page.entries.retain(|entry| !state.dead.contains(&entry.id));

    let cursor = page.next_cursor.clone();
    let events = match state.plugin.as_mut() {
        Some(plugin) => plugin.add_page(page).unwrap_or_default(),
        None => Vec::new(),
    };
    let mut commands = handle_location_events(state, events);
    // The host has offered this folder's views; apply the one remembered for
    // the folder (or its nearest saved ancestor) before the store rebuilds.
    commands.extend(crate::update::views::restore_for_location(state));

    state.listing.cursor = cursor.clone();
    state.listing.loading = cursor.is_some();
    // The first successful page proves the startup target exists, so the
    // fallback of Requirement 2.3 is no longer armed.
    if state
        .startup
        .as_ref()
        .is_some_and(|(home, _)| state.location.as_ref() == Some(home))
    {
        state.startup = None;
    }
    state.view_area.set_listing(if cursor.is_some() {
        ListingPhase::Partial
    } else {
        ListingPhase::Complete
    });

    commands.extend(rebuild_store(state));
    if let Some(cursor) = cursor {
        commands.push(Command::ListPage {
            generation,
            epoch,
            path,
            cursor: Some(cursor),
        });
    }
    commands
}

/// Turns a failed listing into the cannot-open state, a startup fallback, or
/// deleted-Location recovery (Requirements 4.8, 2.3, 7.1).
fn listing_failed(state: &mut AppState, error: EngineError) -> Vec<Command> {
    let path = state.location.clone();

    if let Some((home, fallback)) = state.startup.clone()
        && path.as_ref() == Some(&home)
    {
        state.startup = None;
        if let Some(fallback) = fallback {
            return navigation::go(state, fallback, view_host::NavKind::New);
        }
    }

    if matches!(error, EngineError::NotFound { .. })
        && let Some(missing) = path
    {
        return recovery::start(state, missing);
    }

    state.listing.loading = false;
    state.view_area.set_listing(ListingPhase::Failed(error));
    Vec::new()
}

/// The Watch returned: publish the Live_State and ask for the first page only
/// now (Requirements 8.7, 8.8, 8.9, 8.15).
pub fn watch_opened(
    state: &mut AppState,
    generation: u64,
    result: engine_core::Result<()>,
) -> Vec<Command> {
    if generation != state.load_generation {
        return Vec::new();
    }
    let Some(path) = state.location.clone() else {
        return Vec::new();
    };

    let (life, published) = match result {
        Ok(()) => (WatchLife::Live, WatchState::Live),
        Err(EngineError::Unsupported { .. }) => (WatchLife::Inactive, WatchState::Inactive),
        Err(error) => {
            let reason =
                view_host::wording::short_reason(&error, view_host::LocationPath::host_style());
            (
                WatchLife::NotLive {
                    reason: reason.clone(),
                },
                WatchState::NotLive { reason },
            )
        }
    };
    state.watch = life;

    let mut commands = apply_host_update(state, HostUpdate::Watch(published));
    commands.push(first_page(state, generation, path));
    commands
}

/// Applies one Watch event through the host and rebuilds the store
/// (Requirements 8.4, 8.10).
pub fn watch_event(state: &mut AppState, generation: u64, event: ChangeEvent) -> Vec<Command> {
    if generation != state.load_generation {
        return Vec::new();
    }
    // Something in the open folder changed: whatever the assistant learned
    // about it earlier may be out of date.
    if let Some(location) = state.location.as_ref() {
        state.assistant.memory.note_change(location.as_path());
    }

    match &event {
        ChangeEvent::Removed { id, .. } => state.thumbs.forget(id),
        ChangeEvent::Renamed { old_id, .. } => state.thumbs.forget(old_id),
        _ => {}
    }
    let renamed = tree::renamed_expanded(state, &event);
    let selected_rename = selected_rename(state, &event);
    invalidate_counts(state, &event);
    let rescan = matches!(event, ChangeEvent::RescanRequired { .. });
    let events = match state.plugin.as_mut() {
        Some(plugin) => match plugin.apply_event(event.clone()) {
            Ok(events) => events,
            Err(error) => {
                eprintln!("morph: the watch event could not be applied: {error}");
                Vec::new()
            }
        },
        None => Vec::new(),
    };
    let mut commands = handle_location_events(state, events);
    note_dead_entries(state, &event);

    if rescan {
        // Requirement 8.10: list again and rebuild once that listing
        // completes, not at the `apply_event` return.
        if let Some(path) = state.location.clone() {
            state.view_area.set_listing(ListingPhase::Partial);
            commands.push(first_page(state, generation, path));
        }
    } else {
        // Read the model back before pruning expanded folders and re-opening a
        // renamed one, then rebuild once (Requirements 13.5, 13.6).
        reload_entries(state);
        if let Some((old, new_entry)) = selected_rename {
            crate::update::selection::replaced(state, &old, &new_entry);
        }
        commands.extend(tree::after_event(state, renamed, &event));
        commands.extend(rebuild_from_entries(state));
    }
    commands
}

/// The selected entry a `Renamed` event renames, with the new engine id
/// (Requirement 15.5).
fn selected_rename(
    state: &AppState,
    event: &ChangeEvent,
) -> Option<(plugin_host::SessionId, engine_core::EntryId)> {
    let ChangeEvent::Renamed {
        old_id, new_entry, ..
    } = event
    else {
        return None;
    };
    let old = tree::host_id_for(&state.entries, old_id)?;
    let selected = state
        .selection
        .contains(&view_model::action::SessionId::from(old.clone()));
    selected.then(|| (old, new_entry.id.clone()))
}

/// Remembers which engine ids the event killed, so a page still in flight
/// cannot put them back (Requirement 8.14).
fn note_dead_entries(state: &mut AppState, event: &ChangeEvent) {
    match event {
        ChangeEvent::Removed { id, .. } => {
            state.dead.insert(id.clone());
        }
        ChangeEvent::Renamed {
            old_id, new_entry, ..
        } => {
            if new_entry.id != *old_id {
                state.dead.insert(old_id.clone());
            }
            state.dead.remove(&new_entry.id);
        }
        ChangeEvent::Created { entry } | ChangeEvent::Modified { entry } => {
            state.dead.remove(&entry.id);
        }
        ChangeEvent::RescanRequired { .. } => state.dead.clear(),
        _ => {}
    }
}

/// The Watch stream ended without the Shell closing it (Requirement 8.11).
pub fn watch_ended(state: &mut AppState, generation: u64) -> Vec<Command> {
    if generation != state.load_generation {
        return Vec::new();
    }
    let reason = "Changes are not shown until a refresh".to_owned();
    state.watch = WatchLife::NotLive {
        reason: reason.clone(),
    };

    let mut commands = apply_host_update(state, HostUpdate::Watch(WatchState::NotLive { reason }));
    if let Some(path) = state.location.clone() {
        state.view_area.set_listing(ListingPhase::Partial);
        commands.push(first_page(state, generation, path));
    }
    commands
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::assistant::memory::Remembered;
    use crate::config::{ConfigDir, Startup};
    use crate::state::AppState;
    use engine_core::{EntryId, EntryKind, ProviderId};
    use plugin_host::RuntimeConfig;

    fn path(name: &str) -> VfsPath {
        VfsPath::new(ProviderId::new("local"), std::env::temp_dir().join(name)).expect("abs")
    }

    fn entry(name: &str) -> engine_core::Entry {
        engine_core::Entry {
            id: EntryId::new(name),
            path: path(name),
            display_name: name.to_owned(),
            kind: EntryKind::File,
            size: None,
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        }
    }

    /// Why `listed` filters the dead ids out of a page before `add_page`: the
    /// host model has no tombstone, so a page still in flight re-adds an entry
    /// a watch event removed (Requirement 8.14 is the Shell's guarantee).
    #[test]
    fn the_host_would_resurrect_a_removed_entry_without_the_filter() {
        let (mut runtime, _responses) = plugin_host::Runtime::start(RuntimeConfig::default());
        let base = path("base");
        runtime.open_location(base.clone());
        let page = DirectoryPage {
            path: base.clone(),
            entries: vec![entry("a.md"), entry("b.md")],
            next_cursor: None,
        };
        runtime.add_page(page.clone()).expect("page");
        runtime
            .apply_event(ChangeEvent::Removed {
                id: EntryId::new("a.md"),
                path: path("a.md"),
            })
            .expect("event");
        assert_eq!(runtime.entries().expect("entries").location.len(), 1);

        runtime.add_page(page).expect("page");

        assert_eq!(
            runtime.entries().expect("entries").location.len(),
            2,
            "the host re-adds the entry, so the Shell must filter it"
        );
    }

    /// A watch event for the open folder marks every result about that folder
    /// changed, so the next Turn cannot quote it as current. A stale event
    /// from a replaced generation must not touch the journal.
    #[test]
    fn a_watch_event_marks_results_about_the_open_folder_changed() {
        let config_root = tempfile::tempdir().expect("a config directory");
        let data_root = tempfile::tempdir().expect("a data directory");
        let config_dir = ConfigDir::resolve(&Startup {
            config_dir: Some(config_root.path().to_path_buf()),
            data_dir: Some(data_root.path().to_path_buf()),
            plugin_dirs: Vec::new(),
        })
        .expect("a resolved config directory");
        let mut state = AppState::new(Vec::new(), config_dir);
        let folder = path("watched-folder");
        state.location = Some(folder.clone());
        let kept = Remembered {
            seq: 0,
            tool: "list_folder".to_owned(),
            args: "{}".to_owned(),
            path: PathBuf::from(folder.as_path()),
            show_hidden: false,
            modified_ms: Some(1),
            at_ms: 0,
            text: "3 entries".to_owned(),
        };
        state.assistant.memory.remember(kept.clone());

        let generation = state.load_generation;
        let stale = watch_event(
            &mut state,
            generation.wrapping_add(1),
            ChangeEvent::RescanRequired {
                path: folder.clone(),
            },
        );
        assert!(stale.is_empty(), "a stale event is dropped");
        assert!(!state.assistant.memory.journal_changed(&kept));

        let commands = watch_event(
            &mut state,
            generation,
            ChangeEvent::RescanRequired {
                path: folder.clone(),
            },
        );
        assert!(
            commands.iter().any(
                |command| matches!(command, Command::ListPage { path: opened, .. } if *opened == folder)
            ),
            "the event triggers a fresh listing"
        );
        assert!(state.assistant.memory.journal_changed(&kept));
    }
}
