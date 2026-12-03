//! The assistant panel's pure reducer and key interceptor.

use crate::frame::assistant::message::PanelMessage;
use crate::frame::assistant::project_reduce;
use crate::frame::assistant::state::{
    Catalog, ChatState, PanelFocus, PanelLayout, PanelPopover, PanelScreen, SetupState, SetupStep,
    clamp_width,
};
use crate::frame::keymap::{self, FrameCommand, InTextField, KeyChord, KeyName};
use crate::frame::message::{Effect, FieldSlot};
use crate::frame::state::{FocusRegion, FrameState};

/// What a panel message asks the shell to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelEffect {
    /// A widget effect for Iced, such as focusing the composer.
    Widget(Effect),
    /// Store the panel's open state and width in the Settings_File.
    PersistSettings,
    /// Test the connection the setup screen describes.
    TestConnection {
        /// The test generation, so a stale result can be dropped.
        generation: u64,
    },
    /// Save the connection the model step describes.
    SaveConnection {
        /// The setup generation.
        generation: u64,
    },
    /// Start a Turn with the composer's text.
    SendTurn {
        /// The trimmed text.
        text: String,
    },
    /// Stop the running Turn.
    StopTurn,
    /// Save the open Conversation through the Chat_Store.
    SaveConversation,
    /// Make this connection active.
    SetActiveConnection(view_model::assistant::ConnectionId),
    /// Open an `http` or `https` link through the Opener.
    OpenUrl(String),
    /// Resolve and select an inline-code file link.
    OpenFile(String),
    /// An error card's action.
    CardAction(view_model::assistant::ErrorAction),
    /// An Approval_Card's decision.
    CardDecision {
        /// The card being answered.
        id: view_model::assistant::DecisionId,
        /// The answer.
        decision: view_model::assistant::ApprovalDecision,
    },
    /// Revoke one Folder_Grant.
    RevokeGrant {
        /// The Capability to revoke.
        capability: view_model::assistant::Capability,
        /// The folder it applies to.
        folder: String,
    },
    /// Open one saved Conversation.
    HistoryOpen(view_model::assistant::ConversationId),
    /// Rename one saved Conversation.
    HistoryRename {
        /// The Conversation.
        id: view_model::assistant::ConversationId,
        /// The trimmed title.
        title: String,
    },
    /// Delete one saved Conversation.
    HistoryDelete(view_model::assistant::ConversationId),
    /// Delete every saved Conversation.
    HistoryClearAll,
    /// Load the History list when it is first opened.
    LoadHistory,
    /// Make one Connection active.
    ConnectionSetActive(view_model::assistant::ConnectionId),
    /// Edit one Connection.
    ConnectionEdit(view_model::assistant::ConnectionId),
    /// Remove one Connection.
    ConnectionRemove(view_model::assistant::ConnectionId),
    /// A success card's button.
    SuccessAction(view_model::assistant::SuccessActionKind),
    /// List one Connection's models with its saved key.
    LoadModels(view_model::assistant::ConnectionId),
    /// One Connection's model changed and it became active: store it.
    ConnectionModelChanged(view_model::assistant::ConnectionId),
    /// Take one entry out of the selection in the view.
    DeselectContextItem(String),
    /// Open one plugin as a project.
    OpenProject(String),
    /// Delete a plugin the user owns, after confirmation.
    DeletePlugin(String),
    /// Fork one plugin into a new project.
    ForkProject {
        /// The plugin to copy.
        source: String,
        /// The id of the copy.
        new_id: String,
    },
    /// Create a project from a Starter.
    CreateProject {
        /// The display name; the Shell derives the id.
        name: String,
        /// The Starter.
        starter: view_model::project::Starter,
    },
    /// Save the open project through the Save card.
    SaveProject,
    /// Revert the open project to its Saved_Plugin.
    RevertProject,
    /// Discard the open, never-saved project.
    DiscardProject,
    /// Close the open project, keeping its Draft.
    CloseProject,
    /// Remove a plugin's grant of one Permission.
    RevokePermission {
        /// The plugin id.
        plugin: String,
        /// The Permission's manifest name.
        permission: String,
    },
}

/// The result of offering a key event to the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyOutcome {
    /// The panel handled the key; the frame must not see it.
    Handled(Vec<PanelEffect>),
    /// The key belongs to the frame's existing keymap.
    Pass,
}

