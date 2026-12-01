//! Chat persistence: one redacted, content-free JSON file per Conversation.
//!
//! Files live under `<Data_Directory>/chats/<id>.json` and are written to a
//! same-directory temporary before a rename. Every path is built here from a
//! [`ConversationId`]; no model-provided path is ever joined. A file that does
//! not parse is reported by path and modification time and never blocks the
//! others.
//!
//! Loading returns the canonical safe form: redacted text and, for a
//! content-bearing read result, an omission note with the byte count.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use serde::{Deserialize, Serialize};
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, ApprovalRow, Conversation, ConversationId, ErrorAction,
    ErrorCard, Message, MessageRole, MessageStatus, Mode, Step, StepOutcome, StepSummary,
    SuccessAction, SuccessActionKind, SuccessCard, TimelineItem,
};
use view_model::project::{ProjectEvent, ProjectEventKind};

use crate::redact::Redactor;

/// The current chat-file version.
const CHAT_FILE_VERSION: u8 = 1;

/// The longest generated title.
pub const TITLE_LIMIT: usize = 60;

/// A chat-store failure that never contains file contents or a key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum StoreError {
    /// A filesystem step failed.
    #[error("chat store: {message}")]
    Io {
        /// A short, safe explanation.
        message: String,
    },
    /// The conversation is not saved.
    #[error("chat not found")]
    NotFound,
    /// The saved file could not be parsed.
    #[error("damaged chat file: {path}")]
    Damaged {
        /// The file's path, for the History row.
        path: String,
    },
}

/// One History row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatEntry {
    /// A readable conversation.
    Saved(ChatSummary),
    /// A file that did not parse; only its path and time are trusted.
    Damaged {
        /// The file's path.
        path: String,
        /// Its modification time in milliseconds, when available.
        modified_at_ms: Option<i64>,
    },
}

/// The facts History draws for a saved conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatSummary {
    /// The conversation identity.
    pub id: ConversationId,
    /// The display title.
    pub title: String,
    /// The conversation's mode.
    pub mode: Mode,
    /// When it last changed.
    pub changed_at_ms: i64,
    /// The plugin id of a Project_Conversation.
    pub project: Option<String>,
}

/// Reads and writes one chat root.
#[derive(Debug, Clone)]
pub struct ChatStore {
    root: PathBuf,
    chats: PathBuf,
    redactor: Redactor,
}

impl ChatStore {
    /// A store under `<data_dir>/chats`.
    pub fn new(data_dir: impl AsRef<Path>, redactor: Redactor) -> Self {
        let root = data_dir.as_ref().to_path_buf();
        let chats = root.join("chats");
        Self {
            root,
            chats,
            redactor,
        }
    }

    /// Saves `conversation`, replacing an existing file atomically.
    pub fn save(&self, conversation: &Conversation) -> Result<(), StoreError> {
        let canonical = self.canonical(conversation);
        let file = ChatFileV1::from_conversation(&canonical);
        let json = serde_json::to_vec_pretty(&file).map_err(|error| StoreError::Io {
            message: format!("cannot serialize the chat: {error}"),
        })?;

        fs::create_dir_all(&self.chats).map_err(io_error)?;
        let target = self.chat_path(&conversation.id)?;
        let temp = self.temp_path(&conversation.id);
        fs::write(&temp, &json).map_err(io_error)?;
        if let Err(error) = fs::rename(&temp, &target) {
            let _ = fs::remove_file(&temp);
            return Err(io_error(error));
        }
        Ok(())
    }

