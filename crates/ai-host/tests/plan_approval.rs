//! Property 23: approval executes exactly the immutable typed plan.
//!
//! Feature: ai-panel, Property 23: Approval executes exactly the immutable typed
//! plan
//! **Validates: Requirements 17.2, 17.4, 17.5, 17.6, 17.9**

use std::sync::Mutex;

use ai_host::permission::PermissionGate;
use ai_host::tools::plan::{PlanExecutor, PlanOperation, PlanOutcome, execute, parse};
use async_trait::async_trait;
use engine_core::{ProviderId, VfsPath};
use proptest::prelude::*;
use view_model::assistant::{ApprovalDecision, Mode, PlanId};

fn scope() -> VfsPath {
    VfsPath::new(
        ProviderId::new("local"),
        std::env::temp_dir().join("morph-ai-work"),
    )
    .expect("absolute")
}

fn operations() -> impl Strategy<Value = Vec<ai_host::tools::plan::PlanOperationArgs>> {
    prop::collection::vec("[a-z]{1,8}", 1..20).prop_map(|names| {
        names
            .into_iter()
            .map(|name| ai_host::tools::plan::PlanOperationArgs::Trash { source: name })
            .collect()
    })
}

struct Recorder {
    trace: Mutex<Vec<PlanOperation>>,
}

#[async_trait]
impl PlanExecutor for Recorder {
    async fn run(&self, operation: &PlanOperation) -> Result<String, String> {
        self.trace
            .lock()
            .expect("the recorder lock")
            .push(operation.clone());
        Ok(operation.description())
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn the_card_and_the_trace_are_the_parsed_operations(ops in operations()) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let plan = parse(PlanId::from_bytes([1; 16]), &scope(), ops.clone()).expect("a valid plan");
        let mut gate = PermissionGate::new(scope(), Mode::Assist);

        let card = gate.offer(plan.clone());
        prop_assert_eq!(card.rows.len(), plan.operations.len());

        let approved = gate
            .approve(card.id, ApprovalDecision::Approve)
            .expect("the offered plan");
        let recorder = Recorder {
            trace: Mutex::new(Vec::new()),
        };
        let outcomes = runtime.block_on(execute(&approved, &recorder));
        prop_assert_eq!(outcomes.len(), plan.operations.len());
        prop_assert!(outcomes.iter().all(|outcome| matches!(outcome, PlanOutcome::Done(_))));
        prop_assert_eq!(
            recorder.trace.lock().expect("the lock").clone(),
            plan.operations
        );
    }

    #[test]
    fn denial_runs_nothing(ops in operations()) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let plan = parse(PlanId::from_bytes([2; 16]), &scope(), ops).expect("a valid plan");
        let mut gate = PermissionGate::new(scope(), Mode::Assist);
        let card = gate.offer(plan);
        let approved = gate
            .approve(card.id, ApprovalDecision::Deny)
            .expect("the offered plan");
        let recorder = Recorder {
            trace: Mutex::new(Vec::new()),
        };
        prop_assert_eq!(approved.decision, ApprovalDecision::Deny);
        let outcomes = runtime.block_on(execute(&approved, &recorder));
        prop_assert!(outcomes.is_empty());
        prop_assert!(recorder.trace.lock().expect("the lock").is_empty());
    }
}
