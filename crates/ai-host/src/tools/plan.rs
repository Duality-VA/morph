//! Plan parsing, the Approval_Card rows and the execution protocol.
//!
//! A Plan is at most 200 typed operations. There is no permanent-delete
//! variant, so a delete can never be smuggled in. Execution runs one operation
//! at a time, in order, and stops at the first failure; later rows become
//! `NotRun`. The card is built from the parsed operations only, never from
//! model prose.

use async_trait::async_trait;
use engine_core::VfsPath;
use serde::{Deserialize, Serialize};
use view_model::assistant::{ApprovalCard, ApprovalRow, DecisionId, PlanId};

/// The most operations one Plan may contain.
pub const MAX_PLAN_OPERATIONS: usize = 200;

/// The most bytes of text one `create_file` operation may carry.
///
/// Well under the engine's own 1 MiB write limit: the content travels through
/// the model's reply, so a large file is a copy or a download, not a plan row.
pub const MAX_CREATE_FILE_BYTES: usize = 64 * 1024;

/// One operation as the model proposes it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum PlanOperationArgs {
    /// Create one folder.
    CreateFolder {
        /// The containing folder, relative to the scope or absolute.
        parent: String,
        /// The new folder's name.
        name: String,
    },
    /// Create one new text file. It never replaces an existing file.
    CreateFile {
        /// The containing folder, relative to the scope or absolute.
        parent: String,
        /// The new file's name.
        name: String,
        /// The file's text, at most 64 KiB; empty for an empty file.
        #[serde(default)]
        content: String,
    },
    /// Rename one entry within its folder.
    Rename {
        /// The entry to rename.
        source: String,
        /// The new name.
        new_name: String,
    },
    /// Move one entry.
    Move {
        /// The entry to move.
        source: String,
        /// The destination folder.
        destination: String,
    },
    /// Copy one entry.
    Copy {
        /// The entry to copy.
        source: String,
        /// The destination folder.
        destination: String,
    },
    /// Move one entry to the Trash.
    Trash {
        /// The entry to trash.
        source: String,
    },
    /// Put an entry that was moved to the Trash back where it was. Never
    /// replaces a file that is there now. This is how a Trash is undone.
    Restore {
        /// Where the entry was before it was trashed.
        path: String,
    },
}

/// One validated operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanOperation {
    /// Create one folder.
    CreateFolder {
        /// The containing folder.
        parent: VfsPath,
        /// The new folder's name.
        name: String,
    },
    /// Create one new text file.
    CreateFile {
        /// The containing folder.
        parent: VfsPath,
        /// The new file's name.
        name: String,
        /// The file's text.
        content: String,
    },
    /// Rename one entry.
    Rename {
        /// The entry.
        source: VfsPath,
        /// The new name.
        new_name: String,
    },
    /// Move one entry.
    Move {
        /// The entry.
        source: VfsPath,
        /// The destination folder.
        destination: VfsPath,
    },
    /// Copy one entry.
    Copy {
        /// The entry.
        source: VfsPath,
        /// The destination folder.
        destination: VfsPath,
    },
    /// Move one entry to the Trash.
    Trash {
        /// The entry.
        source: VfsPath,
    },
    /// Put a trashed entry back at `path`.
    Restore {
        /// Where the entry was.
        path: VfsPath,
    },
}

impl PlanOperation {
    /// The paths this operation targets.
    pub fn targets(&self) -> Vec<&VfsPath> {
        match self {
            Self::CreateFolder { parent, .. } | Self::CreateFile { parent, .. } => vec![parent],
            Self::Rename { source, .. } | Self::Trash { source } => vec![source],
            Self::Restore { path } => vec![path],
            Self::Move {
                source,
                destination,
            }
            | Self::Copy {
                source,
                destination,
            } => vec![source, destination],
        }
    }

