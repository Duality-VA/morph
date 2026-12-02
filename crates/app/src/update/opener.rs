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
        .and_then(|runtime| runtime.resolve_id(id))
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
        .and_then(|runtime| runtime.resolve_id(id))
    else {
        return Vec::new();
    };
    let Some(app) = crate::open_with::resolve(role, state.role_env.as_ref()) else {
        return Vec::new();
    };
    state.resolved_roles.insert(role, app.clone());
    vec![open_with_command(&app, &entry)]
}

fn open_with_command(
    app: &crate::open_with::ResolvedApp,
    entry: &plugin_host::ResolvedId,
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
    apply_host_update(
        state,
        HostUpdate::Notify(NotificationSpec {
            text: error.to_string(),
            tone: Tone::Danger,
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
