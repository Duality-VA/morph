//! The Shell's Plugin_Project state, its files and its project record.
//!
//! The Draft belongs to a project, not to one Turn. This module owns the
//! per-window [`ProjectState`], the confined Draft IO, the Project_Store and
//! the Save/Revert paths. Everything that touches the disk runs on the
//! Async_Runtime; the Update_Function only holds plain data.

pub mod draft_io;
pub mod events;
pub mod hash;
pub mod manifest;
pub mod reload;
pub mod save;
pub mod starters;
pub mod store;
pub mod tools;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use ai_host::ProjectSession;
use engine_core::{ProviderId, Vfs, VfsPath};
use view_model::assistant::StepId;
use view_model::project::ProjectStatus;

use crate::config::ConfigDir;

/// The Shell's Plugin_Project state for one window.
#[derive(Debug)]
pub struct ProjectState {
    /// drafts_root, user_plugins and the open project.
    pub session: ProjectSession,
    /// The project records read at start, keyed by plugin id.
    pub records: BTreeMap<String, ProjectRecord>,
    /// The open project's status.
    pub status: Option<ProjectStatus>,
    /// Bumped on every Draft write; a reload result names its revision.
    pub revision: u64,
    /// Edit_Reports waiting for a reload of at least their revision.
    pub waiting: Vec<WaitingReport>,
    /// The Draft's files with their sizes, as the Turn context reports them.
    pub files: Vec<(String, u64)>,
    /// The view the Location showed before the project opened.
    pub previous_view: Option<plugin_host::ViewAddress>,
    /// Preview jobs the Shell started and the replies they answer.
    pub previews: BTreeMap<plugin_host::preview::PreviewTicket, PendingPreview>,
    /// When the last Draft_Reload started.
    pub reload_started: Option<std::time::Instant>,
    /// The content hash of the Draft's files after the newest write.
    pub draft_hash: Option<String>,
    /// The open project's display name, from its manifest.
    pub name: Option<String>,
    /// The newest reload's Structured_Diagnostics, one line each.
    pub diagnostics: Vec<String>,
    /// How many of them are errors; the project header shows the count.
    pub errors: usize,
    /// The Save card a header Save asked, with the token its approval commits.
    pub panel_commit: Option<(view_model::assistant::DecisionId, ai_host::WriteToken)>,
    /// What the Panel was last told, so it hears only about changes.
    pub last_sync: Option<PanelSync>,
    /// The Permissions the open Draft declares.
    pub declared_permissions: BTreeSet<plugin_host::Permission>,
    /// The Permissions the user denied for the open Draft.
    pub denied_permissions: BTreeSet<plugin_host::Permission>,
    /// The open draft Permission cards, by card id.
    pub permission_cards:
        BTreeMap<view_model::assistant::DecisionId, (String, plugin_host::Permission)>,
}

/// The project data the Panel last received.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelSync {
    /// The plugin list.
    pub rows: Vec<view_model::project::PluginRow>,
    /// The open project's header.
    pub header: Option<view_model::project::ProjectHeader>,
    /// The diagnostic lines.
    pub diagnostics: Vec<String>,
}

/// One preview job whose reply waits on `PreviewDone`.
#[derive(Debug)]
pub struct PendingPreview {
    /// The plugin the job belongs to.
    pub plugin: String,
    /// What the job is for.
    pub kind: PendingKind,
    /// The reply the Turn waits on, except for an Edit_Report, which answers
    /// the waiting reports instead.
    pub reply: Option<tokio::sync::oneshot::Sender<ai_host::ProjectOutcome>>,
}

/// Why a preview job ran.
#[derive(Debug)]
pub enum PendingKind {
    /// An Edit_Report waiting for the reload.
    Edit {
        /// The reload revision.
        revision: u64,
    },
    /// A Save validating the draft before its card.
    Save {
        /// What the card lists.
        summary: Box<ai_host::WriteSummary>,
        /// The token an approval carries.
        token: ai_host::WriteToken,
    },
    /// `validate_plugin`.
    Validate,
    /// `preview_render`.
    Render,
    /// `test_scraper`.
    Scrape,
}

