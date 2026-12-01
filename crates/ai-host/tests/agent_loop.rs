//! The Agent_Loop with the Fake_Model.
//!
//! Feature: ai-panel, Requirements 33.2 (Agent_Loop with Fake_Model)

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use ai_host::agent::{self, Platform, TurnContext, TurnEnd, TurnEvent, TurnInput};
use ai_host::provider::{
    ApprovalDecision, ApprovalRequest, ConnectionSecret, FakeModel, FakeScriptItem, ProviderError,
    SecretString, ToolEnvironment, ToolRequest, ToolResult, TurnCancellation,
};
use async_trait::async_trait;
use engine_core::{ProviderId, VfsPath};
use tokio::sync::{Notify, mpsc::unbounded_channel};
use view_model::assistant::{
    Capability, Connection, ConnectionId, Conversation, ConversationId, ErrorAction, Message,
    MessageRole, MessageStatus, Mode, Provider, StepId, TurnId,
};

fn conversation() -> Conversation {
    Conversation {
        id: ConversationId::from_bytes([1; 16]),
        title: "Test".to_owned(),
        mode: Mode::Assist,
        messages: vec![Message {
            role: MessageRole::User,
            status: MessageStatus::Complete,
            text: "read something".to_owned(),
            created_at_ms: 0,
        }],
        timeline: Vec::new(),
        created_at_ms: 0,
        changed_at_ms: 0,
    }
}

fn context() -> TurnContext {
    TurnContext {
        scope: VfsPath::new(ProviderId::new("local"), std::env::temp_dir()).expect("absolute path"),
        display_path: std::env::temp_dir().display().to_string(),
        mode: Mode::Assist,
        platform: Platform::host(),
        selected_names: Vec::new(),
        show_hidden: false,
        earlier: Vec::new(),
    }
}

fn connection() -> ConnectionSecret {
    ConnectionSecret {
        connection: Connection {
            id: ConnectionId::from_bytes([2; 16]),
            label: "Fake".to_owned(),
            provider: Provider::CustomOpenAi,
            base_url: "http://localhost".to_owned(),
            model_id: "fake-model".to_owned(),
        },
        secret: SecretString::new("sk-abcdefghijklmnop"),
    }
}

fn input(script: Vec<FakeScriptItem>) -> (TurnInput, Arc<FakeModel>) {
    let model = Arc::new(FakeModel::with_script(script));
    (
        TurnInput {
            turn: TurnId::from_bytes([3; 16]),
            conversation: conversation(),
            context: context(),
            connection: connection(),
            user_instructions: None,
            plugin_skills: None,
            tools: Vec::new(),
            environment: Arc::new(RecordingEnvironment),
            grants: Vec::new(),
            effort: None,
            attachments: Vec::new(),
        },
        model,
    )
}

#[derive(Default)]
struct RecordingEnvironment;

#[async_trait]
impl ToolEnvironment for RecordingEnvironment {
    async fn execute(&self, request: ToolRequest) -> ToolResult {
        ToolResult {
            id: request.id,
            content: "ok".to_owned(),
            is_error: false,
            content_bytes: 0,
            path: None,
        }
    }

    async fn decide(&self, _request: ApprovalRequest) -> ApprovalDecision {
        ApprovalDecision::Deny
    }
}

async fn run(input: TurnInput, model: Arc<FakeModel>) -> Vec<TurnEvent> {
    let (sender, mut receiver) = unbounded_channel();
    agent::run(input, model, TurnCancellation::new(), sender).await;
    let mut events = Vec::new();
    while let Some(event) = receiver.recv().await {
        events.push(event);
    }
    events
}

