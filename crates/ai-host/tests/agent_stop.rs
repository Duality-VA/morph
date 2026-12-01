//! Property 30: Stop is terminal from every live turn phase.
//!
//! Feature: ai-panel, Property 30: Stop is terminal from every live turn phase
//! **Validates: Requirements 11.5, 22.4**

use std::sync::{Arc, OnceLock};
use std::task::Poll;

use ai_host::agent::{self, Platform, TurnContext, TurnEnd, TurnEvent, TurnInput};
use ai_host::provider::{
    ApprovalDecision, ApprovalRequest, ConnectionSecret, FakeModel, FakeScriptItem, ModelDiscovery,
    ProviderClient, ProviderError, ProviderEvent, ProviderResult, ProviderStream, ProviderTurn,
    SecretString, ToolEnvironment, ToolRequest, ToolResult, ToolSpec, TurnCancellation,
};
use async_trait::async_trait;
use engine_core::{ProviderId, VfsPath};
use futures::StreamExt;
use proptest::prelude::*;
use tokio::runtime::{Builder, Runtime};
use tokio::sync::mpsc::unbounded_channel;
use view_model::assistant::{
    Capability, Connection, ConnectionId, Conversation, ConversationId, Mode, Provider, TurnId,
};

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a tokio runtime")
    })
}

struct Environment;

#[async_trait]
impl ToolEnvironment for Environment {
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

fn input(script: Vec<FakeScriptItem>) -> (TurnInput, Arc<FakeModel>) {
    let conversation = Conversation {
        id: ConversationId::from_bytes([1; 16]),
        title: "Stop".to_owned(),
        mode: Mode::Assist,
        messages: Vec::new(),
        timeline: Vec::new(),
        project: None,
        created_at_ms: 0,
        changed_at_ms: 0,
    };
    let scope =
        VfsPath::new(ProviderId::new("local"), std::env::temp_dir()).expect("absolute path");
    let context = TurnContext {
        project: None,
        session: ai_host::project::ProjectSession {
            drafts_root: scope.clone(),
            user_plugins: scope.clone(),
            open: None,
        },
        scope,
        display_path: std::env::temp_dir().display().to_string(),
        mode: Mode::Assist,
        platform: Platform::host(),
        selected_names: Vec::new(),
        show_hidden: false,
        earlier: Vec::new(),
    };
    let connection = ConnectionSecret {
        connection: Connection {
            id: ConnectionId::from_bytes([2; 16]),
            label: "Fake".to_owned(),
            provider: Provider::CustomOpenAi,
            base_url: "http://localhost".to_owned(),
            model_id: "fake-model".to_owned(),
        },
        secret: SecretString::new("key"),
    };
    (
        TurnInput {
            turn: TurnId::from_bytes([3; 16]),
            conversation,
            context,
            connection,
            user_instructions: None,
            plugin_skills: None,
            tools: Vec::new(),
            environment: Arc::new(Environment),
            grants: Vec::new(),
            effort: None,
            attachments: Vec::new(),
        },
        Arc::new(FakeModel::with_script(script)),
    )
}

/// How the stream ends once it has requested cancellation from inside a poll.
#[derive(Debug, Clone, Copy)]
enum RaceEnding {
    /// The stream ends with `None`.
    WithoutEvent,
    /// The stream ends with `Failed`.
    Failed,
}

/// Cancels from inside the stream's first poll, after the agent's biased
/// select has checked the token. That reaches the cancellation guards on the
/// `None` and `Failed` arms rather than the select's cancellation branch.
struct CancelWhileEnding(RaceEnding);

#[async_trait]
impl ProviderClient for CancelWhileEnding {
    async fn test_connection(
        &self,
        _connection: &ConnectionSecret,
    ) -> ProviderResult<ModelDiscovery> {
        Ok(ModelDiscovery {
            models: Vec::new(),
            listing_supported: true,
            suggested_default: None,
        })
    }

    fn run_turn(
        &self,
        _request: ProviderTurn,
        _tools: Vec<ToolSpec>,
        _environment: Arc<dyn ToolEnvironment>,
        cancellation: TurnCancellation,
    ) -> Box<dyn ProviderStream> {
        Box::new(EndingStream {
            cancellation,
            ending: self.0,
        })
    }
}

struct EndingStream {
    cancellation: TurnCancellation,
    ending: RaceEnding,
}

impl ProviderStream for EndingStream {
    fn into_events(self: Box<Self>) -> futures::stream::BoxStream<'static, ProviderEvent> {
        let Self {
            cancellation,
            ending,
        } = *self;
        let mut polled = false;
        futures::stream::poll_fn(move |_cx| {
            if polled {
                return Poll::Ready(None);
            }
            polled = true;
            cancellation.cancel();
            Poll::Ready(match ending {
                RaceEnding::WithoutEvent => None,
                RaceEnding::Failed => Some(ProviderEvent::Failed(ProviderError::IncompleteStream)),
            })
        })
        .boxed()
    }
}

fn run_ending_race(ending: RaceEnding) -> Vec<TurnEvent> {
    let (input, _fake) = input(Vec::new());
    let cancellation = TurnCancellation::new();
    let (sender, mut receiver) = unbounded_channel();
    runtime().block_on(agent::run(
        input,
        Arc::new(CancelWhileEnding(ending)),
        cancellation,
        sender,
    ));

    let mut events = Vec::new();
    while let Ok(event) = receiver.try_recv() {
        events.push(event);
    }
    events
}

fn assert_stopped_without_error(events: &[TurnEvent]) {
    let ended: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            TurnEvent::Ended(end) => Some(*end),
            _ => None,
        })
        .collect();
    assert_eq!(ended, vec![TurnEnd::Stopped]);
    assert!(
        events
            .iter()
            .all(|event| !matches!(event, TurnEvent::Error(_))),
        "a stop must not emit an error card: {events:?}"
    );
}

#[test]
fn cancel_racing_a_stream_that_ends_without_an_event_stops_without_an_error() {
    assert_stopped_without_error(&run_ending_race(RaceEnding::WithoutEvent));
}

#[test]
fn cancel_racing_a_stream_that_ends_with_failed_stops_without_an_error() {
    assert_stopped_without_error(&run_ending_race(RaceEnding::Failed));
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn a_cancelled_turn_ends_stopped_exactly_once(
        chunks in prop::collection::vec("[a-z ]{0,20}", 0..6),
        tools in 0usize..=4,
    ) {
        let mut script: Vec<FakeScriptItem> = chunks
            .into_iter()
            .map(FakeScriptItem::Text)
            .collect();
        for _ in 0..tools {
            script.push(FakeScriptItem::ToolCall {
                tool: "read_file".to_owned(),
                arguments: "{}".to_owned(),
                label: None,
                capability: Capability::ReadContents,
            });
        }
        let (input, model) = input(script);

        let cancellation = TurnCancellation::new();
        cancellation.cancel();
        let (sender, mut receiver) = unbounded_channel();
        runtime().block_on(agent::run(input, model, cancellation, sender));

        let mut events = Vec::new();
        while let Ok(event) = receiver.try_recv() {
            events.push(event);
        }
        let ended: Vec<_> = events
            .iter()
            .filter_map(|event| match event {
                TurnEvent::Ended(end) => Some(*end),
                _ => None,
            })
            .collect();
        prop_assert_eq!(ended, vec![TurnEnd::Stopped]);
        prop_assert!(
            events
                .iter()
                .all(|event| !matches!(event, TurnEvent::StepStarted(_))),
            "a cancelled turn dispatched a tool"
        );
    }
}