impl ProjectState {
    /// The state for one window, with the configured Draft and plugin folders.
    #[must_use]
    pub fn new(config: &ConfigDir) -> Self {
        Self {
            session: ProjectSession {
                drafts_root: vfs_path(&config.plugin_drafts()),
                user_plugins: vfs_path(&config.user_plugins),
                open: None,
            },
            records: BTreeMap::new(),
            status: None,
            revision: 0,
            waiting: Vec::new(),
            previous_view: None,
            files: Vec::new(),
            previews: BTreeMap::new(),
            reload_started: None,
            draft_hash: None,
            name: None,
            diagnostics: Vec::new(),
            errors: 0,
            panel_commit: None,
            last_sync: None,
            declared_permissions: BTreeSet::new(),
            denied_permissions: BTreeSet::new(),
            permission_cards: BTreeMap::new(),
        }
    }
}

impl Default for ProjectState {
    fn default() -> Self {
        Self {
            session: ProjectSession {
                drafts_root: vfs_path(&std::env::temp_dir().join("morph-plugin-drafts")),
                user_plugins: vfs_path(&std::env::temp_dir().join("morph-plugins")),
                open: None,
            },
            records: BTreeMap::new(),
            status: None,
            revision: 0,
            waiting: Vec::new(),
            previous_view: None,
            files: Vec::new(),
            previews: BTreeMap::new(),
            reload_started: None,
            draft_hash: None,
            name: None,
            diagnostics: Vec::new(),
            errors: 0,
            panel_commit: None,
            last_sync: None,
            declared_permissions: BTreeSet::new(),
            denied_permissions: BTreeSet::new(),
            permission_cards: BTreeMap::new(),
        }
    }
}

/// One Edit_Report waiting for the reload of its revision.
#[derive(Debug)]
pub struct WaitingReport {
    /// The Step whose result carries the report.
    pub step: StepId,
    /// The Draft revision the edit produced.
    pub revision: u64,
    /// The change line, such as `patched views/table.lua: 1 edit`.
    pub change: String,
    /// The prepared Draft this edit produced, for the preview.
    pub prepared: plugin_host::PreparedPlugin,
    /// The reply the bridge waits on.
    pub reply: tokio::sync::oneshot::Sender<ai_host::ProjectOutcome>,
}

/// What a Panel project action produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectUiOutcome {
    /// A project is opening or opened.
    Opened(view_model::project::ProjectHeader),
    /// The project closed.
    Closed,
    /// The action was refused before any IO.
    Refused(String),
    /// The action is running; a later message reports the result.
    Pending,
}

/// Opens one plugin from the landing.
pub fn open_from_panel(
    state: &mut crate::state::AppState,
    id: &str,
) -> (Vec<crate::command::Command>, ProjectUiOutcome) {
    let Some(id) = ai_host::tools::project::paths::PluginIdArg::new(id).ok() else {
        return (
            Vec::new(),
            ProjectUiOutcome::Refused("invalid plugin id".to_owned()),
        );
    };
    if state
        .plugin
        .as_ref()
        .and_then(|runtime| {
            runtime
                .plugins()
                .into_iter()
                .find(|info| info.id.as_str() == id.as_str())
        })
        .is_some_and(|info| info.source == plugin_host::PluginSource::Bundled)
    {
        return (
            Vec::new(),
            ProjectUiOutcome::Refused(format!(
                "{} is bundled and read-only. Use fork_plugin to edit a copy.",
                id
            )),
        );
    }
    let source = id.as_str().to_owned();
    match crate::assistant::update::panel_request(
        state,
        ai_host::ProjectRequest::Open(ai_host::tools::project::args::OpenPluginArgs {
            id: id.clone(),
        }),
        Some(&source),
    ) {
        Ok(commands) => (commands, ProjectUiOutcome::Pending),
        Err(error) => (Vec::new(), ProjectUiOutcome::Refused(error)),
    }
}