/// Applies one panel message. Total: no state or message panics.
///
/// While a frame dialog is open the panel ignores every message
/// (Requirement 3.13).
pub fn reduce(state: &mut FrameState, message: PanelMessage) -> Vec<PanelEffect> {
    if state.captures_input() {
        return Vec::new();
    }

    match message {
        PanelMessage::Toggle => {
            if state.assistant.open {
                close(state)
            } else {
                open(state)
            }
        }
        PanelMessage::Close => close(state),
        PanelMessage::DividerPressed => {
            state.assistant.dragging = true;
            Vec::new()
        }
        PanelMessage::DividerMoved { width } => {
            state.assistant.stored_width = clamp_width(width);
            Vec::new()
        }
        PanelMessage::DragEnded => {
            state.assistant.dragging = false;
            vec![PanelEffect::PersistSettings]
        }
        PanelMessage::Focus(focus) => focus_panel(state, focus),
        PanelMessage::PointerPressed { inside } => {
            if !state.assistant.open {
                return Vec::new();
            }
            // Iced moves its own widget focus on the same press, so no blur
            // effect is needed: one here would also unfocus a field the press
            // just focused, such as the filter.
            if inside {
                // A press on the composer claims it right after this message,
                // through the editor's click action.
                state.assistant.focus = PanelFocus::Header;
                state.focus = FocusRegion::ViewArea;
            } else {
                state.assistant.focus = PanelFocus::Outside;
                if matches!(
                    state.assistant.popover,
                    Some(PanelPopover::Models | PanelPopover::Effort | PanelPopover::Context)
                ) {
                    state.assistant.popover = None;
                }
            }
            Vec::new()
        }
        PanelMessage::ComposerChanged(text) => {
            if state.assistant.open {
                state.assistant.composer = text;
                state
                    .assistant
                    .composer_editor
                    .set_text(&state.assistant.composer);
                state.assistant.focus = PanelFocus::Composer;
            }
            Vec::new()
        }
        PanelMessage::ComposerAction(action) => {
            if !state.assistant.open {
                return Vec::new();
            }
            state.assistant.composer_editor.perform(action);
            state.assistant.composer = state.assistant.composer_editor.text();
            state.assistant.focus = PanelFocus::Composer;
            Vec::new()
        }
        PanelMessage::ComposerImagePasted {
            width,
            height,
            rgba,
        } => {
            if !state.assistant.open || state.assistant.chat.running {
                return Vec::new();
            }
            state.assistant.next_pasted_image = state.assistant.next_pasted_image.wrapping_add(1);
            let id = state.assistant.next_pasted_image;
            state
                .assistant
                .pasted_images
                .push(crate::frame::assistant::state::PastedImage {
                    id,
                    width,
                    height,
                    rgba,
                });
            state.assistant.focus = PanelFocus::Composer;
            Vec::new()
        }
        PanelMessage::ComposerImageRemoved(id) => {
            state
                .assistant
                .pasted_images
                .retain(|image| image.id != id);
            Vec::new()
        }
        PanelMessage::ComposerSubmitted | PanelMessage::SendPressed => send(state),
        PanelMessage::ComposerNewline => {
            if state.assistant.open && !state.assistant.chat.running {
                state.assistant.composer.push('\n');
                state
                    .assistant
                    .composer_editor
                    .set_text(&state.assistant.composer);
                state.assistant.focus = PanelFocus::Composer;
            }
            Vec::new()
        }
        PanelMessage::StopPressed => stop(state),
        PanelMessage::Connect => connect(state),
        PanelMessage::Escape => escape(state),

        PanelMessage::SetupChooseProvider(provider) => {
            let Some(setup) = state.assistant.setup.as_mut() else {
                return Vec::new();
            };
            setup.choose(provider);
            state.assistant.focus = PanelFocus::Header;
            Vec::new()
        }
        PanelMessage::SetupBack => setup_back(state),
        PanelMessage::SetupCancel => setup_cancel(state),
        PanelMessage::SetupLabelChanged(label) => setup_label(state, label),
        PanelMessage::SetupBaseUrlChanged(url) => setup_base_url(state, url),
        PanelMessage::SetupKeyChanged { length } => {
            if let Some(setup) = state.assistant.setup.as_mut() {
                setup.key = crate::frame::assistant::state::KeyProjection {
                    length,
                    visible: setup.key.visible,
                };
                setup.error = None;
            }
            Vec::new()
        }
        PanelMessage::SetupKeyVisibilityToggled => {
            if let Some(setup) = state.assistant.setup.as_mut() {
                setup.key.visible = !setup.key.visible;
            }
            Vec::new()
        }
        PanelMessage::SetupSecretInput(_) => Vec::new(),
        PanelMessage::SetupTestRequested => setup_test(state),
        PanelMessage::SetupTested {
            generation,
            models,
            listing_supported,
            suggested_default,
        } => {
            let Some(setup) = state.assistant.setup.as_mut() else {
                return Vec::new();
            };
            if !setup.test_succeeded(generation, models, listing_supported, suggested_default) {
                return Vec::new();
            }
            state.assistant.focus = PanelFocus::Header;
            // A provider that lists models is saved at once with the chosen
            // default; the model is changed later from the composer's picker.
            // Only a provider that cannot list stays on the model step, where
            // the id is typed.
            if setup.listing_supported && setup.start_save() {
                return vec![PanelEffect::SaveConnection {
                    generation: setup.generation,
                }];
            }
            Vec::new()
        }
        PanelMessage::SetupTestFailed {
            generation,
            message,
        } => {
            if let Some(setup) = state.assistant.setup.as_mut() {
                setup.test_failed(generation, message);
            }
            Vec::new()
        }
        PanelMessage::SetupModelFilterChanged(filter) => {
            if let Some(setup) = state.assistant.setup.as_mut() {
                setup.model_search = filter;
            }
            Vec::new()
        }
        PanelMessage::SetupModelSelected(id) => {
            if let Some(setup) = state.assistant.setup.as_mut() {
                setup.selected_model = Some(id);
            }
            Vec::new()
        }
        PanelMessage::SetupModelIdChanged(id) => {
            if let Some(setup) = state.assistant.setup.as_mut() {
                setup.model_id = id;
            }
            Vec::new()
        }
        PanelMessage::SetupSaveRequested => setup_save(state),
        PanelMessage::SetupSessionOnlyKey => {
            if let Some(setup) = state.assistant.setup.as_mut() {
                setup.session_only = true;
            }
            Vec::new()
        }
        PanelMessage::SetupSaveFailed(message) => {
            if let Some(setup) = state.assistant.setup.as_mut() {
                // The failure shows where the user acted: Connect for a
                // listing provider, Save on the typed-model step otherwise.
                setup.step = if setup.listing_supported {
                    SetupStep::Credentials
                } else {
                    SetupStep::Model
                };
                setup.error = Some(message);
            }
            Vec::new()
        }
        PanelMessage::SetupSaved(connection) => setup_saved(state, connection),

        PanelMessage::ModeChanged(mode) => mode_changed(state, mode),
        PanelMessage::ConnectionChosen(id) => match id {
            Some(id) => {
                state.assistant.chat.active = Some(id);
                vec![PanelEffect::SetActiveConnection(id)]
            }
            None => connect(state),
        },
        PanelMessage::NewChat => new_chat(state),
        PanelMessage::OpenSettings => {
            remember_return_screen(state);
            state.assistant.screen = PanelScreen::Settings;
            state.assistant.focus = PanelFocus::Header;
            Vec::new()
        }
        PanelMessage::OpenHistory => {
            remember_return_screen(state);
            state.assistant.screen = PanelScreen::History;
            state.assistant.focus = PanelFocus::Header;
            vec![PanelEffect::LoadHistory]
        }
        PanelMessage::TranscriptScrolledUp => {
            state.assistant.chat.autoscroll = false;
            Vec::new()
        }
        PanelMessage::ScrollToBottom => {
            state.assistant.chat.autoscroll = true;
            state.assistant.chat.new_messages = false;
            vec![PanelEffect::Widget(Effect::SnapTranscript)]
        }
        PanelMessage::TranscriptScrolled { offset, max } => {
            let chat = &mut state.assistant.chat;
            let offset = i32::try_from(offset).unwrap_or(i32::MAX);
            let at_bottom = max.saturating_sub(offset.unsigned_abs()) <= SCROLL_SLACK;
            // Only a move upward is the user leaving the bottom: content that
            // grows under a still reader changes `max`, never the offset.
            if offset + 4 < chat.scroll_y && !at_bottom {
                chat.autoscroll = false;
            }
            if at_bottom {
                chat.autoscroll = true;
                chat.new_messages = false;
            }
            chat.scroll_y = offset;
            Vec::new()
        }
        PanelMessage::StepSummaryToggled(position) => {
            let expanded = &mut state.assistant.chat.expanded_summaries;
            if !expanded.remove(&position) {
                expanded.insert(position);
            }
            Vec::new()
        }
        PanelMessage::ProjectGroupToggled(position) => {
            let expanded = &mut state.assistant.chat.expanded_project_groups;
            if !expanded.remove(&position) {
                expanded.insert(position);
            }
            Vec::new()
        }
        PanelMessage::LiveStepsToggled => {
            let chat = &mut state.assistant.chat;
            chat.live_expanded = !chat.live_expanded;
            Vec::new()
        }
        PanelMessage::HistoryRenameCancel => {
            state.assistant.history.rename_draft = None;
            Vec::new()
        }
        PanelMessage::HistoryDeleteCancel => {
            state.assistant.history.confirming = None;
            Vec::new()
        }
        PanelMessage::HistoryClearCancel => {
            state.assistant.history.confirming_clear = false;
            Vec::new()
        }
        PanelMessage::ConnectionRemoveCancel => {
            state.assistant.settings.confirming_remove = None;
            Vec::new()
        }
        PanelMessage::PrivacyToggled => {
            let settings = &mut state.assistant.settings;
            settings.privacy_expanded = !settings.privacy_expanded;
            Vec::new()
        }
        PanelMessage::StepToggled(id) => {
            if !state.assistant.chat.expanded_steps.remove(&id) {
                state.assistant.chat.expanded_steps.insert(id);
            }
            Vec::new()
        }
        PanelMessage::TurnStarted { turn } => {
            state.assistant.chat.start_turn(turn, 0);
            state.assistant.focus = PanelFocus::Composer;
            follow(state)
        }
        PanelMessage::TurnText(delta) => {
            state.assistant.chat.push_text(&delta);
            follow(state)
        }
        PanelMessage::TurnReasoning(delta) => {
            state.assistant.chat.push_reasoning(&delta);
            Vec::new()
        }
        PanelMessage::TurnStepStarted(step) => {
            state.assistant.chat.step_started(step);
            follow(state)
        }
        PanelMessage::TurnStepFinished {
            id,
            outcome,
            duration_ms,
        } => {
            state.assistant.chat.step_finished(id, outcome, duration_ms);
            Vec::new()
        }
        PanelMessage::TurnStatus(label) => {
            state.assistant.chat.set_status(label);
            Vec::new()
        }
        PanelMessage::TurnWarning(text) => {
            state.assistant.chat.push_warning(text);
            Vec::new()
        }
        PanelMessage::TurnApproval(card) => {
            let opening = card.is_open();
            let id = card.id;
            // Only a decided or outcome-bearing update replaces the card with
            // the same decision id. A fresh open card appends, even when an
            // earlier turn used the same id, so neither question is lost.
            //
            // The gate can deliver one open card twice, as a turn event and
            // again with the approval request, and the second copy can arrive
            // after the card is already decided. A question is the same one
            // when the id, the heading and the rows agree; only the decision
            // and the outcomes differ, so an open copy of a question already
            // in the transcript is ignored instead of appended again.
            let timeline = &mut state.assistant.chat.conversation.timeline;
            let duplicate_open = opening
                && timeline.iter().any(|item| {
                    matches!(item, view_model::assistant::TimelineItem::Approval(existing)
                        if existing.id == id
                            && existing.title == card.title
                            && existing.rows == card.rows)
                });
            let existing = if opening {
                None
            } else {
                timeline.iter().position(|item| {
                    matches!(item, view_model::assistant::TimelineItem::Approval(existing) if existing.id == card.id)
                })
            };
            if !duplicate_open {
                match existing {
                    Some(index) => {
                        timeline[index] = view_model::assistant::TimelineItem::Approval(card);
                    }
                    None => timeline.push(view_model::assistant::TimelineItem::Approval(card)),
                }
            }
            let mut effects = follow(state);
            if opening {
                state.assistant.card_cursor = 0;
                // The question takes the keyboard only from someone already in
                // the panel: the composer lets go so that Enter and the arrows
                // reach the answers. A person working in the view keeps their
                // keys, so an Enter meant to open a file cannot approve a plan.
                if state.assistant.focus.is_inside() {
                    state.assistant.focus = PanelFocus::Card(id);
                    effects.push(PanelEffect::Widget(Effect::BlurFields));
                }
            }
            effects
        }
        PanelMessage::TurnSuccess(card) => {
            state
                .assistant
                .chat
                .conversation
                .timeline
                .push(view_model::assistant::TimelineItem::Success(card));
            follow(state)
        }
        PanelMessage::TurnError(card) => {
            state.assistant.chat.push_error(card);
            follow(state)
        }
        PanelMessage::TurnEnded { end, duration_ms } => {
            state.assistant.chat.end_turn(end, duration_ms, 0);
            let mut effects = follow(state);
            effects.push(PanelEffect::SaveConversation);
            effects
        }
        PanelMessage::CardAction(action) => vec![PanelEffect::CardAction(action)],
        PanelMessage::CardDecision { id, decision } => {
            // Only an open card with this exact id resolves; a stale or
            // replayed decision does nothing (Requirements 17.3, 19.3).
            let timeline = &mut state.assistant.chat.conversation.timeline;
            let Some(view_model::assistant::TimelineItem::Approval(card)) =
                timeline.iter_mut().find(
                    |item| matches!(item, view_model::assistant::TimelineItem::Approval(card) if card.id == id),
                )
            else {
                return Vec::new();
            };
            if !card.is_open() {
                return Vec::new();
            }
            card.decision = Some(decision);
            let mut effects = vec![PanelEffect::CardDecision { id, decision }];
            if state.assistant.focus == PanelFocus::Card(id) {
                // The answer is given: typing resumes where it left off.
                state.assistant.focus = PanelFocus::Composer;
                effects.push(PanelEffect::Widget(Effect::FocusField(
                    FieldSlot::PanelComposer,
                )));
            }
            effects
        }
        PanelMessage::CardCursorMoved(delta) => {
            let count = state
                .assistant
                .open_card()
                .map_or(0, |card| card.options().len());
            if count > 0 {
                let moved =
                    i64::try_from(state.assistant.card_cursor).unwrap_or(0) + i64::from(delta);
                let count = i64::try_from(count).unwrap_or(1);
                state.assistant.card_cursor = usize::try_from(moved.rem_euclid(count)).unwrap_or(0);
            }
            Vec::new()
        }
        PanelMessage::CardPartToggled { id, part } => {
            let opened = &mut state.assistant.opened_card_parts;
            match opened.iter().position(|entry| *entry == (id, part)) {
                Some(index) => {
                    opened.remove(index);
                }
                None => opened.push((id, part)),
            }
            Vec::new()
        }
        PanelMessage::RevokeGrant { capability, folder } => {
            vec![PanelEffect::RevokeGrant { capability, folder }]
        }
        PanelMessage::GrantsChanged(rows) => {
            state.assistant.settings.grants = rows;
            Vec::new()
        }
        PanelMessage::PrivacyChanged {
            records,
            total_bytes,
        } => {
            state.assistant.settings.privacy = records;
            state.assistant.settings.privacy_total = total_bytes;
            Vec::new()
        }
        PanelMessage::HistoryChanged(rows) => {
            state.assistant.history.rows = rows;
            state.assistant.history.confirming = None;
            state.assistant.history.confirming_clear = false;
            Vec::new()
        }
        PanelMessage::HistoryOpen(id) => vec![PanelEffect::HistoryOpen(id)],
        PanelMessage::HistoryRename { id, title } => {
            let title = title.trim().to_owned();
            if title.is_empty() || title.chars().count() > 60 {
                return Vec::new();
            }
            vec![PanelEffect::HistoryRename { id, title }]
        }
        PanelMessage::HistoryDelete(id) => {
            if state.assistant.history.confirming == Some(id) {
                state.assistant.history.confirming = None;
                vec![PanelEffect::HistoryDelete(id)]
            } else {
                state.assistant.history.confirming = Some(id);
                Vec::new()
            }
        }
        PanelMessage::HistoryClearAll => {
            if state.assistant.history.confirming_clear {
                state.assistant.history.confirming_clear = false;
                vec![PanelEffect::HistoryClearAll]
            } else {
                state.assistant.history.confirming_clear = true;
                Vec::new()
            }
        }
        PanelMessage::ConnectionSetActive(id) => {
            state.assistant.chat.active = Some(id);
            state.assistant.inputs_known = false;
            state.assistant.inputs_loading = false;
            vec![PanelEffect::ConnectionSetActive(id)]
        }
        PanelMessage::ConnectionEdit(id) => vec![PanelEffect::ConnectionEdit(id)],
        PanelMessage::ConnectionRemove(id) => {
            if state.assistant.settings.confirming_remove == Some(id) {
                state.assistant.settings.confirming_remove = None;
                vec![PanelEffect::ConnectionRemove(id)]
            } else {
                state.assistant.settings.confirming_remove = Some(id);
                Vec::new()
            }
        }
        PanelMessage::HistoryRenameDraft { id, title } => {
            state.assistant.history.rename_draft = Some((id, title));
            Vec::new()
        }
        PanelMessage::SuccessActionPressed(kind) => vec![PanelEffect::SuccessAction(kind)],
        PanelMessage::LinkPressed(target) => vec![PanelEffect::OpenUrl(target)],
        PanelMessage::FileLinkPressed(path) => vec![PanelEffect::OpenFile(path)],
        PanelMessage::FileLinksResolved(paths) => {
            state.assistant.chat.resolved_file_links = paths.into_iter().collect();
            Vec::new()
        }
        PanelMessage::ConnectionsChanged {
            connections,
            active,
        } => {
            state.assistant.chat.set_connections(connections, active);
            Vec::new()
        }
        PanelMessage::PluginFolderChanged(folder) => {
            state.assistant.chat.plugin_folder = Some(folder);
            Vec::new()
        }
        PanelMessage::ModelPickerToggled => toggle_model_picker(state),
        PanelMessage::EffortToggled => {
            let levels = state.assistant.efforts.clone();
            if let Some(first) = levels.first()
                && !levels.iter().any(|level| level == &state.assistant.effort)
            {
                state.assistant.effort = first.clone();
            }
            state.assistant.popover = if state.assistant.popover == Some(PanelPopover::Effort) {
                None
            } else {
                Some(PanelPopover::Effort)
            };
            Vec::new()
        }
        PanelMessage::EffortChosen(effort) => {
            state.assistant.effort = effort;
            state.assistant.popover = None;
            Vec::new()
        }
        PanelMessage::ContextItemsChanged(items) => {
            state.assistant.context_items = items;
            if state.assistant.context_items.is_empty()
                && state.assistant.popover == Some(PanelPopover::Context)
            {
                state.assistant.popover = None;
            }
            // Which files the model reads is only worth a network call once
            // something selected could be one of them.
            let wants_inputs = state
                .assistant
                .context_items
                .iter()
                .any(|item| item.kind.is_some_and(|kind| kind.needs_catalog()));
            match state.assistant.chat.active {
                Some(active)
                    if wants_inputs
                        && !state.assistant.inputs_known
                        && !state.assistant.inputs_loading =>
                {
                    state.assistant.inputs_loading = true;
                    vec![PanelEffect::LoadModels(active)]
                }
                _ => Vec::new(),
            }
        }
        PanelMessage::InputsLoaded(inputs) => {
            state.assistant.inputs = inputs;
            state.assistant.inputs_known = true;
            state.assistant.inputs_loading = false;
            Vec::new()
        }
        PanelMessage::ContextToggled => {
            if state.assistant.context_items.is_empty() {
                return Vec::new();
            }
            state.assistant.popover = if state.assistant.popover == Some(PanelPopover::Context) {
                None
            } else {
                Some(PanelPopover::Context)
            };
            Vec::new()
        }
        PanelMessage::ContinuePressed => {
            if state.assistant.chat.running {
                return Vec::new();
            }
            state.assistant.composer = "Continue".to_owned();
            state.assistant.composer_editor.set_text("Continue");
            send(state)
        }
        PanelMessage::ContextItemRemoved(key) => {
            // Optimistic: the Shell confirms by sending the new selection.
            state.assistant.context_items.retain(|item| item.key != key);
            if state.assistant.context_items.is_empty() {
                state.assistant.popover = None;
            }
            vec![PanelEffect::DeselectContextItem(key)]
        }
        PanelMessage::EffortsLoaded(efforts) => {
            state.assistant.efforts = efforts;
            if let Some(first) = state.assistant.efforts.first().cloned()
                && !state
                    .assistant
                    .efforts
                    .iter()
                    .any(|level| level == &state.assistant.effort)
            {
                state.assistant.effort = first;
            }
            Vec::new()
        }
        PanelMessage::ModelSearchChanged(search) => {
            if state.assistant.popover == Some(PanelPopover::Models) {
                state.assistant.model_search = search;
                state.assistant.focus = PanelFocus::ModelSearch;
            }
            Vec::new()
        }
        PanelMessage::ModelChosen { connection, model } => choose_model(state, connection, model),
        PanelMessage::ModelsRetry(id) => {
            if !state
                .assistant
                .chat
                .connections
                .iter()
                .any(|row| row.id == id)
            {
                return Vec::new();
            }
            state.assistant.chat.catalogs.insert(id, Catalog::Loading);
            vec![PanelEffect::LoadModels(id)]
        }
        PanelMessage::ModelsLoaded { connection, result } => {
            if !state
                .assistant
                .chat
                .connections
                .iter()
                .any(|row| row.id == connection)
            {
                return Vec::new();
            }
            let current = state.assistant.chat.catalogs.get(&connection);
            match result {
                Ok(models) => {
                    // A refresh that lists the same models changes nothing.
                    if matches!(current, Some(Catalog::Loaded(existing)) if existing == &models) {
                        return Vec::new();
                    }
                    state
                        .assistant
                        .chat
                        .catalogs
                        .insert(connection, Catalog::Loaded(models));
                }
                // A failed background refresh keeps the cached rows usable.
                Err(_) if matches!(current, Some(Catalog::Loaded(_))) => {}
                Err(message) => {
                    state
                        .assistant
                        .chat
                        .catalogs
                        .insert(connection, Catalog::Failed(message));
                }
            }
            Vec::new()
        }
        PanelMessage::ConversationOpened(conversation) => {
            state.assistant.chat.conversation = conversation;
            state.assistant.chat.expanded_events.clear();
            state.assistant.chat.expanded_project_groups.clear();
            state.assistant.screen = if state.assistant.project.is_some()
                && state.assistant.chat.mode() == view_model::assistant::Mode::Plugin
            {
                PanelScreen::Project
            } else {
                PanelScreen::Chat
            };
            Vec::new()
        }
        PanelMessage::Project(message) => project_reduce::reduce(state, message),
    }
}

