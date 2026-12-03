//! The assistant panel's state and pure width rule.
//!
//! The panel lives beside the frame's own state and stays allocated while it is
//! closed, so reopening restores the same screen, composer and scroll anchor
//! (Requirement 3.12). The width rule below is a total function of the window,
//! the sidebar and the stored width; it never mutates the stored value.

use std::collections::{BTreeMap, BTreeSet};

use view_model::assistant::{
    Capability, Connection, ConnectionId, Conversation, ConversationId, DecisionId, ErrorCard,
    Message, MessageRole, MessageStatus, Mode, ModelRow, Provider, Step, StepId, StepOutcome,
    StepSummary, TimelineItem, TurnId,
};
use view_model::project::{PluginRow, ProjectHeader, Starter};

/// The panel's minimum width in logical pixels (PD-2).
pub const PANEL_MIN_WIDTH: u16 = 340;
/// The panel's maximum width in logical pixels (PD-2).
pub const PANEL_MAX_WIDTH: u16 = 720;
/// The panel's default width in logical pixels (PD-2): wide enough for the
/// mode, model and effort chips beside the Send control.
pub const PANEL_DEFAULT_WIDTH: u16 = 460;
/// The view area's minimum width while the panel is docked (PD-3).
pub const VIEW_MIN_WIDTH: u16 = 320;

/// The content the panel shows at one time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PanelScreen {
    /// No Connection is configured.
    #[default]
    Empty,
    /// The connection setup sequence.
    Setup,
    /// The open Conversation.
    Chat,
    /// The saved Conversations.
    History,
    /// The Connections, permissions and privacy sections.
    Settings,
    /// Plugin mode with no open project (Requirement 13.1).
    PluginLanding,
    /// An open Plugin_Project (Requirement 15.1).
    Project,
}

impl PanelScreen {
    /// Whether the screen shows the Chat timeline and the composer.
    pub const fn is_chat(self) -> bool {
        matches!(self, Self::Chat | Self::Project)
    }
}

/// One step of the connection setup sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SetupStep {
    /// Choose the provider.
    #[default]
    Provider,
    /// Enter the label, key and base URL.
    Credentials,
    /// Test the connection.
    Testing,
    /// Choose the model.
    Model,
    /// Save the connection.
    Saving,
}

/// Which panel control has focus.
///
/// [`PanelFocus::Outside`] is the only value that leaves the panel unfocused;
/// every other value represents the panel's focus region, so a non-panel region
/// is never active at the same time (Requirement 5.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PanelFocus {
    /// The panel is not the focused region.
    #[default]
    Outside,
    /// The panel header.
    Header,
    /// The mode and scope context row.
    Context,
    /// The transcript.
    Transcript,
    /// The message composer.
    Composer,
    /// The model picker's search field.
    ModelSearch,
    /// One approval or decision card.
    Card(DecisionId),
}

impl PanelFocus {
    /// Whether focus is inside the panel.
    pub const fn is_inside(self) -> bool {
        !matches!(self, Self::Outside)
    }

    /// Whether the focused control edits text.
    ///
    /// The "Text wins" commands yield to every panel editor (Requirement 5.5).
    pub const fn edits_text(self) -> bool {
        matches!(self, Self::Composer | Self::ModelSearch)
    }
}

/// A popover the panel opened above its content.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PanelPopover {
    /// The panel settings card.
    Settings,
    /// The model picker above the composer.
    Models,
    /// The list of selected entries above the composer.
    Context,
    /// The reasoning-effort picker above the composer.
    Effort,
}

/// A separately openable part of an answered approval card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardPart {
    /// The rows that were proposed.
    Proposal,
    /// What each row came to.
    Result,
}

/// One selected entry the panel offers the model as context.
///
/// Names and sizes only: the bytes of a file are read when a message is sent,
/// never held by the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextItem {
    /// The entry's session id, used to take it out of the selection.
    pub key: String,
    /// The entry's display name.
    pub name: String,
    /// Whether the entry is a folder.
    pub is_folder: bool,
    /// The file's size, when known.
    pub size: Option<u64>,
    /// What the file is when the model could read it directly.
    pub kind: Option<view_model::attachment::AttachmentKind>,
}

impl ContextItem {
    /// The item as the attachment rules see it.
    pub fn candidate(&self) -> view_model::attachment::Candidate {
        view_model::attachment::Candidate {
            kind: self.kind,
            size: self.size,
        }
    }
}

/// One image pasted into the composer, waiting for the next message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PastedImage {
    /// The panel-assigned identity used to remove it.
    pub id: u64,
    /// The image width in pixels.
    pub width: u32,
    /// The image height in pixels.
    pub height: u32,
    /// `width * height * 4` RGBA bytes.
    pub rgba: Vec<u8>,
}

/// One Connection's model catalog in the model picker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Catalog {
    /// The Shell is listing the provider's models.
    Loading,
    /// The models the provider listed, in its order.
    Loaded(Vec<ModelRow>),
    /// Listing failed; the safe inline message.
    Failed(String),
}

/// The models of `catalog` whose id contains `search`, case-insensitively.
pub fn matching_models<'a>(catalog: &'a [ModelRow], search: &str) -> Vec<&'a ModelRow> {
    let needle = search.trim().to_lowercase();
    catalog
        .iter()
        .filter(|model| needle.is_empty() || model.id.to_lowercase().contains(&needle))
        .collect()
}

/// The transcript's scroll anchor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct ScrollState {
    /// The first visible transcript line.
    pub anchor: usize,
}

/// The masked key projection the panel draws.
///
/// The typed key itself never enters [`PanelState`]: the Shell keeps it in its
/// own draft and updates only the length here (Requirement 7.14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyProjection {
    /// How many characters have been typed.
    pub length: usize,
    /// Whether the user asked to reveal the field.
    pub visible: bool,
}

impl KeyProjection {
    /// A projection of a key of `length` characters.
    pub const fn new(length: usize) -> Self {
        Self {
            length,
            visible: false,
        }
    }

    /// Whether a key has been entered.
    pub const fn is_empty(self) -> bool {
        self.length == 0
    }

    /// The text the secured field shows: one bullet per entered character.
    ///
    /// The real characters are never part of this projection.
    pub fn masked_text(self) -> String {
        "\u{2022}".repeat(self.length.min(64))
    }
}

