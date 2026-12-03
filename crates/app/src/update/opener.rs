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
use crate::state::{AppState, PendingOpen};
use crate::update::{apply_host_update, diagnostics, navigation, views};
use crate::uri::{self, CheckedUri};

/// What the Shell does with one pressed Uri_Action (Requirement 37.5).
pub enum UriDecision {
    /// The URI was refused; the commands record the notification.
    Refused(Vec<Command>),
    /// The first allowed press for this plugin and scheme asks the user.
    Confirm {
        /// The plugin's display name.
        plugin_name: String,
        /// The URI that passed every check.
        uri: CheckedUri,
    },
    /// The pair was already confirmed, so the commands open it.
    Open(Vec<Command>),
}

/// Answers one `LocationEvent::OpenUriRequested` (Requirements 37.3, 37.5).
pub fn uri_requested(
    state: &mut AppState,
    plugin: &plugin_host::PluginId,
    uri: &str,
) -> UriDecision {
    let checked = match uri::check(uri) {
        Ok(checked) => checked,
        Err(refusal) => {
            let mut cut = uri;
            while cut.len() > 256 {
                cut = &cut[..cut.len() - 1];
            }
            if let Some(runtime) = state.plugin.as_ref() {
                runtime.record_plugin_diagnostic(
                    plugin,
                    plugin_host::Severity::Warning,
                    format!("action.open_uri: {refusal} ({cut})"),
                );
            }
            let mut commands = apply_host_update(
                state,
                HostUpdate::Notify(NotificationSpec {
                    text: "This view tried to open a link Morph does not allow".to_owned(),
                    tone: Tone::Danger,
                    details: Vec::new(),
                    raised_at: state.now,
                }),
            );
            commands.extend(diagnostics::refresh(state));
            return UriDecision::Refused(commands);
        }
    };
    if state
        .confirmed_uris
        .contains(&(plugin.clone(), checked.scheme()))
    {
        return UriDecision::Open(vec![Command::OpenUri { uri: checked }]);
    }
    let plugin_name = state
        .plugin
        .as_ref()
        .and_then(|runtime| {
            runtime
                .plugins()
                .into_iter()
                .find(|info| info.id == *plugin)
                .map(|info| info.manifest.name().to_owned())
        })
        .unwrap_or_else(|| plugin.as_str().to_owned());
    UriDecision::Confirm {
        plugin_name,
        uri: checked,
    }
}

/// Handles one `LocationEvent::OpenUriRequested`: a refusal notifies, an
/// allowed link opens or asks first (Requirements 37.3 and 37.5).
pub fn uri_event(state: &mut AppState, plugin: &plugin_host::PluginId, uri: &str) -> Vec<Command> {
    match uri_requested(state, plugin, uri) {
        UriDecision::Refused(commands) => commands,
        UriDecision::Open(mut commands) => {
            commands.extend(status_note(state, view_host::frame::status::uri_text(uri)));
            commands
        }
        UriDecision::Confirm { plugin_name, uri } => {
            let request = view_host::frame::dialog::DialogRequest::OpenUri {
                plugin_name,
                uri: uri.as_str().to_owned(),
            };
            state.pending_open = Some(PendingOpen::Uri {
                plugin: plugin.clone(),
                uri,
            });
            apply_host_update(state, HostUpdate::OpenDialog(request))
        }
    }
}

/// The user confirmed the open-link dialog.
pub fn confirm_pending_uri(state: &mut AppState) -> Vec<Command> {
    let mut commands = Vec::new();
    if let Some(PendingOpen::Uri { plugin, uri }) = state.pending_open.take() {
        let text = view_host::frame::status::uri_text(uri.as_str());
        commands.extend(confirm_uri(state, &plugin, uri, true));
        commands.extend(status_note(state, text));
    }
    commands.extend(apply_host_update(state, HostUpdate::DialogClosed));
    commands
}

/// Shows a short note in the status bar for five seconds.
fn status_note(state: &mut AppState, text: String) -> Vec<Command> {
    let raised_at = state.now;
    apply_host_update(state, HostUpdate::StatusNote { text, raised_at })
}

/// Records the user's answer for one plugin and scheme (Requirement 37.5).
pub fn confirm_uri(
    state: &mut AppState,
    plugin: &plugin_host::PluginId,
    uri: CheckedUri,
    open: bool,
) -> Vec<Command> {
    if !open {
        return Vec::new();
    }
    state.confirmed_uris.insert((plugin.clone(), uri.scheme()));
    vec![Command::OpenUri { uri }]
}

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

/// What the Shell does with one pressed Open_With_Action (Requirement 49.5).
pub enum OpenWithDecision {
    /// No application fills the Role.
    NoApp,
    /// The first press for this plugin and Role asks the user.
    Confirm {
        /// The plugin's display name.
        plugin_name: String,
        /// The entry's display name.
        entry_name: String,
        /// The resolved application's display name.
        display: String,
        /// Its program path.
        program: std::path::PathBuf,
    },
    /// The pair was already confirmed, so the commands start the application.
    Open(Vec<Command>),
}

