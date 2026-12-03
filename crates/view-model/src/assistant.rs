//! Plain assistant data shared by the panel, the Shell and the assistant host.
//!
//! Why this file exists: the transcript, cards and connection rows are drawn by
//! `view-host` from data `ai-host` produces, and neither crate should depend on
//! the other. Everything here is plain data with no serialization traits, so
//! `view-model` keeps its two-dependency contract (`thiserror` and `toml`).
//!
//! Identities are newtypes over sixteen raw bytes rather than strings or
//! `uuid::Uuid`: `ai-host` mints and prints them, while `view-model` only
//! compares, hashes and copies them.

use std::fmt;

macro_rules! identity {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name([u8; 16]);

        impl $name {
            /// Builds the identity from its raw sixteen bytes.
            pub const fn from_bytes(bytes: [u8; 16]) -> Self {
                Self(bytes)
            }

            /// The raw sixteen bytes.
            pub const fn as_bytes(&self) -> &[u8; 16] {
                &self.0
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "("))?;
                for byte in self.0 {
                    write!(f, "{byte:02x}")?;
                }
                f.write_str(")")
            }
        }
    };
}

identity!(
    /// Identifies one saved Connection.
    ConnectionId
);
identity!(
    /// Identifies one Conversation.
    ConversationId
);
identity!(
    /// Identifies one Turn.
    TurnId
);
identity!(
    /// Identifies one progress Step.
    StepId
);
identity!(
    /// Identifies one Approval_Card decision.
    DecisionId
);
identity!(
    /// Identifies one approved Plan.
    PlanId
);
identity!(
    /// Identifies one approved plugin installation.
    InstallId
);

/// Which tool set and prompt the conversation uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Read the folder and propose file plans.
    Assist,
    /// Read the folder and create plugins; no file mutation.
    Plugin,
}

impl Mode {
    /// The label shown on the mode switch.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Assist => "Assist",
            Self::Plugin => "Plugin",
        }
    }
}

/// One provider Morph can connect to.
///
/// The order of the variants is the order the setup screen lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Provider {
    /// OpenAI's own API.
    OpenAi,
    /// Anthropic's API.
    Anthropic,
    /// Google's Gemini API.
    Gemini,
    /// OpenRouter's OpenAI-compatible endpoint.
    OpenRouter,
    /// Groq's OpenAI-compatible endpoint.
    Groq,
    /// DeepSeek's OpenAI-compatible endpoint.
    DeepSeek,
    /// Mistral's OpenAI-compatible endpoint.
    Mistral,
    /// xAI's OpenAI-compatible endpoint.
    Xai,
    /// A local Ollama server.
    Ollama,
    /// A local LM Studio server.
    LmStudio,
    /// The OpenCode Go subscription's OpenAI-compatible endpoint.
    OpenCodeGo,
    /// Any other OpenAI-compatible server.
    CustomOpenAi,
}

impl Provider {
    /// Every provider, in setup order.
    pub const ALL: [Self; 12] = [
        Self::OpenAi,
        Self::Anthropic,
        Self::Gemini,
        Self::OpenRouter,
        Self::Groq,
        Self::DeepSeek,
        Self::Mistral,
        Self::Xai,
        Self::OpenCodeGo,
        Self::Ollama,
        Self::LmStudio,
        Self::CustomOpenAi,
    ];

    /// The stable settings spelling.
    pub const fn id(self) -> &'static str {
        match self {
            Self::OpenAi => "open_ai",
            Self::Anthropic => "anthropic",
            Self::Gemini => "gemini",
            Self::OpenRouter => "open_router",
            Self::Groq => "groq",
            Self::DeepSeek => "deepseek",
            Self::Mistral => "mistral",
            Self::Xai => "xai",
            Self::Ollama => "ollama",
            Self::LmStudio => "lm_studio",
            Self::OpenCodeGo => "opencode_go",
            Self::CustomOpenAi => "custom_open_ai",
        }
    }

    /// The name a person sees.
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::Gemini => "Google Gemini",
            Self::OpenRouter => "OpenRouter",
            Self::Groq => "Groq",
            Self::DeepSeek => "DeepSeek",
            Self::Mistral => "Mistral",
            Self::Xai => "xAI",
            Self::Ollama => "Ollama",
            Self::LmStudio => "LM Studio",
            Self::OpenCodeGo => "OpenCode Go",
            Self::CustomOpenAi => "Custom OpenAI-compatible",
        }
    }

    /// Whether the server normally runs on this computer.
    pub const fn is_local(self) -> bool {
        matches!(self, Self::Ollama | Self::LmStudio)
    }

    /// Looks a provider up by its settings spelling.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|provider| provider.id() == id)
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.display_name())
    }
}