    /// Loads one conversation in its canonical safe form.
    pub fn load(&self, id: &ConversationId) -> Result<Conversation, StoreError> {
        let path = self.chat_path(id)?;
        let bytes = fs::read(&path).map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                StoreError::NotFound
            } else {
                io_error(error)
            }
        })?;
        let file: ChatFileV1 = serde_json::from_slice(&bytes).map_err(|_| StoreError::Damaged {
            path: path.display().to_string(),
        })?;
        file.into_conversation(&self.redactor, *id)
            .ok_or_else(|| StoreError::Damaged {
                path: path.display().to_string(),
            })
    }

    /// Lists every saved file, newest first.
    pub fn list(&self) -> Result<Vec<ChatEntry>, StoreError> {
        let entries = match fs::read_dir(&self.chats) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(io_error(error)),
        };

        let mut chats = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|extension| extension.to_str()) != Some("json") {
                continue;
            }
            let Some(id) = id_from_file_name(&path) else {
                continue;
            };
            match fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<ChatFileV1>(&bytes).ok())
                .and_then(|file| file.into_summary(&self.redactor, id))
            {
                Some(summary) => chats.push(ChatEntry::Saved(summary)),
                None => chats.push(ChatEntry::Damaged {
                    path: path.display().to_string(),
                    modified_at_ms: modified_ms(&path),
                }),
            }
        }

        chats.sort_by(|left, right| match (left, right) {
            (ChatEntry::Saved(left), ChatEntry::Saved(right)) => {
                right.changed_at_ms.cmp(&left.changed_at_ms)
            }
            (
                ChatEntry::Damaged {
                    modified_at_ms: left,
                    ..
                },
                ChatEntry::Damaged {
                    modified_at_ms: right,
                    ..
                },
            ) => right.cmp(left),
            (ChatEntry::Saved(_), ChatEntry::Damaged { .. }) => std::cmp::Ordering::Less,
            (ChatEntry::Damaged { .. }, ChatEntry::Saved(_)) => std::cmp::Ordering::Greater,
        });
        Ok(chats)
    }

    /// Renames one saved conversation (Requirement 27.7).
    ///
    /// The title is trimmed and cut to sixty scalars; an empty result is an
    /// error, so a Conversation never loses its title.
    pub fn rename(&self, id: &ConversationId, title: &str) -> Result<(), StoreError> {
        let title: String = title.trim().chars().take(60).collect();
        if title.is_empty() {
            return Err(StoreError::Io {
                message: "a title cannot be empty".to_owned(),
            });
        }
        let mut conversation = self.load(id)?;
        conversation.title = title;
        self.save(&conversation)
    }

    /// Deletes one saved conversation.
    pub fn delete(&self, id: &ConversationId) -> Result<(), StoreError> {
        let path = self.chat_path(id)?;
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(error)),
        }
    }

    /// Deletes every saved conversation.
    pub fn clear(&self) -> Result<(), StoreError> {
        match fs::remove_dir_all(&self.chats) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(io_error(error)),
        }
    }

    /// The canonical safe form of `conversation`.
    pub fn canonical(&self, conversation: &Conversation) -> Conversation {
        let mut canonical = conversation.clone();
        canonical.title = self.redactor.redact(&canonical.title);
        canonical.project = canonical.project.map(|id| self.redactor.redact(&id));
        for message in &mut canonical.messages {
            message.text = self.redactor.redact(&message.text);
        }
        canonical.timeline = canonical
            .timeline
            .iter()
            .map(|item| self.canonical_item(item))
            .collect();
        canonical
    }

    fn canonical_item(&self, item: &TimelineItem) -> TimelineItem {
        match item {
            TimelineItem::Message(message) => TimelineItem::Message(Message {
                text: self.redactor.redact(&message.text),
                ..message.clone()
            }),
            TimelineItem::StepSummary(summary) => TimelineItem::StepSummary(StepSummary {
                steps: summary
                    .steps
                    .iter()
                    .map(|step| self.canonical_step(step))
                    .collect(),
                duration_ms: summary.duration_ms,
            }),
            TimelineItem::Approval(card) => TimelineItem::Approval(ApprovalCard {
                title: self.redactor.redact(&card.title),
                rows: card
                    .rows
                    .iter()
                    .map(|row| ApprovalRow {
                        description: self.redactor.redact(&row.description),
                        outside: row.outside.clone(),
                        verb: row.verb.clone(),
                        subject: row
                            .subject
                            .as_deref()
                            .map(|text| self.redactor.redact(text)),
                        to: row.to.as_deref().map(|text| self.redactor.redact(text)),
                        detail: row.detail.clone(),
                    })
                    .collect(),
                outcomes: card
                    .outcomes
                    .iter()
                    .map(|outcome| self.redactor.redact(outcome))
                    .collect(),
                ..card.clone()
            }),
            TimelineItem::Success(card) => TimelineItem::Success(SuccessCard {
                title: self.redactor.redact(&card.title),
                body: card
                    .body
                    .iter()
                    .map(|line| self.redactor.redact(line))
                    .collect(),
                actions: card.actions.clone(),
            }),
            TimelineItem::Error(card) => TimelineItem::Error(ErrorCard {
                title: self.redactor.redact(&card.title),
                message: self.redactor.redact(&card.message),
                actions: card.actions.clone(),
            }),
            TimelineItem::Warning(text) => TimelineItem::Warning(self.redactor.redact(text)),
            TimelineItem::Project(event) => TimelineItem::Project(ProjectEvent {
                text: self.redactor.redact(&event.text),
                diff: event.diff.as_deref().map(|diff| self.redactor.redact(diff)),
                ..event.clone()
            }),
        }
    }

    fn canonical_step(&self, step: &Step) -> Step {
        let outcome = match (&step.outcome, step.tool.as_str()) {
            (
                StepOutcome::Succeeded { output },
                "read_file" | "find" | "summarize" | "search_text",
            ) => {
                // File contents never reach the chat file.
                StepOutcome::Succeeded {
                    output: format!("[content omitted: {} bytes]", output.len()),
                }
            }
            (StepOutcome::Succeeded { output }, _) => StepOutcome::Succeeded {
                output: self.redactor.redact(output),
            },
            (StepOutcome::Failed { error }, _) => StepOutcome::Failed {
                error: self.redactor.redact(error),
            },
            (other, _) => other.clone(),
        };
        Step {
            label: self.redactor.redact(&step.label),
            input: self.redactor.redact(&step.input),
            reasoning: self.redactor.redact(&step.reasoning),
            outcome,
            ..step.clone()
        }
    }

    /// The path this store would use for `id`.
    ///
    /// Every path is built here, from a `ConversationId`; no model-provided
    /// path is accepted.
    pub fn path_for(&self, id: &ConversationId) -> Result<PathBuf, StoreError> {
        self.chat_path(id)
    }

    fn chat_path(&self, id: &ConversationId) -> Result<PathBuf, StoreError> {
        let name = format!("{}.json", uuid_text(id));
        let path = self.chats.join(name);
        self.checked(&path)
    }

    fn temp_path(&self, id: &ConversationId) -> PathBuf {
        self.chats.join(format!(".{}.tmp", uuid_text(id)))
    }

    fn checked(&self, path: &Path) -> Result<PathBuf, StoreError> {
        if path.starts_with(&self.chats) && path.starts_with(&self.root) {
            Ok(path.to_path_buf())
        } else {
            Err(StoreError::Io {
                message: "a chat path escaped its data directory".to_owned(),
            })
        }
    }
}