    /// A one-line description for the card.
    pub fn description(&self) -> String {
        match self {
            Self::CreateFolder { parent, name } => {
                format!("Create folder {name} in {}", parent.display())
            }
            Self::CreateFile {
                parent,
                name,
                content,
            } => format!(
                "Create file {name} in {} ({} bytes)",
                parent.display(),
                content.len()
            ),
            Self::Rename { source, new_name } => {
                format!("Rename {} to {new_name}", source.display())
            }
            Self::Move {
                source,
                destination,
            } => format!("Move {} to {}", source.display(), destination.display()),
            Self::Copy {
                source,
                destination,
            } => format!("Copy {} to {}", source.display(), destination.display()),
            Self::Trash { source } => format!("Move {} to the Trash", source.display()),
            Self::Restore { path } => format!("Restore {} from the Trash", path.display()),
        }
    }
}

/// A parsed Plan, not yet approved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The Plan's identity.
    pub id: PlanId,
    /// The immutable Scope_Folder.
    pub scope: VfsPath,
    /// The operations in execution order.
    pub operations: Vec<PlanOperation>,
}

/// Why a proposal was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PlanError {
    /// The model proposed no operations.
    #[error("the plan has no operations")]
    Empty,
    /// The model proposed more than [`MAX_PLAN_OPERATIONS`].
    #[error("the plan has more than {MAX_PLAN_OPERATIONS} operations")]
    TooMany,
    /// One path could not be resolved.
    #[error("invalid path: {message}")]
    InvalidPath {
        /// A short explanation.
        message: String,
    },
    /// A `create_file` operation carried more than [`MAX_CREATE_FILE_BYTES`].
    #[error(
        "create_file content is over {MAX_CREATE_FILE_BYTES} bytes; split it or copy a file instead"
    )]
    FileTooLarge,
    /// Permanent delete is not available.
    #[error("Permanent delete is not available to the assistant")]
    PermanentDelete,
}

/// Parses the model's operations against the immutable scope.
///
/// Relative paths resolve against `scope`; an absolute path is accepted with
/// the scope's provider. Every path is normalised here, before a card exists.
pub fn parse(
    id: PlanId,
    scope: &VfsPath,
    operations: Vec<PlanOperationArgs>,
) -> Result<Plan, PlanError> {
    if operations.is_empty() {
        return Err(PlanError::Empty);
    }
    if operations.len() > MAX_PLAN_OPERATIONS {
        return Err(PlanError::TooMany);
    }
    let operations = operations
        .into_iter()
        .map(|operation| {
            Ok(match operation {
                PlanOperationArgs::CreateFolder { parent, name } => PlanOperation::CreateFolder {
                    parent: resolve(scope, &parent)?,
                    name,
                },
                PlanOperationArgs::CreateFile {
                    parent,
                    name,
                    content,
                } => {
                    if content.len() > MAX_CREATE_FILE_BYTES {
                        return Err(PlanError::FileTooLarge);
                    }
                    PlanOperation::CreateFile {
                        parent: resolve(scope, &parent)?,
                        name,
                        content,
                    }
                }
                PlanOperationArgs::Rename { source, new_name } => PlanOperation::Rename {
                    source: resolve(scope, &source)?,
                    new_name,
                },
                PlanOperationArgs::Move {
                    source,
                    destination,
                } => PlanOperation::Move {
                    source: resolve(scope, &source)?,
                    destination: resolve(scope, &destination)?,
                },
                PlanOperationArgs::Copy {
                    source,
                    destination,
                } => PlanOperation::Copy {
                    source: resolve(scope, &source)?,
                    destination: resolve(scope, &destination)?,
                },
                PlanOperationArgs::Trash { source } => PlanOperation::Trash {
                    source: resolve(scope, &source)?,
                },
                PlanOperationArgs::Restore { path } => PlanOperation::Restore {
                    path: resolve(scope, &path)?,
                },
            })
        })
        .collect::<Result<Vec<_>, PlanError>>()?;
    Ok(Plan {
        id,
        scope: scope.clone(),
        operations,
    })
}