/// A saved connection. It carries no key; keys live in the Key_Store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    /// The identity the Key_Store uses.
    pub id: ConnectionId,
    /// The name shown in the panel.
    pub label: String,
    /// Which provider dialect to use.
    pub provider: Provider,
    /// The base URL as stored text; the Shell validates it on load.
    pub base_url: String,
    /// The exact model id this connection uses.
    pub model_id: String,
}

/// Who wrote a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageRole {
    /// The person using the panel.
    User,
    /// The model.
    Assistant,
}

/// How complete a message is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageStatus {
    /// Chunks are still arriving.
    Streaming,
    /// The turn finished normally.
    Complete,
    /// The user stopped the turn.
    Stopped,
    /// The provider stream failed after some text arrived.
    Incomplete,
}

/// One message in a conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Who wrote it.
    pub role: MessageRole,
    /// How complete it is.
    pub status: MessageStatus,
    /// The source text. Rendering parses it; task 8.1 adds the parsed form.
    pub text: String,
    /// When it was created, in milliseconds since the Unix epoch.
    pub created_at_ms: i64,
}

/// One conversation with its transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    /// The identity used by the Chat_Store.
    pub id: ConversationId,
    /// The display title, derived from the first user message.
    pub title: String,
    /// Which mode the conversation runs in.
    pub mode: Mode,
    /// The plain messages, in chronological order.
    pub messages: Vec<Message>,
    /// Everything the transcript shows, including steps and cards.
    pub timeline: Vec<TimelineItem>,
    /// The plugin id of a Project_Conversation, when this is one (18.1, 18.4).
    pub project: Option<String>,
    /// When it was created, in milliseconds since the Unix epoch.
    pub created_at_ms: i64,
    /// When it last changed, in milliseconds since the Unix epoch.
    pub changed_at_ms: i64,
}

/// One row of the transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TimelineItem {
    /// A user or assistant message.
    Message(Message),
    /// A collapsible summary of the Steps in one part of a Turn.
    StepSummary(StepSummary),
    /// A card that asks for a decision.
    Approval(ApprovalCard),
    /// A card that reports a completed action.
    Success(SuccessCard),
    /// A card that reports a failure and offers recovery.
    Error(ErrorCard),
    /// A short non-fatal notice.
    Warning(String),
    /// One change of the open Plugin_Project.
    Project(crate::project::ProjectEvent),
}

/// One progress Step, created when a tool call is dispatched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    /// Stable within the Turn.
    pub id: StepId,
    /// The tool name.
    pub tool: String,
    /// The model's label when valid, otherwise a bounded fallback.
    pub label: String,
    /// Redacted input for the expanded view.
    pub input: String,
    /// What happened.
    pub outcome: StepOutcome,
    /// Reasoning text that belongs to this Step.
    pub reasoning: String,
    /// How long it ran.
    pub duration_ms: u64,
}

/// The outcome of one Step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepOutcome {
    /// The call is still running.
    Running,
    /// The call finished and produced the text.
    Succeeded {
        /// The result, redacted for display; the model may see more.
        output: String,
    },
    /// The call failed with the typed reason.
    Failed {
        /// A user-safe explanation.
        error: String,
    },
    /// The plan stopped before this Step could run.
    NotRun,
}

/// The collapsed line that summarizes one or more Steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepSummary {
    /// The Steps in dispatch order.
    pub steps: Vec<Step>,
    /// The total elapsed time.
    pub duration_ms: u64,
}

impl StepSummary {
    /// `▸ <n> steps · <s> s`, the line the panel draws.
    pub fn label(&self) -> String {
        let seconds = self.duration_ms as f64 / 1000.0;
        format!("\u{25b8} {} steps \u{b7} {seconds:.1} s", self.steps.len())
    }
}

/// Why the user answered a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ApprovalDecision {
    /// Run this one operation set once.
    Approve,
    /// Run it and allow its folder for this session. A read card covers both
    /// listing and reading; a write card covers writing.
    ApproveForSession,
    /// Run it and keep its folder for later sessions. A read card covers both
    /// listing and reading; a write card covers writing.
    ApproveForFolder,
    /// Do nothing.
    Deny,
}