fn uuid_text(id: &ConversationId) -> String {
    uuid::Uuid::from_bytes(*id.as_bytes()).to_string()
}

fn id_from_file_name(path: &Path) -> Option<ConversationId> {
    let stem = path.file_stem()?.to_str()?;
    let uuid = uuid::Uuid::parse_str(stem).ok()?;
    Some(ConversationId::from_bytes(*uuid.as_bytes()))
}

fn modified_ms(path: &Path) -> Option<i64> {
    let modified = fs::metadata(path).ok()?.modified().ok()?;
    let since = modified.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(since.as_millis()).ok()
}

fn io_error(error: std::io::Error) -> StoreError {
    StoreError::Io {
        message: format!("{error}"),
    }
}

/// A title from the first user message, at most 60 scalars on a word boundary.
pub fn title_for(first_user_message: &str) -> String {
    let trimmed = first_user_message.trim();
    if trimmed.chars().count() <= TITLE_LIMIT {
        return trimmed.to_owned();
    }
    let cut: String = trimmed.chars().take(TITLE_LIMIT).collect();
    match cut.rfind(char::is_whitespace) {
        Some(index) if index > 0 => cut[..index].trim_end().to_owned(),
        _ => cut,
    }
}

// ---------------------------------------------------------------------------
// Serialized form
// ---------------------------------------------------------------------------