/// Answers one `LocationEvent::OpenWithRequested` (Requirements 49.4 to 49.7).
pub fn open_with_requested(
    state: &mut AppState,
    plugin: &plugin_host::PluginId,
    id: &HostSessionId,
    role: view_model::action::Role,
) -> OpenWithDecision {
    let Some(entry) = state
        .plugin
        .as_ref()
        .and_then(|runtime| runtime.resolve_open_target(id))
    else {
        return OpenWithDecision::NoApp;
    };
    let Some(app) = crate::open_with::resolve(role, state.role_env.as_ref()) else {
        state.resolved_roles.remove(&role);
        return OpenWithDecision::NoApp;
    };
    state.resolved_roles.insert(role, app.clone());
    if state.confirmed_roles.contains(&(plugin.clone(), role)) {
        return OpenWithDecision::Open(vec![open_with_command(&app, &entry)]);
    }
    let plugin_name = state
        .plugin
        .as_ref()
        .and_then(|runtime| {
            runtime
                .plugins()
                .into_iter()
                .find(|info| info.id == *plugin)
                .map(|info| info.manifest.name().to_owned())
        })
        .unwrap_or_else(|| plugin.as_str().to_owned());
    OpenWithDecision::Confirm {
        plugin_name,
        entry_name: entry.name.clone(),
        display: app.display.clone(),
        program: app.program.clone(),
    }
}

/// Records the user's answer for one plugin and Role (Requirement 49.5).
pub fn confirm_open_with(
    state: &mut AppState,
    plugin: &plugin_host::PluginId,
    id: &HostSessionId,
    role: view_model::action::Role,
    open: bool,
) -> Vec<Command> {
    if !open {
        return Vec::new();
    }
    state.confirmed_roles.insert((plugin.clone(), role));
    let Some(entry) = state
        .plugin
        .as_ref()
        .and_then(|runtime| runtime.resolve_open_target(id))
    else {
        return Vec::new();
    };
    let Some(app) = crate::open_with::resolve(role, state.role_env.as_ref()) else {
        return Vec::new();
    };
    state.resolved_roles.insert(role, app.clone());
    vec![open_with_command(&app, &entry)]
}

/// Handles one `LocationEvent::OpenWithRequested`: no application raises the
/// notification, otherwise the entry opens or the user is asked first
/// (Requirements 49.4 to 49.7).
pub fn open_with_event(
    state: &mut AppState,
    plugin: &plugin_host::PluginId,
    id: &HostSessionId,
    role: view_model::action::Role,
) -> Vec<Command> {
    match open_with_requested(state, plugin, id, role) {
        OpenWithDecision::NoApp => apply_host_update(
            state,
            HostUpdate::NotifyWithAction {
                spec: NotificationSpec {
                    text: format!("No application is configured for {}", role.as_str()),
                    tone: Tone::Warning,
                    details: Vec::new(),
                    raised_at: state.now,
                },
                action: view_host::frame::notify::NotificationAction {
                    label: "Settings".to_owned(),
                    request: view_host::HostRequest::OpenSettingsFolder,
                },
            },
        ),
        OpenWithDecision::Confirm {
            plugin_name,
            entry_name,
            display,
            program,
        } => {
            state.pending_open = Some(PendingOpen::With {
                plugin: plugin.clone(),
                id: id.clone(),
                role,
            });
            apply_host_update(
                state,
                HostUpdate::OpenDialog(view_host::frame::dialog::DialogRequest::OpenWith {
                    plugin_name,
                    entry_name,
                    display,
                    program: program.display().to_string(),
                }),
            )
        }
        OpenWithDecision::Open(mut commands) => {
            commands.extend(note_launch(state, id, role));
            commands
        }
    }
}

/// The user confirmed the open-with dialog.
pub fn confirm_pending_open_with(state: &mut AppState) -> Vec<Command> {
    let mut commands = Vec::new();
    if let Some(PendingOpen::With { plugin, id, role }) = state.pending_open.take() {
        commands.extend(confirm_open_with(state, &plugin, &id, role, true));
        commands.extend(note_launch(state, &id, role));
    }
    commands.extend(apply_host_update(state, HostUpdate::DialogClosed));
    commands
}

/// Remembers the entry and application of a launch, and shows
/// `Opening <entry> in <application>` in the status bar (Requirement 49.4).
fn note_launch(
    state: &mut AppState,
    id: &HostSessionId,
    role: view_model::action::Role,
) -> Vec<Command> {
    let entry_name = state
        .plugin
        .as_ref()
        .and_then(|runtime| runtime.resolve_open_target(id))
        .map(|entry| entry.name.clone());
    let display = state
        .resolved_roles
        .get(&role)
        .map(|app| app.display.clone());
    let (Some(entry_name), Some(display)) = (entry_name, display) else {
        return Vec::new();
    };
    let text = view_host::frame::status::open_with_text(&entry_name, &display);
    state.last_launch = Some((entry_name, display));
    status_note(state, text)
}

fn open_with_command(
    app: &crate::open_with::ResolvedApp,
    entry: &plugin_host::OpenTarget,
) -> Command {
    Command::OpenWith {
        program: app.program.clone(),
        argument: crate::open_with::native_argument(entry.path.as_path()),
    }
}

/// A `Command::OpenWith` reply (Requirements 49.6, 49.7).
pub fn opened_with(
    state: &mut AppState,
    result: std::result::Result<(), crate::open_with::LaunchError>,
) -> Vec<Command> {
    let Err(error) = result else {
        return Vec::new();
    };
    // A path the launcher cannot take safely names the entry and the
    // application, so the user knows which press failed (Requirement 49.7).
    let text = match (&error, state.last_launch.as_ref()) {
        (crate::open_with::LaunchError::Unsafe, Some((entry, display))) => {
            format!("Could not open {entry} with {display}: {error}")
        }
        _ => error.to_string(),
    };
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

/// A `Command::OpenUri` reply (Requirement 37.5).
pub fn uri_opened(
    state: &mut AppState,
    result: std::result::Result<(), crate::opener_impl::OpenError>,
) -> Vec<Command> {
    let Err(error) = result else {
        return Vec::new();
    };
    apply_host_update(
        state,
        HostUpdate::Notify(NotificationSpec {
            text: format!("The link could not be opened: {}", error.message()),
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
