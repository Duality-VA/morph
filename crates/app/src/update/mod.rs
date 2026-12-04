//! The pure `Update_Function`: `(AppState, Msg) -> Vec<Command>`, no I/O.
//!
//! The reducer mutates `AppState` and returns the asynchronous work to run. It
//! holds no `Arc<dyn Vfs>` and performs no filesystem call, no blocking wait and
//! no plugin call beyond the in-memory Location_API (Requirement 2.6).

pub mod clipboard;
pub(crate) mod diagnostics;
pub(crate) mod folder;
pub mod names;
mod navigation;
pub mod opener;
pub mod operations;
mod plugins;
mod recovery;
mod scrape;
pub mod selection;
pub(crate) mod settings;
pub mod tabs;
pub mod teardown;
mod tree;
pub(crate) mod views;

use engine_core::VfsPath;
use plugin_host::Severity;
use view_host::HostRequest;
use view_host::view_area::ViewAreaOutput;
use view_host::{Effect, FrameMessage, HostUpdate};

use crate::command::{Command, StatIntent};
use crate::message::{Lifecycle, Msg, Reply};
use crate::state::{AppState, PluginPhase};

/// Applies one message and returns the Commands it asks for.
///
/// After every message the Panel hears about changes to the plugin list and
/// the open project (Requirements 13.3, 15.2).
pub fn update(state: &mut AppState, message: Msg) -> Vec<Command> {
    let commands = update_inner(state, message);
    crate::assistant::project::sync_panel(state);
    commands
}

fn update_inner(state: &mut AppState, message: Msg) -> Vec<Command> {
    match message {
        Msg::Frame(message) => {
            let mut commands = match crate::assistant::update::intercept(state, message) {
                Ok(commands) => commands,
                Err(message) => {
                    let effects = view_host::reduce(&mut state.frame, *message);
                    let mut commands = apply_effects(state, effects);
                    commands.extend(settings::after_frame_change(state));
                    commands.extend(crate::assistant::update::refresh_context(state));
                    commands
                }
            };
            // Leaving Plugin mode closes the open project, whichever route the
            // Mode switch took (Requirement 19.2).
            if state.frame.assistant.chat.mode() == view_model::assistant::Mode::Assist
                && state.assistant.project.session.open.is_some()
            {
                commands.extend(crate::assistant::project::close_project(state));
            }
            commands
        }
        Msg::ViewArea(message) => {
            let captures_input = state.frame.captures_input();
            match state.view_area.update(message, captures_input) {
                ViewAreaOutput::Frame(message) => {
                    let effects = view_host::reduce(&mut state.frame, message);
                    let mut commands = apply_effects(state, effects);
                    commands.extend(settings::after_frame_change(state));
                    commands.extend(crate::assistant::update::refresh_context(state));
                    commands
                }
                ViewAreaOutput::Request(request) => handle_request(state, request),
                ViewAreaOutput::Action(action) => views::deliver(state, action),
                ViewAreaOutput::Note(note) => views::file_note(state, &note),
                ViewAreaOutput::Nothing => Vec::new(),
            }
        }
        Msg::Template(message) => views::template_message(state, message),
        // The window loop sets `now` on every tick so raised notices and the
        // listing's pending clock advance (Requirement 2.5).
        Msg::Lifecycle(Lifecycle::Tick(now)) => {
            state.now = now;
            Vec::new()
        }
        // Re-read the Places and re-send them only when they changed
        // (Requirement 6.2).
        Msg::Lifecycle(Lifecycle::Focused) => vec![Command::Roots],
        // The waits themselves run in `app.rs`, because taking the Runtime out
        // of `AppState` is not a Command (Requirements 3.1, 3.4).
        Msg::Lifecycle(Lifecycle::CloseRequested) => teardown::begin(state),
        Msg::AssistantEvent(event) => crate::assistant::update::event(state, event),
        Msg::AssistantToolRequest { .. }
        | Msg::AssistantApprovalRequest { .. }
        | Msg::AssistantProjectCall { .. }
        | Msg::AssistantPlanRequest { .. } => crate::assistant::update::message(state, message),
        Msg::Response(response) => {
            let events = match state.plugin.as_mut() {
                Some(plugin) => plugin.observe(&response),
                None => Vec::new(),
            };
            views::handle_location_events(state, events)
        }
        Msg::Reply(reply) => handle_reply(state, reply),
    }
}