/// Forks one plugin from the landing.
pub fn fork_from_panel(
    state: &mut crate::state::AppState,
    source: &str,
    new_id: &str,
) -> (Vec<crate::command::Command>, ProjectUiOutcome) {
    let (Ok(source), Ok(new_id)) = (
        ai_host::tools::project::paths::PluginIdArg::new(source),
        ai_host::tools::project::paths::PluginIdArg::new(new_id),
    ) else {
        return (
            Vec::new(),
            ProjectUiOutcome::Refused("invalid plugin id".to_owned()),
        );
    };
    match crate::assistant::update::panel_request(
        state,
        ai_host::ProjectRequest::Fork(ai_host::tools::project::args::ForkPluginArgs {
            source: source.clone(),
            new_id,
        }),
        Some(source.as_str()),
    ) {
        Ok(commands) => (commands, ProjectUiOutcome::Pending),
        Err(error) => (Vec::new(), ProjectUiOutcome::Refused(error)),
    }
}

/// Creates one plugin from the landing.
pub fn create_from_panel(
    state: &mut crate::state::AppState,
    name: &str,
    starter: view_model::project::Starter,
) -> (Vec<crate::command::Command>, ProjectUiOutcome) {
    let taken = taken_ids(state);
    let id = view_model::project::derive_id(name, &taken);
    let Ok(plugin) = ai_host::tools::project::paths::PluginIdArg::new(&id) else {
        return (
            Vec::new(),
            ProjectUiOutcome::Refused("invalid plugin id".to_owned()),
        );
    };
    let starter = match starter {
        view_model::project::Starter::Table => ai_host::tools::project::args::StarterArg::Table,
        view_model::project::Starter::Tree => ai_host::tools::project::args::StarterArg::Tree,
        view_model::project::Starter::Grid => ai_host::tools::project::args::StarterArg::Grid,
        view_model::project::Starter::Cards => ai_host::tools::project::args::StarterArg::Cards,
        view_model::project::Starter::Blank => ai_host::tools::project::args::StarterArg::Blank,
        view_model::project::Starter::Projects => {
            ai_host::tools::project::args::StarterArg::Projects
        }
    };
    match crate::assistant::update::panel_request(
        state,
        ai_host::ProjectRequest::Create(ai_host::tools::project::args::CreatePluginArgs {
            id: plugin,
            name: name.to_owned(),
            starter,
        }),
        None,
    ) {
        Ok(commands) => (commands, ProjectUiOutcome::Pending),
        Err(error) => (Vec::new(), ProjectUiOutcome::Refused(error)),
    }
}

/// Saves the open draft from the project header.
pub fn save_from_button(
    state: &mut crate::state::AppState,
) -> (Vec<crate::command::Command>, ProjectUiOutcome) {
    match crate::assistant::update::panel_request(state, ai_host::ProjectRequest::SaveSummary, None)
    {
        Ok(commands) => (commands, ProjectUiOutcome::Pending),
        Err(error) => (Vec::new(), ProjectUiOutcome::Refused(error)),
    }
}

/// Reverts the open draft from the project header.
pub fn revert_from_panel(
    state: &mut crate::state::AppState,
) -> (Vec<crate::command::Command>, ProjectUiOutcome) {
    if state
        .assistant
        .project
        .records
        .get(
            state
                .assistant
                .project
                .session
                .open
                .as_ref()
                .map_or("", |open| open.plugin.as_str()),
        )
        .is_none_or(|record| record.saved_hash.is_none())
    {
        return (
            Vec::new(),
            ProjectUiOutcome::Refused("the project was never saved".to_owned()),
        );
    }
    (
        vec![crate::command::Command::AssistantRevert {
            session: state.assistant.project.session.clone(),
        }],
        ProjectUiOutcome::Pending,
    )
}

/// Discards the open draft from the project header.
pub fn discard_from_panel(
    state: &mut crate::state::AppState,
) -> (Vec<crate::command::Command>, ProjectUiOutcome) {
    match crate::assistant::update::panel_request(state, ai_host::ProjectRequest::Discard, None) {
        Ok(commands) => (commands, ProjectUiOutcome::Pending),
        Err(error) => (Vec::new(), ProjectUiOutcome::Refused(error)),
    }
}

