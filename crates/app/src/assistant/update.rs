//! The Shell's interception of assistant panel input and runtime events.
//!
//! Every other frame message is handed back to the existing frame reducer, so
//! `update/mod.rs` only has to ask this module first (Requirement 32.2).

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use ai_host::agent::{Platform, TurnContext, TurnEnd, TurnEvent};
use ai_host::{
    AssistantEvent, ChatStore, ConnectionSecret, DiagnosticDto, ProjectCall, ProjectOutcome,
    ProjectRequest, Redactor, ToolResult,
};
use view_host::frame::assistant::{
    self, KeyOutcome, PanelEffect, PanelMessage, PanelScreen, SetupState, TurnEnd as PanelTurnEnd,
};
use view_host::frame::notify::NotificationSpec;
use view_host::{Effect, FrameMessage, HostUpdate};
use view_model::assistant::{
    Connection, ConnectionId, ConversationId, ErrorAction, ErrorCard, Mode, TimelineItem, TurnId,
};
use view_model::tokens::Tone;

use crate::assistant::commands::{
    SecretDraft, connection_from_setup, provider_messages, tools_for,
};
use crate::assistant::settings;
use crate::command::Command;
use crate::message::Reply;
use crate::settings::Settings;
use crate::state::AppState;

/// The counter that makes identities unique within one process.
static IDS: AtomicU64 = AtomicU64::new(0);

/// Offers one frame message to the assistant panel.
///
/// `Ok` holds the Commands the panel asks for; `Err` returns the untouched
/// message for the frame reducer.
pub fn intercept(
    state: &mut AppState,
    message: FrameMessage,
) -> Result<Vec<Command>, Box<FrameMessage>> {
    match message {
        FrameMessage::Assistant(PanelMessage::SetupSecretInput(text)) => {
            // The key never enters `PanelState`: the Shell keeps it and the
            // panel receives only its length (Requirement 7.14).
            state.assistant.secret = Some(SecretDraft::new(text.clone()));
            let length = text.chars().count();
            let effects =
                assistant::reduce(&mut state.frame, PanelMessage::SetupKeyChanged { length });
            Ok(apply(state, effects))
        }
        FrameMessage::Assistant(message) => {
            let effects = assistant::reduce(&mut state.frame, message);
            Ok(apply(state, effects))
        }
        FrameMessage::Key {
            chord,
            repeat,
            captured,
        } => match assistant::key(&mut state.frame, chord, repeat, captured) {
            KeyOutcome::Handled(effects) => Ok(apply(state, effects)),
            KeyOutcome::Pass => Err(Box::new(FrameMessage::Key {
                chord,
                repeat,
                captured,
            })),
        },
        other => Err(Box::new(other)),
    }
}

fn apply(state: &mut AppState, effects: Vec<PanelEffect>) -> Vec<Command> {
    let mut widget_effects = Vec::new();
    let mut commands = Vec::new();
    for effect in effects {
        match effect {
            PanelEffect::Widget(effect) => widget_effects.push(effect),
            PanelEffect::PersistSettings => commands.extend(settings::persist(state)),
            PanelEffect::TestConnection { generation } => {
                commands.extend(test_connection(state, generation));
            }
            PanelEffect::SaveConnection { generation } => {
                commands.extend(save_connection(state, generation));
            }
            PanelEffect::SendTurn { .. } => commands.extend(start_turn(state)),
            PanelEffect::StopTurn => {
                // Stop denies a waiting card before it cancels the Turn, so the
                // decision is visible even when the Turn ends first
                // (Requirement 17.7).
                deny_open_cards(state);
                if let (Some(handle), Some(turn)) =
                    (state.assistant.handle.clone(), state.assistant.turn)
                {
                    commands.push(Command::AssistantStop { handle, turn });
                }
            }
            PanelEffect::SaveConversation => commands.extend(save_conversation(state)),
            PanelEffect::SetActiveConnection(id) => {
                state.frame.assistant.chat.active = Some(id);
                let previous = state.settings.assistant.clone();
                state.settings.assistant = settings::AssistantSettings::from_panel_keeping_grants(
                    &state.frame.assistant,
                    &previous,
                );
                commands.extend(crate::update::settings::store_if_changed(state));
            }
            PanelEffect::OpenUrl(url) => commands.push(Command::OpenUrl { url }),
            PanelEffect::OpenFile(path) => {
                if let Some(scope) = state.location.clone() {
                    commands.push(Command::AssistantFileLink { scope, path });
                }
            }
            PanelEffect::CardAction(action) => {
                commands.extend(card_action(state, action));
            }
            PanelEffect::CardDecision { id, decision } => {
                commands.extend(card_decision(state, id, decision));
            }
            PanelEffect::OpenProject(id) => {
                let (more, outcome) = crate::assistant::project::open_from_panel(state, &id);
                commands.extend(more);
                commands.extend(note_project_outcome(state, outcome));
            }
            PanelEffect::ForkProject { source, new_id } => {
                let (more, outcome) =
                    crate::assistant::project::fork_from_panel(state, &source, &new_id);
                commands.extend(more);
                commands.extend(note_project_outcome(state, outcome));
            }
            PanelEffect::CreateProject { name, starter } => {
                let (more, outcome) =
                    crate::assistant::project::create_from_panel(state, &name, starter);
                commands.extend(more);
                commands.extend(note_project_outcome(state, outcome));
            }
            PanelEffect::SaveProject => {
                let (more, outcome) = crate::assistant::project::save_from_button(state);
                commands.extend(more);
                commands.extend(note_project_outcome(state, outcome));
            }
            PanelEffect::RevertProject => {
                let (more, outcome) = crate::assistant::project::revert_from_panel(state);
                commands.extend(more);
                commands.extend(note_project_outcome(state, outcome));
            }
            PanelEffect::DiscardProject => {
                let (more, outcome) = crate::assistant::project::discard_from_panel(state);
                commands.extend(more);
                commands.extend(note_project_outcome(state, outcome));
            }
            PanelEffect::CloseProject => {
                commands.extend(crate::assistant::project::close_project(state));
            }
            PanelEffect::DeletePlugin(id) => {
                commands.extend(crate::assistant::project::delete_plugin(state, &id));
            }
            PanelEffect::RevokePermission { plugin, permission } => {
                if let Some(permission) = plugin_host::Permission::parse(&permission) {
                    commands.extend(crate::grants::revoke_from_panel(state, &plugin, permission));
                }
            }
            PanelEffect::RevokeGrant { capability, folder } => {
                commands.extend(revoke_grant(state, capability, &folder));
            }
            PanelEffect::LoadHistory => commands.push(Command::AssistantHistoryLoad {
                store: chat_store(state),
            }),
            PanelEffect::HistoryOpen(id) => {
                commands.extend(save_conversation(state));
                commands.push(Command::AssistantHistoryOpen {
                    store: chat_store(state),
                    id,
                });
            }
            PanelEffect::HistoryRename { id, title } => {
                commands.push(Command::AssistantHistoryRename {
                    store: chat_store(state),
                    id,
                    title,
                });
            }
            PanelEffect::HistoryDelete(id) => commands.push(Command::AssistantHistoryDelete {
                store: chat_store(state),
                id,
            }),
            PanelEffect::HistoryClearAll => commands.push(Command::AssistantHistoryClear {
                store: chat_store(state),
            }),
            PanelEffect::ConnectionSetActive(id) => {
                state.frame.assistant.chat.active = Some(id);
                state.settings.assistant =
                    settings::AssistantSettings::from_panel(&state.frame.assistant);
                commands.extend(crate::update::settings::store_if_changed(state));
            }
            PanelEffect::ConnectionEdit(id) => commands.extend(edit_connection(state, id)),
            PanelEffect::ConnectionRemove(id) => {
                commands.push(Command::AssistantRemoveConnection { id });
            }
            PanelEffect::SuccessAction(kind) => {
                commands.extend(success_action(state, &kind));
            }
            PanelEffect::LoadModels(id) => {
                if let Some(connection) = state
                    .frame
                    .assistant
                    .chat
                    .connections
                    .iter()
                    .find(|row| row.id == id)
                    .cloned()
                {
                    commands.push(Command::AssistantListModels { connection });
                }
            }
            PanelEffect::DeselectContextItem(key) => {
                commands.extend(crate::update::selection::deselect(state, &key));
            }
            PanelEffect::ConnectionModelChanged(_) => {
                // The panel already changed the model and the active
                // Connection; the next Turn uses them (Requirement 8.6).
                let previous = state.settings.assistant.clone();
                state.settings.assistant = settings::AssistantSettings::from_panel_keeping_grants(
                    &state.frame.assistant,
                    &previous,
                );
                commands.extend(crate::update::settings::store_if_changed(state));
            }
        }
    }
    if !widget_effects.is_empty() {
        commands.push(Command::RunFrameEffects(
            widget_effects
                .into_iter()
                .filter(|effect| !matches!(effect, Effect::Request(_)))
                .collect(),
        ));
    }
    if state.frame.assistant.setup.is_none() {
        // Setup ended: Cancel or a successful Save clears the typed key.
        state.assistant.secret = None;
        state.assistant.previous_secret = None;
        state.assistant.editing = None;
    }
    commands
}

/// Applies one panel message directly, for tests and the headless driver.
#[must_use]
pub fn panel_message(state: &mut AppState, message: PanelMessage) -> Vec<Command> {
    let effects = assistant::reduce(&mut state.frame, message);
    apply(state, effects)
}

/// The Chat_Store under the Data_Directory.
fn chat_store(state: &AppState) -> ChatStore {
    ChatStore::new(
        &state.config_dir.data_dir,
        Redactor::new(active_keys(state)),
    )
}

/// The saved keys the Redactor knows by value.
fn active_keys(state: &AppState) -> Vec<String> {
    // Keys live in the Key_Store, never in the Shell, so the Redactor's exact
    // pass has nothing to match here; the provider patterns still apply.
    let _ = state;
    Vec::new()
}

/// Handles one message from the tool bridge.
pub fn message(state: &mut AppState, message: crate::message::Msg) -> Vec<Command> {
    use crate::message::Msg;
    match message {
        Msg::AssistantToolRequest {
            turn,
            request,
            reply,
        } => {
            let Some(scope) = current_scope(state) else {
                return Vec::new();
            };
            if state.assistant.turn != Some(turn) {
                let _ = reply.send(ai_host::ToolResult {
                    id: request.id,
                    content: "the turn is no longer running".to_owned(),
                    is_error: true,
                    content_bytes: 0,
                    path: None,
                });
                return Vec::new();
            }
            vec![Command::AssistantToolRead {
                scope,
                show_hidden: state.filters.show_hidden,
                request,
                reply,
            }]
        }
        Msg::AssistantApprovalRequest { turn, card, reply } => {
            if state.assistant.turn != Some(turn) {
                let _ = reply.send(view_model::assistant::ApprovalDecision::Deny);
                return Vec::new();
            }
            state.assistant.cards.insert(card.id, reply);
            panel(state, PanelMessage::TurnApproval(card))
        }
        Msg::AssistantPlanRequest { plan, reply, .. } => {
            vec![Command::AssistantRunPlan { plan, reply }]
        }
        Msg::AssistantProjectCall { turn, call, reply } => {
            if state.assistant.turn != Some(turn) {
                let _ = reply.send(failed_outcome(call.step, "the turn is no longer running"));
                return Vec::new();
            }
            project_call(state, call, reply)
        }
        _ => Vec::new(),
    }
}

/// Answering one Approval_Card.
fn card_decision(
    state: &mut AppState,
    id: view_model::assistant::DecisionId,
    decision: view_model::assistant::ApprovalDecision,
) -> Vec<Command> {
    use view_model::assistant::ApprovalDecision;
    // A draft Permission card answers the 5.19 entry points and blocks no
    // Turn (DD-29).
    if state.assistant.project.permission_cards.contains_key(&id) {
        return match decision {
            ApprovalDecision::Deny => crate::assistant::project::deny_draft_permission(state, id),
            _ => crate::assistant::project::approve_draft_permission(state, id),
        };
    }
    // Approving a Save card grants every Permission line it listed as pending
    // (Requirement 47.3). The card's rows carry the names until task 5.26
    // draws the dedicated section.
    let save_permissions = state
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .rev()
        .find_map(|item| match item {
            view_model::assistant::TimelineItem::Approval(card) if card.id == id => {
                let plugin = card.title.strip_prefix("Save plugin ")?.to_owned();
                let permissions: Vec<plugin_host::Permission> = card
                    .rows
                    .iter()
                    .filter(|row| row.verb.as_deref() == Some("Allow"))
                    .filter_map(|row| row.subject.as_deref())
                    .filter_map(plugin_host::Permission::parse)
                    .collect();
                Some((plugin, permissions))
            }
            _ => None,
        });
    let mut permission_commands = Vec::new();
    if matches!(
        decision,
        ApprovalDecision::Approve
            | ApprovalDecision::ApproveForSession
            | ApprovalDecision::ApproveForFolder
    ) && let Some((plugin, permissions)) = save_permissions
        && !permissions.is_empty()
    {
        permission_commands = crate::grants::grant_many(state, &plugin, &permissions);
    }
    // A Save started from the project header has no Turn waiting: Approve
    // commits the Draft the card listed, and Deny writes nothing.
    if state
        .assistant
        .project
        .panel_commit
        .as_ref()
        .is_some_and(|(card, _)| *card == id)
    {
        let token = state
            .assistant
            .project
            .panel_commit
            .take()
            .map(|(_, token)| token);
        let mut commands = permission_commands;
        match (decision, token) {
            (ApprovalDecision::Deny, _) | (_, None) => {}
            (_, Some(token)) => match panel_request(state, ProjectRequest::Commit(token), None) {
                Ok(more) => commands.extend(more),
                Err(message) => commands.extend(panel(
                    state,
                    PanelMessage::Project(assistant::ProjectMessage::ProjectRefused(message)),
                )),
            },
        }
        return commands;
    }
    // The gate records a session or folder approval and reports it as a
    // Granted event, so the Grant names the capability and folder the card
    // actually covered rather than guessing from the current location.
    let mut commands = permission_commands;
    if let Some(reply) = state.assistant.cards.remove(&id) {
        let _ = reply.send(decision);
    }
    if decision != ApprovalDecision::Deny {
        commands.extend(crate::update::settings::store_if_changed(state));
    }
    commands
}