/// The Commands the Shell issues once, when it starts.
///
/// The Iced boot closure and the headless driver both call this: the runtime
/// starts and the Places are read (Requirements 10.2, 6.1).
pub fn startup(state: &mut AppState) -> Vec<Command> {
    if state.plugin_phase != PluginPhase::NotStarted {
        return Vec::new();
    }
    state.plugin_phase = PluginPhase::Starting;

    vec![
        Command::StartPlugins {
            roots: state.plugin_dirs.clone(),
            user_plugins: state.config_dir.user_plugins.clone(),
        },
        Command::Roots,
        // Defaults apply until this read answers (Requirement 23.3).
        Command::LoadSettings {
            path: state.config_dir.settings_file.clone(),
        },
        Command::LoadGrants {
            path: state.config_dir.plugin_grants(),
        },
        Command::AssistantLoadProjects {
            root: engine_core::VfsPath::new(
                engine_core::ProviderId::new(crate::engine::PROVIDER_ID),
                state.config_dir.plugin_projects(),
            )
            .unwrap_or_else(|_| {
                engine_core::VfsPath::new(
                    engine_core::ProviderId::new(crate::engine::PROVIDER_ID),
                    std::env::temp_dir(),
                )
                .expect("the temporary directory is absolute")
            }),
        },
        Command::StartAssistant,
    ]
}

/// Applies the outcome of one asynchronous Command.
fn handle_reply(state: &mut AppState, reply: Reply) -> Vec<Command> {
    match reply {
        Reply::Roots(result) => navigation::roots_replied(state, result),
        Reply::PluginsStarted { runtime, responses } => {
            plugins::started(state, *runtime, responses)
        }
        Reply::Listed {
            generation,
            epoch,
            path: _,
            result,
        } => folder::listed(state, generation, epoch, result),
        Reply::WatchOpened { generation, result } => {
            folder::watch_opened(state, generation, result)
        }
        Reply::WatchEvent { generation, event } => folder::watch_event(state, generation, event),
        Reply::WatchEnded { generation } => folder::watch_ended(state, generation),
        Reply::FolderSize { generation, size } => {
            selection::folder_size_measured(state, generation, size)
        }
        Reply::Stat {
            path,
            intent,
            result,
        } => match intent {
            StatIntent::TypedPath => navigation::typed_replied(state, path, result),
            StatIntent::Recovery { missing } => {
                recovery::stat_replied(state, path, missing, result)
            }
        },
        Reply::ChildListed {
            generation,
            dir,
            path,
            reopen,
            result,
        } => tree::child_listed(state, generation, dir, path, reopen, result),
        Reply::ChildrenCounted {
            generation,
            id,
            result,
        } => folder::child_counted(state, generation, id, result),
        Reply::FolderSizeMeasured {
            generation,
            id,
            result,
        } => folder::folder_size_measured(state, generation, id, result),
        Reply::ThumbDecoded {
            generation,
            key,
            result,
        } => {
            let mut commands = state.thumbs.finished(key, generation, result);
            commands.extend(crate::thumbs::refresh(state));
            commands
        }
        Reply::SvgThumbLoaded {
            generation,
            key,
            result,
        } => {
            let mut commands = state.thumbs.finished_svg(key, generation, result);
            commands.extend(crate::thumbs::refresh(state));
            commands
        }
        Reply::Created {
            generation,
            name,
            result,
        } => operations::created(state, generation, name, result),
        Reply::Renamed {
            generation,
            path,
            result,
        } => operations::renamed(state, generation, path, result),
        Reply::OperationStarted { result, .. } => operations::started(state, result),
        Reply::OperationEvent { event, .. } => operations::event(state, event),
        Reply::Opened { path: _, result } => opener::opened(state, result),
        Reply::PluginDirectoryOpened { result } => opener::plugin_directory_opened(state, result),
        Reply::GrantsLoaded { outcome } => crate::grants::loaded(state, outcome),
        Reply::GrantsStored { result } => {
            if let Err(message) = result
                && let Some(plugin) = state.plugin.as_ref()
            {
                plugin.record_runtime_diagnostic(
                    plugin_host::Severity::Warning,
                    format!("The plugin grants could not be saved: {message}"),
                );
            }
            diagnostics::refresh(state)
        }
        Reply::SettingsLoaded { outcome } => settings::loaded(state, outcome),
        Reply::SettingsStored { result } => settings::stored(state, result),
        reply @ (Reply::AssistantStarted { .. }
        | Reply::AssistantTested { .. }
        | Reply::AssistantModels { .. }
        | Reply::AssistantConnectionSaved { .. }
        | Reply::AssistantTurnQueued { .. }
        | Reply::AssistantStopped
        | Reply::AssistantMissingKey { .. }
        | Reply::AssistantWarning(_)
        | Reply::AssistantChatSaved { .. }
        | Reply::AssistantFileLink { .. }
        | Reply::AssistantLinksResolved(_)
        | Reply::AssistantProjectIoDone { .. }
        | Reply::AssistantDraftReady { .. }
        | Reply::AssistantProjectsLoaded(_)
        | Reply::AssistantPanelOutcome(_)
        | Reply::AssistantReverted { .. }
        | Reply::AssistantProjectRecordSaved
        | Reply::AssistantPluginDeleted { .. }
        | Reply::AssistantHistory(_)
        | Reply::AssistantHistoryChanged { .. }
        | Reply::AssistantChatOpened(_)
        | Reply::AssistantConnectionRemoved { .. }
        | Reply::AssistantPrivacy { .. }
        | Reply::AssistantServed
        | Reply::AssistantRemember(_)
        | Reply::AssistantChanged { .. }
        | Reply::UrlOpened { .. }) => crate::assistant::update::reply(state, reply),
        Reply::UriOpened { result } => crate::update::opener::uri_opened(state, result),
        Reply::OpenedWith { result } => crate::update::opener::opened_with(state, result),
        Reply::CommandFailed { what } => {
            if let Some(plugin) = state.plugin.as_ref() {
                plugin.record_runtime_diagnostic(Severity::Error, format!("{what} failed"));
            }
            Vec::new()
        }
    }
}

