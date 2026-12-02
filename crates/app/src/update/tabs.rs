//! Tabs: several folders open in one window, one of them on screen.
//!
//! The open tab is the Shell's live state, exactly as a single window was:
//! its Location, listing, view, watch and selection. Every other tab is a
//! [`TabSlot`], the little that brings it back: its folder and its back and
//! forward history. Showing another tab writes the open one back to its slot
//! and opens the other tab's folder, which lists it afresh and picks its view
//! again, so a tab in the background keeps no watch and no plugin view.
//!
//! The order and titles live here; the frame draws what [`publish`] sends.

use engine_core::{EntryKind, ProviderId, VfsPath};
use view_host::{HostUpdate, LocationPath, NavKind, PlaceKind};
use view_model::action::SessionId as ViewSessionId;

use crate::command::Command;
use crate::settings::Settings;
use crate::state::{AppState, PathHistory};
use crate::update::apply_host_update;
use crate::update::navigation;

/// What a tab in the background keeps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabSlot {
    /// The tab's folder; `None` only before the first folder opens.
    pub location: Option<VfsPath>,
    /// The Shell's history for the tab.
    pub history: PathHistory,
    /// The frame's copy of the same history, which draws Back and Forward.
    pub frame_history: view_host::frame::state::History,
}

impl TabSlot {
    /// A tab on `path` with no history yet.
    fn at(path: VfsPath) -> Self {
        let mut history = PathHistory::default();
        history.visit(path.clone());
        Self {
            location: Some(path),
            history,
            frame_history: view_host::frame::state::History::default(),
        }
    }
}

/// The name a tab shows for `path`: a place's own name (Home, a drive),
/// otherwise the folder's name.
fn title(state: &AppState, path: &VfsPath) -> String {
    if let Some((place, _)) = state.places.iter().find(|(_, place)| place == path) {
        return match (&place.kind, &place.secondary) {
            (PlaceKind::Home, _) | (_, None) => place.primary.clone(),
            (_, Some(id)) => format!("{} ({id})", place.primary),
        };
    }
    let location = LocationPath::from_vfs(path, LocationPath::host_style());
    location
        .segments
        .last()
        .cloned()
        .unwrap_or_else(|| location.root.clone())
}

/// The folder of the tab at `index`, the open one read from the live state.
fn location_of(state: &AppState, index: usize) -> Option<VfsPath> {
    if index == state.active_tab {
        state.location.clone()
    } else {
        state.tabs.get(index).and_then(|slot| slot.location.clone())
    }
}

/// Sends the tabs to the frame and, while "Reopen tabs on start" is on,
/// stores them as the session.
pub fn publish(state: &mut AppState) -> Vec<Command> {
    let titles = (0..state.tabs.len())
        .map(|index| {
            location_of(state, index)
                .map_or_else(|| "New tab".to_owned(), |path| title(state, &path))
        })
        .collect();
    let mut commands = apply_host_update(
        state,
        HostUpdate::Tabs {
            titles,
            active: state.active_tab,
        },
    );
    if state.settings.reopen_tabs {
        let (tabs, active) = session(state);
        state.settings.tabs = tabs;
        state.settings.active_tab = active;
        commands.extend(crate::update::settings::store_if_changed(state));
    }
    commands
}

/// The tabs' folders as stored text, and the open tab's index among them.
///
/// A folder whose path is not valid text cannot be stored, so it is left
/// out and the index follows the tabs that remain.
pub fn session(state: &AppState) -> (Vec<String>, usize) {
    let mut paths = Vec::new();
    let mut active = 0;
    for index in 0..state.tabs.len() {
        if let Some(text) = location_of(state, index)
            .as_ref()
            .and_then(|path| path.as_path().to_str().map(str::to_owned))
        {
            if index == state.active_tab {
                active = paths.len();
            }
            paths.push(text);
        }
    }
    (paths, active)
}

/// Keeps the stored session for the first Location, when it should reopen.
pub fn remember_session(state: &mut AppState, settings: &Settings) {
    if !settings.reopen_tabs || state.pending_tabs.is_some() {
        return;
    }
    let provider = ProviderId::new(crate::engine::PROVIDER_ID);
    let paths: Vec<VfsPath> = settings
        .tabs
        .iter()
        .filter_map(|text| VfsPath::new(provider.clone(), text).ok())
        .collect();
    if paths.is_empty() {
        return;
    }
    let active = settings.active_tab.min(paths.len() - 1);
    state.pending_tabs = Some((paths, active));
}

/// Opens the saved session's tabs, once, in place of whatever is open.
///
/// A folder that has gone since is handled as any vanished Location is:
/// the Shell moves to the nearest folder that still exists.
pub fn restore_pending(state: &mut AppState) -> Vec<Command> {
    let Some((paths, active)) = state.pending_tabs.take() else {
        return Vec::new();
    };
    state.tabs = paths.into_iter().map(TabSlot::at).collect();
    load(state, active.min(state.tabs.len().saturating_sub(1)))
}

