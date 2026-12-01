//! Property 7: Step, Turn and repair bounds hold.
//!
//! Feature: plugin-mode, Property 7: Step, Turn and repair bounds hold
//! **Validates: Requirements 9.3, 9.5**
//!
//! The Fake_Model scripts several Edit_Tools in one response. Only the last
//! carries `batch.last == true`, so the Shell runs exactly one Draft_Reload, and
//! the Turn_Budget stops the response at its tool-call bound.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use ai_host::agent::{self, Platform, TurnContext, TurnInput};
use ai_host::provider::{
    ApprovalDecision, ApprovalRequest, ConnectionSecret, FakeModel, FakeScriptItem, SecretString,
    ToolEnvironment, ToolRequest, ToolResult, TurnCancellation,
};
use ai_host::{OpenProject, ProjectCall, ProjectOutcome, ProjectRequest, ProjectSession};
use async_trait::async_trait;
use engine_core::{ProviderId, VfsPath};
use proptest::prelude::*;
use tokio::sync::mpsc::unbounded_channel;
use view_model::assistant::{
    Capability, Connection, ConnectionId, Conversation, ConversationId, Message, MessageRole,
    MessageStatus, Mode, Provider, TurnId,
};
use view_model::project::PluginOrigin;

const DRAFT_ID: &str = "demo";

fn scope() -> VfsPath {
    VfsPath::new(
        ProviderId::new("local"),
        std::env::temp_dir().join("morph-ai-plugin-turns"),
    )
    .expect("absolute")
}

fn project() -> ProjectSession {
    let drafts_root = scope().join("plugin-drafts").expect("relative");
    let draft_dir = drafts_root.join(DRAFT_ID).expect("a plugin id");
    ProjectSession {
        drafts_root,
        user_plugins: scope().join("plugins").expect("relative"),
        open: Some(OpenProject {
            plugin: ai_host::tools::project::paths::PluginIdArg::new(DRAFT_ID).expect("a valid id"),
            origin: PluginOrigin::Generated,
            draft_dir,
            conversation: ConversationId::from_bytes([1; 16]),
        }),
    }
}

fn conversation() -> Conversation {
    Conversation {
        id: ConversationId::from_bytes([1; 16]),
        title: "Turns".to_owned(),
        mode: Mode::Plugin,
        messages: vec![Message {
            role: MessageRole::User,
            status: MessageStatus::Complete,
            text: "add a column".to_owned(),
            created_at_ms: 0,
        }],
        timeline: Vec::new(),
        project: Some(DRAFT_ID.to_owned()),
        created_at_ms: 0,
        changed_at_ms: 0,
    }
}

fn context() -> TurnContext {
    TurnContext {
        project: None,
        session: project(),
        scope: scope(),
        display_path: scope().display().to_string(),
        mode: Mode::Plugin,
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

#[derive(Default)]
struct EditEnvironment {
    edits: AtomicUsize,
    reloads: AtomicUsize,
    calls: AtomicUsize,
}

#[async_trait]
impl ToolEnvironment for EditEnvironment {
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
        ApprovalDecision::Approve
    }

    async fn project(&self, call: ProjectCall) -> ProjectOutcome {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let content = if matches!(call.request, ProjectRequest::Write(_)) {
            self.edits.fetch_add(1, Ordering::SeqCst);
            if call.batch.last {
                self.reloads.fetch_add(1, Ordering::SeqCst);
                "patched init.lua: 1 edit, +1 −0 lines\nreloaded: 0 errors"
            } else {
                "applied; see the report of the last edit"
            }
        } else {
            "ok"
        };
        ProjectOutcome::Result(ToolResult {
            id: call.step,
            content: content.to_owned(),
            is_error: false,
            content_bytes: 0,
            path: None,
        })
    }
}

fn edit_call() -> FakeScriptItem {
    FakeScriptItem::ToolCall {
        tool: "write_plugin_file".to_owned(),
        arguments: r#"{"path":"init.lua","content":"return {}"}"#.to_owned(),
        label: Some("add cards view".to_owned()),
        capability: Capability::EditDraft,
    }
}

async fn run(script: Vec<FakeScriptItem>, environment: Arc<EditEnvironment>) {
    let model = Arc::new(FakeModel::with_script(script));
    let input = TurnInput {
        turn: TurnId::from_bytes([3; 16]),
        conversation: conversation(),
        context: context(),
        connection: connection(),
        user_instructions: None,
        plugin_skills: None,
        tools: ai_host::tools::tool_specs(Mode::Plugin),
        environment: environment as Arc<dyn ToolEnvironment>,
        grants: Vec::new(),
        effort: None,
        attachments: Vec::new(),
    };
    let (sender, mut receiver) = unbounded_channel();
    agent::run(input, model, TurnCancellation::new(), sender).await;
    while receiver.recv().await.is_some() {}
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a runtime")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]

    // Feature: plugin-mode, Property 7: Step, Turn and repair bounds hold
    #[test]
    fn several_edits_in_one_response_reload_once(count in 1usize..=10) {
        let environment = Arc::new(EditEnvironment::default());
        let mut script: Vec<FakeScriptItem> = (0..count).map(|_| edit_call()).collect();
        script.push(FakeScriptItem::Finish);
        runtime().block_on(run(script, Arc::clone(&environment)));
        prop_assert_eq!(environment.edits.load(Ordering::SeqCst), count);
        prop_assert_eq!(environment.reloads.load(Ordering::SeqCst), 1);
    }

    // Feature: plugin-mode, Property 7: Step, Turn and repair bounds hold
    #[test]
    fn the_tool_call_budget_stops_a_long_response(count in 30usize..=40) {
        let environment = Arc::new(EditEnvironment::default());
        let script: Vec<FakeScriptItem> = (0..count).map(|_| edit_call()).collect();
        runtime().block_on(run(script, Arc::clone(&environment)));
        prop_assert!(environment.calls.load(Ordering::SeqCst) <= ai_host::MAX_TOOL_CALLS as usize);
    }
}

#[test]
fn a_single_edit_is_the_last_edit_of_its_response() {
    let environment = Arc::new(EditEnvironment::default());
    let mut script = vec![edit_call()];
    script.push(FakeScriptItem::Finish);
    runtime().block_on(run(script, Arc::clone(&environment)));
    assert_eq!(environment.edits.load(Ordering::SeqCst), 1);
    assert_eq!(environment.reloads.load(Ordering::SeqCst), 1);
}