/// Which credential fields one Provider shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProviderFields {
    /// Whether the API key field is shown.
    pub show_key: bool,
    /// Whether a key must be entered before the connection can be tested.
    pub key_required: bool,
    /// Whether the base URL field is shown.
    pub show_base_url: bool,
}

impl ProviderFields {
    /// The fields Provider 7.2 requires for `provider`.
    pub const fn for_provider(provider: Option<Provider>) -> Self {
        match provider {
            Some(Provider::Ollama) => Self {
                show_key: false,
                key_required: false,
                show_base_url: true,
            },
            Some(Provider::LmStudio | Provider::CustomOpenAi) => Self {
                show_key: true,
                key_required: false,
                show_base_url: true,
            },
            _ => Self {
                show_key: true,
                key_required: true,
                show_base_url: false,
            },
        }
    }
}

/// The base URL a Provider pre-fills (PD-5).
pub const fn default_base_url(provider: Provider) -> &'static str {
    match provider {
        Provider::Ollama => "http://localhost:11434",
        Provider::LmStudio => "http://localhost:1234/v1",
        Provider::CustomOpenAi => "",
        _ => "",
    }
}

/// The setup screen's pure validation result.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SetupValidation {
    /// Why Test is disabled, when it is.
    pub reason: Option<&'static str>,
}

impl SetupValidation {
    /// Whether the Test button is enabled.
    pub const fn test_enabled(&self) -> bool {
        self.reason.is_none()
    }
}

/// The composer's editor content.
///
/// `iced`'s `text_editor::Content` is neither `Clone` nor `PartialEq`, while
/// [`PanelState`] must stay both so the frame can keep its value in a test and
/// compare it. The wrapper compares and clones by text; the cursor is rebuilt
/// when the text changes.
#[derive(Debug, Default)]
pub struct EditorContent(iced::widget::text_editor::Content);

impl EditorContent {
    /// Empty content.
    pub fn new() -> Self {
        Self::default()
    }

    /// The content of `text`.
    pub fn with_text(text: &str) -> Self {
        Self(iced::widget::text_editor::Content::with_text(text))
    }

    /// The editor value the widget borrows.
    pub fn content(&self) -> &iced::widget::text_editor::Content {
        &self.0
    }

    /// Replaces the text.
    pub fn set_text(&mut self, text: &str) {
        self.0 = iced::widget::text_editor::Content::with_text(text);
    }

    /// Applies one editor action at the cursor, keeping cursor and selection.
    pub fn perform(&mut self, action: ComposerAction) {
        self.0.perform(action.0);
    }

    /// The whole text.
    pub fn text(&self) -> String {
        self.0.text()
    }
}

impl Clone for EditorContent {
    fn clone(&self) -> Self {
        Self::with_text(&self.text())
    }
}

impl PartialEq for EditorContent {
    fn eq(&self, other: &Self) -> bool {
        self.text() == other.text()
    }
}

impl Eq for EditorContent {}

/// One action of the composer's text editor: an edit, a motion, a click or a
/// selection, applied at the cursor.
///
/// Iced's action carries `f32` click positions and is only `PartialEq`. `Eq` is
/// implemented by hand because [`crate::frame::assistant::PanelMessage`] is
/// `Eq`; no reducer decision compares two actions.
#[derive(Debug, Clone, PartialEq)]
pub struct ComposerAction(pub iced::widget::text_editor::Action);

impl Eq for ComposerAction {}

/// Setup state, including its masked key projection (Requirement 7).
///
/// The secret draft itself never enters [`PanelState`]; only the step the panel
/// draws lives here (design "Panel state").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupState {
    /// The current step.
    pub step: SetupStep,
    /// The chosen Provider, once one is chosen.
    pub provider: Option<Provider>,
    /// The label prefilled with the Provider name.
    pub label: String,
    /// The base URL, for the three Providers that show one.
    pub base_url: String,
    /// The masked key projection.
    pub key: KeyProjection,
    /// Whether a connection test is running.
    pub testing: bool,
    /// The generation the current test belongs to.
    pub generation: u64,
    /// The listed models.
    pub models: Vec<ModelRow>,
    /// Whether the Provider supports listing models.
    pub listing_supported: bool,
    /// The model the Provider suggested.
    pub suggested_default: Option<String>,
    /// The model search filter.
    pub model_search: String,
    /// The selected model id while listing is supported.
    pub selected_model: Option<String>,
    /// The typed model id when listing is unsupported.
    pub model_id: String,
    /// The inline error from a failed test or save.
    pub error: Option<String>,
    /// The connection being edited, when this setup edits one.
    pub editing: Option<ConnectionId>,
    /// Whether the new key will only last this session.
    pub session_only: bool,
}

impl Default for SetupState {
    fn default() -> Self {
        Self {
            step: SetupStep::Provider,
            provider: None,
            label: String::new(),
            base_url: String::new(),
            key: KeyProjection::default(),
            testing: false,
            generation: 0,
            models: Vec::new(),
            listing_supported: true,
            suggested_default: None,
            model_search: String::new(),
            selected_model: None,
            model_id: String::new(),
            error: None,
            editing: None,
            session_only: false,
        }
    }
}

impl SetupState {
    /// A setup starting at the Provider step.
    pub fn provider_step() -> Self {
        Self::default()
    }

    /// A setup editing an existing connection at the Credentials step.
    pub fn edit(connection: &Connection) -> Self {
        let fields = ProviderFields::for_provider(Some(connection.provider));
        Self {
            step: SetupStep::Credentials,
            provider: Some(connection.provider),
            label: connection.label.clone(),
            base_url: if fields.show_base_url {
                connection.base_url.clone()
            } else {
                String::new()
            },
            // The current model stays selected after the edit's connection test.
            selected_model: Some(connection.model_id.clone()),
            model_id: connection.model_id.clone(),
            editing: Some(connection.id),
            ..Self::default()
        }
    }

    /// Chooses a Provider and moves to Credentials with its defaults.
    pub fn choose(&mut self, provider: Provider) {
        self.provider = Some(provider);
        self.label = provider.display_name().to_owned();
        self.base_url = default_base_url(provider).to_owned();
        self.key = KeyProjection::default();
        self.step = SetupStep::Credentials;
        self.error = None;
        self.testing = false;
        self.models.clear();
        self.selected_model = None;
        self.model_id.clear();
    }

