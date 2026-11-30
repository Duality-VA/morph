//! The Shell's side of the tool bridge.
//!
//! The Turn runs on Tokio and asks this environment for every user-file effect.
//! Each request becomes one `Msg`, and the reply travels back on a oneshot
//! channel; the `Update_Function` never awaits and never blocks, and the engine
//! work happens on the Async_Runtime (Requirements 15.2, 31.1, 31.2).

use std::sync::Arc;

use ai_host::plan::{ApprovedPlan, PlanOutcome};
use ai_host::{
    ApprovalDecision, ApprovalRequest, PluginContext, PluginInstallPermit, ToolEnvironment,
    ToolRequest, ToolResult, TurnCancellation,
};
use async_trait::async_trait;
use tokio::sync::mpsc::UnboundedSender;
use tokio::sync::oneshot;
use view_model::assistant::{ApprovalCard, ConversationId, StepId, TurnId};

use crate::message::Msg;

/// The environment the Agent_Loop hands each Tool call to.
pub struct ShellEnvironment {
    sender: UnboundedSender<Msg>,
    turn: TurnId,
    plugin: Option<PluginContext>,
}

impl ShellEnvironment {
    /// Builds the bridge for one Turn.
    pub fn new(sender: UnboundedSender<Msg>, turn: TurnId, plugin: Option<PluginContext>) -> Self {
        Self {
            sender,
            turn,
            plugin,
        }
    }

    fn failed(&self, id: StepId, message: &str) -> ToolResult {
        ToolResult {
            id,
            content: message.to_owned(),
            is_error: true,
            content_bytes: 0,
            path: None,
        }
    }
}

#[async_trait]
impl ToolEnvironment for ShellEnvironment {
    async fn execute(&self, request: ToolRequest) -> ToolResult {
        let id = request.id;
        let (reply, answer) = oneshot::channel();
        if self
            .sender
            .send(Msg::AssistantToolRequest {
                turn: self.turn,
                request,
                reply,
            })
            .is_err()
        {
            return self.failed(id, "the panel is no longer open");
        }
        answer
            .await
            .unwrap_or_else(|_| self.failed(id, "the request was dropped"))
    }

    async fn decide(&self, request: ApprovalRequest) -> ApprovalDecision {
        let (reply, answer) = oneshot::channel();
        if self
            .sender
            .send(Msg::AssistantApprovalRequest {
                turn: self.turn,
                card: request.card,
                reply,
            })
            .is_err()
        {
            return ApprovalDecision::Deny;
        }
        answer.await.unwrap_or(ApprovalDecision::Deny)
    }

    fn plugin_context(&self) -> Option<PluginContext> {
        self.plugin.clone()
    }

    async fn run_plan(&self, plan: &ApprovedPlan) -> Vec<PlanOutcome> {
        let (reply, answer) = oneshot::channel();
        if self
            .sender
            .send(Msg::AssistantPlanRequest {
                turn: self.turn,
                plan: Box::new(plan.clone()),
                reply,
            })
            .is_err()
        {
            return vec![PlanOutcome::NotRun; plan.operations.len()];
        }
        answer.await.unwrap_or_else(|_| {
            vec![PlanOutcome::Failed {
                error: "the plan was dropped".to_owned(),
            }]
        })
    }

    async fn install_plugin(
        &self,
        id: StepId,
        permit: &PluginInstallPermit,
        files: &[(String, String)],
    ) -> ToolResult {
        let (reply, answer) = oneshot::channel();
        if self
            .sender
            .send(Msg::AssistantInstallRequest {
                turn: self.turn,
                permit: Box::new(permit.clone()),
                files: files.to_vec(),
                reply,
            })
            .is_err()
        {
            return self.failed(id, "the panel is no longer open");
        }
        answer
            .await
            .unwrap_or_else(|_| self.failed(id, "the install was dropped"))
    }
}

/// A card the Shell is waiting to answer, kept only in the `Update_Function`.
pub struct PendingCard {
    /// The Turn that asked.
    pub turn: TurnId,
    /// The reply the Turn waits on.
    pub reply: oneshot::Sender<ApprovalDecision>,
}

/// The Conversation an install belongs to, when the Shell offers one.
pub fn plugin_context(
    root: engine_core::VfsPath,
    known_ids: Vec<String>,
    conversation: ConversationId,
) -> PluginContext {
    PluginContext {
        root,
        known_ids,
        conversation,
    }
}

/// Cancels a Turn through its token, for the Shell's Stop path.
pub fn cancel(token: &TurnCancellation) {
    token.cancel();
}

/// Keeps the `Arc` import meaningful for callers building the bridge.
#[allow(dead_code)]
pub type SharedEnvironment = Arc<ShellEnvironment>;

/// The card a Turn is waiting on, for tests.
#[allow(dead_code)]
pub fn waiting_card(card: &ApprovalCard) -> view_model::assistant::DecisionId {
    card.id
}
