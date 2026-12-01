//! Property 30: Stop is terminal from every live turn phase.
//!
//! Feature: ai-panel, Property 30: Stop is terminal from every live turn phase
//! **Validates: Requirements 11.5, 22.4**

use std::sync::{Arc, OnceLock};

use ai_host::agent::{self, Platform, TurnContext, TurnEnd, TurnEvent, TurnInput};
use ai_host::provider::{
    ApprovalDecision, ApprovalRequest, ConnectionSecret, FakeModel, FakeScriptItem, SecretString,
    ToolEnvironment, ToolRequest, ToolResult, TurnCancellation,
};
use async_trait::async_trait;
use engine_core::{ProviderId, VfsPath};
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
        created_at_ms: 0,
        changed_at_ms: 0,
    };
    let context = TurnContext {
        scope: VfsPath::new(ProviderId::new("local"), std::env::temp_dir()).expect("absolute path"),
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