    /// The fields the chosen Provider shows.
    pub const fn fields(&self) -> ProviderFields {
        ProviderFields::for_provider(self.provider)
    }

    /// Moves one step back; the first step cannot go back.
    pub fn back(&mut self) {
        self.error = None;
        self.testing = false;
        match self.step {
            SetupStep::Provider => {}
            SetupStep::Credentials => {
                if self.editing.is_some() {
                    self.step = SetupStep::Credentials;
                } else {
                    self.step = SetupStep::Provider;
                }
            }
            SetupStep::Testing | SetupStep::Model => self.step = SetupStep::Credentials,
            // A listing provider never shows the model step, so it goes back
            // to its credentials.
            SetupStep::Saving if self.listing_supported => self.step = SetupStep::Credentials,
            SetupStep::Saving => self.step = SetupStep::Model,
        }
        self.generation = self.generation.wrapping_add(1);
    }

    /// The pure validation of every field (Requirement 7.6).
    pub fn validation(&self) -> SetupValidation {
        let fields = self.fields();
        let reason = if self.label.trim().is_empty() {
            Some("Enter a name for this connection")
        } else if fields.key_required && self.key.is_empty() && self.editing.is_none() {
            // An edit with an empty key field keeps the stored key
            // (Requirement 8.7), so only a new Connection needs one typed.
            Some("Enter an API key")
        } else if fields.show_base_url && self.base_url.trim().is_empty() {
            Some("Enter a base URL")
        } else if fields.show_base_url && !valid_base_url(&self.base_url) {
            Some("Enter a valid http or https URL")
        } else {
            None
        };
        SetupValidation { reason }
    }

    /// The models matching the search filter, in catalog order (Requirement 7.9).
    pub fn visible_models(&self) -> Vec<&ModelRow> {
        let needle = self.model_search.to_lowercase();
        self.models
            .iter()
            .filter(|model| needle.is_empty() || model.id.to_lowercase().contains(&needle))
            .collect()
    }

    /// Starts a test and returns its generation.
    ///
    /// Starting a new test invalidates the previous result.
    pub fn start_test(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.testing = true;
        self.error = None;
        self.step = SetupStep::Testing;
        self.generation
    }

    /// Applies a successful test, dropping a stale one.
    ///
    /// Returns whether the result was current.
    pub fn test_succeeded(
        &mut self,
        generation: u64,
        models: Vec<ModelRow>,
        listing_supported: bool,
        suggested_default: Option<String>,
    ) -> bool {
        if generation != self.generation {
            return false;
        }
        self.testing = false;
        self.step = SetupStep::Model;
        self.models = models;
        self.listing_supported = listing_supported;
        self.suggested_default = suggested_default;
        self.model_search.clear();
        // An edited Connection keeps its current model when it is still offered.
        let previous = self.editing.and(self.selected_model.take()).or_else(|| {
            let typed = self.model_id.trim();
            (self.editing.is_some() && !typed.is_empty()).then(|| typed.to_owned())
        });
        self.model_id = if listing_supported {
            String::new()
        } else {
            previous.clone().unwrap_or_default()
        };
        self.selected_model = previous
            .filter(|id| self.models.iter().any(|model| &model.id == id))
            .or_else(|| {
                self.suggested_default
                    .clone()
                    .filter(|id| self.models.iter().any(|model| &model.id == id))
            })
            .or_else(|| self.models.first().map(|model| model.id.clone()));
        true
    }

    /// Applies a failed test, dropping a stale one.
    ///
    /// Returns whether the result was current.
    pub fn test_failed(&mut self, generation: u64, message: String) -> bool {
        if generation != self.generation {
            return false;
        }
        self.testing = false;
        self.step = SetupStep::Credentials;
        self.error = Some(message);
        true
    }

    /// The model id Save will store, when it is valid.
    pub fn model_to_save(&self) -> Option<String> {
        let id = if self.listing_supported {
            self.selected_model.clone().unwrap_or_default()
        } else {
            self.model_id.clone()
        };
        let id = id.trim();
        (!id.is_empty()).then(|| id.to_owned())
    }

    /// Whether Save is enabled (Requirement 7.11).
    pub fn can_save(&self) -> bool {
        self.model_to_save().is_some()
    }

    /// Moves to Saving when a model is chosen.
    pub fn start_save(&mut self) -> bool {
        if !self.can_save() {
            return false;
        }
        self.step = SetupStep::Saving;
        self.error = None;
        true
    }
}

/// Whether a link target may be opened (Requirement 13.6).
///
/// The projection itself lives in [`crate::frame::assistant::markdown`], next
/// to the renderer that uses it.
pub use crate::frame::assistant::markdown::is_openable_link;

/// Whether `text` is an absolute `http` or `https` URL with a host.
pub fn valid_base_url(text: &str) -> bool {
    let text = text.trim();
    let rest = text
        .strip_prefix("http://")
        .or_else(|| text.strip_prefix("https://"));
    let Some(rest) = rest else {
        return false;
    };
    if rest.is_empty() || rest.chars().any(char::is_whitespace) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
        .split(':')
        .next()
        .unwrap_or_default();
    !host.is_empty()
}

/// How a Turn ended, as the panel tracks it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnEnd {
    /// The provider finished.
    Complete,
    /// The user stopped it.
    Stopped,
    /// The stream failed after text arrived.
    Incomplete,
    /// A budget limit ended it.
    BudgetExhausted,
}

