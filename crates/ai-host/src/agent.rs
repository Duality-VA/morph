//! One Turn of the assistant loop.
//!
//! The loop owns product policy around the provider: a fixed scope and context,
//! a fresh [`TurnBudget`], the assembled Instruction_Set, Step records, Stop and
//! the terminal event. The provider adapter owns the mechanical model-call and
//! tool-result cycle. Tool calls are already executed by the time the loop sees
//! their `StepStarted`/`StepFinished` events, because the adapter performs them
//! through the [`ToolEnvironment`].
//!
//! Exactly one `Ended` event is emitted, on every path.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use engine_core::VfsPath;
use futures::StreamExt;
use tokio::sync::mpsc::UnboundedSender;
use view_model::assistant::{
    ApprovalCard, Conversation, ErrorCard, Message, MessageRole, MessageStatus, Mode, Step,
    StepOutcome, StepSummary, TimelineItem, TurnId,
};

use crate::budget::TurnBudget;
use crate::gate::GatedEnvironment;
use crate::instructions;
use crate::permission::Grant;
use crate::provider::{
    ConnectionSecret, ProviderClient, ProviderError, ProviderEvent, ProviderMessage, ProviderTurn,
    ToolEnvironment, ToolSpec, TurnCancellation,
};

/// The platform the Turn was started on, for the context projection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Platform {
    /// Linux.
    Linux,
    /// Windows.
    Windows,
    /// macOS.
    MacOs,
    /// Anything else.
    Other,
}

impl Platform {
    /// The host's platform.
    pub fn host() -> Self {
        if cfg!(target_os = "linux") {
            Self::Linux
        } else if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Other
        }
    }
}

/// Whether an earlier tool result can still be trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    /// Nothing known has touched it since: reuse it.
    Unchanged,
    /// Something changed, or may have: call the tool again for current facts.
    Changed,
}

/// One result an earlier turn of this conversation got from a tool.
///
/// The model's history is text only, so without this a result is gone after
/// the turn that made it and the model asks again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EarlierResult {
    /// The tool.
    pub tool: String,
    /// Its arguments, without the step label.
    pub args: String,
    /// When it was taken, in milliseconds since the Unix epoch.
    pub at_ms: i64,
    /// Whether it still holds.
    pub freshness: Freshness,
    /// The result, cut to a few lines. Empty when it is `Changed`: a result
    /// known to be out of date is not shown, so it cannot be used.
    pub text: String,
}

/// A snapshot fixed when the Turn starts.
///
/// Navigation, selection and show-hidden changes after this point do not alter
/// it, nor the Scope_Folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnContext {
    /// The immutable Scope_Folder.
    pub scope: VfsPath,
    /// The display path shown in the context bar.
    pub display_path: String,
    /// The conversation's mode.
    pub mode: Mode,
    /// The host platform.
    pub platform: Platform,
    /// At most the first fifty selected display names.
    pub selected_names: Vec<String>,
    /// Whether hidden entries were visible when the Turn started.
    pub show_hidden: bool,
    /// What earlier turns of this conversation found out, oldest first.
    pub earlier: Vec<EarlierResult>,
    /// The open Plugin_Project's edit permission.
    pub session: crate::project::ProjectSession,
    /// What the model should know about the open project.
    pub project: Option<crate::project::ProjectContext>,
}

/// Everything one run needs that does not come from the provider.
pub struct TurnInput {
    /// The Turn's identity.
    pub turn: TurnId,
    /// The conversation up to the point the Turn starts.
    pub conversation: Conversation,
    /// The fixed context and scope.
    pub context: TurnContext,
    /// The connection and its key.
    pub connection: ConnectionSecret,
    /// The user's AGENTS.md text, when present.
    pub user_instructions: Option<String>,
    /// The Plugin_Skills text, used in Plugin mode only.
    pub plugin_skills: Option<String>,
    /// The tools the mode offers. Empty until the tools are defined.
    pub tools: Vec<ToolSpec>,
    /// The Shell's tool bridge.
    pub environment: Arc<dyn ToolEnvironment>,
    /// The Grants already held when this Turn starts.
    pub grants: Vec<Grant>,
    /// The provider-spelled reasoning effort, when one was chosen.
    pub effort: Option<String>,
    /// Files that travel with the newest user message.
    pub attachments: Vec<crate::provider::Attachment>,
}