fn text_of(events: &[TurnEvent]) -> String {
    events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Text { delta } => Some(delta.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn streaming_preserves_order_and_ends_once() {
    let (input, model) = input(vec![
        FakeScriptItem::Text("Hel".to_owned()),
        FakeScriptItem::Reasoning("thinking".to_owned()),
        FakeScriptItem::Text("lo".to_owned()),
    ]);
    let events = run(input, model).await;

    let order: Vec<&TurnEvent> = events
        .iter()
        .filter(|event| {
            matches!(
                event,
                TurnEvent::Text { .. } | TurnEvent::Reasoning { .. } | TurnEvent::Ended(_)
            )
        })
        .collect();
    assert!(matches!(order[0], TurnEvent::Text { delta } if delta == "Hel"));
    assert!(matches!(order[1], TurnEvent::Reasoning { delta } if delta == "thinking"));
    assert!(matches!(order[2], TurnEvent::Text { delta } if delta == "lo"));
    assert_eq!(order.len(), 4);
    assert!(matches!(order[3], TurnEvent::Ended(TurnEnd::Complete)));
    assert_eq!(text_of(&events), "Hello");
}

#[tokio::test]
async fn a_failure_becomes_a_typed_card_without_secrets() {
    let (input, model) = input(vec![FakeScriptItem::Failure(ProviderError::Authentication)]);
    let events = run(input, model).await;

    let card = events
        .iter()
        .find_map(|event| match event {
            TurnEvent::Error(card) => Some(card),
            _ => None,
        })
        .expect("an error card");
    assert!(card.actions.contains(&ErrorAction::EnterKey));
    assert!(!card.message.contains("sk-abcdefghijklmnop"));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, TurnEvent::Ended(TurnEnd::Complete)))
    );
}

#[tokio::test]
async fn a_failure_after_text_is_incomplete() {
    let (input, model) = input(vec![
        FakeScriptItem::Text("partial".to_owned()),
        FakeScriptItem::Failure(ProviderError::IncompleteStream),
    ]);
    let events = run(input, model).await;
    assert!(
        events
            .iter()
            .any(|event| matches!(event, TurnEvent::Ended(TurnEnd::Incomplete)))
    );
}

#[tokio::test]
async fn no_tool_call_runs_beyond_the_budget() {
    let mut script = Vec::new();
    for _ in 0..40 {
        script.push(FakeScriptItem::ToolCall {
            tool: "read_file".to_owned(),
            arguments: r#"{"path":"a.txt"}"#.to_owned(),
            label: Some("Reading".to_owned()),
            capability: Capability::ReadContents,
        });
    }
    let (input, model) = input(script);
    let events = run(input, model).await;

    let started = events
        .iter()
        .filter(|event| matches!(event, TurnEvent::StepStarted(_)))
        .count();
    assert_eq!(started, usize::from(ai_host::MAX_TOOL_CALLS));
    assert!(
        events
            .iter()
            .any(|event| matches!(event, TurnEvent::Ended(TurnEnd::BudgetExhausted)))
    );
    assert!(events.iter().any(
        |event| matches!(event, TurnEvent::Warning(message) if message.contains("tool-call"))
    ));
}

#[tokio::test]
async fn stop_is_terminal_while_a_tool_runs() {
    struct Blocking {
        gate: Arc<Notify>,
    }

    #[async_trait]
    impl ToolEnvironment for Blocking {
        async fn execute(&self, request: ToolRequest) -> ToolResult {
            self.gate.notified().await;
            ToolResult {
                id: request.id,
                content: "late".to_owned(),
                is_error: false,
                content_bytes: 0,
                path: None,
            }
        }

        async fn decide(&self, _request: ApprovalRequest) -> ApprovalDecision {
            ApprovalDecision::Deny
        }
    }

    let (mut input, model) = input(vec![
        FakeScriptItem::Text("before".to_owned()),
        FakeScriptItem::ToolCall {
            tool: "read_file".to_owned(),
            arguments: r#"{"path":"a.txt"}"#.to_owned(),
            label: None,
            capability: Capability::ReadContents,
        },
        FakeScriptItem::Text("after".to_owned()),
    ]);
    let gate = Arc::new(Notify::new());
    input.environment = Arc::new(Blocking {
        gate: Arc::clone(&gate),
    });

    let cancellation = TurnCancellation::new();
    let (sender, mut receiver) = unbounded_channel();
    let turn = tokio::spawn(agent::run(input, model, cancellation.clone(), sender));

    // Wait for the first text, which means the tool gate is (or is about to
    // be) reached, then stop.
    loop {
        let event = receiver.recv().await.expect("an event");
        if matches!(event, TurnEvent::Text { .. }) {
            break;
        }
    }
    cancellation.cancel();
    gate.notify_waiters();

    let mut ended = Vec::new();
    while let Some(event) = receiver.recv().await {
        if let TurnEvent::Ended(end) = event {
            ended.push(end);
        }
    }
    turn.await.expect("the turn task");
    assert_eq!(ended, vec![TurnEnd::Stopped]);
}