/// Resolves one proposal path against the scope.
pub fn resolve(scope: &VfsPath, raw: &str) -> Result<VfsPath, PlanError> {
    let path = if std::path::Path::new(raw).is_absolute() {
        VfsPath::new(scope.provider().clone(), raw)
    } else {
        VfsPath::resolve(scope.provider().clone(), raw, Some(scope))
    };
    path.map_err(|error| PlanError::InvalidPath {
        message: error.to_string(),
    })
}

/// `path` as the row shows it: relative to `scope` when it lies inside it, so
/// a long run of rows is not a long run of `/home/…/same/prefix`.
fn shown(path: &VfsPath, scope: &VfsPath) -> String {
    if path.is_within(scope)
        && let Ok(relative) = path.as_path().strip_prefix(scope.as_path())
    {
        let relative = relative.display().to_string();
        return if relative.is_empty() {
            ".".to_owned()
        } else {
            relative
        };
    }
    path.display()
}

impl PlanOperation {
    /// The operation split for display: verb, subject, destination, detail.
    fn parts(&self, scope: &VfsPath) -> (&'static str, String, Option<String>, Option<String>) {
        let join = |parent: &VfsPath, name: &str| match parent.join(name) {
            Ok(path) => shown(&path, scope),
            Err(_) => format!("{}/{name}", shown(parent, scope)),
        };
        match self {
            Self::CreateFolder { parent, name } => {
                ("Create folder", join(parent, name), None, None)
            }
            Self::CreateFile {
                parent,
                name,
                content,
            } => (
                "Create file",
                join(parent, name),
                None,
                Some(format!("{} bytes", content.len())),
            ),
            Self::Rename { source, new_name } => {
                ("Rename", shown(source, scope), Some(new_name.clone()), None)
            }
            Self::Move {
                source,
                destination,
            } => (
                "Move",
                shown(source, scope),
                Some(shown(destination, scope)),
                None,
            ),
            Self::Copy {
                source,
                destination,
            } => (
                "Copy",
                shown(source, scope),
                Some(shown(destination, scope)),
                None,
            ),
            Self::Trash { source } => ("Trash", shown(source, scope), None, None),
            Self::Restore { path } => ("Restore", shown(path, scope), None, None),
        }
    }
}

/// The card rows: parsed operations only, with outside targets marked.
pub fn card_rows(plan: &Plan) -> Vec<ApprovalRow> {
    plan.operations
        .iter()
        .map(|operation| {
            let outside = operation
                .targets()
                .into_iter()
                .find(|target| !target.is_within(&plan.scope))
                .map(|target| format!("Outside {}", target.display()));
            let (verb, subject, to, detail) = operation.parts(&plan.scope);
            ApprovalRow {
                description: operation.description(),
                outside,
                verb: Some(verb.to_owned()),
                subject: Some(subject),
                to,
                detail,
            }
        })
        .collect()
}

/// Builds the Approval_Card for `plan`.
pub fn card(plan: &Plan, decision: DecisionId) -> ApprovalCard {
    ApprovalCard {
        id: decision,
        title: format!("Approve this plan ({} operations)", plan.operations.len()),
        rows: card_rows(plan),
        decision: None,
        outcomes: Vec::new(),
    }
}

/// Builds the audit card a granted Plan shows (Requirement 18.4).
pub fn grant_card(plan: &Plan, folder: VfsPath) -> ApprovalCard {
    ApprovalCard {
        id: crate::permission::fresh_decision_id(),
        title: format!("Approved by your grant for {}", folder.display()),
        rows: card_rows(plan),
        decision: Some(view_model::assistant::ApprovalDecision::Approve),
        outcomes: Vec::new(),
    }
}

/// An approved Plan. Only [`crate::permission::PermissionGate::approve`] can
/// build one, so execution never takes the model's original JSON.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovedPlan {
    /// The Plan's identity.
    pub id: PlanId,
    /// The scope it was proposed under.
    pub scope: VfsPath,
    /// The exact parsed operations.
    pub operations: Vec<PlanOperation>,
    /// The user's decision.
    pub decision: view_model::assistant::ApprovalDecision,
}

