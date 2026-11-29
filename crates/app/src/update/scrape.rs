//! Scraped field values and scrape progress (Requirement 21).

use plugin_host::{ScrapeProgress, SessionId as HostSessionId, ViewInstanceId};
use view_host::{HostUpdate, ScrapeStatus};
use view_model::value::FieldSet;

use crate::command::Command;
use crate::state::AppState;
use crate::update::{apply_host_update, folder, views};

/// Stores one `Fields` batch and refreshes the store so the template
/// re-renders those cells (Requirements 21.1, 21.2).
pub fn fields(state: &mut AppState, entries: Vec<(HostSessionId, FieldSet)>) -> Vec<Command> {
    for (id, fields) in entries {
        state.fields.insert(id, fields);
    }
    folder::rebuild_store(state)
}

/// Publishes the scrape status, and clears it once scraping stopped
/// (Requirement 21.3).
///
/// Progress from an instance that is no longer on screen is ignored: its
/// `stopped` event arrives after a switch or a navigation, and it must not
/// clear the indicator the current view owns.
pub fn progress(
    state: &mut AppState,
    instance: ViewInstanceId,
    progress: ScrapeProgress,
) -> Vec<Command> {
    if state.active_instance.map(|(active, _)| active) != Some(instance) {
        return Vec::new();
    }
    if progress.stopped.is_some() {
        return clear(state);
    }

    let title = state
        .active_view
        .clone()
        .map_or_else(String::new, |address| views::view_title(state, &address));
    apply_host_update(
        state,
        HostUpdate::Scrape(Some(ScrapeStatus {
            view_title: title,
            done: u64::from(progress.done),
            total: u64::from(progress.total),
        })),
    )
}

/// Clears the status bar's scrape indicator.
///
/// Called when the view or the Location the indicator named goes away: the
/// host ends that Location_Session's scrape, so its `stopped` progress is not
/// guaranteed to arrive (Requirement 21.3).
pub fn clear(state: &mut AppState) -> Vec<Command> {
    apply_host_update(state, HostUpdate::Scrape(None))
}