/// Offers a key event to the panel before the frame reducer sees it.
///
/// Ctrl+Shift+A fires inside a text field and ignores auto-repeat. Tab and
/// Shift+Tab cycle the four regions while the panel is open. Esc belongs to the
/// panel only while focus or a panel popover is inside it, and text commands
/// yield to every panel editor (Requirements 5.1 to 5.5).
pub fn key(state: &mut FrameState, chord: KeyChord, repeat: bool, _captured: bool) -> KeyOutcome {
    if keymap::is_assistant_toggle(chord) {
        if repeat || state.captures_input() {
            return KeyOutcome::Handled(Vec::new());
        }
        return KeyOutcome::Handled(reduce(state, PanelMessage::Toggle));
    }

    if state.captures_input() || !state.assistant.open {
        return KeyOutcome::Pass;
    }

    if let Some(outcome) = card_key(state, chord, repeat, _captured) {
        return outcome;
    }

    match keymap::lookup(chord).map(|binding| binding.command) {
        Some(FrameCommand::FocusNext) => {
            return KeyOutcome::Handled(tab(state, false));
        }
        Some(FrameCommand::FocusPrevious) => {
            return KeyOutcome::Handled(tab(state, true));
        }
        Some(FrameCommand::Escape)
            if !repeat
                && (state.assistant.popover.is_some() || state.assistant.focus.is_inside()) =>
        {
            return KeyOutcome::Handled(reduce(state, PanelMessage::Escape));
        }
        _ => {}
    }

    if state.assistant.focus.edits_text()
        && keymap::lookup(chord)
            .is_some_and(|binding| binding.in_text_field == InTextField::TextWins)
    {
        return KeyOutcome::Handled(Vec::new());
    }

    KeyOutcome::Pass
}