impl ApprovedPlan {
    /// Builds the immutable value. Crate-private: the gate is the only caller.
    pub(crate) fn new(plan: Plan, decision: view_model::assistant::ApprovalDecision) -> Self {
        Self {
            id: plan.id,
            scope: plan.scope,
            operations: plan.operations,
            decision,
        }
    }
}

/// What happened to one operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlanOutcome {
    /// The operation completed, with its final description.
    Done(String),
    /// The operation failed and the plan stopped.
    Failed {
        /// The user-safe error.
        error: String,
    },
    /// The plan stopped before this operation.
    NotRun,
}

/// Runs operations for a Plan.
#[async_trait]
pub trait PlanExecutor: Send + Sync {
    /// Runs one operation and returns its completion description.
    async fn run(&self, operation: &PlanOperation) -> Result<String, String>;
}

/// Runs an approved Plan in order and stops at the first failure.
pub async fn execute(plan: &ApprovedPlan, executor: &dyn PlanExecutor) -> Vec<PlanOutcome> {
    if plan.decision == view_model::assistant::ApprovalDecision::Deny {
        // Denial runs nothing and returns the fixed result through the caller.
        return Vec::new();
    }
    let mut outcomes = Vec::with_capacity(plan.operations.len());
    let mut failed = false;
    for operation in &plan.operations {
        if failed {
            outcomes.push(PlanOutcome::NotRun);
            continue;
        }
        match executor.run(operation).await {
            Ok(description) => outcomes.push(PlanOutcome::Done(description)),
            Err(error) => {
                outcomes.push(PlanOutcome::Failed { error });
                failed = true;
            }
        }
    }
    outcomes
}