/// The chat screen's retained state (Requirement 9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatState {
    /// The saved connections.
    pub connections: Vec<Connection>,
    /// The active connection's id.
    pub active: Option<ConnectionId>,
    /// The open Conversation.
    pub conversation: Conversation,
    /// Whether a Turn runs.
    pub running: bool,
    /// The running Turn's identity.
    pub running_turn: Option<TurnId>,
    /// The one Status_Line.
    pub status: Option<String>,
    /// The timeline positions of the Step_Summaries the user expanded.
    pub expanded_summaries: BTreeSet<usize>,
    /// The timeline positions of the Project_Event rows whose diff is open.
    pub expanded_events: BTreeSet<usize>,
    /// The timeline positions of the grouped Project_Event rows that are open.
    pub expanded_project_groups: BTreeSet<usize>,
    /// Whether the running Turn's step list is expanded.
    pub live_expanded: bool,
    /// The expanded Step ids.
    pub expanded_steps: BTreeSet<StepId>,
    /// The frame counter of the running indicator's animation.
    pub anim: u32,
    /// Where the running Turn's Step_Summary goes in the timeline: right
    /// after the text that came before its first Step.
    steps_anchor: Option<usize>,
    /// Whether the next text opens a new paragraph of the same answer, because
    /// Steps ran since the last text.
    segment_break: bool,
    /// The transcript's last reported scroll offset in pixels.
    pub scroll_y: i32,
    /// Whether the transcript follows the newest item.
    pub autoscroll: bool,
    /// Whether newer items arrived while the user was scrolled up.
    pub new_messages: bool,
    /// The Steps of the running Turn.
    current_steps: Vec<Step>,
    /// Reasoning that arrived after the last Step.
    thinking: String,
    /// The counter that mints Conversation ids.
    sequence: u64,
    /// The inline error of the Chat screen.
    pub error: Option<String>,
    /// The User_Plugin_Directory shown in the Plugin-mode banner.
    pub plugin_folder: Option<String>,
    /// Inline code spans the Shell resolved to an existing path under the
    /// Turn's Scope_Folder; only these render as file links (Requirement 13.7).
    pub resolved_file_links: BTreeSet<String>,
    /// Each Connection's model catalog, filled when the model picker opens.
    pub catalogs: BTreeMap<ConnectionId, Catalog>,
}

/// A Conversation id that is unique across launches.
///
/// The counter alone restarts at 0 on every launch, so a new chat could take
/// the id of a chat saved earlier and overwrite it, or a project could reopen
/// the wrong chat. The second half holds a per-launch value.
fn fresh_conversation_id(sequence: u64) -> ConversationId {
    use std::sync::OnceLock;
    use std::time::{SystemTime, UNIX_EPOCH};

    static LAUNCH: OnceLock<u64> = OnceLock::new();
    let launch = *LAUNCH.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1, |elapsed| {
                u64::try_from(elapsed.as_nanos() & u128::from(u64::MAX)).unwrap_or(1)
            })
    });
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&sequence.to_le_bytes());
    bytes[8..].copy_from_slice(&launch.to_le_bytes());
    ConversationId::from_bytes(bytes)
}

impl Default for ChatState {
    fn default() -> Self {
        Self {
            connections: Vec::new(),
            active: None,
            conversation: Conversation {
                id: fresh_conversation_id(0),
                title: String::new(),
                mode: Mode::Assist,
                messages: Vec::new(),
                timeline: Vec::new(),
                project: None,
                created_at_ms: 0,
                changed_at_ms: 0,
            },
            running: false,
            running_turn: None,
            status: None,
            expanded_summaries: BTreeSet::new(),
            expanded_events: BTreeSet::new(),
            expanded_project_groups: BTreeSet::new(),
            live_expanded: false,
            expanded_steps: BTreeSet::new(),
            anim: 0,
            steps_anchor: None,
            segment_break: false,
            scroll_y: 0,
            autoscroll: true,
            new_messages: false,
            current_steps: Vec::new(),
            thinking: String::new(),
            sequence: 0,
            error: None,
            resolved_file_links: BTreeSet::new(),
            plugin_folder: None,
            catalogs: BTreeMap::new(),
        }
    }
}

impl ChatState {
    /// The active connection, when one is named and still listed.
    pub fn active_connection(&self) -> Option<&Connection> {
        let active = self.active?;
        self.connections.iter().find(|row| row.id == active)
    }

    /// Whether the Chat or the Empty_State is shown (Requirement 9.14).
    pub const fn has_connection(&self) -> bool {
        self.active.is_some()
    }

    /// The current mode.
    pub const fn mode(&self) -> Mode {
        self.conversation.mode
    }

    /// Replaces the connections and the active id.
    pub fn set_connections(&mut self, connections: Vec<Connection>, active: Option<ConnectionId>) {
        self.connections = connections;
        self.active = active.filter(|id| self.connections.iter().any(|row| row.id == *id));
        let ids: BTreeSet<ConnectionId> = self.connections.iter().map(|row| row.id).collect();
        self.catalogs.retain(|id, _| ids.contains(id));
    }

    /// A number that changes with every new Conversation. The composer's
    /// example text uses it, so each fresh chat shows a different example.
    #[must_use]
    pub const fn conversation_count(&self) -> u64 {
        self.sequence
    }

    /// Starts an empty Conversation in `mode` (Requirement 9.13).
    pub fn new_conversation(&mut self, mode: Mode, now_ms: i64) {
        self.sequence = self.sequence.wrapping_add(1);
        self.conversation = Conversation {
            id: fresh_conversation_id(self.sequence),
            title: String::new(),
            mode,
            messages: Vec::new(),
            timeline: Vec::new(),
            project: None,
            created_at_ms: now_ms,
            changed_at_ms: now_ms,
        };
        self.running = false;
        self.running_turn = None;
        self.status = None;
        self.expanded_summaries.clear();
        self.expanded_events.clear();
        self.expanded_project_groups.clear();
        self.live_expanded = false;
        self.expanded_steps.clear();
        self.current_steps.clear();
        self.thinking.clear();
        self.steps_anchor = None;
        self.segment_break = false;
        self.scroll_y = 0;
        self.autoscroll = true;
        self.new_messages = false;
        self.error = None;
    }

    /// Appends a user message (Requirement 9.9).
    pub fn push_user(&mut self, text: &str, now_ms: i64) {
        let message = Message {
            role: MessageRole::User,
            status: MessageStatus::Complete,
            text: text.to_owned(),
            created_at_ms: now_ms,
        };
        if self.conversation.title.is_empty() {
            self.conversation.title = title_from(text);
        }
        self.conversation.messages.push(message.clone());
        self.conversation
            .timeline
            .push(TimelineItem::Message(message));
        self.conversation.changed_at_ms = now_ms;
        if !self.autoscroll {
            self.new_messages = true;
        }
    }