/// Turns frame effects into Commands: requests go to the handler, the rest to
/// the widgets.
fn apply_effects(state: &mut AppState, effects: Vec<Effect>) -> Vec<Command> {
    let mut commands = Vec::new();
    let mut widget_effects = Vec::new();
    for effect in effects {
        match effect {
            Effect::Request(request) => commands.extend(handle_request(state, request)),
            other => widget_effects.push(other),
        }
    }
    if !widget_effects.is_empty() {
        commands.push(Command::RunFrameEffects(widget_effects));
    }
    commands
}

/// Answers one host request. A request whose feature task has not landed yet
/// returns nothing.
fn handle_request(state: &mut AppState, request: HostRequest) -> Vec<Command> {
    match request {
        HostRequest::Navigate(target) => navigation::navigate(state, target),
        // A Refresh the user asks for (toolbar, F5, context menu) also drops
        // the selection, as Explorer does. Refreshes the Shell runs itself,
        // such as after creating a folder, go through `folder::refresh` and
        // keep it.
        HostRequest::Refresh => {
            let mut commands = selection::clear(state);
            commands.extend(folder::refresh(state));
            commands
        }
        HostRequest::ShowHiddenChanged(show_hidden) => {
            folder::show_hidden_changed(state, show_hidden)
        }
        HostRequest::FilterChanged(name) => folder::filter_changed(state, name),
        HostRequest::SwitchView(id) => views::switch_view(state, &id),
        HostRequest::SelectAll => selection::select_all(state),
        HostRequest::NewTab => tabs::new_tab(state),
        HostRequest::SwitchTab(index) => tabs::switch(state, index),
        HostRequest::CloseTab(index) => tabs::close(state, index),
        HostRequest::MoveTab { from, to } => tabs::move_tab(state, from, to),
        HostRequest::OpenInNewTab { entry, background } => {
            tabs::open_in_new_tab(state, entry, background)
        }
        // The context menu's Open: the focused entry when it is selected,
        // else the first selected one, sent as the same `host.open` a
        // double-click sends.
        HostRequest::OpenSelection => {
            let target = state
                .selection
                .focus()
                .filter(|id| state.selection.contains(id))
                .or_else(|| state.selection.ids().iter().next())
                .cloned();
            match target {
                Some(id) => views::deliver(state, view_model::action::Action::open(id)),
                None => Vec::new(),
            }
        }
        HostRequest::ClearSelection => selection::clear(state),
        HostRequest::Copy => clipboard::copy(state),
        HostRequest::Cut => clipboard::cut(state),
        HostRequest::Paste => operations::paste(state),
        HostRequest::Trash => operations::trash(state),
        HostRequest::DeletePermanently => operations::delete_permanently(state),
        HostRequest::ConfirmDeletePermanently => operations::confirm_delete_permanently(state),
        HostRequest::ConfirmDeleteWithoutTrash => operations::confirm_delete_without_trash(state),
        HostRequest::NewFolder => operations::new_folder(state),
        HostRequest::CreateFolder { name } => operations::create_folder(state, &name),
        HostRequest::NewFile(kind) => operations::new_file(state, kind),
        HostRequest::CreateFile { name } => operations::create_file(state, &name),
        HostRequest::Rename => operations::rename_request(state),
        HostRequest::SubmitRename { name } => operations::submit_rename(state, &name),
        HostRequest::CancelOperation => {
            operations::cancel(state);
            Vec::new()
        }
        HostRequest::ConfirmOpenUri => opener::confirm_pending_uri(state),
        HostRequest::ConfirmOpenWith => opener::confirm_pending_open_with(state),
        HostRequest::OpenSettingsFolder => {
            let directory = state
                .config_dir
                .settings_file
                .parent()
                .map(std::path::Path::to_path_buf);
            match directory {
                Some(directory) => vec![Command::OpenPluginDirectory { directory }],
                None => Vec::new(),
            }
        }
        HostRequest::GrantPermission { plugin, permission } => {
            let mut commands = match plugin_host::Permission::parse(&permission) {
                Some(permission) => crate::grants::grant_from_panel(state, &plugin, permission),
                None => Vec::new(),
            };
            commands.extend(apply_host_update(state, HostUpdate::DialogClosed));
            commands
        }
        HostRequest::RetryPlugin(plugin) => diagnostics::retry_plugin(state, &plugin),
        HostRequest::UseDefaultExplorer => diagnostics::use_default_explorer(state),
        HostRequest::OpenDiagnostics => diagnostics::open(state),
        HostRequest::ClearDiagnostics => diagnostics::clear(state),
        HostRequest::OpenPluginDirectory => opener::open_plugin_directory(state),
    }
}

