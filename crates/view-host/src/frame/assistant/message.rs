//! Messages the assistant panel handles.

use view_model::assistant::{
    ApprovalCard, ApprovalDecision, Capability, Connection, ConnectionId, ConversationId,
    DecisionId, ErrorAction, ErrorCard, Mode, ModelRow, Provider, Step, StepId, StepOutcome,
    SuccessCard, TurnId,
};
use view_model::project::{PluginRow, ProjectHeader, Starter};

use crate::frame::assistant::state::{
    ComposerAction, GrantRow, HistoryRow, PanelFocus, PrivacyRow, TurnEnd,
};

/// A message about the open plugin project (Requirements 16 and 18).
///
/// Group 2 adds the landing and header variants beside this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectMessage {
    /// The Project_Event row at this timeline position was pressed.
    EventPressed(usize),
    /// `New plugin` was pressed on the landing.
    NewPlugin,
    /// The new plugin's name was edited.
    NewNameEdited(String),
    /// A Starter was chosen in the New dialog.
    StarterChosen(Starter),
    /// The New dialog was confirmed.
    ConfirmNew,
    /// The Starter_Prompt at this position was pressed.
    StarterPrompt(usize),
    /// A row's `Open` was pressed.
    Open(String),
    /// A row's `Fork to edit` was pressed.
    Fork(String),
    /// A row's delete control was pressed.
    Delete(String),
    /// Deleting the plugin was confirmed.
    ConfirmDelete,
    /// The fork's new id was edited.
    ForkIdEdited(String),
    /// The Fork dialog was confirmed.
    ConfirmFork,
    /// A landing dialog or a project confirmation was dismissed.
    CancelDialog,
    /// The header's `Save` was pressed.
    Save,
    /// The header's `Revert` was pressed.
    Revert,
    /// Revert was confirmed.
    ConfirmRevert,
    /// The header's `Close project` was pressed.
    Close,
    /// `Discard draft` was pressed.
    Discard,
    /// Discard was confirmed.
    ConfirmDiscard,
    /// The header's error count was pressed.
    ShowDiagnostics,
    /// A row's `Grant` was pressed; the frame asks before anything is granted.
    Grant {
        /// The plugin id.
        plugin: String,
        /// The Permission's manifest name.
        permission: String,
    },
    /// A row's `Revoke` was pressed.
    Revoke {
        /// The plugin id.
        plugin: String,
        /// The Permission's manifest name.
        permission: String,
    },

    // ---- From the Shell ----
    /// The Shell rebuilt the plugin list.
    PluginRowsChanged(Vec<PluginRow>),
    /// The open project's header changed, or no project is open.
    ProjectChanged(Option<ProjectHeader>),
    /// A project opened; show the Project_Screen.
    ProjectOpened(ProjectHeader),
    /// A project action was refused.
    ProjectRefused(String),
    /// The Draft's Structured_Diagnostics changed, one line each.
    DiagnosticsChanged(Vec<String>),
}