    /// Starts a Turn.
    pub fn start_turn(&mut self, turn: TurnId, now_ms: i64) {
        self.running = true;
        self.running_turn = Some(turn);
        // The indicator is never blank while a Turn runs: it starts at
        // "Thinking" and each later label stays until the next one replaces it.
        self.status = Some(THINKING.to_owned());
        self.current_steps.clear();
        self.thinking.clear();
        self.steps_anchor = None;
        self.segment_break = false;
        self.live_expanded = false;
        self.anim = 0;
        self.error = None;
        self.conversation.changed_at_ms = now_ms;
    }

    /// Appends a text delta to the streaming assistant message (Requirement 11.2).
    ///
    /// The conversation keeps one assistant message per Turn, so the provider
    /// sees one answer. The timeline shows it in the order it happened: text
    /// that arrives after a Step opens a new item below that Step.
    pub fn push_text(&mut self, delta: &str) {
        let index = self
            .conversation
            .messages
            .iter()
            .rposition(|message| message.role == MessageRole::Assistant);
        let index = match index {
            Some(index) if self.conversation.messages[index].status == MessageStatus::Streaming => {
                index
            }
            _ => {
                self.conversation.messages.push(Message {
                    role: MessageRole::Assistant,
                    status: MessageStatus::Streaming,
                    text: String::new(),
                    created_at_ms: self.conversation.changed_at_ms,
                });
                self.conversation.messages.len() - 1
            }
        };
        let message = &mut self.conversation.messages[index];
        if self.segment_break && !message.text.is_empty() {
            message.text.push_str("\n\n");
        }
        message.text.push_str(delta);
        self.segment_break = false;

        match self.conversation.timeline.last_mut() {
            Some(TimelineItem::Message(message))
                if message.role == MessageRole::Assistant
                    && message.status == MessageStatus::Streaming =>
            {
                message.text.push_str(delta);
            }
            _ => self
                .conversation
                .timeline
                .push(TimelineItem::Message(Message {
                    role: MessageRole::Assistant,
                    status: MessageStatus::Streaming,
                    text: delta.to_owned(),
                    created_at_ms: self.conversation.changed_at_ms,
                })),
        }
        if self.running && self.status.as_deref() != Some(WRITING) {
            self.status = Some(WRITING.to_owned());
        }
        if !self.autoscroll {
            self.new_messages = true;
        }
    }

    /// Appends a reasoning delta (Requirement 12.6).
    pub fn push_reasoning(&mut self, delta: &str) {
        match self.current_steps.last_mut() {
            Some(step) => step.reasoning.push_str(delta),
            None => self.thinking.push_str(delta),
        }
    }

    /// Records a Step that started.
    pub fn step_started(&mut self, step: Step) {
        // Text so far is a finished paragraph above this Step.
        if let Some(TimelineItem::Message(message)) = self.conversation.timeline.last_mut()
            && message.role == MessageRole::Assistant
            && message.status == MessageStatus::Streaming
        {
            message.status = MessageStatus::Complete;
        }
        if self.steps_anchor.is_none() {
            self.steps_anchor = Some(self.conversation.timeline.len());
        }
        self.segment_break = true;
        self.status = Some(format!("{}\u{2026}", step.label));
        self.current_steps.push(step);
    }

    /// Records a Step that finished.
    ///
    /// The Status_Line is left alone: it keeps naming this Step until the next
    /// one starts, so a call that takes a millisecond is still readable.
    pub fn step_finished(&mut self, id: StepId, outcome: StepOutcome, duration_ms: u64) {
        if let Some(step) = self.current_steps.iter_mut().find(|step| step.id == id) {
            step.outcome = outcome;
            step.duration_ms = duration_ms;
        }
    }

    /// The Steps of the running Turn, oldest first.
    pub fn live_steps(&self) -> &[Step] {
        &self.current_steps
    }

    /// Replaces the Status_Line.
    ///
    /// While a Turn runs a missing label is ignored, so the line never goes
    /// blank between two Steps.
    pub fn set_status(&mut self, label: Option<String>) {
        if label.is_none() && self.running {
            return;
        }
        self.status = label;
    }

    /// Appends a warning line.
    pub fn push_warning(&mut self, text: String) {
        self.conversation.timeline.push(TimelineItem::Warning(text));
    }

    /// Appends an error card.
    pub fn push_error(&mut self, card: ErrorCard) {
        self.conversation.timeline.push(TimelineItem::Error(card));
        if !self.autoscroll {
            self.new_messages = true;
        }
    }

    /// Ends the running Turn and builds its Step_Summary (Requirements 12.3 to 12.6).
    pub fn end_turn(&mut self, end: TurnEnd, duration_ms: u64, now_ms: i64) {
        self.running = false;
        self.running_turn = None;
        self.status = None;
        if let Some(message) = self
            .conversation
            .messages
            .iter_mut()
            .rev()
            .find(|message| message.role == MessageRole::Assistant)
            && message.status == MessageStatus::Streaming
        {
            message.status = match end {
                TurnEnd::Complete | TurnEnd::BudgetExhausted => MessageStatus::Complete,
                TurnEnd::Stopped => MessageStatus::Stopped,
                TurnEnd::Incomplete => MessageStatus::Incomplete,
            };
        }
        if let Some(message) = self
            .conversation
            .timeline
            .iter_mut()
            .rev()
            .find_map(|item| match item {
                TimelineItem::Message(message)
                    if message.role == MessageRole::Assistant
                        && message.status == MessageStatus::Streaming =>
                {
                    Some(message)
                }
                _ => None,
            })
        {
            message.status = match end {
                TurnEnd::Complete | TurnEnd::BudgetExhausted => MessageStatus::Complete,
                TurnEnd::Stopped => MessageStatus::Stopped,
                TurnEnd::Incomplete => MessageStatus::Incomplete,
            };
        }

        let mut steps = std::mem::take(&mut self.current_steps);
        // A Step the Turn ended before it finished must not look like it is
        // still running for ever: say that it did not run.
        for step in &mut steps {
            if matches!(step.outcome, StepOutcome::Running) {
                step.outcome = StepOutcome::NotRun;
            }
        }
        if !self.thinking.is_empty() {
            steps.push(Step {
                id: StepId::from_bytes([u8::MAX; 16]),
                tool: "thinking".to_owned(),
                label: "Thinking".to_owned(),
                input: String::new(),
                outcome: StepOutcome::Succeeded {
                    output: String::new(),
                },
                reasoning: std::mem::take(&mut self.thinking),
                duration_ms: 0,
            });
        }
        if !steps.is_empty() {
            let summary = TimelineItem::StepSummary(StepSummary { steps, duration_ms });
            // The summary sits where the first Step ran, between the text
            // before it and the text after it. A Turn that only reasoned has no
            // Step, so its summary goes above the answer.
            let end = self.conversation.timeline.len();
            let position = self.steps_anchor.map_or_else(
                || {
                    self.conversation
                        .timeline
                        .iter()
                        .rposition(|item| matches!(item, TimelineItem::Message(message) if message.role == MessageRole::Assistant))
                        .unwrap_or(end)
                },
                |anchor| anchor.min(end),
            );
            self.conversation.timeline.insert(position, summary);
        }
        self.steps_anchor = None;
        self.segment_break = false;
        self.anim = 0;
        self.conversation.changed_at_ms = now_ms;
        if !self.autoscroll {
            self.new_messages = true;
        }
    }
}

