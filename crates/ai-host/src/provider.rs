//! The provider-neutral contract the assistant runs on.
//!
//! Why this file exists: Morph's turns must work against any provider and be
//! testable without a network. [`ProviderClient`] is the only way a turn talks
//! to a model, [`ToolEnvironment`] is the only way a turn touches a user file,
//! and [`ProviderEvent`] is the typed stream between them. The Rig adapter in
//! `providers::rig` implements this contract; `FakeModel` implements it from a
//! script.
//!
//! No Rig type appears here, and [`ProviderError`] never carries a response
//! body or a key.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use async_trait::async_trait;
use futures::stream::BoxStream;
use tokio::sync::Notify;

use view_model::assistant::{
    ApprovalCard, Capability, Connection, DecisionId, MessageRole, ModelRow, Provider, StepId,
    StepOutcome,
};

use crate::tools::plan::{ApprovedPlan, PlanOutcome};

pub use view_model::assistant::ApprovalDecision;

/// A result from a provider call.
pub type ProviderResult<T> = std::result::Result<T, ProviderError>;

/// One model connection plus the key it uses for the duration of a call.
///
/// The value is built for a connection test or a Turn and dropped afterwards.
/// It is never serialized and never logged.
#[derive(Debug, Clone)]
pub struct ConnectionSecret {
    /// The saved, non-secret connection description.
    pub connection: Connection,
    /// The API key, or an empty secret for a provider that needs none.
    pub secret: SecretString,
}

/// A string that prints as `[redacted]`.
///
/// Keys, tokens and other credentials travel in this wrapper so an accidental
/// `Debug` or `Display` cannot leak them. The only way to read the value is
/// [`SecretString::expose_secret`], which makes every use explicit.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretString(String);

impl SecretString {
    /// Wraps a secret value.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The secret value.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }

    /// Whether the secret is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl fmt::Display for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        // Clear the owned buffer before it is released. This is hygiene, not a
        // security guarantee: the bytes may have been copied elsewhere, and a
        // safe `String` gives no way to overwrite the allocation first.
        self.0.clear();
    }
}

/// A typed provider failure.
///
/// The variants are the cases the panel renders as Requirement 23 cards. No
/// variant carries a response body, a header value or a key, so `Display` is
/// safe to show and to log.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ProviderError {
    /// The host could not be reached at all.
    #[error("could not reach {provider}")]
    Unreachable {
        /// The provider that could not be reached.
        provider: Provider,
    },
    /// The provider refused the connection, as a local server does when it is
    /// not running.
    #[error("{provider} refused the connection; is the local server running?")]
    RefusedHost {
        /// The provider that refused.
        provider: Provider,
    },
    /// The request exceeded its time limit.
    #[error("the request to {provider} timed out")]
    Timeout {
        /// The provider that timed out.
        provider: Provider,
    },
    /// The key is missing or rejected.
    #[error("authentication failed; check the API key")]
    Authentication,
    /// The provider asked us to slow down.
    #[error("rate limited{}", retry_suffix(*retry_after_seconds))]
    RateLimit {
        /// The provider's retry hint, when supplied.
        retry_after_seconds: Option<u64>,
    },
    /// The conversation no longer fits the model's context window.
    #[error("the conversation is too long for this model's context window")]
    ContextOverflow,
    /// The model does not support tool calls.
    #[error("this model does not support tool calls")]
    ToolsUnsupported,
    /// The stream ended before a final event.
    #[error("the provider stream ended before the answer was complete")]
    IncompleteStream,
    /// A classified failure with a short, safe explanation.
    #[error("{message}")]
    Other {
        /// A user-safe explanation. Never a body or a key.
        message: String,
    },
}

/// `, retry after N s` when the provider gave a hint.
fn retry_suffix(after: Option<u64>) -> String {
    match after {
        Some(seconds) => format!(", retry after {seconds} s"),
        None => String::new(),
    }
}