/// Keeps a Grant the gate reported for later Turns.
fn granted(state: &mut AppState, grant: ai_host::Grant) -> Vec<Command> {
    match grant.lifetime {
        ai_host::GrantLifetime::Session => {
            let held = state.assistant.session_grants.iter().any(|existing| {
                existing.capability == grant.capability && existing.folder == grant.folder
            });
            if !held {
                state.assistant.session_grants.push(grant);
            }
            Vec::new()
        }
        ai_host::GrantLifetime::Folder => {
            let row = settings::FolderGrantSetting::from_grant(grant.capability, &grant.folder);
            if state.settings.assistant.folder_grants.contains(&row) {
                return Vec::new();
            }
            state.settings.assistant.folder_grants.push(row);
            crate::update::settings::store_if_changed(state)
        }
    }
}

/// Revoking one Folder_Grant.
fn revoke_grant(
    state: &mut AppState,
    capability: view_model::assistant::Capability,
    folder: &str,
) -> Vec<Command> {
    state
        .assistant
        .session_grants
        .retain(|grant| !(grant.capability == capability && grant.folder.display() == folder));
    let before = state.settings.assistant.folder_grants.len();
    state.settings.assistant.folder_grants.retain(|row| {
        if row.capability != capability.id() {
            return true;
        }
        match row.grant() {
            Some(grant) => grant.folder.display() != folder,
            None => true,
        }
    });
    let mut commands = Vec::new();
    if state.settings.assistant.folder_grants.len() != before {
        commands.extend(crate::update::settings::store_if_changed(state));
    }
    commands.extend(refresh_grants(state));
    commands
}

/// Re-sends the Permissions and Privacy rows the Settings screen shows.
#[must_use]
pub fn refresh_grants(state: &mut AppState) -> Vec<Command> {
    let mut rows: Vec<view_host::frame::assistant::GrantRow> = Vec::new();
    for grant in &state.assistant.session_grants {
        rows.push(view_host::frame::assistant::GrantRow {
            capability: grant.capability,
            folder: grant.folder.display(),
            persisted: false,
        });
    }
    for row in &state.settings.assistant.folder_grants {
        if let Some(capability) = view_model::assistant::Capability::from_id(&row.capability) {
            let folder = row
                .grant()
                .map(|grant| grant.folder.display())
                .unwrap_or_else(|| "unavailable on this host".to_owned());
            rows.push(view_host::frame::assistant::GrantRow {
                capability,
                folder,
                persisted: true,
            });
        }
    }
    let records: Vec<view_host::frame::assistant::PrivacyRow> = state
        .assistant
        .privacy
        .records()
        .iter()
        .map(|record| view_host::frame::assistant::PrivacyRow {
            line: format!(
                "{} · {} bytes · {} · {}",
                record.path.clone().unwrap_or_default(),
                record.bytes,
                record.connection_label,
                record.conversation_title
            ),
            bytes: record.bytes,
            path: record.path.clone(),
            connection: record.connection_label.clone(),
            conversation: record.conversation_title.clone(),
        })
        .collect();
    let total = state.assistant.privacy.total_bytes();
    panel(state, PanelMessage::GrantsChanged(rows))
        .into_iter()
        .chain(panel(
            state,
            PanelMessage::PrivacyChanged {
                records,
                total_bytes: total,
            },
        ))
        .collect()
}

/// Editing one existing Connection.
fn edit_connection(state: &mut AppState, id: view_model::assistant::ConnectionId) -> Vec<Command> {
    let Some(connection) = state
        .frame
        .assistant
        .chat
        .connections
        .iter()
        .find(|connection| connection.id == id)
        .cloned()
    else {
        return Vec::new();
    };
    state.assistant.editing = Some(id);
    state.assistant.secret = None;
    state.frame.assistant.screen = PanelScreen::Setup;
    state.frame.assistant.setup = Some(SetupState::edit(&connection));
    Vec::new()
}

/// A success card's button (Requirement 24.9).
fn success_action(
    state: &mut AppState,
    kind: &view_model::assistant::SuccessActionKind,
) -> Vec<Command> {
    use view_model::assistant::SuccessActionKind;
    match kind {
        SuccessActionKind::SwitchView(text) => {
            let address = state
                .offered
                .iter()
                .find(|offered| offered.address.as_str() == text)
                .map(|offered| offered.address.clone());
            match address {
                Some(address) => crate::update::views::choose_address(state, &address),
                None => Vec::new(),
            }
        }
        SuccessActionKind::OpenFolder(text) => vec![Command::OpenUrl { url: text.clone() }],
    }
}

/// The Turn's immutable Scope_Folder, when a Location is open.
fn current_scope(state: &AppState) -> Option<engine_core::VfsPath> {
    state
        .assistant
        .context
        .as_ref()
        .map(|context| context.scope.clone())
        .or_else(|| state.location.clone())
}

/// Denies every card the running Turn is waiting on.
fn deny_open_cards(state: &mut AppState) {
    use view_model::assistant::ApprovalDecision;
    let mut ids: Vec<view_model::assistant::DecisionId> = Vec::new();
    for item in &mut state.frame.assistant.chat.conversation.timeline {
        if let TimelineItem::Approval(card) = item
            && card.is_open()
        {
            card.decision = Some(ApprovalDecision::Deny);
            ids.push(card.id);
        }
    }
    for id in ids {
        if let Some(reply) = state.assistant.cards.remove(&id) {
            let _ = reply.send(ApprovalDecision::Deny);
        }
    }
}

fn test_connection(state: &mut AppState, generation: u64) -> Vec<Command> {
    let Some(setup) = state.frame.assistant.setup.as_ref() else {
        return Vec::new();
    };
    let Some(provider) = setup.provider else {
        return Vec::new();
    };
    let id = state.assistant.editing.unwrap_or_else(mint_connection);
    let connection = Connection {
        id,
        label: setup.label.trim().to_owned(),
        provider,
        base_url: setup.base_url.trim().to_owned(),
        model_id: String::new(),
    };
    let secret = state
        .assistant
        .secret
        .as_ref()
        .map(|draft| ai_host::SecretString::new(draft.expose()))
        .unwrap_or_else(|| ai_host::SecretString::new(""));
    state.assistant.test_generation = generation;
    vec![Command::AssistantTestConnection {
        generation,
        connection: Box::new(ConnectionSecret { connection, secret }),
        stored_key: setup.editing,
    }]
}

fn save_connection(state: &mut AppState, generation: u64) -> Vec<Command> {
    let Some(setup) = state.frame.assistant.setup.clone() else {
        return Vec::new();
    };
    let Some(_provider) = setup.provider else {
        return Vec::new();
    };
    let id = setup.editing.unwrap_or_else(mint_connection);
    let Some(connection) = connection_from_setup(&setup, id) else {
        return Vec::new();
    };
    let secret = state
        .assistant
        .secret
        .as_ref()
        .map(|draft| SecretDraft::new(draft.expose()));
    let secret = secret.filter(|draft| !draft.is_empty());
    let previous_secret = state.assistant.previous_secret.take();
    let editing = setup.editing.is_some();
    let mut next_settings = state.settings.clone();
    let row = settings::ConnectionSetting::from_connection(&connection);
    next_settings
        .assistant
        .connections
        .retain(|existing| existing.id != row.id);
    next_settings.assistant.connections.push(row);
    next_settings.assistant.active_connection = Some(settings::id_text(connection.id));
    next_settings = next_settings.sanitised();
    state.assistant.editing = Some(connection.id);
    vec![Command::AssistantSaveConnection {
        generation,
        connection,
        secret,
        previous_secret,
        editing,
        settings: next_settings,
        path: state.config_dir.settings_file.clone(),
        seq: crate::update::settings::next_seq(),
    }]
}

fn start_turn(state: &mut AppState) -> Vec<Command> {
    start_turn_with(state, false)
}

fn start_turn_with(state: &mut AppState, retry: bool) -> Vec<Command> {
    let Some(handle) = state.assistant.handle.clone() else {
        return missing_key_or_error(state, "The assistant is not running");
    };
    let Some(connection) = state.frame.assistant.chat.active_connection().cloned() else {
        return Vec::new();
    };
    // Rebuilt, not read from the cache: the model must see the selection as it
    // is now, and a selection change does not always pass through the frame.
    let Some(mut context) = turn_context(state).or_else(|| state.assistant.context.clone()) else {
        return missing_key_or_error(state, "Open a folder before asking the assistant");
    };
    let turn = mint_turn();
    let mut conversation = state.frame.assistant.chat.conversation.clone();
    if retry {
        while conversation.messages.last().is_some_and(|message| {
            message.role == view_model::assistant::MessageRole::Assistant
                && message.status != view_model::assistant::MessageStatus::Complete
        }) {
            conversation.messages.pop();
        }
        conversation.timeline.retain(|item| {
            !matches!(item, TimelineItem::Message(message)
                if message.role == view_model::assistant::MessageRole::Assistant
                    && message.status != view_model::assistant::MessageStatus::Complete)
        });
    }
    state.assistant.turn = Some(turn);
    state.assistant.turn_started = Some(state.now);
    panel(state, PanelMessage::TurnStarted { turn });
    let instructions = Some(state.config_dir.root.join("AGENTS.md"));
    let grants = held_grants(state);
    let effort =
        (state.frame.assistant.effort != "default").then(|| state.frame.assistant.effort.clone());
    // What earlier turns found out belongs to this conversation only.
    let conversation_id = state.frame.assistant.chat.conversation.id;
    if state.assistant.memory_conversation != Some(conversation_id) {
        state.assistant.memory.clear();
        state.assistant.memory_conversation = Some(conversation_id);
    }
    state.assistant.reference.enter(conversation_id);
    let reference = state.assistant.reference.topics().to_vec();
    let earlier: Vec<crate::command::EarlierCheck> = state
        .assistant
        .memory
        .entries()
        .iter()
        .map(|entry| crate::command::EarlierCheck {
            entry: entry.clone(),
            journal_changed: state.assistant.memory.journal_changed(entry),
        })
        .collect();
    let planned = plan_selection(state);
    let pasted = std::mem::take(&mut state.frame.assistant.pasted_images);
    let mut names = annotated_names(&planned);
    for image in &pasted {
        names.push(format!(
            "Pasted image {} \u{00d7} {}  [attached]",
            image.width, image.height
        ));
    }
    context.selected_names = names.into_iter().take(50).collect();
    let attachments = planned
        .into_iter()
        .filter_map(|item| item.request)
        .collect();
    vec![Command::AssistantStartTurn {
        handle,
        turn,
        conversation,
        context: Box::new(context),
        connection,
        instructions,
        grants,
        effort,
        attachments,
        pasted,
        earlier,
        reference,
    }]
}

/// Every Grant the Turn starts with: this process's Session_Grants and the
/// persisted Folder_Grants this host can use (Requirement 18.3).
fn held_grants(state: &AppState) -> Vec<ai_host::Grant> {
    let mut grants = state.assistant.session_grants.clone();
    for row in &state.settings.assistant.folder_grants {
        if let Some(grant) = row.grant() {
            grants.push(grant);
        }
    }
    grants
}

fn restart_turn(state: &mut AppState, retry: bool) -> Vec<Command> {
    start_turn_with(state, retry)
}

fn save_conversation(state: &mut AppState) -> Vec<Command> {
    let mut conversation = state.frame.assistant.chat.conversation.clone();
    if conversation.messages.is_empty() {
        return Vec::new();
    }
    // The panel is a pure state machine and has no clock, so its conversations
    // carry time 0. History words each chat as "2 h ago" from this stamp.
    let now = now_ms();
    conversation.changed_at_ms = now;
    if conversation.created_at_ms <= 0 {
        conversation.created_at_ms = now;
    }
    state.frame.assistant.chat.conversation.changed_at_ms = now;
    state.frame.assistant.chat.conversation.created_at_ms = conversation.created_at_ms;
    let store = ChatStore::new(&state.config_dir.data_dir, Redactor::new(Vec::new()));
    vec![Command::AssistantSaveChat {
        store,
        conversation,
    }]
}

