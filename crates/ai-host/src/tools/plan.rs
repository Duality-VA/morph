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
}

impl PlanOperation {
    /// The paths this operation targets.
    pub fn targets(&self) -> Vec<&VfsPath> {
        match self {
            Self::CreateFolder { parent, .. } => vec![parent],
            Self::Rename { source, .. } | Self::Trash { source } => vec![source],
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
            ApprovalRow {
                description: operation.description(),
                outside,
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
        id: DecisionId::from_bytes([0; 16]),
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
