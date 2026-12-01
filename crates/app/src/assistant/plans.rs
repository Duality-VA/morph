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
    use engine_core::{
        DirectoryPage, Entry, FileReadResult, ListOptions, ProviderId, ReadOptions,
        Result as VfsResult, Root, VfsPath, WatchHandle, WatchOptions,
    };
    use engine_fs_local::provider::LocalFs;
    use engine_fs_local::testing::FakePlatform;
    use std::sync::Arc;
    use view_model::assistant::{ApprovalDecision, PlanId};

    /// Answers Restore with a fixed error, so both wording branches are reachable
    /// without depending on a real Trash.
    struct RestoreOnly {
        provider: ProviderId,
        failure: EngineError,
    }

    #[async_trait]
    impl Vfs for RestoreOnly {
        fn provider_id(&self) -> &ProviderId {
            &self.provider
        }

        async fn roots(&self) -> VfsResult<Vec<Root>> {
            Err(EngineError::unsupported("roots"))
        }

        async fn list(&self, _path: &VfsPath, _options: ListOptions) -> VfsResult<DirectoryPage> {
            Err(EngineError::unsupported("list"))
        }

        async fn stat(&self, _path: &VfsPath) -> VfsResult<Entry> {
            Err(EngineError::unsupported("stat"))
        }

        async fn read(&self, _path: &VfsPath, _options: ReadOptions) -> VfsResult<FileReadResult> {
            Err(EngineError::unsupported("read"))
        }

        async fn watch(&self, _path: &VfsPath, _options: WatchOptions) -> VfsResult<WatchHandle> {
            Err(EngineError::unsupported("watch"))
        }

        async fn restore_from_trash(&self, _path: &VfsPath) -> VfsResult<Entry> {
            Err(self.failure.clone())
        }
    }

    fn restore_operation() -> PlanOperation {
        PlanOperation::Restore {
            path: scope().join("notes.txt").expect("a path inside the scope"),
        }
    }

    async fn file_bytes(vfs: &Arc<dyn Vfs>, path: &VfsPath) -> Vec<u8> {
        vfs.read(
            path,
            ReadOptions {
                max_bytes: 4096,
                ..ReadOptions::default()
            },
        )
        .await
        .expect("a readable file")
        .bytes
    }

    /// The platform's listing order is not part of the engine contract.
    async fn sorted_names(vfs: &Arc<dyn Vfs>, parent: &VfsPath) -> Vec<String> {
        let mut names: Vec<String> = vfs
            .list(parent, ListOptions::default())
            .await
            .expect("a listing")
            .entries
            .into_iter()
            .map(|entry| entry.display_name)
            .collect();
        names.sort();
        names
    }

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

    #[tokio::test]
    async fn a_create_file_operation_writes_once_and_never_replaces() {
        let vfs = engine();
        let executor = EngineExecutor::new(Arc::clone(&vfs));
        let operation = PlanOperation::CreateFile {
            parent: scope(),
            name: "notes.txt".to_owned(),
            content: "first".to_owned(),
        };
        assert_eq!(
            executor.run(&operation).await,
            Ok("Created file notes.txt".to_owned())
        );
        let path = scope().join("notes.txt").expect("a child path");
        assert_eq!(file_bytes(&vfs, &path).await, b"first".to_vec());

        let again = PlanOperation::CreateFile {
            parent: scope(),
            name: "notes.txt".to_owned(),
            content: "second".to_owned(),
        };
        let error = executor
            .run(&again)
            .await
            .expect_err("CreateNew refuses an existing target");
        assert!(error.contains("already exists"), "{error}");
        assert_eq!(
            file_bytes(&vfs, &path).await,
            b"first".to_vec(),
            "the first content was not replaced"
        );

        let bad_name = PlanOperation::CreateFile {
            parent: scope(),
            name: "nested/evil.txt".to_owned(),
            content: "no".to_owned(),
        };
        let error = executor
            .run(&bad_name)
            .await
            .expect_err("a name with a separator is refused");
        assert!(error.contains("invalid name"), "{error}");
        assert_eq!(
            sorted_names(&vfs, &scope()).await,
            vec!["notes.txt".to_owned()]
        );
    }

    #[tokio::test]
    async fn a_plan_stops_at_the_first_create_file_that_already_exists() {
        let vfs = engine();
        let operations = vec![
            plan::PlanOperationArgs::CreateFile {
                parent: ".".to_owned(),
                name: "a.txt".to_owned(),
                content: "A".to_owned(),
            },
            plan::PlanOperationArgs::CreateFile {
                parent: ".".to_owned(),
                name: "a.txt".to_owned(),
                content: "different".to_owned(),
            },
            plan::PlanOperationArgs::CreateFile {
                parent: ".".to_owned(),
                name: "b.txt".to_owned(),
                content: "B".to_owned(),
            },
        ];
        let parsed =
            plan::parse(PlanId::from_bytes([11; 16]), &scope(), operations).expect("a plan");
        let mut gate = ai_host::PermissionGate::new(scope(), view_model::assistant::Mode::Assist);
        let card = gate.offer(parsed);
        let approved = gate
            .approve(card.id, ApprovalDecision::Approve)
            .expect("an approved plan");
        let outcomes = run(Arc::clone(&vfs), &approved).await;
        assert_eq!(outcomes.len(), 3);
        assert_eq!(
            outcomes[0],
            ai_host::PlanOutcome::Done("Created file a.txt".to_owned())
        );
        assert!(
            matches!(outcomes[1], ai_host::PlanOutcome::Failed { .. }),
            "the second create failed: {:?}",
            outcomes[1]
        );
        assert_eq!(outcomes[2], ai_host::PlanOutcome::NotRun);
        assert_eq!(sorted_names(&vfs, &scope()).await, vec!["a.txt".to_owned()]);
    }

    #[tokio::test]
    async fn restore_names_a_missing_or_taken_target() {
        let missing = EngineExecutor::new(Arc::new(RestoreOnly {
            provider: ProviderId::new("local"),
            failure: EngineError::NotFound { path: scope() },
        }));
        assert_eq!(
            missing.run(&restore_operation()).await,
            Err("Nothing in the Trash came from there".to_owned())
        );

        let taken = EngineExecutor::new(Arc::new(RestoreOnly {
            provider: ProviderId::new("local"),
            failure: EngineError::AlreadyExists { path: scope() },
        }));
        assert_eq!(
            taken.run(&restore_operation()).await,
            Err("Something is already there, so it was not restored".to_owned())
        );
    }

    #[tokio::test]
    async fn restore_on_the_fake_reports_unsupported() {
        let error = EngineExecutor::new(engine())
            .run(&restore_operation())
            .await
            .expect_err("the fake has no Trash");
        assert!(
            error.contains("unsupported operation: restore_from_trash"),
            "{error}"
        );
    }
}