/// Rebuilds the API reference cache from a saved Conversation's steps.
///
/// The topic text is already in the transcript, so a chat opened after a
/// restart does not have to read the same sections again.
fn restore_reference(state: &mut AppState, conversation: &view_model::assistant::Conversation) {
    state.assistant.reference.enter(conversation.id);
    for item in &conversation.timeline {
        let TimelineItem::StepSummary(summary) = item else {
            continue;
        };
        for step in &summary.steps {
            if step.tool != "api_reference" {
                continue;
            }
            let Ok(arguments) = serde_json::from_str::<serde_json::Value>(&step.input) else {
                continue;
            };
            let Some(topic) = arguments.get("topic").and_then(serde_json::Value::as_str) else {
                continue;
            };
            // Use the installed section, not the saved copy: an app update may
            // have changed it since the chat was written.
            if let Some(section) = ai_host::reference::topic(topic) {
                state
                    .assistant
                    .reference
                    .record(topic.to_owned(), section.to_owned());
            }
        }
    }
}

/// The wall clock in milliseconds since the Unix epoch.
fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

fn card_action(state: &mut AppState, action: ErrorAction) -> Vec<Command> {
    match action {
        ErrorAction::Retry => restart_turn(state, true),
        ErrorAction::Continue => restart_turn(state, false),
        ErrorAction::NewChat => panel(state, PanelMessage::NewChat),
        ErrorAction::EnterKey | ErrorAction::EditConnection | ErrorAction::ChangeModel => {
            edit_active_connection(state)
        }
    }
}

fn edit_active_connection(state: &mut AppState) -> Vec<Command> {
    let Some(connection) = state.frame.assistant.chat.active_connection().cloned() else {
        return panel(state, PanelMessage::Connect);
    };
    state.assistant.editing = Some(connection.id);
    state.assistant.secret = None;
    state.frame.assistant.screen = PanelScreen::Setup;
    state.frame.assistant.setup = Some(SetupState::edit(&connection));
    Vec::new()
}

fn panel(state: &mut AppState, message: PanelMessage) -> Vec<Command> {
    let effects = assistant::reduce(&mut state.frame, message);
    apply(state, effects)
}

fn missing_key_or_error(state: &mut AppState, message: &str) -> Vec<Command> {
    state.frame.assistant.chat.running = false;
    state.assistant.turn = None;
    panel(
        state,
        PanelMessage::TurnError(ErrorCard {
            title: message.to_owned(),
            message: message.to_owned(),
            actions: vec![ErrorAction::Retry],
        }),
    )
}

/// Handles one Assistant_Runtime event.
pub fn event(state: &mut AppState, event: AssistantEvent) -> Vec<Command> {
    match event {
        AssistantEvent::Turn { turn, event } => turn_event(state, turn, event),
        AssistantEvent::ConnectionTested { id: _, result } => match result {
            Ok(discovery) => {
                let models = discovery.models.into_iter().map(Into::into).collect();
                panel(
                    state,
                    PanelMessage::SetupTested {
                        generation: state.assistant.test_generation,
                        models,
                        listing_supported: discovery.listing_supported,
                        suggested_default: discovery.suggested_default,
                    },
                )
            }
            Err(error) => {
                let base_url = state
                    .frame
                    .assistant
                    .setup
                    .as_ref()
                    .map(|setup| setup.base_url.clone())
                    .unwrap_or_default();
                panel(
                    state,
                    PanelMessage::SetupTestFailed {
                        generation: state.assistant.test_generation,
                        message: crate::assistant::commands::error_text(&error, &base_url),
                    },
                )
            }
        },
    }
}

fn turn_event(state: &mut AppState, turn: TurnId, event: TurnEvent) -> Vec<Command> {
    if state.assistant.turn.is_some_and(|current| current != turn) {
        return Vec::new();
    }
    // A decision can arrive just after `Ended`, because Stop ends the Turn while
    // the gate is still denying its card. Such an update still belongs to the
    // card already on screen, so it is applied instead of being dropped
    // (Requirements 17.7, 17.8).
    if state.assistant.turn.is_none()
        && let TurnEvent::Approval(card) = &event
        && !state
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::Approval(existing) if existing.id == card.id))
    {
        return Vec::new();
    }
    match event {
        TurnEvent::Text { delta } => panel(state, PanelMessage::TurnText(delta)),
        TurnEvent::Reasoning { delta } => panel(state, PanelMessage::TurnReasoning(delta)),
        TurnEvent::Reference { topic, text } => {
            let conversation = state.frame.assistant.chat.conversation.id;
            state.assistant.reference.enter(conversation);
            state.assistant.reference.record(topic, text);
            Vec::new()
        }
        TurnEvent::StepStarted(step) => panel(state, PanelMessage::TurnStepStarted(step)),
        TurnEvent::StepFinished {
            id,
            outcome,
            duration_ms,
        } => panel(
            state,
            PanelMessage::TurnStepFinished {
                id,
                outcome,
                duration_ms,
            },
        ),
        TurnEvent::Status { label } => panel(state, PanelMessage::TurnStatus(label)),
        TurnEvent::Approval(card) => panel(state, PanelMessage::TurnApproval(card)),
        TurnEvent::Granted(grant) => granted(state, grant),
        TurnEvent::Warning(text) => panel(state, PanelMessage::TurnWarning(text)),
        TurnEvent::Error(card) => panel(state, PanelMessage::TurnError(card)),
        TurnEvent::Ended(end) => {
            let duration_ms = state
                .assistant
                .turn_started
                .take()
                .map(|started| u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX))
                .unwrap_or(0);
            state.assistant.turn = None;
            let end = match end {
                TurnEnd::Complete => PanelTurnEnd::Complete,
                TurnEnd::Stopped => PanelTurnEnd::Stopped,
                TurnEnd::Incomplete => PanelTurnEnd::Incomplete,
                TurnEnd::BudgetExhausted => PanelTurnEnd::BudgetExhausted,
            };
            let mut commands = panel(state, PanelMessage::TurnEnded { end, duration_ms });
            commands.extend(resolve_links(state));
            commands
        }
    }
}

/// Marks this Turn's inline code spans that exist under the scope (13.7).
fn resolve_links(state: &AppState) -> Vec<Command> {
    let Some(scope) = current_scope(state) else {
        return Vec::new();
    };
    let mut texts = Vec::new();
    for message in &state.frame.assistant.chat.conversation.messages {
        if message.role != view_model::assistant::MessageRole::Assistant {
            continue;
        }
        for block in view_model::markdown::parse(&message.text).blocks {
            collect_code(&block, &mut texts);
        }
    }
    texts.sort();
    texts.dedup();
    if texts.is_empty() {
        return Vec::new();
    }
    vec![Command::AssistantResolveLinks { scope, texts }]
}

fn collect_code(block: &view_model::assistant::MarkdownBlock, out: &mut Vec<String>) {
    use view_model::assistant::{Inline, MarkdownBlock};
    let mut push = |inlines: &Vec<Inline>| {
        for inline in inlines {
            collect_inline(inline, out);
        }
    };
    match block {
        MarkdownBlock::Heading { content, .. } | MarkdownBlock::Paragraph(content) => push(content),
        MarkdownBlock::CodeBlock { .. } | MarkdownBlock::Literal(_) => {}
        MarkdownBlock::List { items, .. } => {
            for item in items {
                push(&item.content);
            }
        }
        MarkdownBlock::Table { header, rows } => {
            for cell in header {
                push(cell);
            }
            for row in rows {
                for cell in row {
                    push(cell);
                }
            }
        }
    }
}

fn collect_inline(inline: &view_model::assistant::Inline, out: &mut Vec<String>) {
    use view_model::assistant::Inline;
    match inline {
        Inline::Code(code) => out.push(code.clone()),
        Inline::Bold(content) | Inline::Italic(content) | Inline::Link { label: content, .. } => {
            for inline in content {
                collect_inline(inline, out);
            }
        }
        Inline::Text(_) | Inline::Literal(_) => {}
    }
}

/// Handles one Command reply that belongs to the assistant.
pub fn reply(state: &mut AppState, reply: Reply) -> Vec<Command> {
    match reply {
        Reply::AssistantStarted { handle, events } => {
            state.assistant.handle = Some(handle);
            vec![Command::PumpAssistant(events)]
        }
        Reply::AssistantTested { generation, result } => match result {
            Ok(discovery) => {
                let models = discovery.models.into_iter().map(Into::into).collect();
                panel(
                    state,
                    PanelMessage::SetupTested {
                        generation,
                        models,
                        listing_supported: discovery.listing_supported,
                        suggested_default: discovery.suggested_default,
                    },
                )
            }
            Err(message) => panel(
                state,
                PanelMessage::SetupTestFailed {
                    generation,
                    message,
                },
            ),
        },
        Reply::AssistantModels {
            connection,
            result,
            efforts,
            inputs,
        } => {
            let mut commands = panel(
                state,
                PanelMessage::ModelsLoaded {
                    connection,
                    result: result.map(|models| models.into_iter().map(Into::into).collect()),
                },
            );
            // Only the active Connection's model owns the effort list.
            if state.frame.assistant.chat.active == Some(connection) {
                commands.extend(panel(state, PanelMessage::EffortsLoaded(efforts)));
                commands.extend(panel(state, PanelMessage::InputsLoaded(inputs)));
            }
            // The fetched catalog becomes the one a fresh window shows; a
            // refresh that changed nothing writes nothing.
            commands.extend(crate::assistant::settings::persist(state));
            commands
        }
        Reply::AssistantConnectionSaved {
            generation: _,
            connection,
            result,
        } => match result {
            Ok(()) => {
                state.assistant.secret = None;
                state.assistant.previous_secret = None;
                state.assistant.editing = None;
                let commands = panel(state, PanelMessage::SetupSaved(connection.clone()));
                let previous = state.settings.assistant.clone();
                state.settings.assistant = settings::AssistantSettings::from_panel_keeping_grants(
                    &state.frame.assistant,
                    &previous,
                );
                state.settings = state.settings.clone().sanitised();
                state.settings_stored = state.settings.clone();
                commands
            }
            Err(message) => {
                state.assistant.previous_secret = None;
                panel(state, PanelMessage::SetupSaveFailed(message))
            }
        },
        Reply::AssistantTurnQueued { turn } => {
            state.assistant.turn = Some(turn);
            state.assistant.turn_started = Some(state.now);
            Vec::new()
        }
        Reply::AssistantStopped => Vec::new(),
        Reply::AssistantRemember(entry) => {
            state.assistant.memory.remember(*entry);
            Vec::new()
        }
        Reply::AssistantChanged { paths } => {
            for path in &paths {
                state.assistant.memory.note_change(path);
            }
            Vec::new()
        }
        Reply::AssistantWarning(message) => panel(state, PanelMessage::TurnWarning(message)),
        Reply::AssistantChatSaved { result } => match result {
            Ok(()) => Vec::new(),
            Err(message) => panel(
                state,
                PanelMessage::TurnWarning(format!("The chat could not be saved: {message}")),
            ),
        },
        Reply::AssistantMissingKey { connection } => {
            state.frame.assistant.chat.running = false;
            state.assistant.turn = None;
            state.assistant.editing = Some(connection.id);
            panel(
                state,
                PanelMessage::TurnError(ErrorCard {
                    title: format!("The key for {} is missing", connection.label),
                    message: "Enter the API key to continue.".to_owned(),
                    actions: vec![ErrorAction::EnterKey],
                }),
            )
        }
        Reply::AssistantFileLink { path: _, result } => match result {
            Ok(Some((target, entry))) => {
                let Some(parent) = target.parent() else {
                    return notify(state, "It no longer exists".to_owned(), Tone::Warning);
                };
                let mut commands = crate::update::navigate_to(state, parent);
                state.pending_select.push(entry.id);
                commands.extend(crate::update::selection::resolve_pending(state));
                commands
            }
            Ok(None) | Err(_) => notify(state, "It no longer exists".to_owned(), Tone::Warning),
        },
        Reply::UrlOpened { result } => match result {
            Ok(()) => Vec::new(),
            Err(error) => notify(state, error.to_string(), Tone::Warning),
        },
        Reply::AssistantLinksResolved(texts) => {
            panel(state, PanelMessage::FileLinksResolved(texts))
        }
        Reply::AssistantProjectIoDone {
            turn,
            call,
            outcome,
            reply,
        } => project_io_done(state, turn, call, outcome, reply),
        Reply::AssistantDraftReady { turn, prepared } => {
            if state.assistant.turn == Some(turn)
                && let Some(runtime) = state.plugin.as_mut()
            {
                let _ = runtime.load_draft(*prepared);
            }
            Vec::new()
        }
        Reply::AssistantProjectRecordSaved => Vec::new(),
        Reply::AssistantPluginDeleted { plugin, error } => {
            if let Some(runtime) = state.plugin.as_mut()
                && let Some(id) = plugin_host::manifest::PluginId::parse(&plugin)
            {
                let events = runtime.remove_plugin(&id).unwrap_or_default();
                let _ = crate::update::views::handle_location_events(state, events);
            }
            state.assistant.project.records.remove(&plugin);
            let mut commands = Vec::new();
            crate::assistant::project::sync_panel(state);
            if let Some(error) = error {
                commands.extend(panel(
                    state,
                    PanelMessage::Project(assistant::ProjectMessage::ProjectRefused(error)),
                ));
            }
            commands
        }
        Reply::AssistantProjectsLoaded(loaded) => {
            for record in loaded.records {
                state
                    .assistant
                    .project
                    .records
                    .insert(record.plugin.clone(), record);
            }
            Vec::new()
        }
        Reply::AssistantReverted { result } => {
            match result {
                Ok(prepared) => {
                    if let Some(runtime) = state.plugin.as_mut() {
                        let _ = runtime.load_draft(*prepared);
                    }
                    // The Draft is the saved version again.
                    let saved = state
                        .assistant
                        .project
                        .session
                        .open
                        .as_ref()
                        .and_then(|open| state.assistant.project.records.get(open.plugin.as_str()))
                        .and_then(|record| record.saved_hash.clone());
                    state.assistant.project.draft_hash = saved;
                    state.assistant.project.status =
                        Some(view_model::project::ProjectStatus::Saved);
                    push_event(
                        state,
                        crate::assistant::project::events::reverted(
                            crate::assistant::project::events::now_ms(),
                        ),
                    );
                }
                Err(message) => {
                    state.frame.assistant.settings.error = Some(message);
                }
            }
            Vec::new()
        }
        Reply::AssistantHistory(rows) => panel(state, PanelMessage::HistoryChanged(rows)),
        Reply::AssistantHistoryChanged { result } => match result {
            Ok(rows) => panel(state, PanelMessage::HistoryChanged(rows)),
            Err(message) => {
                state.frame.assistant.settings.error = Some(message);
                Vec::new()
            }
        },
        Reply::AssistantPanelOutcome(outcome) => panel_outcome(state, outcome),
        Reply::AssistantChatOpened(conversation) => {
            restore_reference(state, &conversation);
            let mut commands = panel(
                state,
                PanelMessage::ConversationOpened(*conversation.clone()),
            );
            if conversation.project.is_some() {
                let (project_commands, outcome) =
                    crate::assistant::project::history_open_project(state, &conversation);
                commands.extend(project_commands);
                if let crate::assistant::project::ProjectUiOutcome::Refused(message) = outcome {
                    state.frame.assistant.settings.error = Some(message);
                }
            }
            commands
        }
        Reply::AssistantConnectionRemoved { id, result } => match result {
            Ok(()) => {
                // Drop it from the panel first: rebuilding the settings from
                // the panel afterwards would otherwise put the deleted row
                // straight back into both the table and the view.
                let chat = &mut state.frame.assistant.chat;
                let remaining: Vec<_> = chat
                    .connections
                    .iter()
                    .filter(|row| row.id != id)
                    .cloned()
                    .collect();
                let active = chat.active.filter(|active| *active != id);
                chat.set_connections(remaining, active);
                if state.frame.assistant.screen == PanelScreen::Chat && active.is_none() {
                    state.frame.assistant.screen = PanelScreen::Empty;
                }
                if state.assistant.editing == Some(id) {
                    state.assistant.editing = None;
                    state.assistant.secret = None;
                    state.assistant.previous_secret = None;
                }
                state
                    .settings
                    .assistant
                    .connections
                    .retain(|row| row.id != settings::id_text(id));
                state.settings = state.settings.clone().sanitised();
                let previous = state.settings.assistant.clone();
                state.settings.assistant = settings::AssistantSettings::from_panel_keeping_grants(
                    &state.frame.assistant,
                    &previous,
                );
                let connections = state.settings.assistant.usable_connections();
                let active = state.settings.assistant.active();
                let mut commands = panel(
                    state,
                    PanelMessage::ConnectionsChanged {
                        connections,
                        active,
                    },
                );
                commands.extend(crate::update::settings::store_if_changed(state));
                commands
            }
            Err(message) => {
                state.frame.assistant.settings.error = Some(message);
                Vec::new()
            }
        },
        Reply::AssistantPrivacy { path, bytes } => {
            let connection = state
                .frame
                .assistant
                .chat
                .active_connection()
                .map(|connection| connection.label.clone())
                .unwrap_or_default();
            let conversation = state.frame.assistant.chat.conversation.title.clone();
            let at_ms = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
                .unwrap_or(0);
            state.assistant.privacy.record(ai_host::PrivacyRecord {
                at_ms,
                path,
                bytes,
                connection_label: connection,
                conversation_title: conversation,
            });
            refresh_grants(state)
        }
        _ => Vec::new(),
    }
}

