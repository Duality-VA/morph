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
pub fn progress(
    state: &mut AppState,
    instance: ViewInstanceId,
    progress: ScrapeProgress,
) -> Vec<Command> {
    if progress.stopped.is_some() {
        return apply_host_update(state, HostUpdate::Scrape(None));
    }

    let title = match (state.active_view.clone(), state.active_instance) {
        (Some(address), Some((active, _))) if active == instance => {
            views::view_title(state, &address)
        }
        _ => String::new(),
    };
    apply_host_update(
        state,
        HostUpdate::Scrape(Some(ScrapeStatus {
            view_title: title,
            done: u64::from(progress.done),
            total: u64::from(progress.total),
        })),
    )
}