/// The keys of the card waiting in the dock: ↑ and ↓ move the highlight,
/// Enter takes it, and 1 to 4 take an answer directly.
///
/// Only while that card holds the focus, and only for an unmodified key, so a
/// shortcut and typing in the composer are never swallowed.
fn card_key(
    state: &mut FrameState,
    chord: KeyChord,
    repeat: bool,
    captured: bool,
) -> Option<KeyOutcome> {
    let PanelFocus::Card(id) = state.assistant.focus else {
        return None;
    };
    let card = state.assistant.open_card().filter(|card| card.id == id)?;
    if captured || chord.mods.ctrl || chord.mods.alt || chord.mods.logo {
        return None;
    }
    let options = card.options();
    let chosen = |index: usize| options.get(index).copied();
    let message = match chord.key {
        KeyName::ArrowDown => PanelMessage::CardCursorMoved(1),
        KeyName::ArrowUp => PanelMessage::CardCursorMoved(-1),
        KeyName::Enter if !repeat => {
            let decision = chosen(
                state
                    .assistant
                    .card_cursor
                    .min(options.len().saturating_sub(1)),
            )?;
            PanelMessage::CardDecision { id, decision }
        }
        KeyName::Char(digit @ '1'..='9') if !repeat => {
            let index = usize::try_from(u32::from(digit) - u32::from('1')).ok()?;
            PanelMessage::CardDecision {
                id,
                decision: chosen(index)?,
            }
        }
        _ => return None,
    };
    Some(KeyOutcome::Handled(reduce(state, message)))
}