impl ProviderError {
    /// The recovery actions the panel should offer for this failure.
    pub fn actions(&self) -> Vec<view_model::assistant::ErrorAction> {
        use view_model::assistant::ErrorAction;
        match self {
            Self::Authentication => vec![ErrorAction::EnterKey, ErrorAction::EditConnection],
            Self::ContextOverflow => vec![ErrorAction::NewChat],
            Self::ToolsUnsupported => vec![ErrorAction::ChangeModel],
            Self::RateLimit { .. } | Self::Timeout { .. } | Self::Unreachable { .. } => {
                vec![ErrorAction::Retry]
            }
            Self::RefusedHost { .. } => vec![ErrorAction::EditConnection, ErrorAction::Retry],
            Self::IncompleteStream => vec![ErrorAction::Retry],
            Self::Other { .. } => vec![ErrorAction::Retry],
        }
    }
}

/// What a successful connection test found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelDiscovery {
    /// The models the provider lists, in its order.
    pub models: Vec<ModelOption>,
    /// Whether the list is authoritative. `false` means the provider does not
    /// support listing, so the panel asks for a model id.
    pub listing_supported: bool,
    /// The model the panel should select by default, when one is known.
    pub suggested_default: Option<String>,
}

/// One model a connection can use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelOption {
    /// The exact id a request must name.
    pub id: String,
    /// The context window, when known.
    pub context_window: Option<u64>,
    /// Whether it supports reasoning output, when known.
    pub reasoning: Option<bool>,
    /// A short price description, when known.
    pub price: Option<String>,
}

impl From<ModelOption> for ModelRow {
    fn from(option: ModelOption) -> Self {
        Self {
            id: option.id,
            context_window: option.context_window,
            reasoning: option.reasoning,
            price: option.price,
        }
    }
}

impl From<ModelRow> for ModelOption {
    fn from(row: ModelRow) -> Self {
        Self {
            id: row.id,
            context_window: row.context_window,
            reasoning: row.reasoning,
            price: row.price,
        }
    }
}

/// One message handed to a provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderMessage {
    /// Who wrote it.
    pub role: MessageRole,
    /// The exact text.
    pub text: String,
}

/// One file sent to the model with the newest message.
///
/// The bytes are the file's own; the adapter chooses the wire encoding.
#[derive(Clone, PartialEq, Eq)]
pub struct Attachment {
    /// The file name, for logs and the panel. Never sent as an instruction.
    pub name: String,
    /// What the file is.
    pub kind: view_model::attachment::AttachmentKind,
    /// The file's bytes, at most [`view_model::attachment::MAX_ATTACHMENT_BYTES`].
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for Attachment {
    // The bytes are file content and stay out of every log line.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Attachment")
            .field("name", &self.name)
            .field("kind", &self.kind)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// What a provider's catalog says about one model.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelFacts {
    /// The reasoning-effort variants; empty when no choice is known.
    pub efforts: Vec<String>,
    /// The files the model reads besides text.
    pub inputs: view_model::attachment::InputSupport,
}

/// Everything one provider run needs that does not change during it.
#[derive(Debug, Clone)]
pub struct ProviderTurn {
    /// The connection and its key.
    pub connection: ConnectionSecret,
    /// The assembled Instruction_Set.
    pub instructions: String,
    /// The conversation up to the point the turn starts.
    pub messages: Vec<ProviderMessage>,
    /// A stable id for the conversation, for providers that route or cache
    /// by session. It identifies the conversation only; it is not a secret.
    pub session: Option<String>,
    /// The provider-spelled reasoning effort, when one was chosen.
    pub effort: Option<String>,
    /// Files that travel with the newest user message.
    pub attachments: Vec<Attachment>,
}

/// One tool offered to the model, with Morph's canonical schema bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolSpec {
    /// The tool name the model calls.
    pub name: String,
    /// The description the model reads.
    pub description: String,
    /// The argument schema, canonicalised so equal specs have equal bytes.
    pub schema: Vec<u8>,
    /// The capability the gate checks before dispatch.
    pub capability: Capability,
}

