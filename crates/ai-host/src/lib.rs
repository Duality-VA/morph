//! The assistant host: meaning and policy for the AI panel.
//!
//! Why this file exists: providers, turns, tools, permissions, budgets,
//! redaction and assistant persistence belong to neither the drawing layer nor
//! the Shell. Keeping them here lets `view-host` draw a transcript without a
//! provider and lets the Shell own every user-file effect.
//!
//! Boundary: policy and providers live here; this crate never changes a user
//! file itself. It depends on `engine-core` and `view-model` only among
//! workspace crates, and no Rig type appears in its public API. The private
//! `providers::rig` adapter is the sole module that may name a Rig crate.
//!
//! The architecture is `docs/specs/integration.md`; the implementation plan is
//! `.kiro/specs/ai-panel/tasks.md`.

#![forbid(unsafe_code)]
#![deny(missing_docs)]
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

pub mod agent;
pub mod budget;
pub mod chat_store;
pub mod debug_log;
pub mod error;
pub mod gate;
pub mod instructions;
pub mod key_store;
pub mod permission;
pub mod project;
pub mod provider;
pub mod providers;
pub mod redact;
pub mod reference;
pub mod runtime;
pub mod tool_log;
pub mod tools;

pub use agent::{
    EarlierResult, Freshness, Platform, TurnContext, TurnEnd, TurnEvent, TurnInput, retry_messages,
    step_label,
};
pub use budget::{
    BudgetExceeded, BudgetLimit, MAX_CONTENT_BYTES, MAX_TOKENS, MAX_TOOL_CALLS, TurnBudget,
};
pub use chat_store::{ChatEntry, ChatStore, ChatSummary, StoreError, title_for};
pub use debug_log::{DEBUG_LOG_LIMIT, DebugLog};
pub use error::{AssistantError, Result};
pub use gate::GatedEnvironment;
pub use instructions::{InstructionSet, compile as compile_instructions};
pub use key_store::{KeyPersistence, KeyStore, KeyStoreError, MemoryKeyStore, OsKeyStore};
pub use permission::{AllowedCall, GateDecision, Grant, GrantLifetime, PermissionGate, Refusal};
pub use project::{
    ActiveView, DiagnosticDto, EditBatch, OpenProject, PermissionLine, ProjectCall, ProjectContext,
    ProjectOutcome, ProjectRequest, ProjectSession, ProjectView, WriteSummary, WriteToken,
};
pub use provider::{
    ApprovalDecision, ApprovalRequest, Attachment, ConnectionSecret, DecisionEvent, FakeModel,
    FakeScriptItem, ModelDiscovery, ModelFacts, ModelOption, ProviderClient, ProviderError,
    ProviderEvent, ProviderMessage, ProviderResult, ProviderStream, ProviderTurn, SecretString,
    ToolEnvironment, ToolRequest, ToolResult, ToolSpec, TurnCancellation,
};
pub use providers::ProviderAdapter;
pub use redact::{REDACTED, Redactor};
pub use runtime::{AssistantEvent, AssistantEvents, AssistantHandle, AssistantRequest, start};
pub use tool_log::{PrivacyLog, PrivacyRecord, TOOL_LOG_LIMIT, ToolLog, ToolLogEntry};
pub use tools::plan::{ApprovedPlan, PlanOutcome, execute as execute_plan};

/// The Plan types the Shell's executor implements.
pub mod plan {
    pub use crate::tools::plan::{
        ApprovedPlan, DENIED, PlanExecutor, PlanOperation, PlanOutcome, execute,
    };
}