#[tokio::test]
async fn every_failure_card_is_typed_and_secret_free() {
    let failures = [
        ProviderError::Unreachable {
            provider: Provider::OpenAi,
        },
        ProviderError::RefusedHost {
            provider: Provider::Ollama,
        },
        ProviderError::Timeout {
            provider: Provider::Groq,
        },
        ProviderError::Authentication,
        ProviderError::RateLimit {
            retry_after_seconds: Some(30),
        },
        ProviderError::RateLimit {
            retry_after_seconds: None,
        },
        ProviderError::ContextOverflow,
        ProviderError::ToolsUnsupported,
        ProviderError::IncompleteStream,
        ProviderError::Other {
            message: "safe failure".to_owned(),
        },
    ];

    for failure in failures {
        let expected_actions = failure.actions();
        let (input, model) = input(vec![FakeScriptItem::Failure(failure.clone())]);
        let events = run(input, model).await;
        let card = events
            .iter()
            .find_map(|event| match event {
                TurnEvent::Error(card) => Some(card),
                _ => None,
            })
            .expect("an error card");
        assert_eq!(card.actions, expected_actions, "{failure:?}");
        assert!(!card.message.contains("sk-abcdefghijklmnop"));
        assert!(!card.message.contains("response body"));
        assert!(
            events
                .iter()
                .any(|event| matches!(event, TurnEvent::Ended(_)))
        );
    }
}

// ---------------------------------------------------------------------------
// Task 14.20: tools, approvals, refusals and Stop
// ---------------------------------------------------------------------------

/// An environment that records calls and answers cards from a queue.
#[derive(Default)]
struct Scripted {
    calls: AtomicUsize,
    refusals: AtomicUsize,
    decisions: Mutex<VecDeque<ApprovalDecision>>,
    /// How many install attempts still fail.
    install_failures: AtomicUsize,
    /// The install results in order.
    installs: Mutex<Vec<String>>,
    plugin: Mutex<Option<ai_host::PluginContext>>,
    /// A gate that makes the approval wait until the test releases it.
    hold: Option<(Arc<Notify>, Arc<Notify>)>,
}

impl Scripted {
    fn with_decisions(decisions: Vec<ApprovalDecision>) -> Self {
        Self {
            decisions: Mutex::new(decisions.into()),
            ..Self::default()
        }
    }

    fn with_plugin(root: &str, known: &[&str]) -> Self {
        let context = ai_host::PluginContext {
            root: VfsPath::new(ProviderId::new("local"), root).expect("absolute"),
            known_ids: known.iter().map(|id| (*id).to_owned()).collect(),
            conversation: ConversationId::from_bytes([9; 16]),
        };
        Self {
            plugin: Mutex::new(Some(context)),
            ..Self::default()
        }
    }
}

#[async_trait]
impl ToolEnvironment for Scripted {
    async fn execute(&self, request: ToolRequest) -> ToolResult {
        self.calls.fetch_add(1, Ordering::SeqCst);
        ToolResult {
            id: request.id,
            content: "ok".to_owned(),
            is_error: false,
            content_bytes: 4,
            path: None,
        }
    }

    async fn decide(&self, _request: ApprovalRequest) -> ApprovalDecision {
        if let Some((entered, release)) = &self.hold {
            entered.notify_waiters();
            release.notified().await;
        }
        self.decisions
            .lock()
            .expect("the decision queue")
            .pop_front()
            .unwrap_or(ApprovalDecision::Deny)
    }