/// Whether focus is inside a panel text editor.
pub fn text_editing_focused(state: &FrameState) -> bool {
    state.assistant.open && state.assistant.focus.edits_text()
}

/// The panel layout the frame should draw.
pub fn layout(state: &FrameState, window: u16) -> PanelLayout {
    if !state.assistant.open {
        return PanelLayout::Closed;
    }
    crate::frame::assistant::state::panel_layout(
        window,
        state.sidebar_px(),
        state.assistant.stored_width,
    )
}

/// Cycles the focused region while the panel is open.
///
/// The order is Sidebar, Path bar, View area, Panel and back. Closing the panel
/// before the traversal keeps the original three-region cycle.
pub fn tab(state: &mut FrameState, backwards: bool) -> Vec<PanelEffect> {
    let current = current_region(state);
    let next = if state.assistant.open {
        if backwards {
            previous_region(current)
        } else {
            next_region(current)
        }
    } else {
        match current {
            Region::Sidebar if backwards => Region::ViewArea,
            Region::Sidebar => Region::PathBar,
            Region::PathBar if backwards => Region::Sidebar,
            Region::PathBar => Region::ViewArea,
            Region::ViewArea if backwards => Region::PathBar,
            Region::ViewArea => Region::Sidebar,
            Region::Panel => Region::Sidebar,
        }
    };

    if next == Region::Panel {
        state.assistant.focus = entry_focus(state);
        state.focus = FocusRegion::ViewArea;
        if state.assistant.focus.edits_text() {
            vec![PanelEffect::Widget(Effect::FocusField(
                FieldSlot::PanelComposer,
            ))]
        } else {
            Vec::new()
        }
    } else {
        state.assistant.focus = PanelFocus::Outside;
        state.focus = next.frame_region();
        vec![PanelEffect::Widget(Effect::BlurFields)]
    }
}

/// One of the frame's focus regions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Region {
    Sidebar,
    PathBar,
    ViewArea,
    Panel,
}

impl Region {
    const fn frame_region(self) -> FocusRegion {
        match self {
            Self::Sidebar => FocusRegion::Sidebar,
            Self::PathBar => FocusRegion::PathBar,
            Self::ViewArea | Self::Panel => FocusRegion::ViewArea,
        }
    }
}

fn current_region(state: &FrameState) -> Region {
    if state.assistant.open && state.assistant.focus.is_inside() {
        Region::Panel
    } else {
        match state.focus {
            FocusRegion::Sidebar => Region::Sidebar,
            FocusRegion::PathBar => Region::PathBar,
            FocusRegion::ViewArea => Region::ViewArea,
        }
    }
}

const fn next_region(region: Region) -> Region {
    match region {
        Region::Sidebar => Region::PathBar,
        Region::PathBar => Region::ViewArea,
        Region::ViewArea => Region::Panel,
        Region::Panel => Region::Sidebar,
    }
}

const fn previous_region(region: Region) -> Region {
    match region {
        Region::Sidebar => Region::Panel,
        Region::PathBar => Region::Sidebar,
        Region::ViewArea => Region::PathBar,
        Region::Panel => Region::ViewArea,
    }
}

fn open(state: &mut FrameState) -> Vec<PanelEffect> {
    state.assistant.open = true;
    state.assistant.popover = None;
    state.assistant.focus = entry_focus(state);
    state.focus = FocusRegion::ViewArea;
    let mut effects = vec![PanelEffect::PersistSettings];
    if state.assistant.focus.edits_text() {
        effects.push(PanelEffect::Widget(Effect::FocusField(
            FieldSlot::PanelComposer,
        )));
    }
    // The model and effort pickers read the same catalog, so start listing as
    // soon as the panel is on screen instead of waiting for a picker to open.
    // A catalog already on screen stays until the reply differs, and one in
    // flight is not asked for twice.
    if state.assistant.screen.is_chat() {
        let ids: Vec<_> = state
            .assistant
            .chat
            .connections
            .iter()
            .map(|connection| connection.id)
            .collect();
        for id in ids {
            if matches!(
                state.assistant.chat.catalogs.get(&id),
                Some(Catalog::Loading)
            ) {
                continue;
            }
            state
                .assistant
                .chat
                .catalogs
                .entry(id)
                .or_insert(Catalog::Loading);
            effects.push(PanelEffect::LoadModels(id));
        }
    }
    effects
}

fn close(state: &mut FrameState) -> Vec<PanelEffect> {
    state.assistant.open = false;
    state.assistant.focus = PanelFocus::Outside;
    state.assistant.popover = None;
    state.assistant.dragging = false;
    state.focus = FocusRegion::ViewArea;
    vec![
        PanelEffect::Widget(Effect::BlurFields),
        PanelEffect::PersistSettings,
    ]
}

fn focus_panel(state: &mut FrameState, focus: PanelFocus) -> Vec<PanelEffect> {
    if !state.assistant.open {
        return Vec::new();
    }
    if focus.is_inside() {
        state.assistant.focus = focus;
        state.focus = FocusRegion::ViewArea;
        if focus.edits_text() {
            return vec![PanelEffect::Widget(Effect::FocusField(
                FieldSlot::PanelComposer,
            ))];
        }
        Vec::new()
    } else {
        state.assistant.focus = PanelFocus::Outside;
        state.focus = FocusRegion::ViewArea;
        vec![PanelEffect::Widget(Effect::BlurFields)]
    }
}

/// Notes the screen History or Settings will return to.
fn remember_return_screen(state: &mut FrameState) {
    let screen = state.assistant.screen;
    if screen.is_chat() || screen == PanelScreen::PluginLanding {
        state.assistant.return_screen = screen;
    }
}

fn escape(state: &mut FrameState) -> Vec<PanelEffect> {
    if let Some(popover) = state.assistant.popover.take() {
        if matches!(
            popover,
            PanelPopover::Models | PanelPopover::Effort | PanelPopover::Context
        ) {
            state.assistant.focus = PanelFocus::Composer;
            return vec![PanelEffect::Widget(Effect::FocusField(
                FieldSlot::PanelComposer,
            ))];
        }
        return Vec::new();
    }
    if state.assistant.screen == PanelScreen::Setup {
        return setup_cancel(state);
    }
    if matches!(
        state.assistant.screen,
        PanelScreen::History | PanelScreen::Settings
    ) {
        state.assistant.screen = if state.assistant.return_screen == PanelScreen::Project
            && state.assistant.project.is_none()
        {
            project_reduce::rest_screen(state)
        } else {
            state.assistant.return_screen
        };
    }
    Vec::new()
}