/// Opens one draft Permission card per declared and not-yet-granted
/// Permission (Requirement 47.3, DD-29).
pub fn open_draft_permission_cards(
    state: &mut crate::state::AppState,
) -> Vec<crate::command::Command> {
    let Some(open) = state.assistant.project.session.open.as_ref() else {
        return Vec::new();
    };
    let Some(id) = plugin_host::manifest::PluginId::parse(open.plugin.as_str()) else {
        return Vec::new();
    };
    let plugin = id.as_str().to_owned();
    let declared = state.assistant.project.declared_permissions.clone();
    let mut commands = Vec::new();
    for permission in declared {
        if state.grants.get(&id, permission).is_some()
            || state
                .assistant
                .project
                .denied_permissions
                .contains(&permission)
            || state.assistant.project.permission_cards.values().any(
                |(card_plugin, card_permission)| {
                    card_plugin == &plugin && card_permission == &permission
                },
            )
        {
            continue;
        }
        let card = draft_permission_card(&plugin, permission);
        state
            .assistant
            .project
            .permission_cards
            .insert(card.id, (plugin.clone(), permission));
        commands.extend(crate::assistant::update::panel_message(
            state,
            view_host::frame::assistant::PanelMessage::TurnApproval(card),
        ));
    }
    commands
}

/// The draft permission Approval_Card (Requirement 47.3).
fn draft_permission_card(
    plugin: &str,
    permission: plugin_host::Permission,
) -> view_model::assistant::ApprovalCard {
    view_model::assistant::ApprovalCard {
        id: ai_host::permission::fresh_decision_id(),
        title: format!("Allow draft {plugin} to {}", permission.description()),
        rows: vec![view_model::assistant::ApprovalRow {
            description: format!("permission {}", permission.name()),
            verb: Some("Allow".to_owned()),
            subject: Some(permission.name().to_owned()),
            ..Default::default()
        }],
        decision: None,
        outcomes: Vec::new(),
    }
}

/// Records the grant a draft Permission card approves (Requirement 47.3).
pub fn approve_draft_permission(
    state: &mut crate::state::AppState,
    card: view_model::assistant::DecisionId,
) -> Vec<crate::command::Command> {
    let Some((plugin, permission)) = state.assistant.project.permission_cards.remove(&card) else {
        return Vec::new();
    };
    crate::grants::grant_from_panel(state, &plugin, permission)
}

/// Keeps a denied draft Permission quiet until the Draft's list changes
/// (Requirement 47.4).
pub fn deny_draft_permission(
    state: &mut crate::state::AppState,
    card: view_model::assistant::DecisionId,
) -> Vec<crate::command::Command> {
    let Some((_plugin, permission)) = state.assistant.project.permission_cards.remove(&card) else {
        return Vec::new();
    };
    state
        .assistant
        .project
        .denied_permissions
        .insert(permission);
    Vec::new()
}

/// Closes the open project, keeping its Draft on disk.
pub fn close_project(state: &mut crate::state::AppState) -> Vec<crate::command::Command> {
    let Some(open) = state.assistant.project.session.open.take() else {
        return Vec::new();
    };
    state.assistant.project.name = None;
    state.assistant.project.diagnostics.clear();
    state.assistant.project.errors = 0;
    state.assistant.project.declared_permissions.clear();
    state.assistant.project.denied_permissions.clear();
    state.assistant.project.permission_cards.clear();
    if let Some(plugin) = plugin_id_of(state, open.plugin.as_str())
        && let Some(runtime) = state.plugin.as_mut()
    {
        let _ = runtime.unload_draft(&plugin);
    }
    if let Some(previous) = state.assistant.project.previous_view.take()
        && let Some(runtime) = state.plugin.as_mut()
        && let Ok(events) = runtime.choose_view(&previous)
    {
        return crate::update::views::handle_location_events(state, events);
    }
    state.assistant.project.status = None;
    Vec::new()
}

fn plugin_id_of(state: &crate::state::AppState, id: &str) -> Option<plugin_host::PluginId> {
    state.plugin.as_ref().and_then(|runtime| {
        runtime
            .plugins()
            .into_iter()
            .find(|info| info.id.as_str() == id)
            .map(|info| info.id)
    })
}

