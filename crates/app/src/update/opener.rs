//! Opening files and folders (design "Opening files").
//!
//! `OpenRequested` comes from a plugin action or a template press and names a
//! Session_Id. The Shell resolves it to the path `Runtime::resolve` returned —
//! never a plugin-supplied string — and either opens it or navigates into it
//! (Requirements 22.1, 22.2, 22.5).

use engine_core::EntryKind;
use plugin_host::SessionId as HostSessionId;
use view_host::frame::notify::NotificationSpec;
use view_host::{HostUpdate, NavKind};
use view_model::tokens::Tone;

use crate::command::Command;
use crate::state::AppState;
use crate::update::{apply_host_update, diagnostics, navigation, views};

/// Answers one `LocationEvent::OpenRequested` (Requirements 22.1, 22.2,
/// 22.8, 12.9).
pub fn requested(state: &mut AppState, id: &HostSessionId) -> Vec<Command> {
    let resolved = state.plugin.as_ref().and_then(|plugin| plugin.resolve(id));

    match resolved {
        Some((path, Some(entry))) if entry.kind == EntryKind::Directory => {
            navigation::go(state, path, NavKind::New)
        }
        Some((path, Some(_))) => vec![Command::OpenInDefaultApp { path }],
        // A `None` or a `Some((path, None))` names an id that is no longer an
        // entry of the session (Requirement 12.9).
        _ => {
            views::file_warning(
                state,
                "An entry could not be opened because it is no longer in the list".to_owned(),
            );
            diagnostics::refresh(state)
        }
    }
}

/// A `Command::OpenInDefaultApp` reply (Requirements 22.3, 22.6).
pub fn opened(
    state: &mut AppState,
    result: std::result::Result<(), crate::opener_impl::OpenError>,
) -> Vec<Command> {
    let Err(error) = result else {
        return Vec::new();
    };
    apply_host_update(
        state,
        HostUpdate::Notify(NotificationSpec {
            text: format!("The file could not be opened: {}", error.message()),
            tone: Tone::Danger,
            details: Vec::new(),
            raised_at: state.now,
        }),
    )
}

/// `OpenPluginDirectory` opens the user plugin directory
/// (Requirement 12.8).
///
/// The directory is created by the Command when it is missing, because the
/// Config_Directory is created lazily and the user plugin directory is normal
/// to be absent on a fresh install.
pub fn open_plugin_directory(state: &mut AppState) -> Vec<Command> {
    vec![Command::OpenPluginDirectory {
        directory: state.config_dir.user_plugins.clone(),
    }]
}

/// The plugin directory Command answered (Requirement 12.8).
pub fn plugin_directory_opened(
    state: &mut AppState,
    result: std::result::Result<(), crate::opener_impl::OpenError>,
) -> Vec<Command> {
    let Err(error) = result else {
        return Vec::new();
    };
    apply_host_update(
        state,
        HostUpdate::Notify(NotificationSpec {
            text: format!(
                "The plugin directory could not be opened: {}",
                error.message()
            ),
            tone: Tone::Danger,
            details: Vec::new(),
            raised_at: state.now,
        }),
    )
}