fn connect(state: &mut FrameState) -> Vec<PanelEffect> {
    state.assistant.screen = PanelScreen::Setup;
    state.assistant.setup = Some(SetupState::provider_step());
    state.assistant.focus = PanelFocus::Header;
    Vec::new()
}

fn setup_back(state: &mut FrameState) -> Vec<PanelEffect> {
    let Some(setup) = state.assistant.setup.as_mut() else {
        return Vec::new();
    };
    // The first step goes back out of Setup: the provider list for a new
    // Connection, the credentials of an edited one.
    let first = if setup.editing.is_some() {
        setup.step == SetupStep::Credentials
    } else {
        setup.step == SetupStep::Provider
    };
    if first {
        return setup_cancel(state);
    }
    setup.back();
    Vec::new()
}

fn setup_cancel(state: &mut FrameState) -> Vec<PanelEffect> {
    let editing = state
        .assistant
        .setup
        .take()
        .is_some_and(|setup| setup.editing.is_some());
    state.assistant.screen = if editing {
        // An edit starts from Panel_Settings and returns there.
        PanelScreen::Settings
    } else if state.assistant.chat.has_connection() {
        PanelScreen::Chat
    } else {
        PanelScreen::Empty
    };
    state.assistant.focus = PanelFocus::Header;
    Vec::new()
}

fn setup_label(state: &mut FrameState, label: String) -> Vec<PanelEffect> {
    if let Some(setup) = state.assistant.setup.as_mut() {
        setup.label = label;
        setup.error = None;
    }
    Vec::new()
}

fn setup_base_url(state: &mut FrameState, url: String) -> Vec<PanelEffect> {
    if let Some(setup) = state.assistant.setup.as_mut() {
        setup.base_url = url;
        setup.error = None;
    }
    Vec::new()
}

fn setup_test(state: &mut FrameState) -> Vec<PanelEffect> {
    let Some(setup) = state.assistant.setup.as_mut() else {
        return Vec::new();
    };
    if setup.step != SetupStep::Credentials || !setup.validation().test_enabled() {
        return Vec::new();
    }
    let generation = setup.start_test();
    vec![PanelEffect::TestConnection { generation }]
}

fn setup_save(state: &mut FrameState) -> Vec<PanelEffect> {
    let Some(setup) = state.assistant.setup.as_mut() else {
        return Vec::new();
    };
    if setup.step != SetupStep::Model || !setup.start_save() {
        return Vec::new();
    }
    vec![PanelEffect::SaveConnection {
        generation: setup.generation,
    }]
}

/// Opens the model picker and starts listing every Connection not listed yet,
/// or closes it.
fn toggle_model_picker(state: &mut FrameState) -> Vec<PanelEffect> {
    if !state.assistant.open || !state.assistant.screen.is_chat() {
        return Vec::new();
    }
    if state.assistant.popover == Some(PanelPopover::Models) {
        state.assistant.popover = None;
        state.assistant.focus = PanelFocus::Composer;
        return vec![PanelEffect::Widget(Effect::FocusField(
            FieldSlot::PanelComposer,
        ))];
    }
    state.assistant.popover = Some(PanelPopover::Models);
    state.assistant.model_search.clear();
    state.assistant.focus = PanelFocus::ModelSearch;
    let mut effects = vec![PanelEffect::Widget(Effect::FocusField(
        FieldSlot::ModelSearch,
    ))];
    let chat = &mut state.assistant.chat;
    for connection in &chat.connections {
        if let std::collections::btree_map::Entry::Vacant(entry) =
            chat.catalogs.entry(connection.id)
        {
            entry.insert(Catalog::Loading);
            effects.push(PanelEffect::LoadModels(connection.id));
        }
    }
    effects
}

/// Makes `model` the model of `connection` and that Connection active.
fn choose_model(
    state: &mut FrameState,
    connection: view_model::assistant::ConnectionId,
    model: String,
) -> Vec<PanelEffect> {
    let chat = &mut state.assistant.chat;
    let Some(row) = chat.connections.iter_mut().find(|row| row.id == connection) else {
        return Vec::new();
    };
    if model.trim().is_empty() {
        return Vec::new();
    }
    row.model_id = model;
    chat.active = Some(connection);
    state.assistant.inputs_known = false;
    state.assistant.inputs_loading = false;
    state.assistant.popover = None;
    state.assistant.model_search.clear();
    state.assistant.focus = PanelFocus::Composer;
    vec![
        PanelEffect::ConnectionModelChanged(connection),
        // The effort variants are model-specific: reload the catalog after a
        // model switch so the picker does not keep the old model's options.
        PanelEffect::LoadModels(connection),
        PanelEffect::Widget(Effect::FocusField(FieldSlot::PanelComposer)),
    ]
}

fn setup_saved(
    state: &mut FrameState,
    connection: view_model::assistant::Connection,
) -> Vec<PanelEffect> {
    // The test that preceded the save listed the models; the picker reuses
    // them instead of asking the provider again.
    if let Some(setup) = &state.assistant.setup
        && setup.listing_supported
        && !setup.models.is_empty()
    {
        state
            .assistant
            .chat
            .catalogs
            .insert(connection.id, Catalog::Loaded(setup.models.clone()));
    }
    let ChatState {
        connections,
        active,
        ..
    } = &mut state.assistant.chat;
    let connection_id = connection.id;
    connections.retain(|row| row.id != connection.id);
    connections.push(connection.clone());
    *active = Some(connection.id);
    state.assistant.inputs_known = false;
    state.assistant.inputs_loading = false;
    state.assistant.setup = None;
    state.assistant.screen = PanelScreen::Chat;
    state.assistant.focus = PanelFocus::Composer;
    state
        .assistant
        .chat
        .new_conversation(state.assistant.chat.mode(), 0);
    vec![
        PanelEffect::Widget(Effect::FocusField(FieldSlot::PanelComposer)),
        PanelEffect::PersistSettings,
        // The saved model's effort variants are not part of the test result:
        // fetch them so the effort picker is filled without a model switch.
        PanelEffect::LoadModels(connection_id),
    ]
}

pub(crate) fn send(state: &mut FrameState) -> Vec<PanelEffect> {
    if !state.assistant.can_send() {
        return Vec::new();
    }
    let text = state.assistant.composer.trim().to_owned();
    let text = if text.is_empty() {
        "See the attached image.".to_owned()
    } else {
        text
    };
    let chat = &mut state.assistant.chat;
    chat.push_user(&text, 0);
    chat.running = true;
    state.assistant.composer.clear();
    state.assistant.composer_editor.set_text("");
    state.assistant.chat.autoscroll = true;
    state.assistant.chat.new_messages = false;
    vec![
        PanelEffect::SendTurn { text },
        PanelEffect::Widget(Effect::SnapTranscript),
    ]
}

fn stop(state: &mut FrameState) -> Vec<PanelEffect> {
    if state.assistant.chat.running {
        vec![PanelEffect::StopTurn]
    } else {
        Vec::new()
    }
}

