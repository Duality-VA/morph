//! Loading, applying and storing the Settings_File (design "Settings
//! storage").
//!
//! The reads and writes happen in the Command runner; this module decides what
//! they mean, and it is the only place the in-memory and stored settings meet.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, PoisonError};

use view_host::frame::notify::NotificationSpec;
use view_host::{DisplaySettings, HostUpdate};
use view_model::tokens::Tone;

use crate::command::Command;
use crate::message::LoadOutcome;
use crate::settings::{self, Settings};
use crate::state::AppState;
use crate::update::apply_host_update;

/// The sequence number the next write takes, so the caller's writes have an
/// order even though they run on different blocking threads.
static ISSUED: AtomicU64 = AtomicU64::new(0);

/// The newest write each Settings_File holds, and the lock that serialises the
/// writes themselves. Both are keyed by path, so two Shells writing different
/// files never wait for each other.
static WRITES: LazyLock<Mutex<HashMap<PathBuf, u64>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

/// The sequence number the next write takes.
pub(crate) fn next_seq() -> u64 {
    ISSUED.fetch_add(1, Ordering::SeqCst) + 1
}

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
/// Writes are serialised and each carries the sequence number it was issued
/// with, because a display change can issue a second write while the first is
/// still running: without the lock both would build the same `<name>.tmp`, and
/// without the sequence the write that finished last would win even when it
/// carried the older value. A write older than the one already on disk is
/// dropped, so the file always ends up with the newest accepted value.
///
/// # Errors
///
/// Returns the platform error when the directory, the temporary file or the
/// rename fails. A failed rename removes the temporary file, so the old file
/// is left intact.
pub fn store(path: &Path, settings: &Settings, seq: u64) -> std::io::Result<()> {
    let mut written = WRITES.lock().unwrap_or_else(PoisonError::into_inner);
    if written.get(path).is_some_and(|newest| seq < *newest) {
        // A newer write already landed; this one is older than the file.
        return Ok(());
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temporary = temporary(path);
    std::fs::write(&temporary, settings::print(settings))?;
    match std::fs::rename(&temporary, path) {
        Ok(()) => {
            written.insert(path.to_path_buf(), seq);
            Ok(())
        }
        Err(error) => {
            let _ = std::fs::remove_file(&temporary);
            Err(error)
        }
    }
}

/// The `<name>.tmp` file the writer renames over the target.
///
/// The name is fixed because [`WRITES`] serialises the writers: only one of
/// them owns the temporary file at a time.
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
    let mut commands = match outcome {
        LoadOutcome::Missing => apply(state, Settings::default()),
        LoadOutcome::Loaded(settings) => apply(state, settings),
        LoadOutcome::Damaged { message } => {
            let mut commands = apply(state, Settings::default());
            commands.extend(warn(
                state,
                format!(
                    "The settings file could not be read and was kept as a .bad copy: {message}"
                ),
            ));
            commands
        }
        LoadOutcome::Error { message } => {
            let mut commands = apply(state, Settings::default());
            commands.extend(warn(
                state,
                format!("The settings file could not be read: {message}"),
            ));
            commands
        }
    };
    // A monospaced family is for code, not the interface: fall back to Inter
    // and correct the stored value.
    if !crate::fonts::is_ui_family(&state.settings.font_family) {
        state.settings.font_family = crate::fonts::DEFAULT.to_owned();
        state.frame.settings.font_family = crate::fonts::DEFAULT;
        commands.extend(store_if_changed(state));
    }
    // The startup pre-read used the same file; this also covers a late or
    // repaired load.
    crate::fonts::apply(&state.settings.font_family);
    // Settings may load after the first location opened; apply the remembered
    // view now that the table exists.
    commands.extend(crate::update::views::restore_for_location(state));
    commands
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
///
/// The hidden flag is also one of the Shell's own Filters (Requirements 9.1,
/// 9.6), so it has to reach them before the first listing: otherwise the
/// toolbar draws the toggle as on while the listing drops the hidden entries,
/// and the first click turns it off. When a Location is already open the host
/// is told about the new Filters too, so the plugin's `data.entries` and the
/// store agree (Requirement 9.8).
fn apply(state: &mut AppState, settings: Settings) -> Vec<Command> {
    let settings = settings.sanitised();
    state.frame.settings = settings.display();
    crate::assistant::settings::restore(state, settings.assistant.clone());
    let commands = crate::assistant::settings::refresh_catalogs(state);
    state.settings = settings.clone();
    state.settings_stored = settings.clone();
    state.filters.show_hidden = settings.show_hidden;
    state
        .role_env
        .update_setting(settings.open_with.editor.clone());
    let role = view_model::action::Role::Editor;
    match crate::open_with::resolve(role, state.role_env.as_ref()) {
        Some(app) => {
            state.resolved_roles.insert(role, app);
        }
        None => {
            state.resolved_roles.remove(&role);
        }
    }

    crate::update::tabs::remember_session(state, &settings);
    if state.location.is_none() {
        // The first Location opens with these Filters, and `open_location`
        // pushes them to the host. The saved tabs, if any, open then too.
        return commands;
    }
    let mut commands = crate::update::folder::rebuild_filters(state);
    // Settings that arrive after the first Location opened restore the saved
    // tabs now.
    commands.extend(crate::update::tabs::restore_pending(state));
    commands
}

/// After a `reduce` call: a display-settings change is stored once, and a
/// sidebar drag is stored on its `DragEnded` (Requirements 23.6, 23.8).
///
/// `SetTheme`, `SetFontScale`, `SetDensity` and a drag's `CursorMoved` assign
/// the frame's field and emit no request, so the change is detected by
/// comparing the frame's settings with the stored ones.
pub fn after_frame_change(state: &mut AppState) -> Vec<Command> {
    let display: DisplaySettings = state.frame.settings;
    let mut next = Settings::from_display(&display, state.settings.show_hidden);
    // A display change must not reset the assistant table.
    next.assistant = state.settings.assistant.clone();
    let previous_font = state.settings.font_family.clone();
    next.column_widths = state.settings.column_widths.clone();
    next.folder_views = state.settings.folder_views.clone();
    // The session follows the switch: kept while it is on, dropped when off.
    if next.reopen_tabs {
        let (tabs, active) = crate::update::tabs::session(state);
        next.tabs = tabs;
        next.active_tab = active;
    }
    state.settings = next;
    if state.settings.font_family != previous_font {
        crate::fonts::apply(&state.settings.font_family);
    }
    refresh_editor_role(state);

    if state.frame.sidebar_dragging {
        return Vec::new();
    }
    store_if_changed(state)
}

/// Re-resolves the editor role after the Settings screen changes it.
fn refresh_editor_role(state: &mut AppState) {
    state
        .role_env
        .update_setting(state.settings.open_with.editor.clone());
    let role = view_model::action::Role::Editor;
    match crate::open_with::resolve(role, state.role_env.as_ref()) {
        Some(app) => {
            state.resolved_roles.insert(role, app);
        }
        None => {
            state.resolved_roles.remove(&role);
        }
    }
}

/// Stores the settings when the in-memory value differs from the stored one
/// (Requirement 23.6).
pub(crate) fn store_if_changed(state: &mut AppState) -> Vec<Command> {
    if state.settings == state.settings_stored {
        return Vec::new();
    }
    state.settings_stored = state.settings.clone();
    vec![Command::StoreSettings {
        path: state.config_dir.settings_file.clone(),
        settings: state.settings.clone(),
        seq: ISSUED.fetch_add(1, Ordering::SeqCst) + 1,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{ThemeSetting, parse};
    use tempfile::TempDir;

    fn themed(theme: ThemeSetting) -> Settings {
        Settings {
            theme,
            ..Settings::default()
        }
    }

    /// A second display change can issue its write while the first is still
    /// running. The writes are serialised and ordered, so a write that finishes
    /// after a newer one does not put the older value back
    /// (Requirement 23.6).
    #[test]
    fn a_write_older_than_the_file_is_dropped() {
        let directory = TempDir::new().expect("a temporary directory");
        let path = directory.path().join("settings.toml");
        let first = ISSUED.fetch_add(2, Ordering::SeqCst) + 1;

        store(&path, &themed(ThemeSetting::Dark), first).expect("the first write");
        store(&path, &themed(ThemeSetting::Light), first + 1).expect("the second write");
        store(&path, &themed(ThemeSetting::System), first).expect("the stale write");

        let text = std::fs::read_to_string(&path).expect("the settings file");
        assert_eq!(
            parse(&text).expect("the file parses").theme,
            ThemeSetting::Light,
            "the newest write is the one on disk"
        );
    }

    /// The temporary file is gone after a successful write.
    #[test]
    fn a_successful_write_leaves_no_temporary_file() {
        let directory = TempDir::new().expect("a temporary directory");
        let path = directory.path().join("settings.toml");
        let seq = ISSUED.fetch_add(1, Ordering::SeqCst) + 1;

        store(&path, &themed(ThemeSetting::Dark), seq).expect("the write");

        assert!(path.is_file(), "the settings file exists");
        assert!(!temporary(&path).exists(), "the temporary file is renamed");
    }
}
