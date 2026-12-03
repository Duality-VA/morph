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

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use async_trait::async_trait;
use engine_core::VfsPath;
use tokio::sync::mpsc::UnboundedSender;
use view_model::assistant::{ApprovalCard, ApprovalDecision, ApprovalRow, Capability, StepId};

use crate::agent::TurnEvent;
use crate::budget::TurnBudget;
use crate::permission::{GateDecision, Grant, GrantLifetime, PermissionGate};
use crate::project::{ProjectCall, ProjectOutcome, ProjectRequest, ProjectSession};
use crate::provider::{
    ApprovalRequest, ToolEnvironment, ToolRequest, ToolResult, TurnCancellation,
};
use crate::tools::access::{self, Call};
use crate::tools::plan::{self, ApprovedPlan, PlanOutcome};
use crate::tools::project::report::cap_result;

/// The bytes one API reference page carries.
const REFERENCE_PAGE: usize = 4 * 1024;

/// One page of a reference topic, with the next offset when more remains.
fn reference_page(section: &str, topic: &str, offset: usize) -> String {
    if offset > section.len() {
        return format!(
            "offset {offset} is past the end of `{topic}` ({} bytes); omit offset to start again",
            section.len()
        );
    }
    let mut start = offset;
    while start > 0 && !section.is_char_boundary(start) {
        start -= 1;
    }
    if start == section.len() {
        return format!("end of `{topic}`");
    }
    let mut end = (start + REFERENCE_PAGE).min(section.len());
    while end > start && !section.is_char_boundary(end) {
        end -= 1;
    }
    let mut page = section[start..end].to_owned();
    if end < section.len() {
        page.push_str(&format!(
            "\n\n… {} more bytes; call api_reference with topic = {:?} and offset = {end}",
            section.len() - end,
            topic
        ));
    }
    page
}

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
    /// The project the Shell keeps across Turns; the Shell's copy is the
    /// source of truth and the gate updates this one from each outcome.
    project: Mutex<ProjectSession>,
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
        project: ProjectSession,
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
            project: Mutex::new(project),
        }
    }

    fn lock_project(&self) -> std::sync::MutexGuard<'_, ProjectSession> {
        self.project.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_gate(&self) -> std::sync::MutexGuard<'_, PermissionGate> {
        self.gate.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records the Grants an answer offered, for this Turn and for later ones.
    fn grant_access(&self, lifetime: GrantLifetime, capabilities: &[Capability], folder: VfsPath) {
        for capability in capabilities {
            let grant = Grant {
                lifetime,
                capability: *capability,
                folder: folder.clone(),
            };
            self.lock_gate()
                .record_grant(lifetime, *capability, folder.clone());
            self.send(TurnEvent::Granted(grant));
        }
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
            Call::Project {
                access,
                request: project,
            } => self.dispatch_project(request, access, project).await,
            Call::Reference {
                access,
                topic,
                offset,
            } => {
                self.dispatch_reference(request, access, topic, offset)
                    .await
            }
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
                        // A folder grant on a read covers both listing and
                        // reading, so the next tool in this Turn does not ask
                        // for the same folder again.
                        if let (Some(lifetime), Some(folder)) =
                            (grant_lifetime(decision), read_grant_folder(&access))
                        {
                            self.grant_access(
                                lifetime,
                                &[Capability::ReadListing, Capability::ReadContents],
                                folder,
                            );
                        }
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
        if let Some(lifetime) = grant_lifetime(decision) {
            self.grant_access(lifetime, &[Capability::ModifyFiles], plan.scope.clone());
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

    async fn dispatch_project(
        &self,
        request: ToolRequest,
        access: crate::permission::ToolAccess,
        project_request: ProjectRequest,
    ) -> ToolResult {
        match access.capability {
            view_model::assistant::Capability::WritePlugin => {
                let call = ProjectCall {
                    step: request.id,
                    request: project_request,
                    batch: crate::project::EditBatch {
                        last: request.last_edit,
                    },
                };
                match self.inner.project(call).await {
                    ProjectOutcome::NeedsApproval { summary, token } => {
                        self.ask_and_commit(request.id, summary, token).await
                    }
                    outcome => self.apply_project_outcome(request.id, outcome),
                }
            }
            _ => {
                let decision = self.lock_gate().decide(&access);
                match decision {
                    GateDecision::Refuse(refusal) => failed(request.id, refusal.reason),
                    GateDecision::Allow(_) => {
                        let call = ProjectCall {
                            step: request.id,
                            request: project_request,
                            batch: crate::project::EditBatch {
                                last: request.last_edit,
                            },
                        };
                        let outcome = self.inner.project(call).await;
                        self.apply_project_outcome(request.id, outcome)
                    }
                    GateDecision::Ask(card) => {
                        self.send(TurnEvent::Approval(card.card.clone()));
                        match self.ask(&card).await {
                            None | Some(ApprovalDecision::Deny) => {
                                let mut decided = card.card;
                                decided.decision = Some(ApprovalDecision::Deny);
                                self.send(TurnEvent::Approval(decided));
                                failed(request.id, crate::permission::DENIED_READ)
                            }
                            Some(decision) => {
                                let mut decided = card.card;
                                decided.decision = Some(decision);
                                self.send(TurnEvent::Approval(decided));
                                let call = ProjectCall {
                                    step: request.id,
                                    request: project_request,
                                    batch: crate::project::EditBatch {
                                        last: request.last_edit,
                                    },
                                };
                                let outcome = self.inner.project(call).await;
                                self.apply_project_outcome(request.id, outcome)
                            }
                        }
                    }
                }
            }
        }
    }

    fn apply_project_outcome(&self, id: StepId, outcome: ProjectOutcome) -> ToolResult {
        let result = match outcome {
            ProjectOutcome::Result(result) => result,
            ProjectOutcome::Opened { result, project } => {
                self.lock_project().open = Some(project);
                result
            }
            ProjectOutcome::Closed { result } => {
                self.lock_project().open = None;
                result
            }
            ProjectOutcome::NeedsApproval { .. } => {
                return failed(id, "the project did not build a card");
            }
        };
        let mut result = result;
        if !self.charge(result.content_bytes) {
            return failed(id, "This turn reached its content limit.");
        }
        result.id = id;
        result.content = cap_result(&result.content);
        result
    }

    /// Shows a Save or delete card and, on Approve, commits the token.
    async fn ask_and_commit(
        &self,
        id: StepId,
        summary: crate::project::WriteSummary,
        token: crate::project::WriteToken,
    ) -> ToolResult {
        let card = write_card(&summary);
        self.send(TurnEvent::Approval(card.clone()));
        let decision = self.ask(&ApprovalRequest { card: card.clone() }).await;
        let mut decided = card;
        let approved = matches!(
            decision,
            Some(ApprovalDecision::Approve)
                | Some(ApprovalDecision::ApproveForSession)
                | Some(ApprovalDecision::ApproveForFolder)
        );
        decided.decision = Some(if approved {
            decision.unwrap_or(ApprovalDecision::Deny)
        } else {
            ApprovalDecision::Deny
        });
        self.send(TurnEvent::Approval(decided));
        if !approved {
            return failed(id, crate::permission::DENIED_WRITE);
        }
        let call = ProjectCall {
            step: id,
            request: ProjectRequest::Commit(token),
            batch: crate::project::EditBatch::default(),
        };
        let outcome = self.inner.project(call).await;
        self.apply_project_outcome(id, outcome)
    }

    async fn dispatch_reference(
        &self,
        request: ToolRequest,
        access: crate::permission::ToolAccess,
        topic: String,
        offset: usize,
    ) -> ToolResult {
        match self.lock_gate().decide(&access) {
            GateDecision::Refuse(refusal) => failed(request.id, refusal.reason),
            GateDecision::Allow(_) | GateDecision::Ask(_) => {
                let text = match crate::reference::topic(&topic) {
                    Some(section) => {
                        self.send(TurnEvent::Reference {
                            topic: topic.clone(),
                            text: section.to_owned(),
                        });
                        reference_page(section, &topic, offset)
                    }
                    None => format!("topics: {}", crate::reference::topics().join(", ")),
                };
                ToolResult {
                    id: request.id,
                    content: text.clone(),
                    is_error: false,
                    content_bytes: u64::try_from(text.len()).unwrap_or(u64::MAX),
                    path: None,
                }
            }
        }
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
        let project = self.lock_project().clone();
        let call = match access::decode(
            request.id,
            &request.tool,
            &request.arguments,
            &self.scope,
            self.show_hidden,
            &project,
        ) {
            Ok(call) => call,
            Err(error) => return failed(request.id, error.to_string()),
        };
        self.dispatch(request, call).await
    }

    async fn decide(&self, request: ApprovalRequest) -> ApprovalDecision {
        self.inner.decide(request).await
    }

    async fn run_plan(&self, plan: &ApprovedPlan) -> Vec<PlanOutcome> {
        self.inner.run_plan(plan).await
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

/// The lifetime an answer grants, or `None` for a one-call approval.
fn grant_lifetime(decision: ApprovalDecision) -> Option<GrantLifetime> {
    match decision {
        ApprovalDecision::ApproveForSession => Some(GrantLifetime::Session),
        ApprovalDecision::ApproveForFolder => Some(GrantLifetime::Folder),
        ApprovalDecision::Approve | ApprovalDecision::Deny => None,
    }
}

/// The folder a read answer keeps. A listing tool names its folder; other
/// reads name a file, whose containing folder is the one to trust. The answer
/// is `None` when the targets do not all share that folder.
fn read_grant_folder(access: &crate::permission::ToolAccess) -> Option<VfsPath> {
    let first = access.targets.first()?;
    let folder = match access.tool.as_str() {
        "list_folder" | "find" | "summarize" | "disk_space" | "peek_folder" => first.clone(),
        _ => first.parent()?,
    };
    access
        .targets
        .iter()
        .all(|target| target.is_within(&folder))
        .then_some(folder)
}

/// The Approval_Card of a Save or delete request, shared by the gate and by a
/// Save started from the project header.
#[must_use]
pub fn write_card(summary: &crate::project::WriteSummary) -> ApprovalCard {
    let title = if summary.delete {
        format!("Delete plugin {}", summary.plugin)
    } else {
        format!("Save plugin {}", summary.plugin)
    };
    let target = summary.target.display();
    // The typed fields let the card draw a verb column, the path and the size;
    // `description` keeps the whole sentence for anything that reads only it.
    let mut rows = vec![ApprovalRow {
        description: target.clone(),
        verb: Some(if summary.delete { "Trash" } else { "Save to" }.to_owned()),
        subject: Some(target),
        ..Default::default()
    }];
    for (path, size) in &summary.added {
        rows.push(ApprovalRow {
            description: format!("add {path} ({size} bytes)"),
            verb: Some("Add".to_owned()),
            subject: Some(path.clone()),
            detail: Some(format!("{size} bytes")),
            ..Default::default()
        });
    }
    for (path, size) in &summary.changed {
        rows.push(ApprovalRow {
            description: format!("change {path} ({size} bytes)"),
            verb: Some("Change".to_owned()),
            subject: Some(path.clone()),
            detail: Some(format!("{size} bytes")),
            ..Default::default()
        });
    }
    for path in &summary.removed {
        rows.push(ApprovalRow {
            description: format!("remove {path}"),
            verb: Some("Remove".to_owned()),
            subject: Some(path.clone()),
            ..Default::default()
        });
    }
    // Until task 5.26 draws the dedicated section, the plain-text rows carry
    // the Permission lines the Save card lists (Requirement 47.3).
    for line in &summary.permissions {
        if line.granted {
            rows.push(ApprovalRow {
                description: format!("allowed: {}", line.description),
                verb: Some("Allowed".to_owned()),
                subject: Some(line.permission.clone()),
                ..Default::default()
            });
        } else {
            rows.push(ApprovalRow {
                description: format!("asks to {}", line.description),
                verb: Some("Allow".to_owned()),
                subject: Some(line.permission.clone()),
                ..Default::default()
            });
        }
    }
    ApprovalCard {
        id: crate::permission::fresh_decision_id(),
        title,
        rows,
        decision: None,
        outcomes: Vec::new(),
    }
}