fn mode_changed(state: &mut FrameState, mode: view_model::assistant::Mode) -> Vec<PanelEffect> {
    let chat = &mut state.assistant.chat;
    if chat.running || chat.mode() == mode {
        return Vec::new();
    }
    state.assistant.popover = None;
    let chat = &mut state.assistant.chat;
    let mut effects = Vec::new();
    let blank = chat.conversation.messages.is_empty()
        && chat.conversation.timeline.is_empty()
        && chat.conversation.project.is_none();
    if blank {
        chat.conversation.mode = mode;
    } else {
        if !chat.conversation.messages.is_empty() {
            effects.push(PanelEffect::SaveConversation);
        }
        chat.new_conversation(mode, 0);
    }
    // Leaving Plugin mode closes the open project (Requirement 19.2); the
    // Shell unloads the Draft and keeps it on disk. Entering it shows the
    // landing (Requirement 13.1).
    if mode == view_model::assistant::Mode::Assist {
        state.assistant.project = None;
        state.assistant.project_confirm = None;
        state.assistant.diagnostics_open = false;
        state.assistant.project_diagnostics.clear();
    }
    if state.assistant.screen.is_chat() || state.assistant.screen == PanelScreen::PluginLanding {
        state.assistant.screen = project_reduce::rest_screen(state);
    }
    effects
}

fn new_chat(state: &mut FrameState) -> Vec<PanelEffect> {
    let mode = state.assistant.chat.mode();
    let mut effects = Vec::new();
    if state.assistant.project.is_some() {
        // A project keeps its one Conversation (Requirement 18.1): New chat
        // returns to it, and `Close project` is the way out.
        if state.assistant.chat.has_connection() {
            state.assistant.screen = PanelScreen::Project;
        }
        return effects;
    }
    if !state.assistant.chat.conversation.messages.is_empty() {
        effects.push(PanelEffect::SaveConversation);
    }
    state.assistant.chat.new_conversation(mode, 0);
    // From History or Settings the new chat must also be shown; without this
    // the button cleared the chat but left the other screen on display.
    if state.assistant.chat.has_connection() {
        state.assistant.screen = project_reduce::rest_screen(state);
    }
    state.assistant.popover = None;
    state.assistant.history.rename_draft = None;
    state.assistant.focus = PanelFocus::Composer;
    effects.push(PanelEffect::Widget(Effect::FocusField(
        FieldSlot::PanelComposer,
    )));
    effects
}

/// How close to the end, in pixels, still counts as reading the newest item.
const SCROLL_SLACK: u32 = 24;

/// Keeps the newest item in view while the reader has not scrolled away.
fn follow(state: &FrameState) -> Vec<PanelEffect> {
    if state.assistant.chat.autoscroll {
        vec![PanelEffect::Widget(Effect::SnapTranscript)]
    } else {
        Vec::new()
    }
}