/// Denial is a fixed result, not an error.
pub const DENIED: &str = "The user denied the plan";

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::ProviderId;

    fn scope() -> VfsPath {
        VfsPath::new(
            ProviderId::new("local"),
            std::env::temp_dir().join("morph-ai-work"),
        )
        .expect("absolute")
    }

    /// A relative path as the card renders it: with the host's separator.
    fn native(path: &str) -> String {
        path.split('/')
            .collect::<Vec<_>>()
            .join(std::path::MAIN_SEPARATOR_STR)
    }

    #[test]
    fn card_rows_split_each_operation_into_verb_path_and_destination() {
        let operations = vec![
            PlanOperationArgs::CreateFolder {
                parent: "photos".to_owned(),
                name: "001".to_owned(),
            },
            PlanOperationArgs::Move {
                source: "photos/IMG_1.jpg".to_owned(),
                destination: "photos/001".to_owned(),
            },
            PlanOperationArgs::Rename {
                source: "a.txt".to_owned(),
                new_name: "b.txt".to_owned(),
            },
            PlanOperationArgs::CreateFile {
                parent: ".".to_owned(),
                name: "n.md".to_owned(),
                content: "hello".to_owned(),
            },
            PlanOperationArgs::Restore {
                path: "old/x.log".to_owned(),
            },
        ];
        let plan = parse(PlanId::from_bytes([3; 16]), &scope(), operations).expect("a plan");
        let rows = card_rows(&plan);
        let seen: Vec<(&str, String, Option<String>)> = rows
            .iter()
            .map(|row| {
                (
                    row.verb.as_deref().unwrap_or(""),
                    row.subject.clone().unwrap_or_default(),
                    row.to.clone(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            vec![
                ("Create folder", native("photos/001"), None),
                (
                    "Move",
                    native("photos/IMG_1.jpg"),
                    Some(native("photos/001")),
                ),
                ("Rename", "a.txt".to_owned(), Some("b.txt".to_owned())),
                ("Create file", "n.md".to_owned(), None),
                ("Restore", native("old/x.log"), None),
            ]
        );
        assert_eq!(rows[3].detail.as_deref(), Some("5 bytes"));
        assert!(rows.iter().all(|row| row.outside.is_none()));
        // The sentence stays whole, for anything that still reads it.
        assert!(rows[1].description.starts_with("Move "));
    }

    #[test]
    fn a_row_outside_the_scope_shows_its_full_path_and_is_marked() {
        let operations = vec![PlanOperationArgs::Trash {
            source: "/var/elsewhere/x.log".to_owned(),
        }];
        let plan = parse(PlanId::from_bytes([4; 16]), &scope(), operations).expect("a plan");
        let rows = card_rows(&plan);
        // The row shows the resolved path in full. On Windows that path gains
        // a drive prefix and native separators, so compare with the resolved
        // operation rather than a hard-coded Unix spelling.
        let PlanOperation::Trash { source } = &plan.operations[0] else {
            panic!("the parsed operation is a trash");
        };
        assert_eq!(
            rows[0].subject.as_deref(),
            Some(source.display().to_string().as_str())
        );
        assert!(rows[0].outside.is_some());
    }

    #[test]
    fn a_create_file_carries_at_most_sixty_four_kib() {
        let too_large = "x".repeat(MAX_CREATE_FILE_BYTES + 1);
        let operations = vec![PlanOperationArgs::CreateFile {
            parent: ".".to_owned(),
            name: "large.txt".to_owned(),
            content: too_large,
        }];
        assert_eq!(
            parse(PlanId::from_bytes([7; 16]), &scope(), operations),
            Err(PlanError::FileTooLarge)
        );

        let at_limit = "x".repeat(MAX_CREATE_FILE_BYTES);
        let operations = vec![PlanOperationArgs::CreateFile {
            parent: ".".to_owned(),
            name: "exact.txt".to_owned(),
            content: at_limit.clone(),
        }];
        let plan =
            parse(PlanId::from_bytes([7; 16]), &scope(), operations).expect("64 KiB is allowed");
        let PlanOperation::CreateFile { name, content, .. } = &plan.operations[0] else {
            panic!("the parsed operation is a create_file");
        };
        assert_eq!(name, "exact.txt");
        assert_eq!(content, &at_limit);
        assert_eq!(
            card_rows(&plan)[0].detail.as_deref(),
            Some("65536 bytes"),
            "the card shows the size of the content"
        );
    }

    #[test]
    fn a_restore_operation_resolves_its_target_and_describes_it() {
        let operations = vec![PlanOperationArgs::Restore {
            path: "old/notes.txt".to_owned(),
        }];
        let plan = parse(PlanId::from_bytes([8; 16]), &scope(), operations).expect("a plan");
        let expected = scope().join("old/notes.txt").expect("a child path");
        assert_eq!(
            plan.operations,
            vec![PlanOperation::Restore {
                path: expected.clone()
            }]
        );
        let rows = card_rows(&plan);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].verb.as_deref(), Some("Restore"));
        assert_eq!(
            rows[0].subject.as_deref(),
            Some(native("old/notes.txt").as_str())
        );
        assert_eq!(
            rows[0].description,
            format!("Restore {} from the Trash", expected.display())
        );
    }

    #[test]
    fn a_plan_cannot_be_empty_or_oversized() {
        assert_eq!(
            parse(PlanId::from_bytes([1; 16]), &scope(), Vec::new()),
            Err(PlanError::Empty)
        );
        let operations = (0..=MAX_PLAN_OPERATIONS)
            .map(|index| PlanOperationArgs::Trash {
                source: format!("f{index}"),
            })
            .collect();
        assert_eq!(
            parse(PlanId::from_bytes([1; 16]), &scope(), operations),
            Err(PlanError::TooMany)
        );
    }

    #[test]
    fn card_rows_are_the_parsed_operations() {
        let plan = parse(
            PlanId::from_bytes([1; 16]),
            &scope(),
            vec![
                PlanOperationArgs::CreateFolder {
                    parent: String::new(),
                    name: "new".to_owned(),
                },
                PlanOperationArgs::Trash {
                    source: std::env::temp_dir()
                        .join("morph-ai-other")
                        .display()
                        .to_string(),
                },
            ],
        )
        .expect("a valid plan");
        let rows = card_rows(&plan);
        assert_eq!(rows.len(), 2);
        assert!(rows[0].outside.is_none());
        assert!(rows[1].outside.is_some());
    }
}
