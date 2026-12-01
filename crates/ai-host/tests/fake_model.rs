//! The `FakeModel` contract: script order, cancellation and erasure.

use std::sync::Arc;

use ai_host::provider::{
    ApprovalDecision, ApprovalRequest, ConnectionSecret, FakeModel, FakeScriptItem, ProviderClient,
    ProviderEvent, ProviderTurn, SecretString, ToolEnvironment, ToolRequest, ToolResult,
    TurnCancellation,
};
use async_trait::async_trait;
use futures::StreamExt;
use view_model::assistant::{Connection, ConnectionId, Provider};

fn connection() -> ConnectionSecret {
    ConnectionSecret {
        connection: Connection {
            id: ConnectionId::from_bytes([7; 16]),
            label: "Fake".to_owned(),
            provider: Provider::CustomOpenAi,
            base_url: "http://localhost".to_owned(),
            model_id: "fake-model".to_owned(),
        },
        secret: SecretString::new("not-a-real-key"),
    }
}

fn turn() -> ProviderTurn {
    ProviderTurn {
        connection: connection(),
        instructions: "test".to_owned(),
        messages: Vec::new(),
        session: None,
        effort: None,
        attachments: Vec::new(),
    }
}

/// Records every tool call and returns a fixed result.
struct RecordingEnvironment;

#[async_trait]
impl ToolEnvironment for RecordingEnvironment {
    async fn execute(&self, request: ToolRequest) -> ToolResult {
        ToolResult {
            id: request.id,
            content: format!("ran {}", request.tool),
            is_error: false,
            content_bytes: 0,
            path: None,
        }
    }

    async fn decide(&self, _request: ApprovalRequest) -> ApprovalDecision {
        ApprovalDecision::Approve
    }
}

#[tokio::test]
async fn events_replay_in_script_order() {
    let model = FakeModel::with_script(vec![
        FakeScriptItem::Text("Hel".to_owned()),
        FakeScriptItem::Reasoning("thinking".to_owned()),
        FakeScriptItem::Usage {
            input: Some(10),
            output: Some(2),
        },
        FakeScriptItem::Text("lo".to_owned()),
        FakeScriptItem::Finish,
    ]);
    let stream = model.run_turn(
        turn(),
        Vec::new(),
        Arc::new(RecordingEnvironment),
        TurnCancellation::new(),
    );
    let events: Vec<ProviderEvent> = stream.into_events().collect().await;

    assert_eq!(
        events,
        vec![
            ProviderEvent::Text {
                delta: "Hel".to_owned()
            },
            ProviderEvent::Reasoning {
                delta: "thinking".to_owned()
            },
            ProviderEvent::Usage {
                input: Some(10),
                output: Some(2)
            },
            ProviderEvent::Text {
                delta: "lo".to_owned()
            },
            ProviderEvent::Finished,
        ]
    );
}

#[tokio::test]
async fn a_scripted_tool_call_goes_through_the_environment() {
    let model = FakeModel::with_script(vec![FakeScriptItem::ToolCall {
        tool: "read_file".to_owned(),
        arguments: "{}".to_owned(),
        label: Some("Reading".to_owned()),
        capability: view_model::assistant::Capability::ReadContents,
    }]);
    let stream = model.run_turn(
        turn(),
        Vec::new(),
        Arc::new(RecordingEnvironment),
        TurnCancellation::new(),
    );
    let events: Vec<ProviderEvent> = stream.into_events().collect().await;

    assert!(matches!(
        events.first(),
        Some(ProviderEvent::StepStarted { tool, .. }) if tool == "read_file"
    ));
    assert!(matches!(
        events.get(1),
        Some(ProviderEvent::StepFinished {
            outcome: view_model::assistant::StepOutcome::Succeeded { output },
            ..
        }) if output == "ran read_file"
    ));
    assert_eq!(events.last(), Some(&ProviderEvent::Finished));
}

#[tokio::test]
async fn cancellation_ends_the_stream() {
    let cancellation = TurnCancellation::new();
    let model = FakeModel::with_script(vec![
        FakeScriptItem::Text("first".to_owned()),
        FakeScriptItem::Text("second".to_owned()),
        FakeScriptItem::Finish,
    ]);
    let mut events = model
        .run_turn(
            turn(),
            Vec::new(),
            Arc::new(RecordingEnvironment),
            cancellation.clone(),
        )
        .into_events();

    assert_eq!(
        events.next().await,
        Some(ProviderEvent::Text {
            delta: "first".to_owned()
        })
    );
    cancellation.cancel();
    assert_eq!(events.next().await, None);
}

#[tokio::test]
async fn a_cancelled_script_emits_nothing() {
    let cancellation = TurnCancellation::new();
    cancellation.cancel();
    let model = FakeModel::with_script(vec![FakeScriptItem::Text("never".to_owned())]);
    let events: Vec<ProviderEvent> = model
        .run_turn(
            turn(),
            Vec::new(),
            Arc::new(RecordingEnvironment),
            cancellation,
        )
        .into_events()
        .collect()
        .await;
    assert!(events.is_empty());
}

#[tokio::test]
async fn the_client_is_object_safe() {
    let client: Arc<dyn ProviderClient> = Arc::new(FakeModel::with_script(Vec::new()));
    let discovery = client
        .test_connection(&connection())
        .await
        .expect("the fake lists its models");
    assert_eq!(discovery.suggested_default.as_deref(), Some("fake-model"));
}

#[tokio::test]
async fn a_typed_failure_is_last() {
    let model = FakeModel::with_script(vec![
        FakeScriptItem::Text("partial".to_owned()),
        FakeScriptItem::Failure(ai_host::provider::ProviderError::Timeout {
            provider: Provider::CustomOpenAi,
        }),
        FakeScriptItem::Text("never".to_owned()),
    ]);
    let events: Vec<ProviderEvent> = model
        .run_turn(
            turn(),
            Vec::new(),
            Arc::new(RecordingEnvironment),
            TurnCancellation::new(),
        )
        .into_events()
        .collect()
        .await;
    assert_eq!(
        events.last(),
        Some(&ProviderEvent::Failed(
            ai_host::provider::ProviderError::Timeout {
                provider: Provider::CustomOpenAi
            }
        ))
    );
    assert_eq!(events.len(), 2);
}