fn taken_ids(state: &crate::state::AppState) -> std::collections::BTreeSet<String> {
    let mut taken: std::collections::BTreeSet<String> =
        state.assistant.project.records.keys().cloned().collect();
    if let Some(runtime) = state.plugin.as_ref() {
        taken.extend(
            runtime
                .plugins()
                .into_iter()
                .map(|info| info.id.as_str().to_owned()),
        );
    }
    taken
}

/// Opens the Project_Conversation's project from History (Requirement 18.4).
pub fn history_open_project(
    state: &mut crate::state::AppState,
    conversation: &view_model::assistant::Conversation,
) -> (Vec<crate::command::Command>, ProjectUiOutcome) {
    let Some(project) = conversation.project.as_deref() else {
        return (
            Vec::new(),
            ProjectUiOutcome::Refused("not a project conversation".to_owned()),
        );
    };
    let known = state.assistant.project.records.contains_key(project)
        || state.plugin.as_ref().is_some_and(|runtime| {
            runtime
                .plugins()
                .iter()
                .any(|info| info.id.as_str() == project)
        });
    if !known {
        return (
            Vec::new(),
            ProjectUiOutcome::Refused(format!("{project} is no longer available")),
        );
    }
    open_from_panel(state, project)
}

/// The Project_Status of the open project: `Draft` before the first Save,
/// `Saved` while the Draft's hash equals the saved one, and `Unsaved changes`
/// otherwise (Requirement 15.3).
#[must_use]
pub fn status_of(state: &crate::state::AppState) -> view_model::project::ProjectStatus {
    use view_model::project::ProjectStatus;
    let Some(open) = state.assistant.project.session.open.as_ref() else {
        return ProjectStatus::Draft;
    };
    let saved = state
        .assistant
        .project
        .records
        .get(open.plugin.as_str())
        .and_then(|record| record.saved_hash.as_deref());
    match (saved, state.assistant.project.draft_hash.as_deref()) {
        (None, _) => ProjectStatus::Draft,
        (Some(saved), Some(draft)) if saved == draft => ProjectStatus::Saved,
        (Some(_), _) => ProjectStatus::UnsavedChanges,
    }
}

/// Tells the Panel what changed in the plugin list, the open project's header
/// and its diagnostics since the last call (Requirements 13.3 and 15.2).
///
/// The Shell owns this data; the Panel only displays it. Nothing is sent when
/// Plugin mode is not in use or nothing changed.
pub fn sync_panel(state: &mut crate::state::AppState) {
    use view_host::frame::assistant::{PanelMessage, ProjectMessage};
    let plugin_mode = state.frame.assistant.chat.mode() == view_model::assistant::Mode::Plugin;
    let open = state.assistant.project.session.open.is_some();
    if !plugin_mode && !open && state.assistant.project.last_sync.is_none() {
        return;
    }
    let snapshot = PanelSync {
        rows: if plugin_mode || open {
            landing_rows(state)
        } else {
            Vec::new()
        },
        header: project_header(state),
        diagnostics: state.assistant.project.diagnostics.clone(),
    };
    let previous = state.assistant.project.last_sync.clone();
    if previous.as_ref() == Some(&snapshot) {
        return;
    }
    let mut messages = Vec::new();
    if previous.as_ref().map(|sync| &sync.rows) != Some(&snapshot.rows) {
        messages.push(ProjectMessage::PluginRowsChanged(snapshot.rows.clone()));
    }
    if previous.as_ref().map(|sync| &sync.diagnostics) != Some(&snapshot.diagnostics) {
        messages.push(ProjectMessage::DiagnosticsChanged(
            snapshot.diagnostics.clone(),
        ));
    }
    if state.frame.assistant.project != snapshot.header {
        messages.push(ProjectMessage::ProjectChanged(snapshot.header.clone()));
    }
    state.assistant.project.last_sync = Some(snapshot);
    for message in messages {
        // These messages return no effect the Shell must run.
        let _ =
            view_host::frame::assistant::reduce(&mut state.frame, PanelMessage::Project(message));
    }
}