#[derive(Debug, Serialize, Deserialize)]
struct ChatFileV1 {
    version: u8,
    id: String,
    title: String,
    mode: String,
    messages: Vec<StoredMessage>,
    timeline: Vec<StoredItem>,
    /// The plugin id of a Project_Conversation; absent in older files (18.1).
    #[serde(default)]
    project: Option<String>,
    created_at_ms: i64,
    changed_at_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredMessage {
    role: String,
    status: String,
    text: String,
    created_at_ms: i64,
}

#[derive(Debug, Serialize, Deserialize)]
enum StoredItem {
    Message(StoredMessage),
    StepSummary {
        steps: Vec<StoredStep>,
        duration_ms: u64,
    },
    Approval {
        id: String,
        title: String,
        rows: Vec<StoredRow>,
        decision: Option<String>,
        outcomes: Vec<String>,
    },
    Success {
        title: String,
        body: Vec<String>,
        actions: Vec<StoredAction>,
    },
    Error {
        title: String,
        message: String,
        actions: Vec<String>,
    },
    Warning(String),
    Project {
        kind: String,
        text: String,
        #[serde(default)]
        diff: Option<String>,
        at_ms: i64,
    },
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredRow {
    description: String,
    outside: Option<String>,
    // Chats saved before rows were split for display have none of these.
    #[serde(default)]
    verb: Option<String>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    to: Option<String>,
    #[serde(default)]
    detail: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredAction {
    label: String,
    kind: String,
    target: String,
}

#[derive(Debug, Serialize, Deserialize)]
struct StoredStep {
    id: String,
    tool: String,
    label: String,
    input: String,
    outcome: StoredOutcome,
    reasoning: String,
    duration_ms: u64,
}

#[derive(Debug, Serialize, Deserialize)]
enum StoredOutcome {
    Running,
    Succeeded(String),
    Failed(String),
    NotRun,
}

impl ChatFileV1 {
    fn from_conversation(conversation: &Conversation) -> Self {
        Self {
            version: CHAT_FILE_VERSION,
            id: uuid_text(&conversation.id),
            title: conversation.title.clone(),
            mode: mode_id(conversation.mode).to_owned(),
            messages: conversation.messages.iter().map(stored_message).collect(),
            timeline: conversation.timeline.iter().map(stored_item).collect(),
            project: conversation.project.clone(),
            created_at_ms: conversation.created_at_ms,
            changed_at_ms: conversation.changed_at_ms,
        }
    }

    fn into_conversation(self, redactor: &Redactor, id: ConversationId) -> Option<Conversation> {
        if self.version != CHAT_FILE_VERSION {
            return None;
        }
        Some(Conversation {
            id,
            title: redactor.redact(&self.title),
            mode: mode_from(&self.mode)?,
            messages: self
                .messages
                .into_iter()
                .filter_map(loaded_message)
                .collect(),
            timeline: self.timeline.into_iter().filter_map(loaded_item).collect(),
            project: self.project,
            created_at_ms: self.created_at_ms,
            changed_at_ms: self.changed_at_ms,
        })
    }

    fn into_summary(self, redactor: &Redactor, id: ConversationId) -> Option<ChatSummary> {
        if self.version != CHAT_FILE_VERSION {
            return None;
        }
        Some(ChatSummary {
            id,
            title: redactor.redact(&self.title),
            mode: mode_from(&self.mode)?,
            changed_at_ms: self.changed_at_ms,
            project: self.project,
        })
    }
}

fn mode_id(mode: Mode) -> &'static str {
    match mode {
        Mode::Assist => "assist",
        Mode::Plugin => "plugin",
    }
}

fn mode_from(id: &str) -> Option<Mode> {
    match id {
        "assist" => Some(Mode::Assist),
        "plugin" => Some(Mode::Plugin),
        _ => None,
    }
}

fn stored_message(message: &Message) -> StoredMessage {
    StoredMessage {
        role: match message.role {
            MessageRole::User => "user",
            MessageRole::Assistant => "assistant",
        }
        .to_owned(),
        status: match message.status {
            MessageStatus::Streaming => "streaming",
            MessageStatus::Complete => "complete",
            MessageStatus::Stopped => "stopped",
            MessageStatus::Incomplete => "incomplete",
        }
        .to_owned(),
        text: message.text.clone(),
        created_at_ms: message.created_at_ms,
    }
}

fn loaded_message(message: StoredMessage) -> Option<Message> {
    Some(Message {
        role: match message.role.as_str() {
            "user" => MessageRole::User,
            "assistant" => MessageRole::Assistant,
            _ => return None,
        },
        status: match message.status.as_str() {
            "streaming" => MessageStatus::Streaming,
            "complete" => MessageStatus::Complete,
            "stopped" => MessageStatus::Stopped,
            "incomplete" => MessageStatus::Incomplete,
            _ => return None,
        },
        created_at_ms: message.created_at_ms,
        text: message.text,
    })
}

fn stored_item(item: &TimelineItem) -> StoredItem {
    match item {
        TimelineItem::Message(message) => StoredItem::Message(stored_message(message)),
        TimelineItem::StepSummary(summary) => StoredItem::StepSummary {
            steps: summary.steps.iter().map(stored_step).collect(),
            duration_ms: summary.duration_ms,
        },
        TimelineItem::Approval(card) => StoredItem::Approval {
            id: hex_id(card.id.as_bytes()),
            title: card.title.clone(),
            rows: card
                .rows
                .iter()
                .map(|row| StoredRow {
                    description: row.description.clone(),
                    outside: row.outside.clone(),
                    verb: row.verb.clone(),
                    subject: row.subject.clone(),
                    to: row.to.clone(),
                    detail: row.detail.clone(),
                })
                .collect(),
            decision: card.decision.map(|decision| {
                match decision {
                    ApprovalDecision::Approve => "approve",
                    ApprovalDecision::ApproveForSession => "approve_session",
                    ApprovalDecision::ApproveForFolder => "approve_folder",
                    ApprovalDecision::Deny => "deny",
                }
                .to_owned()
            }),
            outcomes: card.outcomes.clone(),
        },
        TimelineItem::Success(card) => StoredItem::Success {
            title: card.title.clone(),
            body: card.body.clone(),
            actions: card
                .actions
                .iter()
                .map(|action| {
                    let (kind, target) = match &action.kind {
                        SuccessActionKind::SwitchView(view) => ("switch_view", view.clone()),
                        SuccessActionKind::OpenFolder(path) => ("open_folder", path.clone()),
                    };
                    StoredAction {
                        label: action.label.clone(),
                        kind: kind.to_owned(),
                        target,
                    }
                })
                .collect(),
        },
        TimelineItem::Error(card) => StoredItem::Error {
            title: card.title.clone(),
            message: card.message.clone(),
            actions: card
                .actions
                .iter()
                .map(|action| error_action_id(*action).to_owned())
                .collect(),
        },
        TimelineItem::Warning(text) => StoredItem::Warning(text.clone()),
        TimelineItem::Project(event) => StoredItem::Project {
            kind: project_event_kind_id(event.kind).to_owned(),
            text: event.text.clone(),
            diff: event.diff.clone(),
            at_ms: event.at_ms,
        },
    }
}

fn loaded_item(item: StoredItem) -> Option<TimelineItem> {
    Some(match item {
        StoredItem::Message(message) => TimelineItem::Message(loaded_message(message)?),
        StoredItem::StepSummary { steps, duration_ms } => TimelineItem::StepSummary(StepSummary {
            steps: steps.into_iter().filter_map(loaded_step).collect(),
            duration_ms,
        }),
        StoredItem::Approval {
            id,
            title,
            rows,
            decision,
            outcomes,
        } => TimelineItem::Approval(ApprovalCard {
            id: view_model::assistant::DecisionId::from_bytes(bytes_id(&id)?),
            title,
            rows: rows
                .into_iter()
                .map(|row| ApprovalRow {
                    description: row.description,
                    outside: row.outside,
                    verb: row.verb,
                    subject: row.subject,
                    to: row.to,
                    detail: row.detail,
                })
                .collect(),
            decision: decision.and_then(|decision| {
                Some(match decision.as_str() {
                    "approve" => ApprovalDecision::Approve,
                    "approve_session" => ApprovalDecision::ApproveForSession,
                    "approve_folder" => ApprovalDecision::ApproveForFolder,
                    "deny" => ApprovalDecision::Deny,
                    _ => return None,
                })
            }),
            outcomes,
        }),
        StoredItem::Success {
            title,
            body,
            actions,
        } => TimelineItem::Success(SuccessCard {
            title,
            body,
            actions: actions
                .into_iter()
                .filter_map(|action| {
                    Some(SuccessAction {
                        label: action.label,
                        kind: match action.kind.as_str() {
                            "switch_view" => SuccessActionKind::SwitchView(action.target),
                            "open_folder" => SuccessActionKind::OpenFolder(action.target),
                            _ => return None,
                        },
                    })
                })
                .collect(),
        }),
        StoredItem::Error {
            title,
            message,
            actions,
        } => TimelineItem::Error(ErrorCard {
            title,
            message,
            actions: actions
                .into_iter()
                .filter_map(|action| error_action_from(&action))
                .collect(),
        }),
        StoredItem::Warning(text) => TimelineItem::Warning(text),
        StoredItem::Project {
            kind,
            text,
            diff,
            at_ms,
        } => TimelineItem::Project(ProjectEvent {
            kind: project_event_kind_from(&kind)?,
            text,
            diff,
            at_ms,
        }),
    })
}

/// The stable spelling of a Project_Event kind.
fn project_event_kind_id(kind: ProjectEventKind) -> &'static str {
    match kind {
        ProjectEventKind::Created => "created",
        ProjectEventKind::Forked => "forked",
        ProjectEventKind::Opened => "opened",
        ProjectEventKind::Edited => "edited",
        ProjectEventKind::Added => "added",
        ProjectEventKind::Removed => "removed",
        ProjectEventKind::Renamed => "renamed",
        ProjectEventKind::Manifest => "manifest",
        ProjectEventKind::Reloaded => "reloaded",
        ProjectEventKind::Preview => "preview",
        ProjectEventKind::Saved => "saved",
        ProjectEventKind::Reverted => "reverted",
        ProjectEventKind::Discarded => "discarded",
    }
}

fn project_event_kind_from(id: &str) -> Option<ProjectEventKind> {
    Some(match id {
        "created" => ProjectEventKind::Created,
        "forked" => ProjectEventKind::Forked,
        "opened" => ProjectEventKind::Opened,
        "edited" => ProjectEventKind::Edited,
        "added" => ProjectEventKind::Added,
        "removed" => ProjectEventKind::Removed,
        "renamed" => ProjectEventKind::Renamed,
        "manifest" => ProjectEventKind::Manifest,
        "reloaded" => ProjectEventKind::Reloaded,
        "preview" => ProjectEventKind::Preview,
        "saved" => ProjectEventKind::Saved,
        "reverted" => ProjectEventKind::Reverted,
        "discarded" => ProjectEventKind::Discarded,
        _ => return None,
    })
}

fn stored_step(step: &Step) -> StoredStep {
    StoredStep {
        id: hex_id(step.id.as_bytes()),
        tool: step.tool.clone(),
        label: step.label.clone(),
        input: step.input.clone(),
        outcome: match &step.outcome {
            StepOutcome::Running => StoredOutcome::Running,
            StepOutcome::Succeeded { output } => StoredOutcome::Succeeded(output.clone()),
            StepOutcome::Failed { error } => StoredOutcome::Failed(error.clone()),
            StepOutcome::NotRun => StoredOutcome::NotRun,
        },
        reasoning: step.reasoning.clone(),
        duration_ms: step.duration_ms,
    }
}

fn loaded_step(step: StoredStep) -> Option<Step> {
    Some(Step {
        id: view_model::assistant::StepId::from_bytes(bytes_id(&step.id)?),
        tool: step.tool,
        label: step.label,
        input: step.input,
        outcome: match step.outcome {
            StoredOutcome::Running => StepOutcome::Running,
            StoredOutcome::Succeeded(output) => StepOutcome::Succeeded { output },
            StoredOutcome::Failed(error) => StepOutcome::Failed { error },
            StoredOutcome::NotRun => StepOutcome::NotRun,
        },
        reasoning: step.reasoning,
        duration_ms: step.duration_ms,
    })
}

fn error_action_id(action: ErrorAction) -> &'static str {
    match action {
        ErrorAction::Retry => "retry",
        ErrorAction::EditConnection => "edit_connection",
        ErrorAction::NewChat => "new_chat",
        ErrorAction::ChangeModel => "change_model",
        ErrorAction::EnterKey => "enter_key",
        ErrorAction::Continue => "continue",
    }
}

