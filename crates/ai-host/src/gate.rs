//! The gated tool path every Turn runs its tools through.
//!
//! The provider adapter (or `FakeModel`) hands each tool call to this
//! environment instead of the Shell's. It decodes the typed arguments, asks the
//! [`PermissionGate`], waits for an Approval_Card when the gate asks, and only
//! then forwards the call to the Shell. Malformed arguments, refusals, denials
//! and budget failures all become tool results, so the model learns what
//! happened without an effect (Requirements 16.8, 17.6, 17.7, 19.1, 22.1,
//! 22.4).
//!
//! `Stop` during a card select denies the card and ends the Turn: the select is
//! biased on cancellation, and the loop's own cancellation select ends the
//! stream.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use tokio::sync::mpsc::UnboundedSender;
use view_model::assistant::{ApprovalCard, ApprovalDecision, StepId};

use crate::agent::TurnEvent;
use crate::budget::TurnBudget;
use crate::permission::{GateDecision, Grant, PermissionGate};
use crate::provider::{
    ApprovalRequest, PluginContext, ToolEnvironment, ToolRequest, ToolResult, TurnCancellation,
};
use crate::tools::access::{self, Call};
use crate::tools::plan::{self, ApprovedPlan, PlanOutcome};
use crate::tools::plugin::{self, PluginInstallPermit};

/// An environment that enforces the Turn's policy before the Shell sees a call.
pub struct GatedEnvironment {
    inner: Arc<dyn ToolEnvironment>,
    gate: Arc<Mutex<PermissionGate>>,
    budget: Arc<Mutex<TurnBudget>>,
    cancellation: TurnCancellation,
    events: UnboundedSender<TurnEvent>,
    exhausted: Arc<AtomicBool>,
    scope: engine_core::VfsPath,
    show_hidden: bool,
    installs: Mutex<HashMap<String, PluginInstallPermit>>,
    /// The last load diagnostics of each install, for the final error card.
    last_load: Mutex<HashMap<String, String>>,
}

