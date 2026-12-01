//! Running an approved Plan through the Engine.
//!
//! One operation runs at a time, in the order the Approval_Card listed, and the
//! first failure stops the Plan: every later operation stays `NotRun`
//! (Requirement 15.6). `create_dir`, `write_file` (never replacing) and `rename`
//! call the Engine directly; a
//! copy, move or Trash is one `OperationRequest` awaited to its summary, so the
//! same engine path as an interactive operation is used. A Trash that this
//! location cannot do reports `This location has no Trash` and never falls back
//! to a permanent delete (Requirement 15.4).

use std::sync::Arc;

use ai_host::ApprovedPlan;
use ai_host::plan::{PlanExecutor, PlanOperation};
use async_trait::async_trait;
use engine_core::{
    EngineError, OperationEvent, OperationKind, OperationRequest, OperationSummary, Vfs, WriteMode,
};

/// The Engine-backed Plan executor.
pub struct EngineExecutor {
    vfs: Arc<dyn Vfs>,
}

impl EngineExecutor {
    /// An executor over `vfs`.
    pub fn new(vfs: Arc<dyn Vfs>) -> Self {
        Self { vfs }
    }

    /// Runs one queued operation and returns its description.
    async fn operation(
        &self,
        kind: OperationKind,
        source: engine_core::VfsPath,
        destination: Option<engine_core::VfsPath>,
        describe: impl Fn(Option<&engine_core::Entry>) -> String,
    ) -> Result<String, String> {
        let request = OperationRequest {
            kind,
            sources: vec![source],
            destination,
        };
        let mut handle = self.vfs.start(request).await.map_err(trash_text)?;
        let mut summary: Option<OperationSummary> = None;
        while let Some(event) = handle.next().await {
            match event {
                OperationEvent::Finished(finished) => summary = Some(finished),
                OperationEvent::ItemFailed { error, .. } => return Err(trash_text(error)),
                _ => {}
            }
        }
        let summary = summary.ok_or_else(|| "the operation ended without a summary".to_owned())?;
        if summary.cancelled {
            return Err("the operation was stopped".to_owned());
        }
        if summary.failed > 0 {
            return Err("the operation failed".to_owned());
        }
        Ok(describe(
            summary
                .completed
                .first()
                .and_then(|item| item.result.as_ref()),
        ))
    }
}

/// The user-facing text of a failed operation.
fn trash_text(error: EngineError) -> String {
    match error {
        EngineError::Unsupported { operation, .. } if operation == "trash" => {
            "This location has no Trash".to_owned()
        }
        other => other.to_string(),
    }
}

#[async_trait]
impl PlanExecutor for EngineExecutor {
    async fn run(&self, operation: &PlanOperation) -> Result<String, String> {
        match operation {
            PlanOperation::CreateFolder { parent, name } => self
                .vfs
                .create_dir(parent, name)
                .await
                .map(|_| format!("Created folder {name}"))
                .map_err(|error| error.to_string()),
            PlanOperation::CreateFile {
                parent,
                name,
                content,
            } => self
                .vfs
                .write_file(parent, name, content.as_bytes(), WriteMode::CreateNew)
                .await
                .map(|_| format!("Created file {name}"))
                .map_err(|error| error.to_string()),
            PlanOperation::Rename { source, new_name } => self
                .vfs
                .rename(source, new_name)
                .await
                .map(|_| format!("Renamed to {new_name}"))
                .map_err(|error| error.to_string()),
            PlanOperation::Move {
                source,
                destination,
            } => {
                let describe = |entry: Option<&engine_core::Entry>| match entry {
                    Some(entry) => format!("Moved as {}", entry.display_name),
                    None => "Moved".to_owned(),
                };
                self.operation(
                    OperationKind::Move,
                    source.clone(),
                    Some(destination.clone()),
                    describe,
                )
                .await
            }
            PlanOperation::Copy {
                source,
                destination,
            } => {
                let describe = |entry: Option<&engine_core::Entry>| match entry {
                    Some(entry) => format!("Copied as {}", entry.display_name),
                    None => "Copied".to_owned(),
                };
                self.operation(
                    OperationKind::Copy,
                    source.clone(),
                    Some(destination.clone()),
                    describe,
                )
                .await
            }
            PlanOperation::Restore { path } => self
                .vfs
                .restore_from_trash(path)
                .await
                .map(|_| "Restored from the Trash".to_owned())
                .map_err(|error| match error {
                    EngineError::NotFound { .. } => {
                        "Nothing in the Trash came from there".to_owned()
                    }
                    EngineError::AlreadyExists { .. } => {
                        "Something is already there, so it was not restored".to_owned()
                    }
                    other => other.to_string(),
                }),
            PlanOperation::Trash { source } => {
                self.operation(OperationKind::Trash, source.clone(), None, |_| {
                    "Moved to the Trash".to_owned()
                })
                .await
            }
        }
    }
}

/// Runs an approved Plan and returns its outcomes.
pub async fn run(vfs: Arc<dyn Vfs>, plan: &ApprovedPlan) -> Vec<ai_host::PlanOutcome> {
    let executor = EngineExecutor::new(vfs);
    ai_host::plan::execute(plan, &executor).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unsupported_trash_names_the_reason() {
        let error = EngineError::unsupported("trash");
        assert_eq!(trash_text(error), "This location has no Trash");
    }
}

#[cfg(test)]
mod executor_tests {
    use super::*;
    use ai_host::tools::plan;
    use engine_core::{ProviderId, VfsPath};
    use engine_fs_local::provider::LocalFs;
    use engine_fs_local::testing::FakePlatform;
    use std::sync::Arc;
    use view_model::assistant::{ApprovalDecision, PlanId};

    fn engine() -> Arc<dyn Vfs> {
        let platform = FakePlatform::builder().dir("home").build();
        Arc::new(LocalFs::new(ProviderId::new("local"), Arc::new(platform)))
    }

    fn scope() -> VfsPath {
        VfsPath::new(ProviderId::new("local"), FakePlatform::path("home")).expect("absolute")
    }

    #[tokio::test]
    async fn a_trash_plan_reports_its_outcomes() {
        let operations = vec![plan::PlanOperationArgs::Trash {
            source: "notes.txt".to_owned(),
        }];
        let parsed =
            plan::parse(PlanId::from_bytes([1; 16]), &scope(), operations).expect("a plan");
        let mut gate = ai_host::PermissionGate::new(scope(), view_model::assistant::Mode::Assist);
        let card = gate.offer(parsed);
        let approved = gate
            .approve(card.id, ApprovalDecision::Approve)
            .expect("an approved plan");
        let outcomes = run(engine(), &approved).await;
        assert_eq!(outcomes.len(), 1);
    }
}