/// One event the assistant panel handles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelMessage {
    /// Open the panel when it is closed, or close it when it is open.
    Toggle,
    /// Close the panel from its header control.
    Close,
    /// The panel's left divider was pressed.
    DividerPressed,
    /// The pointer implies this panel width while the divider is dragged.
    DividerMoved {
        /// The width the pointer implies, before clamping.
        width: u16,
    },
    /// The divider drag ended.
    DragEnded,
    /// A panel control asked for focus.
    Focus(PanelFocus),
    /// A mouse button went down; `inside` tells whether it landed on the panel.
    ///
    /// The panel owns the keyboard exactly while the last press landed on it,
    /// so a key typed after clicking the panel never reaches the view.
    PointerPressed {
        /// Whether the press landed on the panel.
        inside: bool,
    },
    /// The composer's text changed.
    ComposerChanged(String),
    /// The composer editor produced an edit.
    ComposerAction(ComposerAction),
    /// An image was pasted from the clipboard.
    ComposerImagePasted {
        /// The image width in pixels.
        width: u32,
        /// The image height in pixels.
        height: u32,
        /// `width * height * 4` RGBA bytes.
        rgba: Vec<u8>,
    },
    /// The pasted image with this identity was removed.
    ComposerImageRemoved(u64),
    /// Enter was pressed in the composer.
    ComposerSubmitted,
    /// Shift+Enter was pressed in the composer.
    ComposerNewline,
    /// The Send button was pressed.
    SendPressed,
    /// The Stop button was pressed.
    StopPressed,
    /// The Empty_State's Connect button was pressed.
    Connect,
    /// The effort chip was pressed.
    EffortToggled,
    /// A provider-spelled reasoning effort was chosen.
    EffortChosen(String),
    /// The active model's catalog supplied its reasoning-effort variants.
    EffortsLoaded(Vec<String>),
    /// The entries selected in the view changed.
    ContextItemsChanged(Vec<crate::frame::assistant::state::ContextItem>),
    /// The active model's catalog said which files it reads.
    InputsLoaded(view_model::attachment::InputSupport),
    /// The highlight in the waiting card moved by this many answers.
    CardCursorMoved(i32),
    /// A part of an answered card was opened or closed.
    CardPartToggled {
        /// The card.
        id: view_model::assistant::DecisionId,
        /// The part.
        part: crate::frame::assistant::state::CardPart,
    },
    /// The context chip was pressed.
    ContextToggled,
    /// `Continue` under the tool-call limit notice was pressed.
    ContinuePressed,
    /// One entry was taken out of the context, and so out of the selection.
    ContextItemRemoved(String),
    /// The Esc cascade inside the panel.
    Escape,

    // ---- Setup ----
    /// A Provider was chosen on the provider step.
    SetupChooseProvider(Provider),
    /// Back was pressed.
    SetupBack,
    /// Cancel was pressed.
    SetupCancel,
    /// The label was edited.
    SetupLabelChanged(String),
    /// The base URL was edited.
    SetupBaseUrlChanged(String),
    /// The key field produced text; the Shell keeps the value.
    SetupSecretInput(String),
    /// The key's projected length changed.
    SetupKeyChanged {
        /// How many characters the Shell now holds.
        length: usize,
    },
    /// The show/hide control was pressed.
    SetupKeyVisibilityToggled,
    /// Test connection was pressed.
    SetupTestRequested,
    /// A connection test succeeded.
    SetupTested {
        /// The test generation.
        generation: u64,
        /// The listed models.
        models: Vec<ModelRow>,
        /// Whether the Provider supports listing.
        listing_supported: bool,
        /// The model to select by default.
        suggested_default: Option<String>,
    },
    /// A connection test failed.
    SetupTestFailed {
        /// The test generation.
        generation: u64,
        /// The safe inline message.
        message: String,
    },
    /// The model search was edited.
    SetupModelFilterChanged(String),
    /// A listed model was selected.
    SetupModelSelected(String),
    /// A model id was typed when listing is unsupported.
    SetupModelIdChanged(String),
    /// Save was pressed.
    SetupSaveRequested,
    /// The Shell will store the key in memory only.
    SetupSessionOnlyKey,
    /// Saving failed; the model step stays visible.
    SetupSaveFailed(String),
    /// Saving succeeded.
    SetupSaved(Connection),

    // ---- Chat ----
    /// The mode switch was changed.
    ModeChanged(Mode),
    /// A connection was chosen in the model dropdown, or `None` for
    /// `Add connection…`.
    ConnectionChosen(Option<ConnectionId>),
    /// New chat was pressed.
    NewChat,
    /// A new chat is requested by an error card.
    OpenSettings,
    /// The History control was pressed.
    OpenHistory,
    /// The transcript was scrolled away from the bottom.
    TranscriptScrolledUp,
    /// The user asked to return to the newest item.
    ScrollToBottom,
    /// The Step_Summary at this timeline position was pressed.
    StepSummaryToggled(usize),
    /// A group of Project_Events at this timeline position was pressed.
    ProjectGroupToggled(usize),
    /// The running Turn's step list was pressed.
    LiveStepsToggled,
    /// The transcript scrolled; both values are in pixels.
    TranscriptScrolled {
        /// How far the content is scrolled from its top.
        offset: u32,
        /// The furthest the content can scroll.
        max: u32,
    },
    /// A History row's rename was dismissed.
    HistoryRenameCancel,
    /// A pending History delete was dismissed.
    HistoryDeleteCancel,
    /// A pending `Clear all` was dismissed.
    HistoryClearCancel,
    /// A pending Connection removal was dismissed.
    ConnectionRemoveCancel,
    /// The Privacy list was expanded or collapsed.
    PrivacyToggled,
    /// One expanded Step was pressed.
    StepToggled(StepId),
    /// A Turn started.
    TurnStarted {
        /// The Turn's identity.
        turn: TurnId,
    },
    /// A text delta arrived.
    TurnText(String),
    /// A reasoning delta arrived.
    TurnReasoning(String),
    /// A Step started.
    TurnStepStarted(Step),
    /// A Step finished.
    TurnStepFinished {
        /// The Step's identity.
        id: StepId,
        /// What happened.
        outcome: StepOutcome,
        /// How long it ran.
        duration_ms: u64,
    },
    /// The Status_Line changed.
    TurnStatus(Option<String>),
    /// A warning line arrived.
    TurnWarning(String),
    /// An approval card arrived.
    TurnApproval(ApprovalCard),
    /// A success card arrived.
    TurnSuccess(SuccessCard),
    /// An error card arrived.
    TurnError(ErrorCard),
    /// The Turn ended.
    TurnEnded {
        /// How it ended.
        end: TurnEnd,
        /// How long it ran.
        duration_ms: u64,
    },
    /// An error card's button was pressed.
    CardAction(ErrorAction),
    /// An Approval_Card's button was pressed.
    CardDecision {
        /// The card being answered.
        id: DecisionId,
        /// The answer.
        decision: ApprovalDecision,
    },
    /// A Folder_Grant's `Revoke` was pressed.
    RevokeGrant {
        /// The Capability to revoke.
        capability: Capability,
        /// The folder it applies to.
        folder: String,
    },
    /// The Shell replaced the Permissions section's rows.
    GrantsChanged(Vec<GrantRow>),
    /// The Shell replaced the Privacy section's rows.
    PrivacyChanged {
        /// The records, newest first.
        records: Vec<PrivacyRow>,
        /// The total bytes sent.
        total_bytes: u64,
    },
    /// The Shell replaced the History list.
    HistoryChanged(Vec<HistoryRow>),
    /// A History row's `Open` was pressed.
    HistoryOpen(ConversationId),
    /// A History row's `Rename` was pressed.
    HistoryRename {
        /// The Conversation.
        id: ConversationId,
        /// The new title, already trimmed by the Shell.
        title: String,
    },
    /// A History row is being renamed, and its draft changed.
    HistoryRenameDraft {
        /// The Conversation.
        id: ConversationId,
        /// The draft title.
        title: String,
    },
    /// A success card's button was pressed.
    SuccessActionPressed(view_model::assistant::SuccessActionKind),
    /// A History row's `Delete` was pressed.
    HistoryDelete(ConversationId),
    /// `Clear all` was pressed.
    HistoryClearAll,
    /// A Connections row's `Set active` was pressed.
    ConnectionSetActive(ConnectionId),
    /// A Connections row's `Edit` was pressed.
    ConnectionEdit(ConnectionId),
    /// A Connections row's `Remove` was pressed.
    ConnectionRemove(ConnectionId),
    /// An `http` or `https` link was pressed.
    LinkPressed(String),
    /// An inline-code file link was pressed.
    FileLinkPressed(String),
    /// The Shell resolved this Turn's inline code spans against the scope.
    FileLinksResolved(Vec<String>),
    /// The Shell replaced the connection list after loading settings.
    ConnectionsChanged {
        /// The saved connections.
        connections: Vec<Connection>,
        /// The active connection.
        active: Option<ConnectionId>,
    },
    /// The Shell told the panel where generated plugins are installed.
    PluginFolderChanged(String),
    /// The composer's model button was pressed.
    ModelPickerToggled,
    /// The model picker's search text changed.
    ModelSearchChanged(String),
    /// A model of one Connection was chosen in the picker.
    ModelChosen {
        /// The Connection the model belongs to.
        connection: ConnectionId,
        /// The exact model id.
        model: String,
    },
    /// `Retry` was pressed on a Connection whose listing failed.
    ModelsRetry(ConnectionId),
    /// The Shell listed one Connection's models.
    ModelsLoaded {
        /// The Connection.
        connection: ConnectionId,
        /// The models, or a safe inline message.
        result: Result<Vec<ModelRow>, String>,
    },
    /// The conversation was reset by the Shell.
    ConversationOpened(view_model::assistant::Conversation),
    /// A plugin project control was used.
    Project(ProjectMessage),
}