/// Feeds one host update back through the reducer, so the frame and
/// `AppState` never diverge (Requirement 4.7).
pub(crate) fn apply_host_update(state: &mut AppState, update: HostUpdate) -> Vec<Command> {
    let effects = view_host::reduce(&mut state.frame, FrameMessage::Host(update));
    apply_effects(state, effects)
}

/// Handles every `LocationEvent` one Location_API call returned.
///
/// Public so the headless suite can feed the dispatcher events a plugin would
/// otherwise have to produce (Requirements 21.1, 21.3).
pub fn handle_location_events(
    state: &mut AppState,
    events: Vec<plugin_host::LocationEvent>,
) -> Vec<Command> {
    views::handle_location_events(state, events)
}

/// Delivers one action from the view on screen to the Plugin_Host
/// (Requirement 12.2).
pub fn deliver_action(state: &mut AppState, action: view_model::action::Action) -> Vec<Command> {
    views::deliver(state, action)
}

/// Moves to `target` from another module of the Shell, with a `New` history
/// entry. The assistant's file links use it.
pub(crate) fn navigate_to(state: &mut AppState, target: VfsPath) -> Vec<Command> {
    navigation::go(state, target, view_host::NavKind::New)
}

/// Folds a frame message through the reducer, for the harness and the pure
/// reducer tests.
#[must_use]
pub fn reduce_frame(state: &mut AppState, message: FrameMessage) -> Vec<Effect> {
    view_host::reduce(&mut state.frame, message)
}