impl GatedEnvironment {
    /// Wraps `inner` with the policy of one Turn.
    ///
    /// The argument list is the whole per-Turn policy snapshot; keeping it flat
    /// avoids a second type that carries exactly the same fields.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        inner: Arc<dyn ToolEnvironment>,
        scope: engine_core::VfsPath,
        mode: view_model::assistant::Mode,
        grants: Vec<Grant>,
        budget: Arc<Mutex<TurnBudget>>,
        exhausted: Arc<AtomicBool>,
        cancellation: TurnCancellation,
        events: UnboundedSender<TurnEvent>,
        show_hidden: bool,
    ) -> Self {
        let mut gate = PermissionGate::new(scope.clone(), mode);
        for grant in grants {
            gate.grant(grant);
        }
        Self {
            inner,
            gate: Arc::new(Mutex::new(gate)),
            budget,
            cancellation,
            events,
            exhausted,
            scope,
            show_hidden,
            installs: Mutex::new(HashMap::new()),
            last_load: Mutex::new(HashMap::new()),
        }
    }

    fn lock_gate(&self) -> std::sync::MutexGuard<'_, PermissionGate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn send(&self, event: TurnEvent) {
        let _ = self.events.send(event);
    }

    /// Waits for the user's answer, denying it when the Turn is stopped.
    async fn ask(&self, request: &ApprovalRequest) -> Option<ApprovalDecision> {
        let decide = self.inner.decide(request.clone());
        let cancel = self.cancellation.cancelled();
        tokio::select! {
            biased;
            () = cancel => None,
            decision = decide => Some(decision),
        }
    }

    /// Charges file-content bytes and reports a reached limit.
    fn charge(&self, bytes: u64) -> bool {
        if bytes == 0 {
            return true;
        }
        let result = {
            let mut budget = self.budget.lock().unwrap_or_else(PoisonError::into_inner);
            budget.charge_content(bytes)
        };
        match result {
            Ok(()) => true,
            Err(exceeded) => {
                self.exhausted.store(true, Ordering::SeqCst);
                self.send(TurnEvent::Warning(exceeded.limit.message().to_owned()));
                false
            }
        }
    }

    async fn dispatch(&self, request: ToolRequest, call: Call) -> ToolResult {
        match call {
            Call::Read { access } => self.dispatch_read(request, access).await,
            Call::Plan { access, plan } => self.dispatch_plan(request, access, plan).await,
            Call::Plugin { args } => self.dispatch_plugin(request, args).await,
        }
    }

    async fn dispatch_read(
        &self,
        request: ToolRequest,
        access: crate::permission::ToolAccess,
    ) -> ToolResult {
        let decision = self.lock_gate().decide(&access);
        match decision {
            GateDecision::Allow(allowed) => self.run_allowed(allowed.into_request()).await,
            GateDecision::Refuse(refusal) => failed(request.id, refusal.reason),
            GateDecision::Ask(card) => {
                self.send(TurnEvent::Approval(card.card.clone()));
                match self.ask(&card).await {
                    Some(ApprovalDecision::Deny) | None => {
                        let mut decided = card.card;
                        decided.decision = Some(ApprovalDecision::Deny);
                        self.send(TurnEvent::Approval(decided));
                        failed(request.id, "The user denied the request")
                    }
                    Some(decision) => {
                        let mut decided = card.card;
                        decided.decision = Some(decision);
                        self.send(TurnEvent::Approval(decided));
                        let mut allowed_request = request;
                        allowed_request.capability = access.capability;
                        self.run_allowed(allowed_request).await
                    }
                }
            }
        }
    }

    async fn dispatch_plan(
        &self,
        request: ToolRequest,
        access: crate::permission::ToolAccess,
        plan: plan::Plan,
    ) -> ToolResult {
        let granted = {
            let gate = self.lock_gate();
            match gate.decide(&access) {
                GateDecision::Refuse(refusal) => {
                    return failed(request.id, refusal.reason);
                }
                GateDecision::Allow(_) => true,
                GateDecision::Ask(_) => false,
            }
        };

        if granted {
            let approved = self.lock_gate().grant_plan(plan.clone());
            let card = plan::grant_card(&plan, self.scope.clone());
            return self.run_plan(request.id, &approved, card).await;
        }

        let card = {
            let mut gate = self.lock_gate();
            gate.offer(plan.clone())
        };
        self.send(TurnEvent::Approval(card.clone()));
        let Some(decision) = self.ask(&ApprovalRequest { card: card.clone() }).await else {
            let mut decided = card;
            decided.decision = Some(ApprovalDecision::Deny);
            self.send(TurnEvent::Approval(decided));
            return failed(request.id, plan::DENIED);
        };

        let approved = {
            let mut gate = self.lock_gate();
            gate.approve(card.id, decision)
        };
        let Some(approved) = approved else {
            return failed(request.id, "The plan is no longer open");
        };
        if decision == ApprovalDecision::Deny {
            let mut decided = card;
            decided.decision = Some(decision);
            self.send(TurnEvent::Approval(decided));
            return failed(request.id, plan::DENIED);
        }
        self.run_plan(request.id, &approved, card).await
    }

    async fn run_plan(
        &self,
        id: StepId,
        approved: &ApprovedPlan,
        card: ApprovalCard,
    ) -> ToolResult {
        let outcomes = self.inner.run_plan(approved).await;
        let text = plan_result_text(&outcomes);
        let mut decided = card;
        decided.decision = Some(approved.decision);
        decided.outcomes = outcomes.iter().map(outcome_text).collect();
        self.send(TurnEvent::Approval(decided));
        let failed_operation = outcomes
            .iter()
            .any(|outcome| matches!(outcome, PlanOutcome::Failed { .. }));
        ToolResult {
            id,
            content: text,
            is_error: failed_operation,
            content_bytes: 0,
            path: None,
        }
    }

    async fn dispatch_plugin(
        &self,
        request: ToolRequest,
        args: plugin::ProposePluginArgs,
    ) -> ToolResult {
        let Some(context) = self.inner.plugin_context() else {
            return failed(request.id, "Plugin installation is not available");
        };
        let target = match context.root.join(&args.id) {
            Ok(target) => target,
            Err(error) => return failed(request.id, error.to_string()),
        };

        // A second proposal for an approved install is a bounded Repair_Attempt:
        // it rewrites the same files without a new card.
        let repairing = {
            let installs = self.installs.lock().unwrap_or_else(PoisonError::into_inner);
            installs.contains_key(&args.id)
        };

        if repairing {
            return self.repair_plugin(request, args, context, target).await;
        }

        let proposal = match plugin::validate(args, context.root.clone(), &context.known_ids) {
            Ok(proposal) => proposal,
            Err(error) => return failed(request.id, error.to_string()),
        };
        let card = self.lock_gate().offer_install(&proposal, &target);
        self.send(TurnEvent::Approval(card.clone()));
        let Some(decision) = self.ask(&ApprovalRequest { card: card.clone() }).await else {
            let mut decided = card;
            decided.decision = Some(ApprovalDecision::Deny);
            self.send(TurnEvent::Approval(decided));
            return failed(request.id, "The user denied the install");
        };
        if decision == ApprovalDecision::Deny {
            let mut decided = card;
            decided.decision = Some(ApprovalDecision::Deny);
            self.send(TurnEvent::Approval(decided));
            return failed(request.id, "The user denied the install");
        }
        let files: Vec<(String, String)> = proposal
            .files
            .iter()
            .map(|file| (file.path.clone(), file.content.clone()))
            .collect();
        let permit = {
            let mut gate = self.lock_gate();
            gate.approve_install(card.id, decision, context.conversation)
        };
        let Some(permit) = permit else {
            return failed(request.id, "The install card is no longer open");
        };
        self.record_install(permit.clone());
        let mut decided = card;
        decided.decision = Some(decision);
        let result = self.run_install(request.id, permit, files).await;
        decided.outcomes.push(result.content.clone());
        self.send(TurnEvent::Approval(decided));
        result
    }

    async fn repair_plugin(
        &self,
        request: ToolRequest,
        args: plugin::ProposePluginArgs,
        context: PluginContext,
        target: engine_core::VfsPath,
    ) -> ToolResult {
        let proposal = match plugin::validate(args, context.root.clone(), &[]) {
            Ok(proposal) => proposal,
            Err(error) => return failed(request.id, error.to_string()),
        };
        let mut permit = {
            let mut installs = self.installs.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(permit) = installs.remove(&proposal.id) else {
                return failed(request.id, "The install is no longer open");
            };
            permit
        };
        if let Err(error) = permit.repair() {
            self.record_install(permit);
            let last = self.last_load(&proposal.id);
            self.send(TurnEvent::Error(repair_error(&proposal.id, &target, &last)));
            let _ = error;
            return failed(request.id, "This install has used its three repairs");
        }
        permit = permit.with_files(
            proposal
                .files
                .iter()
                .map(|file| file.path.clone())
                .collect(),
        );
        let files: Vec<(String, String)> = proposal
            .files
            .iter()
            .map(|file| (file.path.clone(), file.content.clone()))
            .collect();
        self.record_install(permit.clone());
        self.run_install(request.id, permit, files).await
    }

    fn record_install(&self, permit: PluginInstallPermit) {
        let mut installs = self.installs.lock().unwrap_or_else(PoisonError::into_inner);
        installs.insert(permit.id.clone(), permit);
    }

    /// The last load diagnostics the Shell reported for `id`.
    fn last_load(&self, id: &str) -> String {
        self.last_load
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
            .unwrap_or_else(|| "the plugin still does not load".to_owned())
    }

    async fn run_install(
        &self,
        id: StepId,
        permit: PluginInstallPermit,
        files: Vec<(String, String)>,
    ) -> ToolResult {
        let mut result = self.inner.install_plugin(id, &permit, &files).await;
        if result.is_error {
            self.last_load
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(permit.id.clone(), result.content.clone());
        }
        if !self.charge(result.content_bytes) {
            return failed(id, "This turn reached its content limit.");
        }
        if result.path.is_none() {
            result.path = Some(permit.root.display());
        }
        result
    }

    async fn run_allowed(&self, request: ToolRequest) -> ToolResult {
        let id = request.id;
        let mut result = self.inner.execute(request).await;
        if !self.charge(result.content_bytes) {
            return failed(id, "This turn reached its content limit.");
        }
        result.id = id;
        result
    }
}