    fn plugin_context(&self) -> Option<ai_host::PluginContext> {
        self.plugin.lock().expect("the plugin context").clone()
    }

    async fn install_plugin(
        &self,
        id: StepId,
        permit: &ai_host::PluginInstallPermit,
        _files: &[(String, String)],
    ) -> ToolResult {
        self.refusals.fetch_add(1, Ordering::SeqCst);
        let remaining = self.install_failures.load(Ordering::SeqCst);
        self.installs
            .lock()
            .expect("the install list")
            .push(format!("{} repair={}", permit.id, permit.repairs()));
        if remaining > 0 {
            self.install_failures.store(remaining - 1, Ordering::SeqCst);
            return ToolResult {
                id,
                content: "load failed: init.lua:3: unexpected symbol".to_owned(),
                is_error: true,
                content_bytes: 0,
                path: Some(permit.root.display().to_string()),
            };
        }
        ToolResult {
            id,
            content: "loaded with 1 view".to_owned(),
            is_error: false,
            content_bytes: 0,
            path: Some(permit.root.display().to_string()),
        }
    }
}

/// The folder an install test writes into, absolute on every host.
fn plugins_root() -> String {
    std::env::temp_dir()
        .join("morph-ai-plugins")
        .display()
        .to_string()
}

fn plan_call() -> FakeScriptItem {
    FakeScriptItem::ToolCall {
        tool: "propose_plan".to_owned(),
        arguments: r#"{"operations":[{"kind":"trash","source":"old.log"}]}"#.to_owned(),
        label: Some("Trashing".to_owned()),
        capability: Capability::ModifyFiles,
    }
}

fn plugin_call(id: &str) -> FakeScriptItem {
    FakeScriptItem::ToolCall {
        tool: "propose_plugin".to_owned(),
        arguments: format!(
            r#"{{"id":"{id}","files":[{{"path":"plugin.toml","content":"id = \"{id}\""}},{{"path":"init.lua","content":"return {{}}"}}],"views":[{{"id":"cards","title":"Cards"}}]}}"#
        ),
        label: Some("Installing".to_owned()),
        capability: Capability::WritePlugin,
    }
}

#[tokio::test]
async fn a_refusal_becomes_the_tool_result_and_keeps_the_step() {
    let (mut input, model) = input(vec![plan_call(), FakeScriptItem::Finish]);
    input.context.mode = Mode::Plugin;
    let environment = Arc::new(Scripted::default());
    input.environment = Arc::clone(&environment) as Arc<dyn ToolEnvironment>;

    let events = run(input, model).await;

    assert_eq!(
        environment.calls.load(Ordering::SeqCst),
        0,
        "a refused call never reaches the Shell"
    );
    let outcome = events
        .iter()
        .find_map(|event| match event {
            TurnEvent::StepFinished { outcome, .. } => Some(outcome.clone()),
            _ => None,
        })
        .expect("a finished step");
    match outcome {
        view_model::assistant::StepOutcome::Failed { error } => {
            assert!(
                error.contains("Plugin mode cannot modify files"),
                "the refusal reason reaches the model: {error}"
            );
        }
        other => panic!("a refusal must fail the Step, got {other:?}"),
    }
    assert!(
        events
            .iter()
            .any(|event| matches!(event, TurnEvent::Ended(TurnEnd::Complete)))
    );
}

#[tokio::test]
async fn an_approved_plan_runs_and_reports_its_outcomes() {
    let (mut input, model) = input(vec![plan_call(), FakeScriptItem::Finish]);
    let environment = Arc::new(Scripted::with_decisions(vec![
        ApprovalDecision::ApproveForSession,
    ]));
    input.environment = Arc::clone(&environment) as Arc<dyn ToolEnvironment>;

    let events = run(input, model).await;

    let cards: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Approval(card) => Some(card.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(cards.len(), 2, "the card and its decided update");
    assert_eq!(cards[0].rows.len(), 1);
    assert_eq!(cards[0].decision, None);
    assert_eq!(cards[1].decision, Some(ApprovalDecision::ApproveForSession));
    assert_eq!(
        cards[1].outcomes.len(),
        1,
        "each operation reports an outcome"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, TurnEvent::Ended(TurnEnd::Complete)))
    );
}