/// One operation row of a Plan Approval_Card.
///
/// `description` is the whole operation as a sentence and is always set. The
/// other fields split it for display, so a row can be scanned by its verb and
/// its path; a row from a source that has no such split leaves them empty and
/// is drawn from `description`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ApprovalRow {
    /// The operation in the user's terms.
    pub description: String,
    /// `Some(name)` when the target lies outside the Turn's scope.
    pub outside: Option<String>,
    /// What the operation does, such as `Move` or `Create folder`.
    pub verb: Option<String>,
    /// What it acts on, relative to the Turn's scope where it can be.
    pub subject: Option<String>,
    /// Where it goes, or the new name.
    pub to: Option<String>,
    /// Anything else worth a glance, such as a size.
    pub detail: Option<String>,
}

/// A card that asks the user to approve something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalCard {
    /// The decision this card resolves; stale ids are ignored.
    pub id: DecisionId,
    /// The heading, for example `Approve this plan`.
    pub title: String,
    /// The typed rows, in execution order.
    pub rows: Vec<ApprovalRow>,
    /// The decision, once made.
    pub decision: Option<ApprovalDecision>,
    /// Per-row outcomes, in row order, once execution has started.
    pub outcomes: Vec<String>,
}

impl ApprovalCard {
    /// Whether the card still waits for a decision.
    pub fn is_open(&self) -> bool {
        self.decision.is_none()
    }

    /// The answers the card offers, in the order they are listed.
    ///
    /// A plugin install has only `Approve` and `Deny`: a folder or session
    /// grant has no meaning for it (PD-17). Saving, deleting and discarding a
    /// project ask the same way.
    #[must_use]
    pub fn options(&self) -> Vec<ApprovalDecision> {
        let confirm_only = [
            "Save plugin",
            "Delete plugin",
            "Discard draft",
            "Allow draft",
        ]
        .iter()
        .any(|prefix| self.title.starts_with(prefix));
        [
            ApprovalDecision::Approve,
            ApprovalDecision::ApproveForSession,
            ApprovalDecision::ApproveForFolder,
            ApprovalDecision::Deny,
        ]
        .into_iter()
        .filter(|decision| {
            !confirm_only || matches!(decision, ApprovalDecision::Approve | ApprovalDecision::Deny)
        })
        .collect()
    }

    /// How many rows carry each verb, in the order the verbs first appear.
    #[must_use]
    pub fn verb_counts(&self) -> Vec<(String, usize)> {
        let mut counts: Vec<(String, usize)> = Vec::new();
        for row in &self.rows {
            let Some(verb) = &row.verb else { continue };
            match counts.iter_mut().find(|(name, _)| name == verb) {
                Some((_, count)) => *count += 1,
                None => counts.push((verb.clone(), 1)),
            }
        }
        counts
    }
}

/// One button-like action on a success card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuccessAction {
    /// The button label.
    pub label: String,
    /// What pressing it means.
    pub kind: SuccessActionKind,
}

/// The meaning of a [`SuccessAction`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuccessActionKind {
    /// Make this view the active one.
    SwitchView(String),
    /// Open the plugin's folder.
    OpenFolder(String),
}

/// A card that reports a completed action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuccessCard {
    /// The heading, for example `Plugin notes installed`.
    pub title: String,
    /// Detail lines.
    pub body: Vec<String>,
    /// Buttons, in display order.
    pub actions: Vec<SuccessAction>,
}

/// The recovery a failure card offers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorAction {
    /// Rebuild the request and try again.
    Retry,
    /// Open the connection credentials.
    EditConnection,
    /// Start a new conversation.
    NewChat,
    /// Choose another model.
    ChangeModel,
    /// Open the credentials step to enter a key.
    EnterKey,
    /// Continue from the completed work.
    Continue,
}

impl ErrorAction {
    /// The button label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Retry => "Retry",
            Self::EditConnection => "Edit connection",
            Self::NewChat => "New chat",
            Self::ChangeModel => "Change model",
            Self::EnterKey => "Enter key",
            Self::Continue => "Continue",
        }
    }
}

/// A card that reports a failure and offers recovery.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ErrorCard {
    /// The heading, for example `Could not reach the provider`.
    pub title: String,
    /// A user-safe explanation; never a body or a key.
    pub message: String,
    /// The buttons this failure offers, in display order.
    pub actions: Vec<ErrorAction>,
}

/// What a tool may do. The mode and the Permission_Gate decide which are used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Capability {
    /// List folder entries.
    ReadListing,
    /// Read file contents.
    ReadContents,
    /// Create, rename, move, copy or Trash an entry.
    ModifyFiles,
    /// Write a generated plugin inside an approved installation.
    WritePlugin,
    /// Change the open Plugin_Project's Draft.
    EditDraft,
}

