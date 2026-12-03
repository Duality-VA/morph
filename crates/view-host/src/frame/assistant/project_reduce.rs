//! The reducer for the Plugin_Landing and the Project_Screen.
//!
//! Every transition of the design's Panel state diagram lives here. The Panel
//! only records what the person asked and emits a [`PanelEffect`]; the Shell
//! runs the same code a model call runs and answers with `ProjectOpened`,
//! `ProjectChanged` or `ProjectRefused`.

use std::collections::BTreeSet;

use view_model::assistant::Mode;
use view_model::project::{
    PermissionState, ProjectHeader, ProjectStatus, STARTER_PROMPTS, Starter, fork_id,
};

use crate::frame::assistant::message::ProjectMessage;
use crate::frame::assistant::reduce::{PanelEffect, send};
use crate::frame::assistant::state::{LandingDialog, PanelFocus, PanelScreen, ProjectConfirm};
use crate::frame::dialog::{Dialog, DialogRequest};
use crate::frame::state::FrameState;

/// Which header controls are enabled (Requirements 15.4 and 15.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProjectControls {
    /// `Save`.
    pub save: bool,
    /// `Revert`.
    pub revert: bool,
    /// `Close project`.
    pub close: bool,
    /// `Discard draft`, offered for a project that was never saved.
    pub discard: bool,
}

impl ProjectControls {
    /// The controls for `header` while a Turn does or does not run.
    #[must_use]
    pub fn of(header: &ProjectHeader, turn_running: bool) -> Self {
        let idle = !turn_running;
        Self {
            save: idle && header.status != ProjectStatus::Saved,
            revert: idle && header.ever_saved && header.status == ProjectStatus::UnsavedChanges,
            close: idle,
            discard: idle && !header.ever_saved,
        }
    }
}

/// The screen a person returns to when a sub-screen closes.
pub(crate) fn rest_screen(state: &FrameState) -> PanelScreen {
    let chat = &state.assistant.chat;
    if chat.mode() != Mode::Plugin {
        return PanelScreen::Chat;
    }
    if state.assistant.project.is_some() {
        PanelScreen::Project
    } else if chat.conversation.messages.is_empty() && chat.conversation.timeline.is_empty() {
        PanelScreen::PluginLanding
    } else {
        PanelScreen::Chat
    }
}

/// Whether `id` is a plugin id (plugin.md §5.2): `[a-z0-9-]`, 1 to 64
/// characters, no leading or trailing `-`.
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && !id.starts_with('-')
        && !id.ends_with('-')
        && id
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
}

/// Shows the Project_Screen for `header`.
fn show_project(state: &mut FrameState, header: ProjectHeader) {
    let panel = &mut state.assistant;
    panel.project = Some(header);
    panel.popover = None;
    panel.landing.dialog = None;
    panel.landing.error = None;
    panel.project_confirm = None;
    if matches!(
        panel.screen,
        PanelScreen::PluginLanding | PanelScreen::Chat | PanelScreen::Project
    ) {
        panel.screen = PanelScreen::Project;
    } else {
        panel.return_screen = PanelScreen::Project;
    }
}

/// Leaves the Project_Screen for a fresh landing.
fn show_landing(state: &mut FrameState) {
    let panel = &mut state.assistant;
    panel.project = None;
    panel.project_confirm = None;
    panel.project_diagnostics.clear();
    panel.diagnostics_open = false;
    if panel.chat.conversation.project.is_some() {
        panel.chat.new_conversation(Mode::Plugin, 0);
    }
    let rest = rest_screen(state);
    let panel = &mut state.assistant;
    if panel.screen == PanelScreen::Project {
        panel.screen = rest;
    } else if panel.return_screen == PanelScreen::Project {
        panel.return_screen = rest;
    }
}