#[tokio::test]
async fn stop_while_a_card_waits_denies_the_card_and_ends_the_turn() {
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let (mut input, model) = input(vec![plan_call(), FakeScriptItem::Text("late".to_owned())]);
    let environment = Arc::new(Scripted {
        hold: Some((Arc::clone(&entered), Arc::clone(&release))),
        ..Scripted::default()
    });
    input.environment = Arc::clone(&environment) as Arc<dyn ToolEnvironment>;

    let cancellation = TurnCancellation::new();
    let (sender, mut receiver) = unbounded_channel();
    let turn = tokio::spawn(agent::run(input, model, cancellation.clone(), sender));

    loop {
        let event = receiver.recv().await.expect("an event");
        if matches!(event, TurnEvent::Approval(_)) {
            break;
        }
    }
    cancellation.cancel();
    release.notify_waiters();

    let mut ended = Vec::new();
    while let Some(event) = receiver.recv().await {
        if let TurnEvent::Ended(end) = event {
            ended.push(end);
        }
    }
    turn.await.expect("the turn task");
    assert_eq!(ended, vec![TurnEnd::Stopped], "exactly one terminal event");
    assert_eq!(
        environment.calls.load(Ordering::SeqCst),
        0,
        "the denied plan runs nothing"
    );
}

#[tokio::test(start_paused = true)]
async fn stop_while_a_tool_runs_ends_without_advancing_real_time() {
    struct Slow;

    #[async_trait]
    impl ToolEnvironment for Slow {
        async fn execute(&self, request: ToolRequest) -> ToolResult {
            // Under paused time this never completes: only cancellation can
            // end the Turn.
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
            ToolResult {
                id: request.id,
                content: "late".to_owned(),
                is_error: false,
                content_bytes: 0,
                path: None,
            }
        }

        async fn decide(&self, _request: ApprovalRequest) -> ApprovalDecision {
            ApprovalDecision::Deny
        }
    }

    let (mut input, model) = input(vec![FakeScriptItem::ToolCall {
        tool: "read_file".to_owned(),
        arguments: r#"{"path":"a.txt"}"#.to_owned(),
        label: None,
        capability: Capability::ReadContents,
    }]);
    input.environment = Arc::new(Slow);

    let cancellation = TurnCancellation::new();
    let (sender, mut receiver) = unbounded_channel();
    let turn = tokio::spawn(agent::run(input, model, cancellation.clone(), sender));

    loop {
        let event = receiver.recv().await.expect("an event");
        if matches!(event, TurnEvent::StepStarted(_)) {
            break;
        }
    }
    cancellation.cancel();

    let mut ended = Vec::new();
    while let Some(event) = receiver.recv().await {
        if let TurnEvent::Ended(end) = event {
            ended.push(end);
        }
    }
    turn.await.expect("the turn task");
    assert_eq!(ended, vec![TurnEnd::Stopped]);
}

#[tokio::test]
async fn continue_after_a_budget_limit_starts_from_a_fresh_budget() {
    let mut script = Vec::new();
    for _ in 0..usize::from(ai_host::MAX_TOOL_CALLS) + 5 {
        script.push(FakeScriptItem::ToolCall {
            tool: "read_file".to_owned(),
            arguments: r#"{"path":"a.txt"}"#.to_owned(),
            label: None,
            capability: Capability::ReadContents,
        });
    }
    let (first_input, model) = input(script.clone());
    let first = run(first_input, Arc::clone(&model)).await;
    assert!(
        first
            .iter()
            .any(|event| matches!(event, TurnEvent::Ended(TurnEnd::BudgetExhausted)))
    );

    // Continue is a new Turn with a fresh budget: the same script dispatches
    // the full allowance again instead of ending immediately.
    let (second_input, _) = input(script);
    let second = run(second_input, model).await;
    let started = second
        .iter()
        .filter(|event| matches!(event, TurnEvent::StepStarted(_)))
        .count();
    assert_eq!(started, usize::from(ai_host::MAX_TOOL_CALLS));
}