impl Capability {
    /// The stable settings spelling.
    pub const fn id(self) -> &'static str {
        match self {
            Self::ReadListing => "read_listing",
            Self::ReadContents => "read_contents",
            Self::ModifyFiles => "modify_files",
            Self::WritePlugin => "write_plugin",
            Self::EditDraft => "edit_draft",
        }
    }

    /// The Capability a settings spelling names.
    pub fn from_id(id: &str) -> Option<Self> {
        match id {
            "read_listing" => Some(Self::ReadListing),
            "read_contents" => Some(Self::ReadContents),
            "modify_files" => Some(Self::ModifyFiles),
            "write_plugin" => Some(Self::WritePlugin),
            "edit_draft" => Some(Self::EditDraft),
            _ => None,
        }
    }
}

/// One catalog row for the model dropdown.
///
/// Every fact but the id is optional: a provider or an older model may report
/// none of them, and the panel leaves unknown columns blank.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelRow {
    /// The exact model id used in a request.
    pub id: String,
    /// The context window in tokens, when known.
    pub context_window: Option<u64>,
    /// Whether the model supports reasoning output, when known.
    pub reasoning: Option<bool>,
    /// A short price description, when known.
    pub price: Option<String>,
}

/// One parsed Markdown document in Morph's subset.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MarkdownDoc {
    /// The blocks, in document order.
    pub blocks: Vec<MarkdownBlock>,
}

impl MarkdownDoc {
    /// Builds a document. Every block is already within its own bounds.
    pub fn new(blocks: Vec<MarkdownBlock>) -> Self {
        Self { blocks }
    }
}

/// One block in the supported Markdown subset.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkdownBlock {
    /// A heading of level 1 through 3.
    Heading {
        /// The level, 1 through 3.
        level: u8,
        /// The heading's inline content.
        content: Vec<Inline>,
    },
    /// A paragraph of inline content.
    Paragraph(Vec<Inline>),
    /// A fenced code block.
    CodeBlock {
        /// The optional language after the opening fence.
        language: Option<String>,
        /// The code, without the fences.
        code: String,
    },
    /// A list of items.
    List {
        /// Whether the list is numbered.
        ordered: bool,
        /// The items, in order.
        items: Vec<ListItem>,
    },
    /// A table with at most eight columns and fifty rows.
    Table {
        /// The header cells.
        header: Vec<Vec<Inline>>,
        /// The body rows.
        rows: Vec<Vec<Vec<Inline>>>,
    },
    /// Source text the subset does not interpret.
    Literal(String),
}

impl MarkdownBlock {
    /// A heading, or `None` when the level is outside 1 through 3.
    pub fn heading(level: u8, content: Vec<Inline>) -> Option<Self> {
        (1..=3)
            .contains(&level)
            .then_some(Self::Heading { level, content })
    }

    /// A list, or `None` when it is empty or a depth is outside 1 through 3.
    pub fn list(ordered: bool, items: Vec<ListItem>) -> Option<Self> {
        if items.is_empty() || items.iter().any(|item| !(1..=3).contains(&item.depth)) {
            return None;
        }
        Some(Self::List { ordered, items })
    }

    /// A table, or `None` when it has more than eight columns or fifty rows.
    pub fn table(header: Vec<Vec<Inline>>, rows: Vec<Vec<Vec<Inline>>>) -> Option<Self> {
        let columns = header.len();
        if columns == 0 || columns > 8 || rows.len() > 50 {
            return None;
        }
        if rows.iter().any(|row| row.len() != columns) {
            return None;
        }
        Some(Self::Table { header, rows })
    }
}

/// One list item with its indentation depth.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListItem {
    /// The depth, 1 through 3.
    pub depth: u8,
    /// The item's inline content.
    pub content: Vec<Inline>,
}

impl ListItem {
    /// An item at `depth`, or `None` when the depth is outside 1 through 3.
    pub fn new(depth: u8, content: Vec<Inline>) -> Option<Self> {
        (1..=3).contains(&depth).then_some(Self { depth, content })
    }
}

/// One inline span.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inline {
    /// Plain text.
    Text(String),
    /// Bold text.
    Bold(Vec<Inline>),
    /// Italic text.
    Italic(Vec<Inline>),
    /// An inline code span.
    Code(String),
    /// A link.
    Link {
        /// The visible label.
        label: Vec<Inline>,
        /// The target exactly as written.
        target: String,
    },
    /// Source text the subset does not interpret.
    Literal(String),
}

/// The Warning the transcript shows when a Turn used up its tool calls. The
/// panel offers a `Continue` button next to exactly this text.
pub const TOOL_CALL_LIMIT_NOTICE: &str = "This turn reached its tool-call limit.";