/// The control focus enters when the panel becomes the active region.
fn entry_focus(state: &FrameState) -> PanelFocus {
    if let Some(card) = state.assistant.open_card() {
        return PanelFocus::Card(card.id);
    }
    if state.assistant.screen.is_chat() {
        PanelFocus::Composer
    } else {
        PanelFocus::Header
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use view_model::assistant::{ApprovalCard, ApprovalDecision, DecisionId, TimelineItem};

    use super::*;
    use crate::frame::assistant::state::{PanelSettingsState, PanelState, ScrollState, SetupState};
    use crate::frame::dialog::{Dialog, DialogRequest};
    use crate::frame::state::DisplaySettings;

    fn frame() -> FrameState {
        FrameState::new(DisplaySettings::default())
    }

    fn decision() -> impl Strategy<Value = DecisionId> {
        any::<[u8; 16]>().prop_map(DecisionId::from_bytes)
    }

    fn screen() -> impl Strategy<Value = PanelScreen> {
        prop_oneof![
            Just(PanelScreen::Empty),
            Just(PanelScreen::Setup),
            Just(PanelScreen::Chat),
            Just(PanelScreen::History),
            Just(PanelScreen::Settings),
            Just(PanelScreen::PluginLanding),
            Just(PanelScreen::Project),
        ]
    }

    fn setup_step() -> impl Strategy<Value = crate::frame::assistant::state::SetupStep> {
        prop_oneof![
            Just(crate::frame::assistant::state::SetupStep::Provider),
            Just(crate::frame::assistant::state::SetupStep::Credentials),
            Just(crate::frame::assistant::state::SetupStep::Testing),
            Just(crate::frame::assistant::state::SetupStep::Model),
            Just(crate::frame::assistant::state::SetupStep::Saving),
        ]
    }

    fn focus() -> impl Strategy<Value = PanelFocus> {
        prop_oneof![
            Just(PanelFocus::Outside),
            Just(PanelFocus::Header),
            Just(PanelFocus::Context),
            Just(PanelFocus::Transcript),
            Just(PanelFocus::Composer),
            Just(PanelFocus::ModelSearch),
            decision().prop_map(PanelFocus::Card),
        ]
    }

    fn panel_state() -> impl Strategy<Value = PanelState> {
        (
            screen(),
            focus(),
            any::<bool>(),
            any::<u16>(),
            proptest::option::of(prop_oneof![
                Just(crate::frame::assistant::state::PanelPopover::Settings),
                Just(crate::frame::assistant::state::PanelPopover::Models),
            ]),
            "[a-z ]{0,40}",
            any::<usize>(),
            proptest::option::of(setup_step()),
            any::<Option<usize>>(),
            any::<Option<usize>>(),
        )
            .prop_map(
                |(
                    screen,
                    focus,
                    open,
                    stored_width,
                    popover,
                    composer,
                    anchor,
                    step,
                    history,
                    settings,
                )| {
                    PanelState {
                        open,
                        stored_width,
                        screen,
                        focus,
                        popover,
                        effort: Default::default(),
                        efforts: Vec::new(),
                        inputs: Default::default(),
                        inputs_known: false,
                        inputs_loading: false,
                        context_items: Vec::new(),
                        card_cursor: 0,
                        opened_card_parts: Vec::new(),
                        composer,
                        composer_editor: crate::frame::assistant::state::EditorContent::new(),
                        model_search: String::new(),
                        transcript_scroll: ScrollState { anchor },
                        setup: step.map(|step| SetupState {
                            step,
                            ..SetupState::default()
                        }),
                        chat: ChatState::default(),
                        history: crate::frame::assistant::state::HistoryState {
                            selected: history,
                            ..crate::frame::assistant::state::HistoryState::default()
                        },
                        settings: PanelSettingsState {
                            section: settings,
                            ..PanelSettingsState::default()
                        },
                        dragging: false,
                        ..PanelState::default()
                    }
                },
            )
    }

    #[test]
    fn opening_moves_focus_to_the_first_control_and_closing_to_the_view() {
        let mut state = frame();
        let effects = reduce(&mut state, PanelMessage::Toggle);
        assert!(state.assistant.open);
        assert_eq!(state.assistant.focus, PanelFocus::Header);
        assert_eq!(state.focus, FocusRegion::ViewArea);
        assert!(effects.contains(&PanelEffect::PersistSettings));

        state.assistant.screen = PanelScreen::Chat;
        reduce(&mut state, PanelMessage::Close);
        reduce(&mut state, PanelMessage::Toggle);
        assert_eq!(state.assistant.focus, PanelFocus::Composer);
        assert!(effects.contains(&PanelEffect::PersistSettings));
    }

    #[test]
    fn escape_closes_a_popover_then_returns_history_and_settings_to_chat() {
        let mut state = frame();
        state.assistant.open = true;
        state.assistant.focus = PanelFocus::Header;
        state.assistant.popover = Some(crate::frame::assistant::state::PanelPopover::Settings);
        reduce(&mut state, PanelMessage::Escape);
        assert_eq!(state.assistant.popover, None);
        assert_eq!(state.assistant.screen, PanelScreen::Empty);

        state.assistant.screen = PanelScreen::History;
        reduce(&mut state, PanelMessage::Escape);
        assert_eq!(state.assistant.screen, PanelScreen::Chat);

        state.assistant.screen = PanelScreen::Settings;
        reduce(&mut state, PanelMessage::Escape);
        assert_eq!(state.assistant.screen, PanelScreen::Chat);

        reduce(&mut state, PanelMessage::Escape);
        assert!(state.assistant.open);
        assert_eq!(state.assistant.screen, PanelScreen::Chat);
    }

    #[test]
    fn a_divider_drag_clamps_and_persists_on_release() {
        let mut state = frame();
        state.assistant.open = true;
        reduce(&mut state, PanelMessage::DividerPressed);
        reduce(&mut state, PanelMessage::DividerMoved { width: 2_000 });
        assert_eq!(
            state.assistant.stored_width,
            crate::frame::assistant::state::PANEL_MAX_WIDTH
        );
        reduce(&mut state, PanelMessage::DividerMoved { width: 1 });
        assert_eq!(
            state.assistant.stored_width,
            crate::frame::assistant::state::PANEL_MIN_WIDTH
        );
        let effects = reduce(&mut state, PanelMessage::DragEnded);
        assert_eq!(effects, vec![PanelEffect::PersistSettings]);
        assert!(!state.assistant.dragging);
    }

    #[test]
    fn no_message_has_an_effect_while_a_dialog_is_open() {
        let mut state = frame();
        state.dialog = Some(Dialog::from_request(DialogRequest::NewFolder {
            name: "New folder".to_owned(),
        }));
        for message in [
            PanelMessage::Toggle,
            PanelMessage::Close,
            PanelMessage::DividerPressed,
            PanelMessage::DividerMoved { width: 500 },
            PanelMessage::DragEnded,
            PanelMessage::Focus(PanelFocus::Composer),
            PanelMessage::ComposerChanged("hi".to_owned()),
            PanelMessage::Connect,
            PanelMessage::Escape,
        ] {
            assert!(reduce(&mut state, message).is_empty());
        }
        assert!(!state.assistant.open);
    }

    #[test]
    fn the_toggle_chord_fires_inside_a_text_field_and_ignores_repeat() {
        let mut state = frame();
        state.assistant.open = true;
        state.assistant.focus = PanelFocus::Composer;
        let chord = keymap::ASSISTANT_TOGGLE;

        let outcome = key(&mut state, chord, false, false);
        assert!(matches!(outcome, KeyOutcome::Handled(_)));
        assert!(
            !state.assistant.open,
            "a text field does not block the chord"
        );

        let outcome = key(&mut state, chord, true, false);
        assert_eq!(outcome, KeyOutcome::Handled(Vec::new()));
        assert!(!state.assistant.open, "auto-repeat does nothing");
    }

    #[test]
    fn entry_focus_returns_the_open_card() {
        let mut state = frame();
        state.assistant.screen = PanelScreen::Chat;
        let id = DecisionId::from_bytes([3; 16]);
        let open = ApprovalCard {
            id,
            title: "Approve the plan".to_owned(),
            rows: Vec::new(),
            decision: None,
            outcomes: Vec::new(),
        };
        state
            .assistant
            .chat
            .conversation
            .timeline
            .push(TimelineItem::Approval(open.clone()));

        assert_eq!(entry_focus(&state), PanelFocus::Card(id));
        reduce(&mut state, PanelMessage::Toggle);
        assert_eq!(state.assistant.focus, PanelFocus::Card(id));

        let decided = ApprovalCard {
            decision: Some(ApprovalDecision::Deny),
            ..open
        };
        state.assistant.chat.conversation.timeline[0] = TimelineItem::Approval(decided);
        assert_eq!(entry_focus(&state), PanelFocus::Composer);
    }

    // Feature: ai-panel, Property 3: Closing and reopening retains panel work
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn closing_and_reopening_retains_panel_work(panel in panel_state()) {
            let mut state = frame();
            state.assistant = panel.clone();
            state.assistant.open = true;

            reduce(&mut state, PanelMessage::Close);
            prop_assert!(!state.assistant.open);
            prop_assert_eq!(state.assistant.focus, PanelFocus::Outside);
            prop_assert_eq!(state.focus, FocusRegion::ViewArea);

            reduce(&mut state, PanelMessage::Toggle);
            prop_assert!(state.assistant.open);
            prop_assert_eq!(&state.assistant.screen, &panel.screen);
            prop_assert_eq!(&state.assistant.composer, &panel.composer);
            prop_assert_eq!(&state.assistant.transcript_scroll, &panel.transcript_scroll);
            prop_assert_eq!(&state.assistant.setup, &panel.setup);
            prop_assert_eq!(&state.assistant.history, &panel.history);
            prop_assert_eq!(&state.assistant.settings, &panel.settings);
            prop_assert_eq!(&state.assistant.stored_width, &panel.stored_width);
            let expected = if panel.screen.is_chat() {
                PanelFocus::Composer
            } else {
                PanelFocus::Header
            };
            prop_assert_eq!(state.assistant.focus, expected);
        }
    }

    // Feature: ai-panel, Property 4: Panel focus cycles exactly once through each region
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn panel_focus_cycles_exactly_once_through_each_region(
            start in 0usize..4,
            backwards in any::<bool>(),
        ) {
            let mut state = frame();
            state.assistant.open = true;
            state.assistant.screen = PanelScreen::Chat;
            let regions = [Region::Sidebar, Region::PathBar, Region::ViewArea, Region::Panel];
            if regions[start] == Region::Panel {
                state.assistant.focus = PanelFocus::Composer;
            } else {
                state.assistant.focus = PanelFocus::Outside;
                state.focus = regions[start].frame_region();
            }

            let mut seen = Vec::new();
            for _ in 0..4 {
                tab(&mut state, backwards);
                seen.push(current_region(&state));
            }

            prop_assert_eq!(seen.len(), 4);
            for region in regions {
                prop_assert_eq!(seen.iter().filter(|seen| **seen == region).count(), 1);
            }
            let step = |index: usize| {
                let region = regions[start];
                if backwards {
                    (0..index).fold(region, |region, _| previous_region(region))
                } else {
                    (0..index).fold(region, |region, _| next_region(region))
                }
            };
            for (index, region) in seen.iter().enumerate() {
                prop_assert_eq!(*region, step(index + 1));
            }
            prop_assert_eq!(current_region(&state), regions[start]);
        }

        #[test]
        fn text_commands_never_act_on_the_selection_from_a_panel_editor(
            command in prop::sample::select(
                keymap::KEYMAP
                    .iter()
                    .filter(|binding| binding.in_text_field == InTextField::TextWins)
                    .map(|binding| binding.chord)
                    .collect::<Vec<_>>()
            ),
            repeat in any::<bool>(),
        ) {
            let mut state = frame();
            state.assistant.open = true;
            state.assistant.focus = PanelFocus::Composer;
            prop_assert!(text_editing_focused(&state));

            match key(&mut state, command, repeat, false) {
                KeyOutcome::Handled(effects) => {
                    prop_assert!(effects.is_empty(), "the text field wins");
                }
                KeyOutcome::Pass => prop_assert!(false, "the frame must not see the key"),
            }
        }
    }

    #[test]
    fn the_closed_panel_keeps_the_three_region_cycle() {
        let mut state = frame();
        assert!(!state.assistant.open);
        let mut seen = Vec::new();
        for _ in 0..3 {
            tab(&mut state, false);
            seen.push(current_region(&state));
        }
        assert_eq!(
            seen,
            vec![Region::PathBar, Region::ViewArea, Region::Sidebar]
        );
    }
}
