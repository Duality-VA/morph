//! Tree expansion: listing an expanded folder, collapsing it, and keeping a
//! renamed folder expanded (design "Tree expansion").
//!
//! The view host lists no folder, so the Shell answers every
//! `TemplateOutput::Expand` with a child listing and feeds the pages back
//! through `Runtime::add_child_page` (Requirement 13.1).

use std::collections::HashSet;

use engine_core::{ChangeEvent, DirectoryPage, VfsPath};
use plugin_host::{LocationEntries, SessionId as HostSessionId};
use view_host::LocationPath;
use view_model::action::SessionId as ViewSessionId;

use crate::command::Command;
use crate::state::AppState;
use crate::update::folder;
use crate::update::views;

/// Every live Session_Id of the Shell_Entry_List, location and children.
#[must_use]
pub fn live_ids(entries: &LocationEntries) -> HashSet<HostSessionId> {
    let mut live: HashSet<HostSessionId> =
        entries.location.iter().map(|(id, _)| id.clone()).collect();
    for (_, children) in &entries.children {
        live.extend(children.iter().map(|(id, _)| id.clone()));
    }
    live
}

/// The expanded folder whose path the event renames, before it is applied
/// (Requirement 13.6).
#[must_use]
pub fn renamed_expanded(state: &AppState, event: &ChangeEvent) -> Option<HostSessionId> {
    let ChangeEvent::Renamed { old_path, .. } = event else {
        return None;
    };
    let plugin = state.plugin.as_ref()?;
    state
        .expanded
        .iter()
        .find(|id| plugin.resolve(id).map(|(path, _)| path) == Some(old_path.clone()))
        .cloned()
}

/// Drops children of folders that died and re-opens a renamed expanded folder
/// (Requirements 13.5, 13.6).
pub fn after_event(
    state: &mut AppState,
    renamed: Option<HostSessionId>,
    event: &ChangeEvent,
) -> Vec<Command> {
    let live = live_ids(&state.entries);
    let gone: Vec<HostSessionId> = state
        .expanded
        .iter()
        .filter(|id| !live.contains(*id))
        .cloned()
        .collect();
    for id in gone {
        state.expanded.remove(&id);
        state.store.drop_children(&ViewSessionId::from(id));
    }

    match (renamed, event) {
        (Some(old), ChangeEvent::Renamed { new_entry, .. }) => {
            reopen(state, old, &new_entry.id, &new_entry.path)
        }
        _ => Vec::new(),
    }
}

/// Re-lists a renamed expanded folder under its new Session_Id
/// (Requirement 13.6).
fn reopen(
    state: &mut AppState,
    old: HostSessionId,
    new_entry_id: &engine_core::EntryId,
    path: &VfsPath,
) -> Vec<Command> {
    state.store.drop_children(&ViewSessionId::from(old.clone()));
    state.expanded.remove(&old);

    let Some(new_id) = find_folder(state, new_entry_id) else {
        return Vec::new();
    };
    state.expanded.insert(new_id.clone());
    vec![Command::ListChild {
        generation: state.load_generation,
        dir: new_id,
        path: path.clone(),
        cursor: None,
        reopen: true,
    }]
}

/// The Session_Id the Shell_Entry_List gives the entry with this engine id.
pub fn host_id_for(
    entries: &LocationEntries,
    entry_id: &engine_core::EntryId,
) -> Option<HostSessionId> {
    entries
        .location
        .iter()
        .chain(
            entries
                .children
                .iter()
                .flat_map(|(_, children)| children.iter()),
        )
        .find(|(_, entry)| &entry.id == entry_id)
        .map(|(id, _)| id.clone())
}

/// The Session_Id the Shell_Entry_List gives the entry with this engine id.
fn find_folder(state: &AppState, entry_id: &engine_core::EntryId) -> Option<HostSessionId> {
    host_id_for(&state.entries, entry_id)
}

/// Lists an expanded folder page by page (Requirement 13.1).
pub fn expand(state: &mut AppState, id: HostSessionId) -> Vec<Command> {
    // A renamed folder was already listed under its new id before the template
    // was told to stay expanded, so the template's own `Expand` is a no-op.
    if state.expanded.contains(&id) {
        return Vec::new();
    }

    let Some((path, _)) = state.plugin.as_ref().and_then(|plugin| plugin.resolve(&id)) else {
        views::file_warning(
            state,
            "A folder could not be expanded because it is no longer in the list".to_owned(),
        );
        return crate::update::diagnostics::refresh(state);
    };

    state.expanded.insert(id.clone());
    vec![Command::ListChild {
        generation: state.load_generation,
        dir: id,
        path,
        cursor: None,
        reopen: false,
    }]
}