fn notify(state: &mut AppState, text: String, tone: Tone) -> Vec<Command> {
    crate::update::apply_host_update(
        state,
        HostUpdate::Notify(NotificationSpec {
            text,
            tone,
            details: Vec::new(),
            raised_at: state.now,
        }),
    )
}

/// Rebuilds the stored context projection after a Location or Selection change.
pub fn refresh_context(state: &mut AppState) -> Vec<Command> {
    state.assistant.context = turn_context(state);
    // The Plugin-mode banner names the real folder (Requirement 10.5).
    state.frame.assistant.chat.plugin_folder =
        Some(state.config_dir.user_plugins.display().to_string());
    sync_context_items(state)
}

/// The most selected entries the panel lists; the status bar still counts all.
const MAX_CONTEXT_ITEMS: usize = 200;

/// The selected entries in view order: location first, then expanded folders.
fn selected_entries(state: &AppState) -> Vec<(&plugin_host::SessionId, &engine_core::Entry)> {
    state
        .entries
        .location
        .iter()
        .chain(
            state
                .entries
                .children
                .iter()
                .flat_map(|(_, children)| children.iter()),
        )
        .filter(|(id, _)| {
            state
                .selection
                .contains(&view_model::action::SessionId::new(id.as_str()))
        })
        .map(|(id, entry)| (id, entry))
        .collect()
}

/// Tells the panel which entries are selected, when that changed.
///
/// The panel keeps names and sizes only. A file's bytes are read when a
/// message carrying it is sent.
pub fn sync_context_items(state: &mut AppState) -> Vec<Command> {
    let items: Vec<view_host::frame::assistant::ContextItem> = selected_entries(state)
        .into_iter()
        .take(MAX_CONTEXT_ITEMS)
        .map(|(id, entry)| {
            let is_folder = entry.kind == engine_core::EntryKind::Directory;
            view_host::frame::assistant::ContextItem {
                key: id.as_str().to_owned(),
                name: entry.display_name.clone(),
                is_folder,
                size: entry.size,
                kind: (entry.kind == engine_core::EntryKind::File).then(|| {
                    view_model::attachment::AttachmentKind::from_name(&entry.display_name)
                }),
            }
        })
        .collect();
    if items == state.frame.assistant.context_items {
        return Vec::new();
    }
    panel(state, PanelMessage::ContextItemsChanged(items))
}

/// One selected entry and what the next message does with it, by the same
/// rules the panel shows beside each one.
struct PlannedSelection {
    name: String,
    verdict: view_model::attachment::Verdict,
    request: Option<crate::command::AttachmentRequest>,
}

fn plan_selection(state: &AppState) -> Vec<PlannedSelection> {
    let selected = selected_entries(state);
    let candidates: Vec<view_model::attachment::Candidate> = selected
        .iter()
        .map(|(_, entry)| view_model::attachment::Candidate {
            kind: (entry.kind == engine_core::EntryKind::File)
                .then(|| view_model::attachment::AttachmentKind::from_name(&entry.display_name)),
            size: entry.size,
        })
        .collect();
    let verdicts = view_model::attachment::plan(&candidates, &state.frame.assistant.inputs);
    selected
        .into_iter()
        .zip(verdicts)
        .map(|((_, entry), verdict)| PlannedSelection {
            name: entry.display_name.clone(),
            verdict,
            request: match verdict {
                view_model::attachment::Verdict::Send(kind) => {
                    Some(crate::command::AttachmentRequest {
                        path: entry.path.clone(),
                        name: entry.display_name.clone(),
                        kind,
                    })
                }
                _ => None,
            },
        })
        .collect()
}

/// The selected names for the model, each with what happened to it, so it
/// never has to guess whether a file was attached.
fn annotated_names(plan: &[PlannedSelection]) -> Vec<String> {
    plan.iter()
        .map(|item| {
            let note = item
                .verdict
                .reason()
                .unwrap_or_else(|| "attached".to_owned());
            format!("{}  [{note}]", item.name)
        })
        .collect()
}

/// The context projection the next Turn copies (Requirements 9.4, 9.6, 11.1).
#[must_use]
pub fn turn_context(state: &AppState) -> Option<TurnContext> {
    let scope = state.location.clone()?;
    let display_path = state
        .frame
        .pane
        .location
        .as_ref()
        .map(|location| location.path.segments.join("/"))
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| scope.display());
    let selected_names = state
        .entries
        .location
        .iter()
        .chain(
            state
                .entries
                .children
                .iter()
                .flat_map(|(_, children)| children.iter()),
        )
        .filter(|(id, _)| {
            state
                .selection
                .contains(&view_model::action::SessionId::new(id.as_str()))
        })
        .take(50)
        .map(|(_, entry)| entry.display_name.clone())
        .collect();
    let mut context = context_for(
        scope,
        display_path,
        state.frame.assistant.chat.mode(),
        state.filters.show_hidden,
        selected_names,
    );
    context.session = state.assistant.project.session.clone();
    context.project = project_context(state);
    Some(context)
}

fn ok_outcome(step: view_model::assistant::StepId, content: String) -> ProjectOutcome {
    ProjectOutcome::Result(ToolResult {
        id: step,
        content,
        is_error: false,
        content_bytes: 0,
        path: None,
    })
}

fn failed_outcome(
    step: view_model::assistant::StepId,
    message: impl Into<String>,
) -> ProjectOutcome {
    ProjectOutcome::Result(ToolResult {
        id: step,
        content: message.into(),
        is_error: true,
        content_bytes: 0,
        path: None,
    })
}

/// Answers the project Tools that need no IO, or forwards the rest.
fn project_call(
    state: &mut AppState,
    call: ProjectCall,
    reply: tokio::sync::oneshot::Sender<ProjectOutcome>,
) -> Vec<Command> {
    if state.assistant.turn.is_some()
        && matches!(&call.request, ProjectRequest::Create(_))
        && let Some(reason) = create_blocker(state)
    {
        let _ = reply.send(failed_outcome(call.step, reason));
        return Vec::new();
    }
    match &call.request {
        ProjectRequest::ListPlugins => {
            let text = list_plugins_text(state);
            let _ = reply.send(ok_outcome(call.step, text));
            Vec::new()
        }
        ProjectRequest::Diagnostics => {
            let text = diagnostics_for_open(state);
            let _ = reply.send(ok_outcome(call.step, text));
            Vec::new()
        }
        ProjectRequest::SampleData(args) => {
            let rows = sample_rows(state, args.n.get() as usize);
            let text = crate::assistant::project::tools::sample_text(&rows);
            let _ = reply.send(ok_outcome(call.step, text));
            Vec::new()
        }
        request => {
            let Some(scope) = current_scope(state) else {
                let _ = reply.send(failed_outcome(call.step, "no folder is open"));
                return Vec::new();
            };
            let source_dir = source_dir_for(state, request);
            let Some(turn) = state.assistant.turn else {
                let _ = reply.send(failed_outcome(call.step, "no turn is running"));
                return Vec::new();
            };
            vec![Command::AssistantProjectIo {
                turn: Some(turn),
                call,
                session: state.assistant.project.session.clone(),
                scope,
                source_dir,
                reader: state.plugin.as_ref().map(|runtime| runtime.reader_pool()),
                reply,
            }]
        }
    }
}

/// Shows a refused Panel project action where the person acted.
fn note_project_outcome(
    state: &mut AppState,
    outcome: crate::assistant::project::ProjectUiOutcome,
) -> Vec<Command> {
    use crate::assistant::project::ProjectUiOutcome;
    match outcome {
        ProjectUiOutcome::Refused(message) => panel(
            state,
            PanelMessage::Project(assistant::ProjectMessage::ProjectRefused(message)),
        ),
        ProjectUiOutcome::Opened(header) => panel(
            state,
            PanelMessage::Project(assistant::ProjectMessage::ProjectOpened(header)),
        ),
        ProjectUiOutcome::Closed | ProjectUiOutcome::Pending => Vec::new(),
    }
}

/// Handles the answer of a Panel project action: a refusal shows in the
/// Panel, a Save asks through the card dock, and the rest is already in the
/// Shell's state, which the Panel hears about after every message.
fn panel_outcome(state: &mut AppState, outcome: ProjectOutcome) -> Vec<Command> {
    match outcome {
        ProjectOutcome::Result(result) if result.is_error => panel(
            state,
            PanelMessage::Project(assistant::ProjectMessage::ProjectRefused(result.content)),
        ),
        ProjectOutcome::Result(_)
        | ProjectOutcome::Opened { .. }
        | ProjectOutcome::Closed { .. } => Vec::new(),
        ProjectOutcome::NeedsApproval { summary, token } => {
            let card = ai_host::gate::write_card(&summary);
            state.assistant.project.panel_commit = Some((card.id, token));
            panel(state, PanelMessage::TurnApproval(card))
        }
    }
}

