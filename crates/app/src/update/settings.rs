//! Loading, applying and storing the Settings_File (design "Settings
//! storage").
//!
//! The reads and writes happen in the Command runner; this module decides what
//! they mean, and it is the only place the in-memory and stored settings meet.

use std::path::{Path, PathBuf};

use view_host::frame::notify::NotificationSpec;
use view_host::{DisplaySettings, HostUpdate};
use view_model::tokens::Tone;

use crate::command::Command;
use crate::message::LoadOutcome;
use crate::settings::{self, Settings};
use crate::state::AppState;
use crate::update::apply_host_update;

/// Reads the Settings_File and recovers a damaged one (Requirements 23.4,
/// 23.5).
///
/// A file that does not parse is renamed to `<name>.bad` and reported as
/// damaged; its content is kept for inspection (PD-8).
#[must_use]
pub fn load(path: &Path) -> LoadOutcome {
    match std::fs::read_to_string(path) {
        Ok(text) => match settings::parse(&text) {
            Ok(settings) => LoadOutcome::Loaded(settings),
            Err(error) => {
                let _ = std::fs::rename(path, damaged(path));
                LoadOutcome::Damaged {
                    message: error.to_string(),
                }
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => LoadOutcome::Missing,
        Err(error) => LoadOutcome::Error {
            message: error.to_string(),
        },
    }
}

/// Writes the Settings_File through a temporary file and a rename
/// (Requirement 23.6, PD-9).
///
/// # Errors
///
/// Returns the platform error when the directory, the temporary file or the
/// rename fails. A failed rename removes the temporary file, so the old file
/// is left intact.
pub fn store(path: &Path, settings: &Settings) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = temporary(path);
    std::fs::write(&temporary, settings::print(settings))?;
    match std::fs::rename(&temporary, path) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// The `<name>.tmp` file the writer renames over the target.
fn temporary(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".tmp");
    PathBuf::from(name)
}

/// The `<name>.bad` file a damaged Settings_File becomes.
fn damaged(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bad");
    PathBuf::from(name)
}

/// Answers one `SettingsLoaded` reply (Requirements 23.3, 23.4, 23.5).
pub fn loaded(state: &mut AppState, outcome: LoadOutcome) -> Vec<Command> {
    match outcome {
        LoadOutcome::Missing => {
            apply(state, Settings::default());
            Vec::new()
        }
        LoadOutcome::Loaded(settings) => {
            apply(state, settings);
            Vec::new()
        }
        LoadOutcome::Damaged { message } => {
            apply(state, Settings::default());
            warn(
                state,
                format!(
                    "The settings file could not be read and was kept as a .bad copy: {message}"
                ),
            )
        }
        LoadOutcome::Error { message } => {
            apply(state, Settings::default());
            warn(
                state,
                format!("The settings file could not be read: {message}"),
            )
        }
    }
}

/// Answers one `SettingsStored` reply (Requirement 23.7).
pub fn stored(state: &mut AppState, result: std::result::Result<(), String>) -> Vec<Command> {
    match result {
        Ok(()) => Vec::new(),
        Err(message) => {
            // The in-memory value stays, so the user keeps what they chose.
            warn(state, format!("The settings could not be saved: {message}"))
        }
    }
}

/// Applies the loaded or default settings to the frame and remembers that
/// they are stored (Requirement 23.3).
fn apply(state: &mut AppState, settings: Settings) {
    let settings = settings.sanitised();
    state.frame.settings = settings.display();
    state.settings = settings.clone();
    state.settings_stored = settings;
}

/// After a `reduce` call: a display-settings change is stored once, and a
/// sidebar drag is stored on its `DragEnded` (Requirements 23.6, 23.8).
///
/// `SetTheme`, `SetFontScale`, `SetDensity` and a drag's `CursorMoved` assign
/// the frame's field and emit no request, so the change is detected by
/// comparing the frame's settings with the stored ones.
pub fn after_frame_change(state: &mut AppState) -> Vec<Command> {
    let display: DisplaySettings = state.frame.settings;
    let next = Settings::from_display(&display, state.settings.show_hidden);
    state.settings = next;

    if state.frame.sidebar_dragging {
        return Vec::new();
    }
    store_if_changed(state)
}

/// Stores the settings when the in-memory value differs from the stored one
/// (Requirement 23.6).
fn store_if_changed(state: &mut AppState) -> Vec<Command> {
    if state.settings == state.settings_stored {
        return Vec::new();
    }
    state.settings_stored = state.settings.clone();
    vec![Command::StoreSettings {
        path: state.config_dir.settings_file.clone(),
        settings: state.settings.clone(),
    }]
}

/// Stores the show-hidden flag (Requirement 9.7).
pub fn show_hidden_changed(state: &mut AppState, show_hidden: bool) -> Vec<Command> {
    state.settings.show_hidden = show_hidden;
    store_if_changed(state)
}

/// A warning notification about the Settings_File
/// (Requirements 23.5, 23.7).
fn warn(state: &mut AppState, text: String) -> Vec<Command> {
    apply_host_update(
        state,
        HostUpdate::Notify(NotificationSpec {
            text,
            tone: Tone::Warning,
            details: Vec::new(),
            raised_at: state.now,
        }),
    )
}