fn error_action_from(id: &str) -> Option<ErrorAction> {
    Some(match id {
        "retry" => ErrorAction::Retry,
        "edit_connection" => ErrorAction::EditConnection,
        "new_chat" => ErrorAction::NewChat,
        "change_model" => ErrorAction::ChangeModel,
        "enter_key" => ErrorAction::EnterKey,
        "continue" => ErrorAction::Continue,
        _ => return None,
    })
}

fn hex_id(bytes: &[u8; 16]) -> String {
    let mut text = String::with_capacity(32);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(text, "{byte:02x}");
    }
    text
}

fn bytes_id(text: &str) -> Option<[u8; 16]> {
    if text.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (index, chunk) in text.as_bytes().chunks(2).enumerate() {
        let chunk = std::str::from_utf8(chunk).ok()?;
        bytes[index] = u8::from_str_radix(chunk, 16).ok()?;
    }
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_are_bounded_at_a_word_boundary() {
        assert_eq!(title_for("  short title  "), "short title");
        let long = "word ".repeat(30);
        let title = title_for(&long);
        assert!(title.chars().count() <= TITLE_LIMIT);
        assert!(!title.ends_with(' '));

        let no_boundary = "x".repeat(100);
        assert_eq!(title_for(&no_boundary).chars().count(), TITLE_LIMIT);
    }

    #[test]
    fn a_title_counts_scalars_not_bytes() {
        let title = title_for(&"é".repeat(100));
        assert_eq!(title.chars().count(), TITLE_LIMIT);
    }

    #[test]
    fn a_chat_saved_before_approval_split_fields_still_loads() {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let id = ConversationId::from_bytes([9; 16]);
        let store = ChatStore::new(dir.path(), Redactor::new(Vec::new()));
        let legacy = format!(
            r#"{{
                "version": 1,
                "id": "{id_text}",
                "title": "Old plan",
                "mode": "assist",
                "messages": [],
                "timeline": [
                    {{
                        "Approval": {{
                            "id": "03030303030303030303030303030303",
                            "title": "Approve this plan",
                            "rows": [
                                {{
                                    "description": "Read the plan",
                                    "outside": null
                                }}
                            ],
                            "decision": null,
                            "outcomes": []
                        }}
                    }}
                ],
                "created_at_ms": 100,
                "changed_at_ms": 200
            }}"#,
            id_text = uuid_text(&id)
        );
        fs::create_dir_all(&store.chats).expect("the chats directory");
        fs::write(store.path_for(&id).expect("a path"), legacy).expect("write a legacy chat");

        let loaded = store.load(&id).expect("a legacy chat loads");
        assert_eq!(loaded.id, id);
        assert_eq!(loaded.title, "Old plan");
        assert_eq!(loaded.project, None);
        let Some(TimelineItem::Approval(card)) = loaded.timeline.first() else {
            panic!("the approval card was lost");
        };
        assert_eq!(card.rows.len(), 1);
        let row = &card.rows[0];
        assert_eq!(row.description, "Read the plan");
        assert_eq!(row.outside, None);
        assert_eq!(row.verb, None);
        assert_eq!(row.subject, None);
        assert_eq!(row.to, None);
        assert_eq!(row.detail, None);
    }

    #[test]
    fn paths_stay_below_the_root() {
        let store = ChatStore::new("/data", Redactor::new(Vec::new()));
        let id = ConversationId::from_bytes([9; 16]);
        let path = store.chat_path(&id).expect("a valid path");
        assert!(path.starts_with("/data/chats"));
    }
}

#[cfg(test)]
mod title_tests {
    use super::*;
    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        // Feature: ai-panel, Property 40: Conversation titles are bounded at a word boundary
        // **Validates: Requirements 27.7**
        #[test]
        fn titles_are_bounded_at_a_word_boundary(message in "\\PC{0,300}") {
            let title = title_for(&message);
            prop_assert!(title.chars().count() <= TITLE_LIMIT);
            prop_assert_eq!(title.as_str(), title.trim());
            let trimmed = message.trim();
            if trimmed.chars().count() <= TITLE_LIMIT {
                prop_assert_eq!(title, trimmed);
            } else {
                let expected_prefix: String = trimmed.chars().take(TITLE_LIMIT).collect();
                if let Some(index) = expected_prefix.rfind(char::is_whitespace)
                    && index > 0
                {
                    prop_assert_eq!(title, expected_prefix[..index].trim_end());
                    return Ok(());
                }
                prop_assert_eq!(title.chars().count(), TITLE_LIMIT);
            }
        }
    }
}