#[async_trait]
impl ToolEnvironment for GatedEnvironment {
    async fn execute(&self, request: ToolRequest) -> ToolResult {
        if self.cancellation.is_cancelled() {
            return failed(request.id, "The turn was stopped");
        }
        let call = match access::decode(
            request.id,
            &request.tool,
            &request.arguments,
            &self.scope,
            self.show_hidden,
        ) {
            Ok(call) => call,
            Err(error) => return failed(request.id, error.to_string()),
        };
        self.dispatch(request, call).await
    }

    async fn decide(&self, request: ApprovalRequest) -> ApprovalDecision {
        self.inner.decide(request).await
    }

    fn plugin_context(&self) -> Option<PluginContext> {
        self.inner.plugin_context()
    }

    async fn run_plan(&self, plan: &ApprovedPlan) -> Vec<PlanOutcome> {
        self.inner.run_plan(plan).await
    }

    async fn install_plugin(
        &self,
        id: StepId,
        permit: &PluginInstallPermit,
        files: &[(String, String)],
    ) -> ToolResult {
        self.inner.install_plugin(id, permit, files).await
    }
}

/// A failure the model reads, never an effect.
fn failed(id: StepId, message: impl Into<String>) -> ToolResult {
    ToolResult {
        id,
        content: message.into(),
        is_error: true,
        content_bytes: 0,
        path: None,
    }
}

/// The tool result text for a Plan's outcomes (Requirement 15.7).
fn plan_result_text(outcomes: &[PlanOutcome]) -> String {
    if outcomes.is_empty() {
        return plan::DENIED.to_owned();
    }
    outcomes
        .iter()
        .enumerate()
        .map(|(index, outcome)| format!("{}. {}", index + 1, outcome_text(outcome)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn outcome_text(outcome: &PlanOutcome) -> String {
    match outcome {
        PlanOutcome::Done(description) => format!("ok: {description}"),
        PlanOutcome::Failed { error } => format!("failed: {error}"),
        PlanOutcome::NotRun => "not run".to_owned(),
    }
}

fn repair_error(
    plugin: &str,
    folder: &engine_core::VfsPath,
    reason: &str,
) -> view_model::assistant::ErrorCard {
    view_model::assistant::ErrorCard {
        title: format!("Plugin {plugin} still does not load"),
        message: format!("{reason}. Its files are in {}.", folder.display()),
        actions: Vec::new(),
    }
}