/// Applies one project message.
pub(crate) fn reduce(state: &mut FrameState, message: ProjectMessage) -> Vec<PanelEffect> {
    match message {
        ProjectMessage::EventPressed(position) => {
            toggle_event(state, position);
            Vec::new()
        }
        ProjectMessage::NewPlugin => {
            state.assistant.landing.error = None;
            state.assistant.landing.dialog = Some(LandingDialog::NewPlugin {
                name: String::new(),
                starter: Starter::Table,
            });
            Vec::new()
        }
        ProjectMessage::NewNameEdited(value) => {
            if let Some(LandingDialog::NewPlugin { name, .. }) =
                state.assistant.landing.dialog.as_mut()
            {
                *name = value;
            }
            Vec::new()
        }
        ProjectMessage::StarterChosen(choice) => {
            if let Some(LandingDialog::NewPlugin { starter, .. }) =
                state.assistant.landing.dialog.as_mut()
            {
                *starter = choice;
            }
            Vec::new()
        }
        ProjectMessage::ConfirmNew => {
            let Some(LandingDialog::NewPlugin { name, starter }) =
                state.assistant.landing.dialog.clone()
            else {
                return Vec::new();
            };
            let name = name.trim().to_owned();
            if name.is_empty() {
                return Vec::new();
            }
            state.assistant.landing.dialog = None;
            vec![PanelEffect::CreateProject { name, starter }]
        }
        ProjectMessage::StarterPrompt(index) => starter_prompt(state, index),
        ProjectMessage::Open(id) => {
            if !state.assistant.landing.rows.iter().any(|row| row.id == id) {
                return Vec::new();
            }
            state.assistant.landing.error = None;
            vec![PanelEffect::OpenProject(id)]
        }
        ProjectMessage::Fork(source) => {
            let panel = &mut state.assistant;
            let taken: BTreeSet<String> = panel
                .landing
                .rows
                .iter()
                .map(|row| row.id.clone())
                .collect();
            panel.landing.error = None;
            panel.landing.dialog = Some(LandingDialog::Fork {
                new_id: fork_id(&source, &taken),
                source,
            });
            Vec::new()
        }
        ProjectMessage::ForkIdEdited(value) => {
            if let Some(LandingDialog::Fork { new_id, .. }) =
                state.assistant.landing.dialog.as_mut()
            {
                *new_id = value;
                state.assistant.landing.error = None;
            }
            Vec::new()
        }
        ProjectMessage::ConfirmFork => confirm_fork(state),
        ProjectMessage::Delete(id) => {
            let Some(row) = state.assistant.landing.rows.iter().find(|row| row.id == id) else {
                return Vec::new();
            };
            let name = row.name.clone();
            state.assistant.landing.error = None;
            state.assistant.landing.dialog = Some(LandingDialog::Delete { id, name });
            Vec::new()
        }
        ProjectMessage::ConfirmDelete => {
            let Some(LandingDialog::Delete { id, .. }) =
                state.assistant.landing.dialog.clone()
            else {
                return Vec::new();
            };
            state.assistant.landing.dialog = None;
            vec![PanelEffect::DeletePlugin(id)]
        }
        ProjectMessage::CancelDialog => {
            state.assistant.landing.dialog = None;
            state.assistant.landing.error = None;
            state.assistant.project_confirm = None;
            Vec::new()
        }
        ProjectMessage::Save => match controls(state) {
            Some(controls) if controls.save => vec![PanelEffect::SaveProject],
            _ => Vec::new(),
        },
        ProjectMessage::Revert => {
            if controls(state).is_some_and(|controls| controls.revert) {
                state.assistant.project_confirm = Some(ProjectConfirm::Revert);
            }
            Vec::new()
        }
        ProjectMessage::ConfirmRevert => {
            let allowed = controls(state).is_some_and(|controls| controls.revert);
            if allowed && state.assistant.project_confirm == Some(ProjectConfirm::Revert) {
                state.assistant.project_confirm = None;
                return vec![PanelEffect::RevertProject];
            }
            Vec::new()
        }
        ProjectMessage::Close => {
            if !controls(state).is_some_and(|controls| controls.close) {
                return Vec::new();
            }
            let mut effects = Vec::new();
            if !state.assistant.chat.conversation.messages.is_empty() {
                effects.push(PanelEffect::SaveConversation);
            }
            effects.push(PanelEffect::CloseProject);
            show_landing(state);
            effects
        }
        ProjectMessage::Discard => {
            if controls(state).is_some_and(|controls| controls.discard) {
                state.assistant.project_confirm = Some(ProjectConfirm::Discard);
            }
            Vec::new()
        }
        ProjectMessage::ConfirmDiscard => {
            let allowed = controls(state).is_some_and(|controls| controls.discard);
            if allowed && state.assistant.project_confirm == Some(ProjectConfirm::Discard) {
                state.assistant.project_confirm = None;
                return vec![PanelEffect::DiscardProject];
            }
            Vec::new()
        }
        ProjectMessage::Grant { plugin, permission } => {
            // The grant waits for the dialog's own Grant button.
            let description = permission_row(state, &plugin, &permission)
                .filter(|row| row.state != PermissionState::Granted)
                .map(|row| row.description.clone());
            if let Some(description) = description {
                state.popover = None;
                state.dialog = Some(Dialog::from_request(DialogRequest::GrantPermission {
                    plugin,
                    permission,
                    description,
                }));
            }
            Vec::new()
        }
        ProjectMessage::Revoke { plugin, permission } => {
            let granted = permission_row(state, &plugin, &permission)
                .is_some_and(|row| row.state == PermissionState::Granted);
            if granted {
                vec![PanelEffect::RevokePermission { plugin, permission }]
            } else {
                Vec::new()
            }
        }
        ProjectMessage::ShowDiagnostics => {
            if state.assistant.project.is_some() {
                state.assistant.diagnostics_open = !state.assistant.diagnostics_open;
            }
            Vec::new()
        }
        ProjectMessage::PluginRowsChanged(mut rows) => {
            rows.sort_by(|left, right| {
                left.name
                    .to_lowercase()
                    .cmp(&right.name.to_lowercase())
                    .then_with(|| left.id.cmp(&right.id))
            });
            state.assistant.landing.rows = rows;
            Vec::new()
        }
        ProjectMessage::ProjectChanged(Some(header)) => {
            if state.assistant.chat.mode() == Mode::Plugin {
                show_project(state, header);
            }
            Vec::new()
        }
        ProjectMessage::ProjectChanged(None) => {
            show_landing(state);
            Vec::new()
        }
        ProjectMessage::ProjectOpened(header) => {
            state.assistant.chat.conversation.mode = Mode::Plugin;
            show_project(state, header);
            Vec::new()
        }
        ProjectMessage::ProjectRefused(message) => {
            state.assistant.landing.error = Some(message);
            state.assistant.project_confirm = None;
            Vec::new()
        }
        ProjectMessage::DiagnosticsChanged(lines) => {
            state.assistant.project_diagnostics = lines;
            Vec::new()
        }
    }
}