/// How a Turn ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnEnd {
    /// The provider finished normally.
    Complete,
    /// The user stopped the Turn.
    Stopped,
    /// The stream failed after text arrived.
    Incomplete,
    /// The budget refused the next dispatch.
    BudgetExhausted,
}

/// One event the Shell applies to the conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnEvent {
    /// A text delta for the assistant message.
    Text {
        /// The new text.
        delta: String,
    },
    /// A reasoning delta.
    Reasoning {
        /// The new text.
        delta: String,
    },
    /// An API reference topic was read, so the Shell can keep it for the next
    /// Turn of this conversation.
    Reference {
        /// The topic name.
        topic: String,
        /// The section the model saw.
        text: String,
    },
    /// A Step started; this is also the one Status_Line.
    StepStarted(Step),
    /// A Step finished.
    StepFinished {
        /// The Step's identity.
        id: view_model::assistant::StepId,
        /// What happened.
        outcome: StepOutcome,
        /// How long it ran.
        duration_ms: u64,
    },
    /// A short Status_Line that is not a Step.
    Status {
        /// The line, or `None` to clear it.
        label: Option<String>,
    },
    /// A card asks for a decision.
    Approval(ApprovalCard),
    /// The person allowed a capability for a session or a folder, so the Shell
    /// can keep the Grant for later Turns.
    Granted(Grant),
    /// A non-fatal warning.
    Warning(String),
    /// A typed failure card.
    Error(ErrorCard),
    /// The Turn ended. Exactly one of these is emitted.
    Ended(TurnEnd),
}

/// Runs one Turn, sending each event as it happens.
///
/// `events` is the runtime's event channel. The function returns after the
/// terminal [`TurnEvent::Ended`] has been sent. Dropping it early (a dropped
/// receiver) stops the stream.
pub async fn run(
    input: TurnInput,
    provider: Arc<dyn ProviderClient>,
    cancellation: TurnCancellation,
    events: UnboundedSender<TurnEvent>,
) {
    let mut instructions = instructions::compile(
        input.context.mode,
        input.plugin_skills.as_deref(),
        input.user_instructions.as_deref(),
    );
    instructions.text.push('\n');
    instructions
        .text
        .push_str(&instructions::context_section(&input.context, now_ms()));
    if instructions.user_instructions_cut {
        let _ = events.send(TurnEvent::Warning(
            "Your instructions were cut to 16 KiB.".to_owned(),
        ));
    }

    let budget = Arc::new(Mutex::new(TurnBudget::new()));
    let exhausted = Arc::new(AtomicBool::new(false));
    let gated: Arc<dyn ToolEnvironment> = Arc::new(GatedEnvironment::new(
        Arc::clone(&input.environment),
        input.context.scope.clone(),
        input.context.mode,
        input.grants.clone(),
        Arc::clone(&budget),
        Arc::clone(&exhausted),
        cancellation.clone(),
        events.clone(),
        input.context.show_hidden,
        input.context.session.clone(),
    ));
    let request = ProviderTurn {
        connection: input.connection,
        instructions: instructions.text,
        messages: provider_messages(&input.conversation),
        session: Some(session_id(input.conversation.id)),
        effort: input.effort,
        attachments: input.attachments,
    };
    let mut stream = provider
        .run_turn(request, input.tools, gated, cancellation.clone())
        .into_events();

    let mut saw_text = false;
    loop {
        if exhausted.load(Ordering::SeqCst) {
            let _ = events.send(TurnEvent::Ended(TurnEnd::BudgetExhausted));
            return;
        }
        let next = tokio::select! {
            biased;
            () = cancellation.cancelled() => {
                // Drop the stream below, which cancels the provider request.
                let _ = events.send(TurnEvent::Status { label: None });
                let _ = events.send(TurnEvent::Ended(TurnEnd::Stopped));
                return;
            }
            next = stream.next() => next,
        };

        match next {
            None if cancellation.is_cancelled() => {
                let _ = events.send(TurnEvent::Status { label: None });
                let _ = events.send(TurnEvent::Ended(TurnEnd::Stopped));
                return;
            }
            Some(ProviderEvent::Failed(_)) if cancellation.is_cancelled() => {
                let _ = events.send(TurnEvent::Status { label: None });
                let _ = events.send(TurnEvent::Ended(TurnEnd::Stopped));
                return;
            }
            None => {
                // The stream ended without a terminal event.
                let card = error_card(ProviderError::IncompleteStream);
                let _ = events.send(TurnEvent::Error(card));
                let _ = events.send(TurnEvent::Ended(TurnEnd::Incomplete));
                return;
            }
            Some(ProviderEvent::Text { delta }) => {
                saw_text = true;
                let _ = events.send(TurnEvent::Text { delta });
            }
            Some(ProviderEvent::Reasoning { delta }) => {
                let _ = events.send(TurnEvent::Reasoning { delta });
            }
            Some(ProviderEvent::StepStarted {
                id,
                tool,
                label,
                input,
            }) => {
                let reserved = {
                    let mut budget = budget.lock().unwrap_or_else(PoisonError::into_inner);
                    budget.reserve_call()
                };
                if reserved.is_err() {
                    let limit = crate::budget::BudgetLimit::ToolCalls;
                    let _ = events.send(TurnEvent::Warning(limit.message().to_owned()));
                    let _ = events.send(TurnEvent::Ended(TurnEnd::BudgetExhausted));
                    return;
                }
                let step = Step {
                    id,
                    label: step_label(&tool, label.as_deref()),
                    input,
                    tool,
                    outcome: StepOutcome::Running,
                    reasoning: String::new(),
                    duration_ms: 0,
                };
                let _ = events.send(TurnEvent::Status {
                    label: Some(format!("{}…", step.label)),
                });
                let _ = events.send(TurnEvent::StepStarted(step));
            }
            Some(ProviderEvent::StepFinished {
                id,
                outcome,
                duration_ms,
            }) => {
                let _ = events.send(TurnEvent::Status { label: None });
                let _ = events.send(TurnEvent::StepFinished {
                    id,
                    outcome,
                    duration_ms,
                });
            }
            Some(ProviderEvent::Usage { input, output }) => {
                let charged = {
                    let mut budget = budget.lock().unwrap_or_else(PoisonError::into_inner);
                    budget.charge_usage(input.unwrap_or(0), output.unwrap_or(0))
                };
                if charged.is_err() {
                    let limit = crate::budget::BudgetLimit::Tokens;
                    let _ = events.send(TurnEvent::Warning(limit.message().to_owned()));
                    let _ = events.send(TurnEvent::Ended(TurnEnd::BudgetExhausted));
                    return;
                }
            }
            Some(ProviderEvent::Finished) => {
                let _ = events.send(TurnEvent::Status { label: None });
                let _ = events.send(TurnEvent::Ended(TurnEnd::Complete));
                return;
            }
            Some(ProviderEvent::Failed(error)) => {
                let _ = events.send(TurnEvent::Status { label: None });
                let _ = events.send(TurnEvent::Error(error_card(error)));
                let _ = events.send(TurnEvent::Ended(if saw_text {
                    TurnEnd::Incomplete
                } else {
                    TurnEnd::Complete
                }));
                return;
            }
        }
    }
}