/// Runs one project request for a Panel action, outside a Turn.
pub fn panel_request(
    state: &mut AppState,
    request: ProjectRequest,
    source_id: Option<&str>,
) -> Result<Vec<Command>, String> {
    let scope = current_scope(state).ok_or_else(|| "no folder is open".to_owned())?;
    let source_dir = source_id.and_then(|id| {
        state.plugin.as_ref().and_then(|runtime| {
            runtime
                .plugins()
                .into_iter()
                .find(|info| info.id.as_str() == id)
                .map(|info| info.dir)
        })
    });
    let (reply, answer) = tokio::sync::oneshot::channel();
    Ok(vec![
        Command::AssistantAwaitPanel { answer },
        Command::AssistantProjectIo {
            turn: None,
            call: ProjectCall {
                step: view_model::assistant::StepId::from_bytes([0; 16]),
                request,
                batch: ai_host::EditBatch { last: true },
            },
            session: state.assistant.project.session.clone(),
            scope,
            source_dir,
            reader: state.plugin.as_ref().map(|runtime| runtime.reader_pool()),
            reply,
        },
    ])
}

fn project_context(state: &AppState) -> Option<ai_host::ProjectContext> {
    let open = state.assistant.project.session.open.as_ref()?;
    let diagnostics = if let Some(runtime) = state.plugin.as_ref() {
        runtime
            .plugins()
            .into_iter()
            .find(|info| info.id.as_str() == open.plugin.as_str())
            .and_then(|info| runtime.diagnostics(&info.id).ok())
            .map(|diagnostics| {
                diagnostics
                    .iter()
                    .rev()
                    .take(5)
                    .map(dto_of)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let (views, active_view) = project_views(state, open.plugin.as_str());
    Some(ai_host::ProjectContext {
        plugin: open.plugin.clone(),
        origin: open.origin,
        status: state
            .assistant
            .project
            .status
            .unwrap_or(view_model::project::ProjectStatus::Draft),
        files: state.assistant.project.files.clone(),
        diagnostics,
        views,
        active_view,
    })
}

/// The views the open project's plugin installs, and the view on screen.
///
/// The model needs both: which view the user means by "this table", and which
/// file of the draft defines it.
fn project_views(
    state: &AppState,
    plugin: &str,
) -> (Vec<ai_host::ProjectView>, Option<ai_host::ActiveView>) {
    let Some(runtime) = state.plugin.as_ref() else {
        return (Vec::new(), None);
    };
    let active = state.active_view.as_ref();
    let views = runtime
        .views()
        .into_iter()
        .filter(|view| view.address.plugin().as_str() == plugin)
        .map(|view| {
            let id = view
                .address
                .as_str()
                .split_once('.')
                .map_or_else(String::new, |(_, id)| id.to_owned());
            let file = format!("views/{id}.lua");
            ai_host::ProjectView {
                file: state
                    .assistant
                    .project
                    .files
                    .iter()
                    .any(|(path, _)| path == &file)
                    .then_some(file),
                active: active == Some(&view.address),
                title: view.title,
                id,
            }
        })
        .collect();
    let active_view = active.and_then(|address| {
        let info = runtime
            .views()
            .into_iter()
            .find(|view| &view.address == address)?;
        let plugin_name = runtime
            .plugins()
            .into_iter()
            .find(|plugin| plugin.id == *address.plugin())
            .map_or_else(
                || address.plugin().as_str().to_owned(),
                |plugin| plugin.manifest.name().to_owned(),
            );
        Some(ai_host::ActiveView {
            address: address.as_str().to_owned(),
            title: info.title,
            plugin_name,
            in_project: address.plugin().as_str() == plugin,
        })
    });
    (views, active_view)
}

fn source_dir_for(state: &AppState, request: &ProjectRequest) -> Option<std::path::PathBuf> {
    let id = match request {
        ProjectRequest::Open(args) => args.id.as_str(),
        ProjectRequest::Fork(args) => args.source.as_str(),
        _ => return None,
    };
    state.plugin.as_ref().and_then(|runtime| {
        runtime
            .plugins()
            .into_iter()
            .find(|info| info.id.as_str() == id)
            .map(|info| info.dir)
    })
}

fn list_plugins_text(state: &AppState) -> String {
    if state.plugin.is_none() {
        return "the Plugin_Runtime is not running".to_owned();
    }
    // Use the Landing's rows, not only the loaded plugins: a Draft whose
    // project is closed is not in the runtime, but it is still on disk and
    // must be visible so the model opens it instead of creating a duplicate.
    let rows: Vec<ai_host::tools::project::report::PluginLine> =
        crate::assistant::project::landing_rows(state)
            .into_iter()
            .map(|row| ai_host::tools::project::report::PluginLine {
                id: row.id,
                name: row.name,
                origin: row.origin,
                load: row.load,
                views: row.view_titles,
                has_draft: row.has_draft,
                unsaved: row.unsaved,
            })
            .collect();
    ai_host::tools::project::report::list_plugins_text(&rows)
}

/// Why the model should not create another plugin in this Turn.
///
/// A project that is already open, or an unsaved Draft left from an earlier
/// session, is the thing the request is almost certainly about. Returning this
/// as a Tool failure makes the model list and open it instead of building a
/// second plugin beside it.
fn create_blocker(state: &AppState) -> Option<String> {
    if let Some(open) = state.assistant.project.session.open.as_ref() {
        return Some(format!(
            "A plugin project is already open (`{}`). Edit it, or close/discard it before creating another.",
            open.plugin.as_str()
        ));
    }
    let record = state
        .assistant
        .project
        .records
        .values()
        .find(|record| record.saved_hash.is_none())?;
    Some(format!(
        "An unsaved plugin `{}` already exists. Open it with open_plugin, or discard it before creating another.",
        record.plugin
    ))
}

fn diagnostics_for_open(state: &AppState) -> String {
    let Some(open) = state.assistant.project.session.open.as_ref() else {
        return "no plugin project is open".to_owned();
    };
    let Some(runtime) = state.plugin.as_ref() else {
        return "the Plugin_Runtime is not running".to_owned();
    };
    let plugin = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == open.plugin.as_str())
        .map(|info| info.id);
    let Some(plugin) = plugin else {
        return "the open plugin is not registered".to_owned();
    };
    let mut diagnostics = runtime.diagnostics(&plugin).unwrap_or_default();
    diagnostics.reverse();
    diagnostics.truncate(20);
    let dtos: Vec<DiagnosticDto> = diagnostics.iter().map(dto_of).collect();
    if dtos.is_empty() {
        "no diagnostics".to_owned()
    } else {
        crate::assistant::project::tools::diagnostics_text(&dtos)
    }
}

fn dto_of(diagnostic: &plugin_host::Diagnostic) -> DiagnosticDto {
    DiagnosticDto {
        severity: match diagnostic.severity {
            plugin_host::Severity::Info => "info",
            plugin_host::Severity::Warning => "warning",
            plugin_host::Severity::Error => "error",
        }
        .to_owned(),
        file: diagnostic.file.clone(),
        line: diagnostic.line,
        phase: diagnostic
            .phase
            .map(|phase| phase.to_string())
            .unwrap_or_else(|| "unknown".to_owned()),
        message: diagnostic.message.clone(),
    }
}

fn sample_rows(state: &AppState, limit: usize) -> Vec<ai_host::tools::project::report::SampleRow> {
    use view_model::format::{self, FixedOffset};
    state
        .store
        .entries()
        .iter()
        .take(limit)
        .map(|entry| ai_host::tools::project::report::SampleRow {
            name: entry.name.clone(),
            kind: match entry.kind {
                engine_core::dto::EntryKind::Directory => "folder",
                engine_core::dto::EntryKind::Symlink => "link",
                _ => "file",
            }
            .to_owned(),
            ext: entry.ext.clone(),
            size: entry.size.unwrap_or(0),
            modified: entry
                .modified
                .map(|time| format::date(time, &FixedOffset::UTC)),
            child_count: None,
            fields: Vec::new(),
        })
        .collect()
}

fn project_io_done(
    state: &mut AppState,
    turn: Option<TurnId>,
    call: ProjectCall,
    outcome: crate::assistant::project::tools::IoOutcome,
    reply: tokio::sync::oneshot::Sender<ProjectOutcome>,
) -> Vec<Command> {
    use crate::assistant::project::tools::IoOutcome;
    if let Some(turn) = turn
        && state.assistant.turn != Some(turn)
    {
        let _ = reply.send(failed_outcome(call.step, "the turn is no longer running"));
        return Vec::new();
    }
    match outcome {
        IoOutcome::Text {
            content,
            is_error,
            content_bytes,
            path,
        } => {
            let _ = reply.send(ProjectOutcome::Result(ToolResult {
                id: call.step,
                content,
                is_error,
                content_bytes,
                path,
            }));
            Vec::new()
        }
        IoOutcome::Failed(message) => {
            let _ = reply.send(failed_outcome(call.step, message));
            Vec::new()
        }
        IoOutcome::Opened {
            message,
            prepared,
            origin,
            starter,
            forked_from,
            files,
            draft_hash,
        } => {
            state.assistant.project.files = files;
            state.assistant.project.draft_hash = Some(draft_hash);
            apply_opened(
                state,
                call.step,
                message,
                prepared,
                origin,
                starter,
                forked_from,
                reply,
            )
        }
        IoOutcome::Closed { message } => {
            let discarded = state
                .assistant
                .project
                .session
                .open
                .as_ref()
                .map(|open| open.plugin.as_str().to_owned());
            state.assistant.project.session.open = None;
            state.assistant.project.name = None;
            state.assistant.project.status = None;
            let mut commands = discarded
                .as_deref()
                .map(|plugin| crate::assistant::project::end_draft(state, plugin))
                .unwrap_or_default();
            if let Some(plugin) = discarded.as_deref() {
                let never_saved = state
                    .assistant
                    .project
                    .records
                    .get(plugin)
                    .is_some_and(|record| record.saved_hash.is_none());
                if never_saved {
                    state.assistant.project.records.remove(plugin);
                    if let Some(root) = vfs_path(&state.config_dir.plugin_projects()) {
                        commands.push(Command::AssistantRemoveProjectRecord {
                            root,
                            plugin: plugin.to_owned(),
                        });
                    }
                }
            }
            push_event(
                state,
                crate::assistant::project::events::discarded(
                    crate::assistant::project::events::now_ms(),
                ),
            );
            let _ = reply.send(ProjectOutcome::Closed {
                result: ToolResult {
                    id: call.step,
                    content: message,
                    is_error: false,
                    content_bytes: 0,
                    path: None,
                },
            });
            commands
        }
        IoOutcome::Edited {
            change,
            added,
            removed,
            diff,
            files,
            draft_hash,
            prepared,
        } => {
            state.assistant.project.files = files;
            state.assistant.project.draft_hash = Some(draft_hash);
            apply_edit(state, call, reply, change, added, removed, diff, prepared)
        }
        IoOutcome::SaveSummary {
            summary,
            token,
            prepared,
        } => start_validate(state, call, reply, summary, token, prepared),
        IoOutcome::DeleteSummary { summary, token } => {
            let _ = reply.send(ProjectOutcome::NeedsApproval { summary, token });
            Vec::new()
        }
        IoOutcome::Saved { message, prepared } => {
            let hash = match &call.request {
                ProjectRequest::Commit(token) => token.draft_hash.clone(),
                _ => None,
            };
            let commands = apply_saved(state, message, prepared, hash);
            let _ = reply.send(ok_outcome(call.step, "Saved.".to_owned()));
            commands
        }
        IoOutcome::Deleted { message } => {
            let _ = reply.send(ok_outcome(call.step, message));
            Vec::new()
        }
        IoOutcome::Preview { prepared, kind } => {
            start_tool_preview(state, call.step, reply, prepared, kind)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_opened(
    state: &mut AppState,
    step: view_model::assistant::StepId,
    message: String,
    prepared: plugin_host::PreparedPlugin,
    origin: view_model::project::PluginOrigin,
    starter: String,
    forked_from: Option<String>,
    reply: tokio::sync::oneshot::Sender<ProjectOutcome>,
) -> Vec<Command> {
    let id = prepared.manifest.id().as_str().to_owned();
    let Some(plugin) = ai_host::tools::project::paths::PluginIdArg::new(&id).ok() else {
        let _ = reply.send(failed_outcome(step, "invalid plugin id"));
        return Vec::new();
    };
    let Some(draft_dir) = vfs_path(&prepared.dir) else {
        let _ = reply.send(failed_outcome(step, "the draft folder is not available"));
        return Vec::new();
    };
    let conversation = state.frame.assistant.chat.conversation.id;
    let existing = state.assistant.project.records.get(&id).cloned();
    // Reopening a project continues its saved Conversation.
    let mut commands = Vec::new();
    if let Some(record) = &existing
        && let Some(saved) = crate::assistant::project::store::conversation_id(&record.conversation)
        && saved != conversation
    {
        commands.push(Command::AssistantHistoryOpen {
            store: chat_store(state),
            id: saved,
        });
    }
    let project = ai_host::OpenProject {
        plugin: plugin.clone(),
        origin,
        draft_dir,
        conversation,
    };
    state.assistant.project.session.open = Some(project.clone());
    state.assistant.project.name = Some(prepared.manifest.name().to_owned());
    let record = crate::assistant::project::ProjectRecord {
        version: crate::assistant::project::store::STORE_VERSION,
        plugin: id.clone(),
        name: prepared.manifest.name().to_owned(),
        origin: match origin {
            view_model::project::PluginOrigin::Generated => "generated",
            _ => "yours",
        }
        .to_owned(),
        forked_from: forked_from.clone().or_else(|| {
            existing
                .as_ref()
                .and_then(|record| record.forked_from.clone())
        }),
        conversation: crate::assistant::project::store::conversation_text(conversation),
        saved_hash: existing
            .as_ref()
            .and_then(|record| record.saved_hash.clone())
            .or_else(|| {
                // Opening a plugin that is installed starts from its saved
                // files, so the Draft equals the Saved_Plugin.
                let installed = state.plugin.as_ref().is_some_and(|runtime| {
                    runtime.plugins().iter().any(|info| {
                        info.id.as_str() == id && info.source != plugin_host::PluginSource::Bundled
                    })
                });
                installed
                    .then(|| state.assistant.project.draft_hash.clone())
                    .flatten()
            }),
        starter: if starter.is_empty() {
            existing
                .as_ref()
                .map(|record| record.starter.clone())
                .unwrap_or_else(|| starter.clone())
        } else {
            starter.clone()
        },
    };
    state
        .assistant
        .project
        .records
        .insert(id.clone(), record.clone());
    state.assistant.project.status = Some(crate::assistant::project::status_of(state));
    state.frame.assistant.chat.conversation.project = Some(id.clone());
    let event = if message.starts_with("Forked") {
        Some(crate::assistant::project::events::forked(
            forked_from.as_deref().unwrap_or("plugin"),
            &id,
            crate::assistant::project::events::now_ms(),
        ))
    } else if message.contains("created from the") {
        Some(crate::assistant::project::events::created(
            &id,
            if starter.is_empty() {
                "blank"
            } else {
                &starter
            },
            crate::assistant::project::events::now_ms(),
        ))
    } else {
        Some(crate::assistant::project::events::opened(
            &id,
            crate::assistant::project::events::now_ms(),
        ))
    };
    if let Some(event) = event {
        push_event(state, event);
    }
    if let Some(root) = vfs_path(&state.config_dir.plugin_projects()) {
        commands.push(Command::AssistantSaveProjectRecord { root, record });
    }
    if let Some(runtime) = state.plugin.as_mut()
        && let Err(error) = runtime.load_draft(prepared)
    {
        let _ = reply.send(failed_outcome(step, error.to_string()));
        return Vec::new();
    }
    let _ = reply.send(ProjectOutcome::Opened {
        result: ToolResult {
            id: step,
            content: message,
            is_error: false,
            content_bytes: 0,
            path: None,
        },
        project,
    });
    commands
}

#[allow(clippy::too_many_arguments)]
fn apply_edit(
    state: &mut AppState,
    call: ProjectCall,
    reply: tokio::sync::oneshot::Sender<ProjectOutcome>,
    change: String,
    added: usize,
    removed: usize,
    diff: Option<String>,
    prepared: plugin_host::PreparedPlugin,
) -> Vec<Command> {
    state.assistant.project.revision += 1;
    let revision = state.assistant.project.revision;
    state.assistant.project.status = Some(crate::assistant::project::status_of(state));
    push_event(
        state,
        crate::assistant::project::events::edited(
            view_model::project::ProjectEventKind::Edited,
            &change,
            None,
            added,
            removed,
            diff.as_deref(),
            crate::assistant::project::events::now_ms(),
        ),
    );
    if !call.batch.last {
        let _ = reply.send(ok_outcome(
            call.step,
            "applied; see the report of the last edit".to_owned(),
        ));
        return Vec::new();
    }
    state
        .assistant
        .project
        .waiting
        .push(crate::assistant::project::WaitingReport {
            step: call.step,
            revision,
            change,
            prepared: prepared.clone(),
            reply,
        });
    let now = Instant::now();
    let delay =
        crate::assistant::project::reload::delay(state.assistant.project.reload_started, now);
    state.assistant.project.reload_started = Some(now);
    let Some(turn) = state.assistant.turn else {
        return Vec::new();
    };
    vec![Command::AssistantDraftReload {
        turn,
        prepared: Box::new(prepared),
        delay,
    }]
}

fn start_validate(
    state: &mut AppState,
    call: ProjectCall,
    reply: tokio::sync::oneshot::Sender<ProjectOutcome>,
    summary: ai_host::WriteSummary,
    token: ai_host::WriteToken,
    prepared: plugin_host::PreparedPlugin,
) -> Vec<Command> {
    let files: Vec<(String, String)> = Vec::new();
    let job = plugin_host::preview::PreviewJob::Validate { files };
    start_preview(
        state,
        call.step,
        Some(reply),
        prepared,
        job,
        crate::assistant::project::PendingKind::Save {
            summary: Box::new(summary),
            token,
        },
    )
}

fn start_tool_preview(
    state: &mut AppState,
    step: view_model::assistant::StepId,
    reply: tokio::sync::oneshot::Sender<ProjectOutcome>,
    prepared: plugin_host::PreparedPlugin,
    kind: crate::assistant::project::tools::PreviewKind,
) -> Vec<Command> {
    use crate::assistant::project::PendingKind;
    use crate::assistant::project::tools::PreviewKind as Kind;
    let plugin = prepared.manifest.id().as_str().to_owned();
    let (job, pending) = match kind {
        Kind::Validate { files } => (
            plugin_host::preview::PreviewJob::Validate { files },
            PendingKind::Validate,
        ),
        Kind::Render { view_id } => {
            let view = view_for(state, &plugin, view_id.as_deref());
            let Some(view) = view else {
                let _ = reply.send(failed_outcome(step, "the draft offers no view"));
                return Vec::new();
            };
            (
                plugin_host::preview::PreviewJob::Render { view },
                PendingKind::Render,
            )
        }
        Kind::Scrape { paths } => {
            let entries = scraped_entries(state, &paths);
            (
                plugin_host::preview::PreviewJob::Scrape { entries },
                PendingKind::Scrape,
            )
        }
    };
    start_preview(state, step, Some(reply), prepared, job, pending)
}

fn start_preview(
    state: &mut AppState,
    _step: view_model::assistant::StepId,
    reply: Option<tokio::sync::oneshot::Sender<ProjectOutcome>>,
    prepared: plugin_host::PreparedPlugin,
    job: plugin_host::preview::PreviewJob,
    kind: crate::assistant::project::PendingKind,
) -> Vec<Command> {
    let plugin = prepared.manifest.id().as_str().to_owned();
    let Some(runtime) = state.plugin.as_mut() else {
        if let Some(reply) = reply {
            let _ = reply.send(failed_outcome(
                view_model::assistant::StepId::from_bytes([0; 16]),
                "the Plugin_Runtime is not running",
            ));
        }
        return Vec::new();
    };
    match runtime.preview(prepared, job) {
        Ok(ticket) => {
            state.assistant.project.previews.insert(
                ticket,
                crate::assistant::project::PendingPreview {
                    plugin,
                    kind,
                    reply,
                },
            );
        }
        Err(error) => {
            if let Some(reply) = reply {
                let _ = reply.send(failed_outcome(
                    view_model::assistant::StepId::from_bytes([0; 16]),
                    error.to_string(),
                ));
            }
        }
    }
    Vec::new()
}

fn view_for(state: &AppState, plugin: &str, view_id: Option<&str>) -> Option<plugin_host::ViewId> {
    let runtime = state.plugin.as_ref()?;
    let views = runtime.views();
    let views: Vec<&plugin_host::ViewInfo> = views
        .iter()
        .filter(|view| view.address.plugin().as_str() == plugin)
        .collect();
    views
        .iter()
        .find(|view| view_id.is_some_and(|id| view.address.view().as_str() == id))
        .or_else(|| views.first())
        .map(|view| view.address.view().clone())
}

fn scraped_entries(state: &AppState, paths: &[String]) -> Vec<plugin_host::SessionId> {
    let mut entries = Vec::new();
    for path in paths {
        let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
        if let Some((id, _)) = state
            .entries
            .location
            .iter()
            .find(|(_, entry)| entry.display_name == name)
        {
            entries.push(id.clone());
        }
    }
    entries
}

fn apply_saved(
    state: &mut AppState,
    message: String,
    prepared: plugin_host::PreparedPlugin,
    hash: Option<String>,
) -> Vec<Command> {
    let id = prepared.manifest.id().clone();
    let view = state
        .active_view
        .clone()
        .filter(|address| address.plugin() == &id);
    if let Some(runtime) = state.plugin.as_mut() {
        let known = runtime.plugins().into_iter().any(|info| info.id == id);
        let started = if known {
            runtime.replace_plugin(prepared)
        } else {
            runtime.add_plugin(prepared)
        };
        if started.is_ok() {
            // The draft stays on screen until the saved plugin has loaded
            // (`PluginAdded`), so the view never disappears in between.
            state.assistant.project.finishing_save =
                Some(crate::assistant::project::FinishingSave {
                    plugin: id.as_str().to_owned(),
                    view,
                });
        } else {
            let _ = runtime.unload_draft(&id);
        }
    }
    // The Saved_Plugin loaded, so the Draft it was written from is the saved
    // version now (Requirement 10.5).
    let mut commands = Vec::new();
    if let Some(record) = state.assistant.project.records.get_mut(id.as_str()) {
        record.saved_hash = hash.clone();
        let record = record.clone();
        if let Some(root) = vfs_path(&state.config_dir.plugin_projects()) {
            commands.push(Command::AssistantSaveProjectRecord { root, record });
        }
    }
    if hash.is_some() {
        state.assistant.project.draft_hash = hash;
    }
    state.assistant.project.status = Some(crate::assistant::project::status_of(state));
    push_event(
        state,
        crate::assistant::project::events::saved(crate::assistant::project::events::now_ms()),
    );
    let _ = message;
    commands
}

fn push_event(state: &mut AppState, event: view_model::project::ProjectEvent) {
    state
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .push(TimelineItem::Project(event));
}

fn vfs_path(path: &std::path::Path) -> Option<engine_core::VfsPath> {
    engine_core::VfsPath::new(
        engine_core::ProviderId::new(crate::engine::PROVIDER_ID),
        path,
    )
    .ok()
}

/// Shows a failed Draft_Reload in the view area and the project header: the
/// view area gets the view.md §5.2 failure state with the first diagnostic,
/// and the header lists the newest errors (Requirements 15.7 and 17.4).
fn show_draft_failure(state: &mut AppState, plugin: &str, diagnostics: &[plugin_host::Diagnostic]) {
    let lines: Vec<String> = diagnostics
        .iter()
        .rev()
        .filter(|diagnostic| matches!(diagnostic.severity, plugin_host::Severity::Error))
        .take(5)
        .map(|diagnostic| crate::assistant::project::tools::diagnostics_text(&[dto_of(diagnostic)]))
        .collect();
    state.assistant.project.errors = lines.len().max(1);
    let reason = lines
        .first()
        .cloned()
        .unwrap_or_else(|| "the draft failed to load".to_owned());
    state.assistant.project.diagnostics = lines;
    let plugin_name = state
        .plugin
        .as_ref()
        .and_then(|runtime| {
            runtime
                .plugins()
                .into_iter()
                .find(|info| info.id.as_str() == plugin)
                .map(|info| info.manifest.name().to_owned())
        })
        .unwrap_or_else(|| plugin.to_owned());
    state
        .view_area
        .set_view(view_host::view_area::model::ActiveView::Failed(
            view_host::view_area::model::ViewFailure {
                plugin: view_host::frame::state::PluginRef::new(plugin),
                plugin_name,
                view_title: "Draft".to_owned(),
                reason,
            },
        ));
}

/// The note an Edit_Report adds for a Permission that still waits for the
/// user (Requirement 47.3).
fn draft_permission_note(state: &AppState) -> Option<String> {
    let open = state.assistant.project.session.open.as_ref()?;
    let id = plugin_host::manifest::PluginId::parse(open.plugin.as_str())?;
    let lines: Vec<String> = state
        .assistant
        .project
        .declared_permissions
        .iter()
        .filter(|permission| {
            state.grants.get(&id, **permission).is_none()
                && !state
                    .assistant
                    .project
                    .denied_permissions
                    .contains(*permission)
        })
        .map(|permission| {
            format!(
                "permission {}: waiting for the user's approval",
                permission.name()
            )
        })
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// Handles `DraftLoaded` from the Plugin_Runtime.
pub fn draft_loaded(
    state: &mut AppState,
    plugin: &str,
    result: &Result<Vec<plugin_host::ViewInfo>, plugin_host::RuntimeError>,
    diagnostics: &[plugin_host::Diagnostic],
) -> Vec<Command> {
    let waiting: Vec<usize> = state
        .assistant
        .project
        .waiting
        .iter()
        .enumerate()
        .filter(|(_, report)| report.prepared.manifest.id().as_str() == plugin)
        .map(|(index, _)| index)
        .collect();
    if result.is_err() {
        show_draft_failure(state, plugin, diagnostics);
    } else if waiting.is_empty() {
        state.assistant.project.diagnostics.clear();
        state.assistant.project.errors = 0;
    }
    if waiting.is_empty() {
        return Vec::new();
    }
    if let Err(error) = result {
        let text = format!(
            "reload failed\n{error}\n{}",
            crate::assistant::project::tools::diagnostics_text(
                &diagnostics.iter().map(dto_of).collect::<Vec<_>>()
            )
        );
        for index in waiting.into_iter().rev() {
            let report = state.assistant.project.waiting.swap_remove(index);
            let _ = report.reply.send(ProjectOutcome::Result(ToolResult {
                id: report.step,
                content: text.clone(),
                is_error: true,
                content_bytes: 0,
                path: None,
            }));
        }
        return Vec::new();
    }
    let Some(report) = state
        .assistant
        .project
        .waiting
        .iter()
        .find(|report| report.prepared.manifest.id().as_str() == plugin)
    else {
        return Vec::new();
    };
    let prepared = report.prepared.clone();
    state.assistant.project.name = Some(prepared.manifest.name().to_owned());
    state.assistant.project.declared_permissions = prepared.manifest.permissions().clone();
    state
        .assistant
        .project
        .denied_permissions
        .retain(|permission| prepared.manifest.permissions().contains(permission));
    let revision = report.revision;
    // The live draft becomes the active view. The first load remembers the
    // previous view; later reloads keep the address when the draft still has
    // the same view id.
    let desired = {
        let Some(runtime) = state.plugin.as_ref() else {
            return Vec::new();
        };
        let views: Vec<plugin_host::ViewAddress> = runtime
            .views()
            .into_iter()
            .filter(|view| view.address.plugin().as_str() == plugin)
            .map(|view| view.address)
            .collect();
        let current = state.active_view.clone();
        if let Some(current) = current.filter(|address| views.contains(address)) {
            current
        } else {
            let Some(first) = views.first() else {
                return Vec::new();
            };
            first.clone()
        }
    };
    if state.assistant.project.previous_view.is_none() {
        state.assistant.project.previous_view = state.active_view.clone();
    }
    let events = state
        .plugin
        .as_mut()
        .and_then(|runtime| runtime.choose_view(&desired).ok())
        .unwrap_or_default();
    let mut commands = crate::update::views::handle_location_events(state, events);
    let Some(view) = view_for(state, plugin, None) else {
        return commands;
    };
    commands.extend(start_preview(
        state,
        view_model::assistant::StepId::from_bytes([0; 16]),
        None,
        prepared,
        plugin_host::preview::PreviewJob::Render { view },
        crate::assistant::project::PendingKind::Edit { revision },
    ));
    commands
}

/// Handles one finished preview job.
pub fn preview_done(
    state: &mut AppState,
    ticket: plugin_host::preview::PreviewTicket,
    outcome: plugin_host::preview::PreviewOutcome,
) -> Vec<Command> {
    use crate::assistant::project::PendingKind;
    use plugin_host::preview::PreviewOutcome;
    let Some(pending) = state.assistant.project.previews.remove(&ticket) else {
        return Vec::new();
    };
    match pending.kind {
        PendingKind::Edit { revision } => {
            let (diagnostics, preview) = match outcome {
                PreviewOutcome::Rendered {
                    node, diagnostics, ..
                } => {
                    let rows: Vec<view_host::template::store::StoreEntry> =
                        state.store.entries().to_vec();
                    let data = view_host::template::preview::summarize(
                        &node,
                        &rows,
                        crate::assistant::project::events::now_ms(),
                    );
                    (diagnostics, Some(data))
                }
                PreviewOutcome::Failed { diagnostics, .. }
                | PreviewOutcome::Validated { diagnostics } => (diagnostics, None),
                PreviewOutcome::Scraped { diagnostics, .. } => (diagnostics, None),
            };
            let dtos: Vec<DiagnosticDto> = diagnostics.iter().map(dto_of).collect();
            let errors = diagnostics
                .iter()
                .filter(|diagnostic| matches!(diagnostic.severity, plugin_host::Severity::Error))
                .count();
            state.assistant.project.errors = errors;
            state.assistant.project.diagnostics = dtos
                .iter()
                .take(20)
                .map(|dto| {
                    crate::assistant::project::tools::diagnostics_text(std::slice::from_ref(dto))
                })
                .collect();
            let permission_note = draft_permission_note(state);
            let reports: Vec<_> = state
                .assistant
                .project
                .waiting
                .iter()
                .enumerate()
                .filter(|(_, report)| report.revision <= revision)
                .map(|(index, _)| index)
                .collect();
            for (position, index) in reports.into_iter().enumerate().rev() {
                let report = state.assistant.project.waiting.swap_remove(index);
                let _ = position;
                let rendered = crate::assistant::project::tools::render_report(
                    &ai_host::tools::project::report::EditReport {
                        change: report.change.clone(),
                        outcome: if errors == 0 {
                            "reloaded: 0 errors".to_owned()
                        } else {
                            format!("reloaded: {errors} errors")
                        },
                        diagnostics: dtos.clone(),
                        preview: preview.clone(),
                        scraper_note: None,
                        repeat_note: None,
                        permission_note: permission_note.clone(),
                    },
                );
                let _ = report.reply.send(ProjectOutcome::Result(ToolResult {
                    id: report.step,
                    content: rendered,
                    is_error: false,
                    content_bytes: 0,
                    path: None,
                }));
            }
            Vec::new()
        }
        PendingKind::Save { mut summary, token } => {
            let Some(reply) = pending.reply else {
                return Vec::new();
            };
            if let Some(id) = plugin_host::manifest::PluginId::parse(summary.plugin.as_str()) {
                for line in &mut summary.permissions {
                    line.granted = plugin_host::Permission::parse(&line.permission)
                        .is_some_and(|permission| state.grants.get(&id, permission).is_some());
                }
            }
            let diagnostics = diagnostics_of(&outcome);
            let errors: Vec<String> = diagnostics
                .iter()
                .filter(|diagnostic| matches!(diagnostic.severity, plugin_host::Severity::Error))
                .map(dto_of)
                .map(|dto| crate::assistant::project::tools::diagnostics_text(&[dto]))
                .collect();
            if errors.is_empty() {
                let _ = reply.send(ProjectOutcome::NeedsApproval {
                    summary: *summary,
                    token,
                });
            } else {
                let _ = reply.send(failed_outcome(
                    view_model::assistant::StepId::from_bytes([0; 16]),
                    errors.join("\n"),
                ));
            }
            Vec::new()
        }
        PendingKind::Validate => {
            let Some(reply) = pending.reply else {
                return Vec::new();
            };
            let diagnostics = diagnostics_of(&outcome);
            let text = if diagnostics.is_empty() {
                "ok".to_owned()
            } else {
                crate::assistant::project::tools::diagnostics_text(
                    &diagnostics.iter().map(dto_of).collect::<Vec<_>>(),
                )
            };
            let _ = reply.send(ok_outcome(
                view_model::assistant::StepId::from_bytes([0; 16]),
                text,
            ));
            Vec::new()
        }
        PendingKind::Render => {
            let Some(reply) = pending.reply else {
                return Vec::new();
            };
            let text = match outcome {
                PreviewOutcome::Rendered {
                    score,
                    node,
                    shown,
                    cut_at,
                    diagnostics,
                } => {
                    let rows: Vec<view_host::template::store::StoreEntry> =
                        state.store.entries().to_vec();
                    let mut data = view_host::template::preview::summarize(
                        &node,
                        &rows,
                        crate::assistant::project::events::now_ms(),
                    );
                    data.score = score;
                    data.shown = shown;
                    if cut_at.is_some() {
                        data.cut_note = Some("rendered the first 5,000 entries".to_owned());
                    }
                    let _ = diagnostics;
                    ai_host::tools::project::report::preview_text(&data)
                }
                other => crate::assistant::project::tools::diagnostics_text(
                    &diagnostics_of(&other)
                        .iter()
                        .map(dto_of)
                        .collect::<Vec<_>>(),
                ),
            };
            let _ = reply.send(ok_outcome(
                view_model::assistant::StepId::from_bytes([0; 16]),
                text,
            ));
            Vec::new()
        }
        PendingKind::Scrape => {
            let Some(reply) = pending.reply else {
                return Vec::new();
            };
            let text = match outcome {
                PreviewOutcome::Scraped { entries, .. } => {
                    let probes: Vec<ai_host::tools::project::report::ScrapeProbe> = entries
                        .into_iter()
                        .map(|probe| ai_host::tools::project::report::ScrapeProbe {
                            path: format!("{:?}", probe.id),
                            wants: probe.wants.unwrap_or(false),
                            millis: probe.millis,
                            fields: probe.fields,
                            dropped: probe.dropped,
                            diagnostics: probe.diagnostics.iter().map(dto_of).collect(),
                        })
                        .collect();
                    crate::assistant::project::tools::scraper_text(&probes)
                }
                other => crate::assistant::project::tools::diagnostics_text(
                    &diagnostics_of(&other)
                        .iter()
                        .map(dto_of)
                        .collect::<Vec<_>>(),
                ),
            };
            let _ = reply.send(ok_outcome(
                view_model::assistant::StepId::from_bytes([0; 16]),
                text,
            ));
            Vec::new()
        }
    }
}

fn diagnostics_of(outcome: &plugin_host::preview::PreviewOutcome) -> Vec<plugin_host::Diagnostic> {
    use plugin_host::preview::PreviewOutcome;
    match outcome {
        PreviewOutcome::Validated { diagnostics }
        | PreviewOutcome::Failed { diagnostics, .. }
        | PreviewOutcome::Scraped { diagnostics, .. } => diagnostics.clone(),
        PreviewOutcome::Rendered { diagnostics, .. } => diagnostics.clone(),
    }
}

/// The exact context snapshot, with at most fifty selected names.
#[must_use]
pub fn context_for(
    scope: engine_core::VfsPath,
    display_path: String,
    mode: Mode,
    show_hidden: bool,
    selected_names: Vec<String>,
) -> TurnContext {
    TurnContext {
        project: None,
        session: ai_host::ProjectSession {
            drafts_root: scope.clone(),
            user_plugins: scope.clone(),
            open: None,
        },
        scope,
        display_path,
        mode,
        platform: Platform::host(),
        selected_names: selected_names.into_iter().take(50).collect(),
        show_hidden,
        earlier: Vec::new(),
    }
}

/// Mints a Connection identity.
#[must_use]
pub fn mint_connection() -> ConnectionId {
    ConnectionId::from_bytes(mint_bytes())
}

/// Mints a Conversation identity.
#[must_use]
pub fn mint_conversation() -> ConversationId {
    ConversationId::from_bytes(mint_bytes())
}

fn mint_turn() -> TurnId {
    TurnId::from_bytes(mint_bytes())
}

fn mint_bytes() -> [u8; 16] {
    let counter = IDS.fetch_add(1, Ordering::SeqCst);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or_default();
    let mut bytes = [0u8; 16];
    let mixed = now.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ u128::from(counter);
    bytes.copy_from_slice(&mixed.to_le_bytes());
    bytes
}

/// The provider messages of a Retry, for tests.
#[must_use]
pub fn retry_messages(
    conversation: &view_model::assistant::Conversation,
) -> Vec<ai_host::ProviderMessage> {
    provider_messages(conversation)
}

/// Whether this conversation can start a Turn.
#[must_use]
pub fn can_start_turn(state: &AppState) -> bool {
    state.assistant.handle.is_some()
        && state.frame.assistant.chat.active.is_some()
        && state.location.is_some()
}

/// The instant the Turn started, for tests.
#[must_use]
pub fn turn_started_at(state: &AppState) -> Option<Instant> {
    state.assistant.turn_started
}

/// A Timeline item count, for the e2e scenarios.
#[must_use]
pub fn timeline_len(state: &AppState) -> usize {
    state.frame.assistant.chat.conversation.timeline.len()
}

/// The timeline's Step_Summary, when one exists.
#[must_use]
pub fn step_summary(state: &AppState) -> Option<&view_model::assistant::StepSummary> {
    state
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::StepSummary(summary) => Some(summary),
            _ => None,
        })
}

/// The tools this mode offers, exposed for the threading test.
#[must_use]
pub fn mode_tools(mode: Mode) -> Vec<ai_host::ToolSpec> {
    tools_for(mode)
}

/// The Settings a save commits, exposed for tests.
#[must_use]
pub fn settings_after_save(state: &AppState) -> Settings {
    let mut next = state.settings.clone();
    let previous = state.settings.assistant.clone();
    next.assistant =
        settings::AssistantSettings::from_panel_keeping_grants(&state.frame.assistant, &previous);
    next
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ai_host::provider::FakeModel;
    use engine_core::{Entry, EntryId, EntryKind, ProviderId, VfsPath};
    use proptest::prelude::*;
    use view_model::assistant::Mode;
    use view_model::attachment::{AttachmentKind, ImageType, InputSupport, Verdict};
    use view_model::selection::Selection;

    use super::*;

    fn mode() -> impl Strategy<Value = Mode> {
        prop_oneof![Just(Mode::Assist), Just(Mode::Plugin)]
    }

    // Feature: ai-panel, Property 9: Context projection and turn scope are exact snapshots
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn context_projection_and_turn_scope_are_exact_snapshots(
            provider in "[a-z]{1,8}",
            segments in prop::collection::vec("[a-z0-9]{1,8}", 0..6),
            display in "[a-zA-Z0-9/ ]{0,30}",
            mode in mode(),
            show_hidden in any::<bool>(),
            names in prop::collection::vec("[a-zA-Z0-9.]{1,12}", 0..120),
        ) {
            let native = std::env::temp_dir().join(segments.join("/"));
            let scope = engine_core::VfsPath::new(
                engine_core::ProviderId::new(provider),
                &native,
            ).expect("an absolute path");

            let snapshot = context_for(
                scope.clone(),
                display.clone(),
                mode,
                show_hidden,
                names.clone(),
            );

            prop_assert_eq!(&snapshot.scope, &scope);
            prop_assert_eq!(&snapshot.display_path, &display);
            prop_assert_eq!(snapshot.mode, mode);
            prop_assert_eq!(snapshot.show_hidden, show_hidden);
            prop_assert_eq!(snapshot.selected_names.len(), names.len().min(50));
            prop_assert_eq!(
                &snapshot.selected_names,
                &names.iter().take(50).cloned().collect::<Vec<_>>()
            );

            // The copy owns its scope and names: a later change to the inputs
            // cannot alter a Turn's context.
            let mut later = names.clone();
            later.push("later".to_owned());
            let mut later_scope = scope.clone();
            if let Some(parent) = scope.parent() {
                later_scope = parent;
            }
            let _ = (later, later_scope);
            prop_assert_eq!(&snapshot.scope, &scope);
            prop_assert_eq!(snapshot.selected_names.len(), names.len().min(50));
        }
    }

    #[test]
    fn removing_a_connection_drops_it_from_the_panel_and_the_settings() {
        let root =
            std::env::temp_dir().join(format!("morph-remove-connection-{}", std::process::id()));
        let config_dir = crate::config::ConfigDir {
            root: root.clone(),
            data_dir: root.clone(),
            settings_file: root.join("settings.toml"),
            user_plugins: root.join("plugins"),
        };
        let mut state = AppState::new(Vec::new(), config_dir);
        let connection = Connection {
            id: ConnectionId::from_bytes([7; 16]),
            label: "OpenCode Go".to_owned(),
            provider: view_model::assistant::Provider::OpenCodeGo,
            base_url: "http://127.0.0.1:11434".to_owned(),
            model_id: "deepseek-v4.1-flash".to_owned(),
        };
        state
            .frame
            .assistant
            .chat
            .set_connections(vec![connection.clone()], Some(connection.id));
        state.frame.assistant.screen = PanelScreen::Chat;
        state.settings.assistant.connections =
            vec![settings::ConnectionSetting::from_connection(&connection)];
        state.settings.assistant.active_connection = Some(settings::id_text(connection.id));
        // The file on disk already holds the connection, as it does once a
        // connection has been saved; the removal is what changes it.
        state.settings_stored = state.settings.clone();

        let commands = reply(
            &mut state,
            Reply::AssistantConnectionRemoved {
                id: connection.id,
                result: Ok(()),
            },
        );

        assert!(
            state.frame.assistant.chat.connections.is_empty(),
            "the removed connection is still listed: {:?}",
            state.frame.assistant.chat.connections
        );
        assert_eq!(state.frame.assistant.chat.active, None);
        assert_eq!(state.frame.assistant.screen, PanelScreen::Empty);
        assert!(state.settings.assistant.connections.is_empty());
        assert!(
            commands
                .iter()
                .any(|command| matches!(command, Command::StoreSettings { .. })),
            "the removal was not persisted"
        );
    }

    fn test_handle() -> ai_host::AssistantHandle {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime to start the assistant");
        let (handle, _events) = runtime
            .block_on(async { ai_host::start(Arc::new(FakeModel::with_script(Vec::new()))) });
        handle
    }

    fn path(name: &str) -> VfsPath {
        VfsPath::new(
            ProviderId::new(crate::engine::PROVIDER_ID),
            std::env::temp_dir().join(format!("morph-attachments/{name}")),
        )
        .expect("an absolute path")
    }

    fn entry(index: usize, name: String, kind: EntryKind, size: Option<u64>) -> Entry {
        Entry {
            id: EntryId::new(format!("entry-{index}")),
            path: path(&name),
            display_name: name,
            kind,
            size,
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        }
    }

    /// A Shell with an open Location, a connected model and the given
    /// selected entries, so `plan_selection` and `start_turn_with` see the
    /// same state the panel draws.
    fn shell(
        handle: ai_host::AssistantHandle,
        entries: Vec<(plugin_host::SessionId, Entry)>,
        inputs: InputSupport,
    ) -> AppState {
        let root = std::env::temp_dir().join("morph-attachments-tests");
        let config_dir = crate::config::ConfigDir {
            root: root.clone(),
            data_dir: root.join("data"),
            settings_file: root.join("settings.toml"),
            user_plugins: root.join("plugins"),
        };
        let mut state = AppState::new(Vec::new(), config_dir);
        state.assistant.handle = Some(handle);
        state.location = Some(
            VfsPath::new(
                ProviderId::new(crate::engine::PROVIDER_ID),
                root.join("scope"),
            )
            .expect("an absolute path"),
        );
        let connection = Connection {
            id: ConnectionId::from_bytes([3; 16]),
            label: "Test model".to_owned(),
            provider: view_model::assistant::Provider::OpenAi,
            base_url: "http://127.0.0.1".to_owned(),
            model_id: "test-model".to_owned(),
        };
        state
            .frame
            .assistant
            .chat
            .set_connections(vec![connection.clone()], Some(connection.id));
        state.frame.assistant.screen = PanelScreen::Chat;
        state.frame.assistant.inputs = inputs;
        state.frame.assistant.inputs_known = true;
        state.entries.location = entries;
        state.selection = Selection::from_parts(
            state
                .entries
                .location
                .iter()
                .map(|(id, _)| view_model::action::SessionId::from(id.clone())),
            None,
            None,
        );
        state
    }

    #[test]
    fn annotated_names_state_what_happened_to_every_selected_entry() {
        let plan = vec![
            PlannedSelection {
                name: "note.txt".to_owned(),
                verdict: Verdict::Send(AttachmentKind::Text),
                request: Some(crate::command::AttachmentRequest {
                    path: path("note.txt"),
                    name: "note.txt".to_owned(),
                    kind: AttachmentKind::Text,
                }),
            },
            PlannedSelection {
                name: "picture.png".to_owned(),
                verdict: Verdict::Unsupported(AttachmentKind::Image(ImageType::Png)),
                request: None,
            },
            PlannedSelection {
                name: "docs".to_owned(),
                verdict: Verdict::ByPath,
                request: None,
            },
        ];

        assert_eq!(
            annotated_names(&plan),
            [
                "note.txt  [attached]",
                "picture.png  [not supported: this model does not read images]",
                "docs  [read by path]",
            ]
        );
    }

    #[test]
    fn sync_context_items_emits_no_message_when_the_list_is_unchanged() {
        let mut state = shell(
            test_handle(),
            vec![(
                plugin_host::SessionId::new("one"),
                entry(0, "note.txt".to_owned(), EntryKind::File, Some(4)),
            )],
            InputSupport::default(),
        );

        sync_context_items(&mut state);

        assert_eq!(state.frame.assistant.context_items.len(), 1);
        assert_eq!(state.frame.assistant.context_items[0].name, "note.txt");
        let before = state.frame.assistant.context_items.clone();
        assert!(
            sync_context_items(&mut state).is_empty(),
            "the same list must not be sent twice"
        );
        assert_eq!(state.frame.assistant.context_items, before);
    }

    #[test]
    fn sync_context_items_caps_the_panel_at_two_hundred_items() {
        let entries: Vec<_> = (0..205)
            .map(|index| {
                (
                    plugin_host::SessionId::new(format!("entry-{index}")),
                    entry(index, format!("f{index}.txt"), EntryKind::File, Some(1)),
                )
            })
            .collect();
        let mut state = shell(test_handle(), entries, InputSupport::default());

        sync_context_items(&mut state);

        let items = &state.frame.assistant.context_items;
        assert_eq!(items.len(), MAX_CONTEXT_ITEMS);
        assert_eq!(items.first().map(|item| item.name.as_str()), Some("f0.txt"));
        assert_eq!(
            items.last().map(|item| item.name.as_str()),
            Some("f199.txt"),
            "the cap keeps the first two hundred in view order"
        );
    }

    fn size() -> impl Strategy<Value = Option<u64>> {
        prop_oneof![
            Just(None),
            (0u64..4_096).prop_map(Some),
            (90_000u64..120_000).prop_map(Some),
            (260_000u64..300_000).prop_map(Some),
            (10_500_000u64..11_000_000).prop_map(Some),
        ]
    }

    fn inputs() -> impl Strategy<Value = InputSupport> {
        let images = prop::collection::vec(
            prop_oneof![
                Just(ImageType::Png),
                Just(ImageType::Jpeg),
                Just(ImageType::Gif),
                Just(ImageType::Webp),
            ],
            0..5,
        );
        (images, any::<bool>(), any::<bool>(), any::<bool>()).prop_map(
            |(images, pdf, audio, video)| InputSupport {
                images,
                pdf,
                audio,
                video,
            },
        )
    }

    // Feature: ai-panel, Property 5: attachments are exactly the panel's
    // attached files
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn the_shell_sends_exactly_the_files_the_panel_marks_attached(
            candidates in prop::collection::vec((0u8..8, size(), any::<bool>()), 1..12),
            support in inputs(),
        ) {
            let extensions = ["txt", "pdf", "png", "jpg", "mp3", "mp4", "zip", ""];
            let entries: Vec<_> = candidates
                .into_iter()
                .enumerate()
                .map(|(index, (extension, bytes, folder))| {
                    let suffix = extensions[extension as usize];
                    let name = if suffix.is_empty() {
                        format!("f{index}")
                    } else {
                        format!("f{index}.{suffix}")
                    };
                    let kind = if folder {
                        EntryKind::Directory
                    } else {
                        EntryKind::File
                    };
                    (
                        plugin_host::SessionId::new(format!("s-{index}")),
                        entry(index, name, kind, bytes),
                    )
                })
                .collect();
            let mut state = shell(test_handle(), entries, support);
            sync_context_items(&mut state);

            let verdicts = state.frame.assistant.context_verdicts();
            let expected_notes: Vec<String> = state
                .frame
                .assistant
                .context_items
                .iter()
                .zip(&verdicts)
                .map(|(item, verdict)| {
                    let note = verdict.reason().unwrap_or_else(|| "attached".to_owned());
                    format!("{}  [{note}]", item.name)
                })
                .collect();
            let attached: Vec<_> = state
                .frame
                .assistant
                .context_items
                .iter()
                .zip(&verdicts)
                .filter(|(_, verdict)| verdict.is_sent())
                .collect();
            let expected_names: Vec<String> =
                attached.iter().map(|(item, _)| item.name.clone()).collect();
            let expected_kinds: Vec<AttachmentKind> = verdicts
                .iter()
                .filter_map(|verdict| match verdict {
                    Verdict::Send(kind) => Some(*kind),
                    _ => None,
                })
                .collect();
            let expected_paths: Vec<_> = attached
                .iter()
                .map(|(item, _)| {
                    state
                        .entries
                        .location
                        .iter()
                        .find(|(id, _)| id.as_str() == item.key)
                        .map(|(_, entry)| entry.path.clone())
                        .expect("the panel item names a live entry")
                })
                .collect();

            let commands = start_turn_with(&mut state, false);
            let (attachments, notes) = commands
                .into_iter()
                .find_map(|command| match command {
                    Command::AssistantStartTurn { attachments, context, .. } => {
                        Some((attachments, context.selected_names))
                    }
                    _ => None,
                })
                .expect("the Turn was started");

            prop_assert_eq!(notes, expected_notes, "the model saw each verdict");
            prop_assert_eq!(
                attachments.iter().map(|request| request.name.clone()).collect::<Vec<_>>(),
                expected_names,
                "the Shell sent other files than the panel marked attached"
            );
            prop_assert_eq!(
                attachments.iter().map(|request| request.path.clone()).collect::<Vec<_>>(),
                expected_paths,
                "an attachment pointed at another file"
            );
            prop_assert_eq!(
                attachments.iter().map(|request| request.kind).collect::<Vec<_>>(),
                expected_kinds
            );
        }
    }
}