/// The Status_Line a Turn starts with.
pub const THINKING: &str = "Thinking\u{2026}";
/// The Status_Line while the answer streams.
pub const WRITING: &str = "Writing\u{2026}";

/// The first 60 scalars of the first user message, at a word boundary.
fn title_from(text: &str) -> String {
    let text = text.trim();
    if text.chars().count() <= 60 {
        return text.to_owned();
    }
    let mut title: String = text.chars().take(60).collect();
    if let Some(index) = title.rfind(' ') {
        title.truncate(index);
    }
    title
}

/// The most Step output the panel shows (Requirement 12.8).
pub const STEP_OUTPUT_LIMIT: usize = 4096;

/// One bounded Step output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TruncatedOutput {
    /// The shown bytes, ending on a UTF-8 boundary.
    pub shown: String,
    /// How many bytes were not shown.
    pub omitted: usize,
}

/// Cuts `output` to at most `limit` bytes on a UTF-8 boundary.
pub fn truncate_step_output(output: &str, limit: usize) -> TruncatedOutput {
    if output.len() <= limit {
        return TruncatedOutput {
            shown: output.to_owned(),
            omitted: 0,
        };
    }
    let mut end = limit.min(output.len());
    while end > 0 && !output.is_char_boundary(end) {
        end -= 1;
    }
    TruncatedOutput {
        shown: output[..end].to_owned(),
        omitted: output.len() - end,
    }
}

/// The line the expanded Step draws for `output`.
pub fn step_output_text(output: &str) -> String {
    let cut = truncate_step_output(output, STEP_OUTPUT_LIMIT);
    if cut.omitted == 0 {
        cut.shown
    } else {
        format!("{}\n{} more bytes not shown", cut.shown, cut.omitted)
    }
}

/// History state, filled by the history task (Requirement 27).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct HistoryState {
    /// The selected conversation index, when one is highlighted.
    pub selected: Option<usize>,
    /// The rows the Shell loaded, newest first.
    pub rows: Vec<HistoryRow>,
    /// The row waiting for a delete confirmation.
    pub confirming: Option<ConversationId>,
    /// Whether `Clear all` is waiting for its confirmation.
    pub confirming_clear: bool,
    /// The row being renamed and its draft.
    pub rename_draft: Option<(ConversationId, String)>,
}

/// One History row, filled by the Shell from the Chat_Store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HistoryRow {
    /// The Conversation's identity, absent for a damaged file.
    pub id: Option<ConversationId>,
    /// The title, or the damaged file's path.
    pub title: String,
    /// The Mode it was saved in.
    pub mode: Mode,
    /// When it last changed, in milliseconds since the epoch.
    pub changed_at_ms: i64,
    /// Whether the file could not be parsed.
    pub damaged: bool,
    /// The plugin id of a Project_Conversation.
    pub project: Option<String>,
}

/// One row of the Settings Permissions section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrantRow {
    /// What the Grant allows.
    pub capability: Capability,
    /// The folder, as it was persisted.
    pub folder: String,
    /// Whether the Grant is a persisted Folder_Grant.
    pub persisted: bool,
}

/// One row of the Settings Privacy section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivacyRow {
    /// The one-line record.
    pub line: String,
    /// The bytes that record accounts for.
    pub bytes: u64,
    /// The path the content came from, when known.
    pub path: Option<String>,
    /// The Connection that received it.
    pub connection: String,
    /// The Conversation it was sent for.
    pub conversation: String,
}

/// The panel settings screen's own state, filled by the permissions task.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PanelSettingsState {
    /// The section the screen shows, when one is expanded.
    pub section: Option<usize>,
    /// The Permissions rows.
    pub grants: Vec<GrantRow>,
    /// The Privacy rows, newest first.
    pub privacy: Vec<PrivacyRow>,
    /// The total bytes the Privacy section reports.
    pub privacy_total: u64,
    /// The inline error of a failed settings change.
    pub error: Option<String>,
    /// The Connection waiting for a remove confirmation.
    pub confirming_remove: Option<ConnectionId>,
    /// Whether every Privacy record is listed, not only the newest few.
    pub privacy_expanded: bool,
}