/// Applies one page of a child listing (Requirements 13.1, 13.2, 13.3).
pub fn child_listed(
    state: &mut AppState,
    generation: u64,
    dir: HostSessionId,
    path: VfsPath,
    reopen: bool,
    result: engine_core::Result<DirectoryPage>,
) -> Vec<Command> {
    if generation != state.load_generation {
        return Vec::new();
    }

    let page = match result {
        Ok(page) => page,
        Err(error) => {
            let reason = view_host::wording::short_reason(&error, LocationPath::host_style());
            forget_expansion(state, &dir);
            return warning(state, &path, reason);
        }
    };
    let cursor = page.next_cursor.clone();
    if let Some(plugin) = state.plugin.as_mut()
        && let Err(error) = plugin.add_child_page(&dir, page)
    {
        // The host refused the page (a folder deeper than 16 levels, for
        // example); only that row is affected (Requirement 13.3).
        forget_expansion(state, &dir);
        return warning(state, &path, error.to_string());
    }

    let mut commands = folder::rebuild_store(state);
    match cursor {
        Some(cursor) => commands.push(Command::ListChild {
            generation,
            dir,
            path,
            cursor: Some(cursor),
            reopen,
        }),
        None => {
            if reopen {
                commands.extend(views::toggle_expanded(state, &dir));
            }
        }
    }
    commands
}

/// Drops a folder's expansion once its listing failed, so the next chevron
/// press lists it again instead of doing nothing (Requirement 13.2).
fn forget_expansion(state: &mut AppState, dir: &HostSessionId) {
    state.expanded.remove(dir);
    state.store.drop_children(&ViewSessionId::from(dir.clone()));
}

/// Records one `Warning` naming the folder, and raises no notification
/// (Requirements 13.2, 13.3).
fn warning(state: &mut AppState, path: &VfsPath, reason: String) -> Vec<Command> {
    let name = path
        .display_name()
        .unwrap_or_else(|| path.display().to_string());
    views::file_warning(state, format!("{name} could not be expanded: {reason}"));
    crate::update::diagnostics::refresh(state)
}

/// Collapses an expanded folder and drops its children, nested ones included
/// (Requirement 13.4).
pub fn collapse(state: &mut AppState, id: HostSessionId) -> Vec<Command> {
    if !state.expanded.contains(&id) {
        // A folder whose listing failed was never expanded as far as the host
        // is concerned, so the template's Collapse only has to be honoured.
        state.store.drop_children(&ViewSessionId::from(id));
        return Vec::new();
    }

    let subtree = subtree(state, &id);

    if let Some(plugin) = state.plugin.as_mut()
        && let Err(error) = plugin.collapse(&id)
    {
        // The host holds no children key for a folder expanded while it was
        // empty, so the Shell still drops what it holds (Requirement 13.4).
        views::file_warning(state, format!("The folder could not be collapsed: {error}"));
    }

    for folder in subtree {
        state.expanded.remove(&folder);
        state.store.drop_children(&ViewSessionId::from(folder));
    }
    Vec::new()
}

/// The folder and every expanded folder under it, by path.
fn subtree(state: &AppState, id: &HostSessionId) -> Vec<HostSessionId> {
    let parent = state
        .plugin
        .as_ref()
        .and_then(|plugin| plugin.resolve(id))
        .map(|(path, _)| path);

    let mut subtree = vec![id.clone()];
    if let (Some(parent), Some(plugin)) = (parent, state.plugin.as_ref()) {
        for expanded in &state.expanded {
            if expanded == id {
                continue;
            }
            if plugin
                .resolve(expanded)
                .map(|(path, _)| is_within(&path, &parent))
                .unwrap_or(false)
            {
                subtree.push(expanded.clone());
            }
        }
    }
    subtree
}

/// Whether `path` equals `ancestor` or lies below it.
fn is_within(path: &VfsPath, ancestor: &VfsPath) -> bool {
    let mut current = Some(path.clone());
    while let Some(candidate) = current {
        if &candidate == ancestor {
            return true;
        }
        current = candidate.parent();
    }
    false
}