/// One event from a provider stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProviderEvent {
    /// A text delta for the assistant message.
    Text {
        /// The new text.
        delta: String,
    },
    /// A reasoning delta that belongs to the current Step or Thinking row.
    Reasoning {
        /// The new reasoning text.
        delta: String,
    },
    /// A tool call started.
    StepStarted {
        /// The Step's identity.
        id: StepId,
        /// The tool name.
        tool: String,
        /// The model's label, when it supplied one.
        label: Option<String>,
        /// The redacted arguments, for the expanded Step.
        input: String,
    },
    /// A tool call finished.
    StepFinished {
        /// The Step's identity.
        id: StepId,
        /// What happened.
        outcome: StepOutcome,
        /// How long it ran.
        duration_ms: u64,
    },
    /// Provider-reported token usage for the run so far.
    Usage {
        /// Input tokens, when reported.
        input: Option<u64>,
        /// Output tokens, when reported.
        output: Option<u64>,
    },
    /// The run finished normally.
    Finished,
    /// The run failed with a typed reason. Always the last event.
    Failed(ProviderError),
}

/// The stream of events from one provider run.
pub trait ProviderStream: Send {
    /// Turns the stream into its events. Dropping the stream cancels the
    /// provider request.
    fn into_events(self: Box<Self>) -> BoxStream<'static, ProviderEvent>;
}

/// A provider-independent model client.
///
/// The real implementation lives in the private Rig adapter; `FakeModel`
/// replays a script. No method makes a network call in this crate's tests.
#[async_trait]
pub trait ProviderClient: Send + Sync {
    /// Lists the connection's models, or verifies the key when listing is not
    /// supported. The caller wraps this in its own time limit.
    async fn test_connection(
        &self,
        connection: &ConnectionSecret,
    ) -> ProviderResult<ModelDiscovery>;

    /// The reasoning-effort variants one model advertises, when the provider
    /// publishes them in its catalog. An empty list means no choice is known.
    async fn list_efforts(&self, _connection: &ConnectionSecret, _model: &str) -> Vec<String> {
        Vec::new()
    }

    /// Everything the catalog says about one model that the panel acts on:
    /// its effort variants and the files it reads. The default knows only the
    /// efforts, and reads no files.
    async fn model_facts(&self, connection: &ConnectionSecret, model: &str) -> ModelFacts {
        ModelFacts {
            efforts: self.list_efforts(connection, model).await,
            inputs: view_model::attachment::InputSupport::default(),
        }
    }

    /// Starts one run. The returned stream owns the request; dropping it
    /// cancels.
    fn run_turn(
        &self,
        request: ProviderTurn,
        tools: Vec<ToolSpec>,
        environment: Arc<dyn ToolEnvironment>,
        cancellation: TurnCancellation,
    ) -> Box<dyn ProviderStream>;
}

/// One already-decided tool call handed to the Shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolRequest {
    /// The Step this call belongs to.
    pub id: StepId,
    /// The tool name.
    pub tool: String,
    /// The typed arguments, already decoded and checked by the gate.
    pub arguments: String,
    /// The capability the gate allowed.
    pub capability: Capability,
    /// Whether this is the last Edit_Tool call of one model response; the Shell
    /// attaches the full Edit_Report to that call (Requirement 9.3).
    pub last_edit: bool,
}

/// The Shell's answer to one [`ToolRequest`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResult {
    /// The Step this result belongs to.
    pub id: StepId,
    /// The result text the model receives.
    pub content: String,
    /// Whether the call failed.
    pub is_error: bool,
    /// File-content bytes actually sent, for the Turn_Budget and Privacy_Log.
    pub content_bytes: u64,
    /// A path the content came from, when the call was a read.
    pub path: Option<String>,
}

/// A card waiting for a user decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    /// The card and its `DecisionId`.
    pub card: ApprovalCard,
}

/// The Shell's side of a Turn.
///
/// `ai-host` never touches a user file itself: every read and every effect goes
/// through this trait, which the Shell implements over its engine commands.
#[async_trait]
pub trait ToolEnvironment: Send + Sync {
    /// Runs one call the gate already allowed.
    async fn execute(&self, request: ToolRequest) -> ToolResult;