/// Everything the panel draws and retains.
///
/// The state stays allocated while the panel is closed (Requirement 3.12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelState {
    /// Whether the panel is open.
    pub open: bool,
    /// The width the user chose, before the layout clamp.
    pub stored_width: u16,
    /// The screen the panel shows.
    pub screen: PanelScreen,
    /// Which panel control has focus.
    pub focus: PanelFocus,
    /// The open popover, if any.
    pub popover: Option<PanelPopover>,
    /// The selected reasoning-effort value, as the provider spells it.
    pub effort: String,
    /// The effort variants the active model's catalog advertises.
    pub efforts: Vec<String>,
    /// The files the active model reads besides text.
    pub inputs: view_model::attachment::InputSupport,
    /// Whether `inputs` came from the active model's catalog. Until it has,
    /// the panel says it is checking instead of claiming the model reads nothing.
    pub inputs_known: bool,
    /// Whether a request for `inputs` is already on its way.
    pub inputs_loading: bool,
    /// The entries selected in the view, in view order.
    pub context_items: Vec<ContextItem>,
    /// The highlighted answer of the card waiting in the dock.
    pub card_cursor: usize,
    /// The card parts the person opened.
    pub opened_card_parts: Vec<(view_model::assistant::DecisionId, CardPart)>,
    /// The composer's text.
    pub composer: String,
    /// The composer editor's content.
    pub composer_editor: EditorContent,
    /// Images pasted into the composer, sent with the next message.
    pub pasted_images: Vec<PastedImage>,
    /// The identity the next pasted image takes.
    pub next_pasted_image: u64,
    /// The model picker's search text.
    pub model_search: String,
    /// The transcript's scroll anchor.
    pub transcript_scroll: ScrollState,
    /// The setup screen's state, while setup runs.
    pub setup: Option<SetupState>,
    /// The chat screen's retained state.
    pub chat: ChatState,
    /// The history screen's state.
    pub history: HistoryState,
    /// The panel settings screen's state.
    pub settings: PanelSettingsState,
    /// Whether the left divider is being dragged.
    pub dragging: bool,
    /// The Plugin_Landing's rows and dialog.
    pub landing: LandingState,
    /// The open project's header, when a Plugin_Project is open.
    pub project: Option<ProjectHeader>,
    /// The Structured_Diagnostics of the open Draft, one line each.
    pub project_diagnostics: Vec<String>,
    /// Whether the diagnostics list under the project header is open.
    pub diagnostics_open: bool,
    /// The project action waiting for a yes.
    pub project_confirm: Option<ProjectConfirm>,
    /// The screen History and Settings return to.
    pub return_screen: PanelScreen,
}

/// A destructive project action that asks first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProjectConfirm {
    /// Replace the Draft with the Saved_Plugin.
    Revert,
    /// Delete the never-saved Draft.
    Discard,
}

/// A dialog of the Plugin_Landing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LandingDialog {
    /// Ask for a name and a Starter.
    NewPlugin {
        /// The name the user typed.
        name: String,
        /// The Starter chosen.
        starter: Starter,
    },
    /// Ask for the id of a copy of a plugin.
    Fork {
        /// The plugin being forked.
        source: String,
        /// The id of the copy.
        new_id: String,
    },
    /// Confirm deleting a plugin the user owns.
    Delete {
        /// The plugin id.
        id: String,
        /// The display name, for the question.
        name: String,
    },
}

/// The Plugin_Landing's state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LandingState {
    /// The plugin list, as the Shell built it.
    pub rows: Vec<PluginRow>,
    /// The open dialog.
    pub dialog: Option<LandingDialog>,
    /// Why the last action was refused.
    pub error: Option<String>,
}

impl Default for PanelState {
    fn default() -> Self {
        Self {
            open: false,
            stored_width: PANEL_DEFAULT_WIDTH,
            screen: PanelScreen::default(),
            focus: PanelFocus::default(),
            popover: None,
            effort: "default".to_owned(),
            efforts: Vec::new(),
            inputs: view_model::attachment::InputSupport::default(),
            inputs_known: false,
            inputs_loading: false,
            context_items: Vec::new(),
            card_cursor: 0,
            opened_card_parts: Vec::new(),
            composer: String::new(),
            composer_editor: EditorContent::new(),
            pasted_images: Vec::new(),
            next_pasted_image: 0,
            model_search: String::new(),
            transcript_scroll: ScrollState::default(),
            setup: None,
            chat: ChatState::default(),
            history: HistoryState::default(),
            settings: PanelSettingsState::default(),
            dragging: false,
            landing: LandingState::default(),
            project: None,
            project_diagnostics: Vec::new(),
            diagnostics_open: false,
            project_confirm: None,
            return_screen: PanelScreen::Chat,
        }
    }
}

impl PanelState {
    /// Whether the person opened `part` of the card `id`.
    pub fn card_part_open(&self, id: view_model::assistant::DecisionId, part: CardPart) -> bool {
        self.opened_card_parts.contains(&(id, part))
    }

    /// The card that waits for an answer, if any.
    pub fn open_card(&self) -> Option<&view_model::assistant::ApprovalCard> {
        self.chat
            .conversation
            .timeline
            .iter()
            .rev()
            .find_map(|item| match item {
                view_model::assistant::TimelineItem::Approval(card) if card.is_open() => Some(card),
                _ => None,
            })
    }

    /// What happens to each selected item when the next message is sent.
    pub fn context_verdicts(&self) -> Vec<view_model::attachment::Verdict> {
        let candidates: Vec<_> = self
            .context_items
            .iter()
            .map(ContextItem::candidate)
            .collect();
        view_model::attachment::plan(&candidates, &self.inputs)
    }

    /// Whether the panel currently holds focus.
    pub const fn has_focus(&self) -> bool {
        self.open && self.focus.is_inside()
    }

    /// The width the user chose, clamped to the accepted range.
    pub const fn clamped_width(&self) -> u16 {
        clamp_width(self.stored_width)
    }

    /// Whether Send is enabled (Requirements 9.9, 9.12).
    pub fn can_send(&self) -> bool {
        !self.chat.running
            && self.chat.has_connection()
            && (!self.composer.trim().is_empty() || !self.pasted_images.is_empty())
    }
}

/// Clamps a panel width into [`PANEL_MIN_WIDTH`]`..=`[`PANEL_MAX_WIDTH`].
pub const fn clamp_width(width: u16) -> u16 {
    if width < PANEL_MIN_WIDTH {
        PANEL_MIN_WIDTH
    } else if width > PANEL_MAX_WIDTH {
        PANEL_MAX_WIDTH
    } else {
        width
    }
}

/// The panel's rendered layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelLayout {
    /// The panel is closed.
    Closed,
    /// The panel is a right-hand column of the body row.
    Docked {
        /// The rendered width in logical pixels.
        width: u16,
    },
    /// The panel floats above the view area's right side.
    Overlay {
        /// The rendered width in logical pixels.
        width: u16,
    },
}

impl PanelLayout {
    /// The rendered panel width, zero while closed.
    pub const fn width(self) -> u16 {
        match self {
            Self::Closed => 0,
            Self::Docked { width } | Self::Overlay { width } => width,
        }
    }
}