/// Writes the open tab's live state back to its slot.
fn save_open(state: &mut AppState) {
    let slot = TabSlot {
        location: state.location.clone(),
        history: state.history.clone(),
        frame_history: state.frame.pane.history.clone(),
    };
    if let Some(open) = state.tabs.get_mut(state.active_tab) {
        *open = slot;
    }
}

/// Makes the tab at `index` the open one: its history goes back in place and
/// its folder opens.
fn load(state: &mut AppState, index: usize) -> Vec<Command> {
    let Some(slot) = state.tabs.get(index).cloned() else {
        return Vec::new();
    };
    state.active_tab = index;
    state.history = slot.history;
    state.frame.pane.history = slot.frame_history;
    let mut commands = match slot.location {
        Some(path) => navigation::go(state, path, NavKind::Switch),
        None => Vec::new(),
    };
    // `go` already published unless the folder was the one on screen.
    commands.extend(publish(state));
    commands
}

/// Shows the tab at `index`.
pub fn switch(state: &mut AppState, index: usize) -> Vec<Command> {
    if index == state.active_tab || index >= state.tabs.len() {
        return Vec::new();
    }
    save_open(state);
    load(state, index)
}

/// The folder a new tab opens on: Home, or the first place when there is no
/// Home.
fn home(state: &AppState) -> Option<VfsPath> {
    state
        .places
        .iter()
        .find(|(place, _)| place.kind == PlaceKind::Home)
        .or_else(|| state.places.first())
        .map(|(_, path)| path.clone())
}

/// Opens a tab on Home and shows it.
pub fn new_tab(state: &mut AppState) -> Vec<Command> {
    let Some(home) = home(state) else {
        return Vec::new();
    };
    open_tab(state, home, false)
}

/// Adds a tab on `path` after the open one, showing it unless `background`.
fn open_tab(state: &mut AppState, path: VfsPath, background: bool) -> Vec<Command> {
    let at = (state.active_tab + 1).min(state.tabs.len());
    if background {
        state.tabs.insert(at, TabSlot::at(path));
        return publish(state);
    }
    save_open(state);
    state.tabs.insert(at, TabSlot::at(path));
    load(state, at)
}

/// Opens a folder in a new tab: `entry`, or the selected folder.
///
/// Only folders open in a tab; a file, or an id the Shell no longer holds,
/// does nothing.
pub fn open_in_new_tab(
    state: &mut AppState,
    entry: Option<ViewSessionId>,
    background: bool,
) -> Vec<Command> {
    let target = entry.or_else(|| {
        state
            .selection
            .focus()
            .filter(|id| state.selection.contains(id))
            .or_else(|| state.selection.ids().iter().next())
            .cloned()
    });
    let Some(target) = target else {
        return Vec::new();
    };
    let folder = state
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
        .find(|(id, _)| ViewSessionId::from(id.clone()) == target)
        .filter(|(_, entry)| entry.kind == EntryKind::Directory)
        .map(|(_, entry)| entry.path.clone());
    match folder {
        Some(path) => open_tab(state, path, background),
        None => Vec::new(),
    }
}

/// Closes the tab at `index`; the last tab stays open.
pub fn close(state: &mut AppState, index: usize) -> Vec<Command> {
    if state.tabs.len() < 2 || index >= state.tabs.len() {
        return Vec::new();
    }
    state.tabs.remove(index);
    if index == state.active_tab {
        // The open tab is gone, so nothing is saved: the tab that takes its
        // place opens, the one to its right when there is one.
        let next = index.min(state.tabs.len() - 1);
        return load(state, next);
    }
    if index < state.active_tab {
        state.active_tab -= 1;
    }
    publish(state)
}

/// Moves a tab from `from` to `to`, keeping the open tab open.
pub fn move_tab(state: &mut AppState, from: usize, to: usize) -> Vec<Command> {
    let count = state.tabs.len();
    if from == to || from >= count || to >= count {
        return Vec::new();
    }
    let slot = state.tabs.remove(from);
    state.tabs.insert(to, slot);
    let active = state.active_tab;
    state.active_tab = if active == from {
        to
    } else if from < active && active <= to {
        active - 1
    } else if to <= active && active < from {
        active + 1
    } else {
        active
    };
    publish(state)
}

#[cfg(test)]
mod tests {
    fn indices(moves: &[(usize, usize)], count: usize, active: usize) -> usize {
        let mut order: Vec<usize> = (0..count).collect();
        let mut open = active;
        for (from, to) in moves {
            let item = order.remove(*from);
            order.insert(*to, item);
            open = if open == *from {
                *to
            } else if *from < open && open <= *to {
                open - 1
            } else if *to <= open && open < *from {
                open + 1
            } else {
                open
            };
        }
        order[open]
    }

    #[test]
    fn the_open_tab_stays_open_across_moves() {
        // The open tab is the one that started at index 2.
        assert_eq!(indices(&[(2, 0)], 4, 2), 2);
        assert_eq!(indices(&[(0, 3)], 4, 2), 2);
        assert_eq!(indices(&[(3, 0)], 4, 2), 2);
        assert_eq!(indices(&[(0, 1), (3, 2), (1, 3)], 4, 2), 2);
    }
}