    /// Waits for the user's answer to a card. Cancellation is the caller's
    /// select, not a parameter here.
    async fn decide(&self, request: ApprovalRequest) -> ApprovalDecision;

    /// Runs one project Tool the gate already allowed.
    ///
    /// The default body keeps the Shell compiling before it implements the
    /// bridge; a build without a project answers exactly as a closed one does.
    async fn project(&self, call: crate::project::ProjectCall) -> crate::project::ProjectOutcome {
        crate::project::ProjectOutcome::Result(ToolResult {
            id: call.step,
            content:
                "No plugin project is open. Call create_plugin, open_plugin or fork_plugin first."
                    .to_owned(),
            is_error: true,
            content_bytes: 0,
            path: None,
        })
    }

    /// Runs an approved Plan. The default runs nothing, which only happens in
    /// tests that pass no executor.
    async fn run_plan(&self, plan: &ApprovedPlan) -> Vec<PlanOutcome> {
        vec![PlanOutcome::NotRun; plan.operations.len()]
    }
}

/// A cheap, cloneable cancellation token for one Turn.
#[derive(Debug, Clone, Default)]
pub struct TurnCancellation {
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl TurnCancellation {
    /// A fresh token that is not cancelled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Requests cancellation and wakes every waiter.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    /// Whether cancellation was requested.
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    /// Resolves when cancellation is requested.
    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        loop {
            let notified = self.notify.notified();
            if self.is_cancelled() {
                return;
            }
            notified.await;
            if self.is_cancelled() {
                return;
            }
        }
    }
}

/// A card decision that carries its card's identity, so a stale answer cannot
/// resolve a newer card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecisionEvent {
    /// The card being answered.
    pub decision_id: DecisionId,
    /// The answer.
    pub decision: ApprovalDecision,
}

// The tool argument types are added with the tools in task 14.1. This module
// deliberately defines the contract only.

// ---------------------------------------------------------------------------
// FakeModel
// ---------------------------------------------------------------------------

/// One step of a [`FakeModel`] script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeScriptItem {
    /// Emit a text delta.
    Text(String),
    /// Emit a reasoning delta.
    Reasoning(String),
    /// Call a tool through the supplied [`ToolEnvironment`].
    ToolCall {
        /// The tool name.
        tool: String,
        /// The arguments handed to the environment.
        arguments: String,
        /// The model's label, when it supplied one.
        label: Option<String>,
        /// The capability the scripted call needs.
        capability: Capability,
    },
    /// Report token usage.
    Usage {
        /// Input tokens, when reported.
        input: Option<u64>,
        /// Output tokens, when reported.
        output: Option<u64>,
    },
    /// Fail the run with a typed error and stop.
    Failure(ProviderError),
    /// Finish the run normally and stop.
    Finish,
}

/// A provider that replays a script and has no transport at all.
///
/// `FakeModel` is the determinism and no-network proof for the agent loop. It
/// cannot reach a network because it holds no client, URL or socket: only the
/// script, the scripted model list, and the [`ToolEnvironment`] a Turn hands
/// it. Dropping the returned stream, or cancelling its [`TurnCancellation`],
/// ends it.
#[derive(Debug, Clone)]
pub struct FakeModel {
    script: Vec<FakeScriptItem>,
    discovery: ModelDiscovery,
}

impl FakeModel {
    /// A model that replays `script` and reports `discovery` from
    /// [`ProviderClient::test_connection`].
    pub fn new(script: Vec<FakeScriptItem>, discovery: ModelDiscovery) -> Self {
        Self { script, discovery }
    }

    /// A model with a default one-entry discovery list and the suggested model
    /// `fake-model`.
    pub fn with_script(script: Vec<FakeScriptItem>) -> Self {
        let discovery = ModelDiscovery {
            models: vec![ModelOption {
                id: "fake-model".to_owned(),
                context_window: Some(32_000),
                reasoning: Some(true),
                price: None,
            }],
            listing_supported: true,
            suggested_default: Some("fake-model".to_owned()),
        };
        Self::new(script, discovery)
    }
}