/// Chooses the panel layout for a window, sidebar and stored width.
///
/// The stored width is clamped to 300 through 640. When the window minus the
/// sidebar minus 320 leaves at least 300 pixels, the panel docks at the smaller
/// of the stored width and that remainder. Otherwise it overlays the view area
/// at 300 pixels (Requirements 4.5 to 4.8). The stored width is never changed;
/// arithmetic saturates so the function is total for every `u16`.
pub const fn panel_layout(window: u16, sidebar: u16, stored: u16) -> PanelLayout {
    let stored = clamp_width(stored);
    let available = window.saturating_sub(sidebar);
    let max_docked = available.saturating_sub(VIEW_MIN_WIDTH);

    if max_docked >= PANEL_MIN_WIDTH {
        PanelLayout::Docked {
            width: if stored < max_docked {
                stored
            } else {
                max_docked
            },
        }
    } else {
        PanelLayout::Overlay {
            width: PANEL_MIN_WIDTH,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use view_model::assistant::{ApprovalCard, ApprovalDecision};

    use super::*;

    fn saved() -> Connection {
        Connection {
            id: ConnectionId::from_bytes([7; 16]),
            label: "Work".to_owned(),
            provider: Provider::OpenAi,
            base_url: String::new(),
            model_id: "beta".to_owned(),
        }
    }

    fn row(id: &str) -> ModelRow {
        ModelRow {
            id: id.to_owned(),
            context_window: None,
            reasoning: None,
            price: None,
        }
    }

    #[test]
    fn an_edit_tests_with_an_empty_key_but_a_new_connection_does_not() {
        let edit = SetupState::edit(&saved());
        assert!(edit.key.is_empty());
        assert!(edit.validation().test_enabled(), "the stored key is kept");

        let mut new = SetupState::provider_step();
        new.choose(Provider::OpenAi);
        assert_eq!(new.validation().reason, Some("Enter an API key"));
    }

    #[test]
    fn an_edit_keeps_its_current_model_after_the_test() {
        let mut edit = SetupState::edit(&saved());
        let generation = edit.start_test();
        assert!(edit.test_succeeded(
            generation,
            vec![row("alpha"), row("beta")],
            true,
            Some("alpha".to_owned()),
        ));
        assert_eq!(edit.selected_model.as_deref(), Some("beta"));

        let mut new = SetupState::provider_step();
        new.choose(Provider::OpenAi);
        let generation = new.start_test();
        new.test_succeeded(
            generation,
            vec![row("alpha"), row("beta")],
            true,
            Some("alpha".to_owned()),
        );
        assert_eq!(new.selected_model.as_deref(), Some("alpha"));
    }

    #[test]
    fn the_documented_defaults_apply() {
        let state = PanelState::default();
        assert!(!state.open);
        assert_eq!(state.stored_width, PANEL_DEFAULT_WIDTH);
        assert_eq!(state.screen, PanelScreen::Empty);
        assert_eq!(state.focus, PanelFocus::Outside);
        assert!(!state.has_focus());
    }

    #[test]
    fn open_card_is_the_newest_card_still_waiting_for_a_decision() {
        let mut state = PanelState::default();
        assert!(state.open_card().is_none());

        let older = DecisionId::from_bytes([1; 16]);
        let newest = DecisionId::from_bytes([2; 16]);
        let card = |id: DecisionId, decision: Option<ApprovalDecision>| ApprovalCard {
            id,
            title: "Approve the plan".to_owned(),
            rows: Vec::new(),
            decision,
            outcomes: Vec::new(),
        };

        state
            .chat
            .conversation
            .timeline
            .push(TimelineItem::Approval(card(older, None)));
        assert_eq!(state.open_card().map(|card| card.id), Some(older));

        let answered = DecisionId::from_bytes([3; 16]);
        state
            .chat
            .conversation
            .timeline
            .push(TimelineItem::Approval(card(
                answered,
                Some(ApprovalDecision::Approve),
            )));
        assert_eq!(state.open_card().map(|card| card.id), Some(older));

        state
            .chat
            .conversation
            .timeline
            .push(TimelineItem::Approval(card(newest, None)));
        assert_eq!(state.open_card().map(|card| card.id), Some(newest));
    }

    #[test]
    fn wide_windows_dock_at_the_stored_width() {
        assert_eq!(
            panel_layout(1200, 220, 380),
            PanelLayout::Docked { width: 380 }
        );
        assert_eq!(
            panel_layout(900, 160, 640),
            PanelLayout::Docked { width: 420 }
        );
    }

    #[test]
    fn narrow_windows_overlay_at_the_minimum_width() {
        assert_eq!(
            panel_layout(900, 360, 380),
            PanelLayout::Overlay {
                width: PANEL_MIN_WIDTH
            }
        );
        assert_eq!(
            panel_layout(0, 0, 0),
            PanelLayout::Overlay {
                width: PANEL_MIN_WIDTH
            }
        );
    }

    // Feature: ai-panel, Property 2: Panel layout is total, bounded and preserves stored width
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn panel_layout_is_total_bounded_and_preserves_stored_width(
            window in 900u16..=u16::MAX,
            sidebar in 160u16..=360,
            stored in any::<u16>(),
        ) {
            let layout = panel_layout(window, sidebar, stored);
            let clamped_stored = clamp_width(stored);

            // The calculation never changes the stored value.
            prop_assert_eq!(clamp_width(stored), clamped_stored);

            match layout {
                PanelLayout::Closed => prop_assert!(false, "layout is never Closed"),
                PanelLayout::Docked { width } => {
                    prop_assert!((PANEL_MIN_WIDTH..=PANEL_MAX_WIDTH).contains(&width));
                    let available = window.saturating_sub(sidebar);
                    prop_assert!(available.saturating_sub(width) >= VIEW_MIN_WIDTH);
                    let max_docked = available.saturating_sub(VIEW_MIN_WIDTH);
                    prop_assert!(max_docked >= PANEL_MIN_WIDTH);
                    prop_assert_eq!(width, clamped_stored.min(max_docked).clamp(PANEL_MIN_WIDTH, PANEL_MAX_WIDTH));
                }
                PanelLayout::Overlay { width } => {
                    prop_assert_eq!(width, PANEL_MIN_WIDTH);
                    let available = window.saturating_sub(sidebar);
                    prop_assert!(available.saturating_sub(VIEW_MIN_WIDTH) < PANEL_MIN_WIDTH);
                }
            }
        }
    }
}