#[test]
fn retry_rebuilds_from_completed_work_only() {
    let mut conversation = conversation();
    conversation.messages.push(Message {
        role: MessageRole::Assistant,
        status: MessageStatus::Complete,
        text: "an earlier answer".to_owned(),
        created_at_ms: 1,
    });
    conversation.messages.push(Message {
        role: MessageRole::User,
        status: MessageStatus::Complete,
        text: "the failed question".to_owned(),
        created_at_ms: 2,
    });
    conversation.messages.push(Message {
        role: MessageRole::Assistant,
        status: MessageStatus::Streaming,
        text: "half an answer".to_owned(),
        created_at_ms: 3,
    });

    let messages = agent::retry_messages(&conversation);
    assert!(
        !messages
            .iter()
            .any(|message| message.text == "half an answer"),
        "the incomplete assistant text is never replayed"
    );
    assert!(
        messages
            .iter()
            .any(|message| message.text == "the failed question"),
        "the user's question is resent"
    );
    assert_eq!(messages.len(), 3);
}

// ---------------------------------------------------------------------------
// Task 18.7: bounded Repair_Attempts
// ---------------------------------------------------------------------------

#[tokio::test]
async fn a_failed_load_feeds_diagnostics_back_and_repairs_without_a_new_card() {
    let (mut input, model) = input(vec![
        plugin_call("notes"),
        plugin_call("notes"),
        plugin_call("notes"),
        FakeScriptItem::Finish,
    ]);
    input.context.mode = Mode::Plugin;
    let environment = Arc::new(Scripted {
        decisions: Mutex::new(VecDeque::from([ApprovalDecision::Approve])),
        ..Scripted::with_plugin(&plugins_root(), &[])
    });
    environment.install_failures.store(2, Ordering::SeqCst);
    input.environment = Arc::clone(&environment) as Arc<dyn ToolEnvironment>;

    let events = run(input, model).await;

    let cards = events
        .iter()
        .filter(|event| matches!(event, TurnEvent::Approval(_)))
        .count();
    assert_eq!(cards, 2, "one install card and its decided update");
    let installs = environment.installs.lock().expect("installs").clone();
    assert_eq!(
        installs,
        vec![
            "notes repair=0".to_owned(),
            "notes repair=1".to_owned(),
            "notes repair=2".to_owned()
        ],
        "the diagnostics feed a rewrite of the same approved folder"
    );
    assert!(
        events
            .iter()
            .any(|event| matches!(event, TurnEvent::Ended(TurnEnd::Complete))),
        "the corrected package loads"
    );
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, TurnEvent::Error(_))),
        "a successful repair shows no error card"
    );
}

#[tokio::test]
async fn the_fourth_failed_load_ends_with_one_error_card() {
    let script = (0..5).map(|_| plugin_call("notes")).collect::<Vec<_>>();
    let (mut input, model) = input(script);
    input.context.mode = Mode::Plugin;
    let environment = Arc::new(Scripted {
        decisions: Mutex::new(VecDeque::from([ApprovalDecision::Approve])),
        ..Scripted::with_plugin(&plugins_root(), &[])
    });
    environment.install_failures.store(99, Ordering::SeqCst);
    input.environment = Arc::clone(&environment) as Arc<dyn ToolEnvironment>;

    let events = run(input, model).await;

    let errors: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Error(card) => Some(card.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(errors.len(), 1, "exactly one error card after the limit");
    assert!(errors[0].message.contains("init.lua:3"));
    assert!(
        errors[0].message.contains(&plugins_root()),
        "the folder path"
    );
    assert_eq!(
        environment.refusals.load(Ordering::SeqCst),
        4,
        "the initial write plus three repairs"
    );
}