#[async_trait]
impl ProviderClient for FakeModel {
    async fn test_connection(
        &self,
        _connection: &ConnectionSecret,
    ) -> ProviderResult<ModelDiscovery> {
        Ok(self.discovery.clone())
    }

    fn run_turn(
        &self,
        _request: ProviderTurn,
        _tools: Vec<ToolSpec>,
        environment: Arc<dyn ToolEnvironment>,
        cancellation: TurnCancellation,
    ) -> Box<dyn ProviderStream> {
        Box::new(FakeStream {
            state: FakeState {
                items: self.script.clone().into(),
                environment,
                cancellation,
                next_step: 0,
                pending: None,
                done: false,
                finished: false,
            },
        })
    }
}

/// The stream a [`FakeModel`] returns.
struct FakeStream {
    state: FakeState,
}

struct FakeState {
    items: std::collections::VecDeque<FakeScriptItem>,
    environment: Arc<dyn ToolEnvironment>,
    cancellation: TurnCancellation,
    next_step: u8,
    pending: Option<(StepId, String, String, Capability, bool)>,
    done: bool,
    finished: bool,
}

impl ProviderStream for FakeStream {
    fn into_events(self: Box<Self>) -> BoxStream<'static, ProviderEvent> {
        use futures::StreamExt;
        futures::stream::unfold(self.state, |mut state| async move {
            if state.done || state.finished || state.cancellation.is_cancelled() {
                return None;
            }

            if let Some((id, tool, arguments, capability, last_edit)) = state.pending.take() {
                let request = ToolRequest {
                    id,
                    tool: tool.clone(),
                    arguments,
                    capability,
                    last_edit,
                };
                let environment = Arc::clone(&state.environment);
                let cancellation = state.cancellation.clone();
                let execute = Box::pin(environment.execute(request));
                let cancel = Box::pin(cancellation.cancelled());
                let started = std::time::Instant::now();
                match futures::future::select(execute, cancel).await {
                    futures::future::Either::Left((result, _)) => {
                        let outcome = if result.is_error {
                            StepOutcome::Failed {
                                error: result.content,
                            }
                        } else {
                            StepOutcome::Succeeded {
                                output: result.content,
                            }
                        };
                        let duration_ms =
                            u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                        return Some((
                            ProviderEvent::StepFinished {
                                id,
                                outcome,
                                duration_ms,
                            },
                            state,
                        ));
                    }
                    futures::future::Either::Right(_) => return None,
                }
            }

            let Some(item) = state.items.pop_front() else {
                state.finished = true;
                return Some((ProviderEvent::Finished, state));
            };
            match item {
                FakeScriptItem::Text(delta) => Some((ProviderEvent::Text { delta }, state)),
                FakeScriptItem::Reasoning(delta) => {
                    Some((ProviderEvent::Reasoning { delta }, state))
                }
                FakeScriptItem::Usage { input, output } => {
                    Some((ProviderEvent::Usage { input, output }, state))
                }
                FakeScriptItem::Failure(error) => {
                    state.done = true;
                    Some((ProviderEvent::Failed(error), state))
                }
                FakeScriptItem::Finish => {
                    state.finished = true;
                    Some((ProviderEvent::Finished, state))
                }
                FakeScriptItem::ToolCall {
                    tool,
                    arguments,
                    label,
                    capability,
                } => {
                    let id = StepId::from_bytes([state.next_step; 16]);
                    state.next_step = state.next_step.wrapping_add(1);
                    let last_edit = !state.items.iter().any(|item| {
                        matches!(item, FakeScriptItem::ToolCall { tool, .. }
                            if crate::tools::project::is_edit_tool(tool))
                    });
                    let input = arguments.clone();
                    state.pending = Some((id, tool.clone(), arguments, capability, last_edit));
                    Some((
                        ProviderEvent::StepStarted {
                            id,
                            tool,
                            label,
                            input,
                        },
                        state,
                    ))
                }
            }
        })
        .boxed()
    }
}