/// One Permission line of one landing row.
fn permission_row<'a>(
    state: &'a FrameState,
    plugin: &str,
    permission: &str,
) -> Option<&'a view_model::project::PermissionRow> {
    state
        .assistant
        .landing
        .rows
        .iter()
        .find(|row| row.id == plugin)?
        .permissions
        .iter()
        .find(|row| row.permission == permission)
}

/// The header controls for the open project and the current Turn state.
fn controls(state: &FrameState) -> Option<ProjectControls> {
    state
        .assistant
        .project
        .as_ref()
        .map(|header| ProjectControls::of(header, state.assistant.chat.running))
}

fn toggle_event(state: &mut FrameState, position: usize) {
    use view_model::assistant::TimelineItem;
    let has_diff = matches!(
        state.assistant.chat.conversation.timeline.get(position),
        Some(TimelineItem::Project(event)) if event.diff.is_some()
    );
    if has_diff {
        let expanded = &mut state.assistant.chat.expanded_events;
        if !expanded.remove(&position) {
            expanded.insert(position);
        }
    }
}

fn confirm_fork(state: &mut FrameState) -> Vec<PanelEffect> {
    let Some(LandingDialog::Fork { source, new_id }) = state.assistant.landing.dialog.clone()
    else {
        return Vec::new();
    };
    let new_id = new_id.trim().to_owned();
    if !valid_id(&new_id) {
        state.assistant.landing.error = Some(
            "An id uses a to z, 0 to 9 and -, up to 64 characters, and does not start or end with -."
                .to_owned(),
        );
        return Vec::new();
    }
    if state
        .assistant
        .landing
        .rows
        .iter()
        .any(|row| row.id == new_id)
    {
        state.assistant.landing.error = Some(format!("{new_id} already exists."));
        return Vec::new();
    }
    state.assistant.landing.dialog = None;
    vec![PanelEffect::ForkProject { source, new_id }]
}

/// Starts a new Plugin-mode Conversation with a Starter_Prompt as its first
/// Message (Requirement 14.2). Without an Active_Connection the Chat screen
/// shows the Empty_State and the prompt waits in the composer.
fn starter_prompt(state: &mut FrameState, index: usize) -> Vec<PanelEffect> {
    let Some(prompt) = STARTER_PROMPTS.get(index) else {
        return Vec::new();
    };
    if state.assistant.chat.running {
        return Vec::new();
    }
    let mut effects = Vec::new();
    if !state.assistant.chat.conversation.messages.is_empty() {
        effects.push(PanelEffect::SaveConversation);
    }
    let panel = &mut state.assistant;
    panel.chat.new_conversation(Mode::Plugin, 0);
    panel.composer = (*prompt).to_owned();
    panel.composer_editor.set_text(prompt);
    panel.landing.dialog = None;
    panel.landing.error = None;
    panel.screen = PanelScreen::Chat;
    panel.focus = PanelFocus::Composer;
    effects.extend(send(state));
    effects
}