/// The messages a Retry rebuilds from: completed work only.
///
/// A streaming assistant item is excluded, so an incomplete answer is never
/// replayed. Completed messages and Step records stay in the conversation and
/// are not re-dispatched.
pub fn retry_messages(conversation: &Conversation) -> Vec<ProviderMessage> {
    provider_messages(conversation)
}

/// The wall clock in milliseconds since the Unix epoch.
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

/// What the model is told stands in for the answer a stopped request never got.
pub const UNANSWERED_NOTE: &str = "[The person stopped this request before I answered it. \
It is not pending: do not act on it unless they ask again.]";

/// The conversation as provider messages, excluding a streaming assistant item.
///
/// A request that was stopped or failed has no reply, which would leave two
/// user messages in a row and make the first look still open. A note takes the
/// reply's place so the model reads it as abandoned.
fn provider_messages(conversation: &Conversation) -> Vec<ProviderMessage> {
    let mut messages: Vec<ProviderMessage> = Vec::new();
    for message in conversation
        .messages
        .iter()
        .filter(|message| message.status != MessageStatus::Streaming)
    {
        if message.role == view_model::assistant::MessageRole::User
            && messages
                .last()
                .is_some_and(|last| last.role == view_model::assistant::MessageRole::User)
        {
            messages.push(ProviderMessage {
                role: view_model::assistant::MessageRole::Assistant,
                text: UNANSWERED_NOTE.to_owned(),
            });
        }
        messages.push(ProviderMessage {
            role: message.role,
            text: message.text.clone(),
        });
    }
    messages
}