/// The Plugin_Landing rows, sorted by id (Requirement 13.3).
pub fn landing_rows(state: &crate::state::AppState) -> Vec<view_model::project::PluginRow> {
    let Some(runtime) = state.plugin.as_ref() else {
        return Vec::new();
    };
    let views = runtime.views();
    let mut rows: Vec<view_model::project::PluginRow> = runtime
        .plugins()
        .into_iter()
        .map(|info| {
            let titles: Vec<String> = views
                .iter()
                .filter(|view| view.address.plugin() == &info.id)
                .map(|view| view.title.clone())
                .collect();
            let has_draft = state
                .assistant
                .project
                .session
                .open
                .as_ref()
                .is_some_and(|open| open.plugin.as_str() == info.id.as_str())
                && state
                    .assistant
                    .project
                    .records
                    .contains_key(info.id.as_str());
            let permissions = info
                .manifest
                .permissions()
                .iter()
                .map(|permission| view_model::project::PermissionRow {
                    permission: permission.name().to_owned(),
                    description: permission.description().to_owned(),
                    state: if state.grants.get(&info.id, *permission).is_some() {
                        view_model::project::PermissionState::Granted
                    } else {
                        view_model::project::PermissionState::Pending
                    },
                })
                .collect();
            view_model::project::PluginRow {
                id: info.id.as_str().to_owned(),
                name: info.manifest.name().to_owned(),
                origin: origin_of(state, &info),
                load: load_of(&info.status),
                view_titles: titles,
                has_draft,
                permissions,
            }
        })
        .collect();
    rows.sort_by(|left, right| left.id.cmp(&right.id));
    rows
}

/// The open project's header, or `None` when no project is open (Requirement 15.2).
pub fn project_header(
    state: &crate::state::AppState,
) -> Option<view_model::project::ProjectHeader> {
    let open = state.assistant.project.session.open.as_ref()?;
    let record = state.assistant.project.records.get(open.plugin.as_str());
    let name = state
        .assistant
        .project
        .name
        .clone()
        .or_else(|| {
            state.plugin.as_ref().and_then(|runtime| {
                runtime
                    .plugins()
                    .into_iter()
                    .find(|info| info.id.as_str() == open.plugin.as_str())
                    .map(|info| info.manifest.name().to_owned())
            })
        })
        .unwrap_or_else(|| open.plugin.as_str().to_owned());
    Some(view_model::project::ProjectHeader {
        id: open.plugin.as_str().to_owned(),
        name,
        status: state
            .assistant
            .project
            .status
            .unwrap_or(view_model::project::ProjectStatus::Draft),
        errors: state.assistant.project.errors,
        ever_saved: record.is_some_and(|record| record.saved_hash.is_some()),
    })
}

fn origin_of(
    state: &crate::state::AppState,
    info: &plugin_host::PluginInfo,
) -> view_model::project::PluginOrigin {
    use plugin_host::PluginSource;
    use view_model::project::PluginOrigin;
    match info.source {
        PluginSource::Bundled => PluginOrigin::Bundled,
        PluginSource::User | PluginSource::Runtime => {
            if state
                .assistant
                .project
                .records
                .contains_key(info.id.as_str())
            {
                PluginOrigin::Generated
            } else {
                PluginOrigin::Yours
            }
        }
    }
}

fn load_of(status: &plugin_host::LoadStatus) -> view_model::project::PluginLoad {
    use plugin_host::LoadStatus;
    use view_model::project::PluginLoad;
    match status {
        LoadStatus::Loaded => PluginLoad::Loaded,
        LoadStatus::Loading => PluginLoad::Loading,
        LoadStatus::Failed { .. } | LoadStatus::Stopped => PluginLoad::Failed,
    }
}

fn vfs_path(path: &std::path::Path) -> VfsPath {
    VfsPath::new(ProviderId::new(crate::engine::PROVIDER_ID), path)
        .or_else(|_| {
            VfsPath::new(
                ProviderId::new(crate::engine::PROVIDER_ID),
                std::env::temp_dir(),
            )
        })
        .expect("the temporary directory is absolute")
}

/// The record type the store reads and writes.
pub use crate::assistant::project::store::ProjectRecord;

/// Keeps the `Arc` import meaningful for callers building Vfs handles.
#[allow(dead_code)]
pub type SharedVfs = Arc<dyn Vfs>;