/// The Step label: the model's when it has 1..=60 scalars, otherwise a
/// deterministic fallback from the tool name.
pub fn step_label(tool: &str, model_label: Option<&str>) -> String {
    valid_label(model_label).unwrap_or_else(|| fallback_label(tool))
}

/// The model's label when it has 1..=60 Unicode scalars.
fn valid_label(label: Option<&str>) -> Option<String> {
    let label = label?.trim();
    let count = label.chars().count();
    (1..=60).contains(&count).then(|| label.to_owned())
}

/// A bounded fallback label from the tool name.
fn fallback_label(tool: &str) -> String {
    let label = match tool {
        "list_folder" => "Listing the folder".to_owned(),
        "stat" => "Checking a file".to_owned(),
        "read_file" => "Reading a file".to_owned(),
        "find" => "Finding files".to_owned(),
        "summarize" => "Totalling a folder".to_owned(),
        "disk_space" => "Checking disk space".to_owned(),
        "search_text" => "Searching file contents".to_owned(),
        "propose_plan" => "Preparing a plan".to_owned(),
        "list_plugins" => "Listing plugins".to_owned(),
        "create_plugin" => "Creating a plugin".to_owned(),
        "open_plugin" => "Opening a plugin".to_owned(),
        "fork_plugin" => "Forking a plugin".to_owned(),
        "list_plugin_files" => "Listing plugin files".to_owned(),
        "read_plugin_file" => "Reading a plugin file".to_owned(),
        "write_plugin_file" => "Writing a plugin file".to_owned(),
        "patch_plugin_file" => "Patching a plugin file".to_owned(),
        "delete_plugin_file" => "Deleting a plugin file".to_owned(),
        "rename_plugin_file" => "Renaming a plugin file".to_owned(),
        "set_manifest" => "Editing the manifest".to_owned(),
        "get_diagnostics" => "Reading diagnostics".to_owned(),
        "validate_plugin" => "Validating the plugin".to_owned(),
        "preview_render" => "Previewing the view".to_owned(),
        "sample_data" => "Sampling the folder".to_owned(),
        "peek_file" => "Peeking at a file".to_owned(),
        "peek_folder" => "Peeking at a folder".to_owned(),
        "test_scraper" => "Testing the scraper".to_owned(),
        "api_reference" => "Reading the API reference".to_owned(),
        "save_plugin" => "Saving the plugin".to_owned(),
        "discard_draft" => "Discarding the draft".to_owned(),
        "delete_plugin" => "Deleting the plugin".to_owned(),
        other => format!("Using {other}"),
    };
    label.chars().take(60).collect()
}

/// A typed failure as the card Requirement 23 expects.
pub fn error_card(error: ProviderError) -> ErrorCard {
    ErrorCard {
        title: error_title(&error).to_owned(),
        message: error.to_string(),
        actions: error.actions(),
    }
}

fn error_title(error: &ProviderError) -> &'static str {
    match error {
        ProviderError::Unreachable { .. } => "Could not reach the provider",
        ProviderError::RefusedHost { .. } => "The local server refused the connection",
        ProviderError::Timeout { .. } => "The provider timed out",
        ProviderError::Authentication => "Authentication failed",
        ProviderError::RateLimit { .. } => "The provider is rate limiting requests",
        ProviderError::ContextOverflow => "The conversation is too long",
        ProviderError::ToolsUnsupported => "This model cannot use tools",
        ProviderError::IncompleteStream => "The answer was not finished",
        ProviderError::Other { .. } => "The provider request failed",
    }
}

/// Builds an assistant message from completed text.
pub fn assistant_message(text: String, status: MessageStatus, now_ms: i64) -> Message {
    Message {
        role: MessageRole::Assistant,
        status,
        text,
        created_at_ms: now_ms,
    }
}

/// Builds the timeline summary of `steps`, finished at `started`.
pub fn step_summary(steps: Vec<Step>, started: Instant) -> StepSummary {
    StepSummary {
        steps,
        duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    }
}

/// Whether `item` is a content-bearing timeline item.
pub fn is_content_bearing(item: &TimelineItem) -> bool {
    matches!(item, TimelineItem::Message(_))
}

/// The conversation's stable session id: `morph-` and its id in hex.
fn session_id(id: view_model::assistant::ConversationId) -> String {
    use std::fmt::Write as _;
    let mut text = String::from("morph-");
    for byte in id.as_bytes() {
        let _ = write!(text, "{byte:02x}");
    }
    text
}
