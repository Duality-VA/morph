//! Property 20: plans stop at the first failure.
//!
//! Feature: ai-panel, Property 20: Plans stop at the first failure
//! **Validates: Requirements 15.6**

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

struct Failing {
    fail_at: usize,
    seen: Mutex<Vec<usize>>,
}

#[async_trait]
impl PlanExecutor for Failing {
    async fn run(&self, operation: &PlanOperation) -> Result<String, String> {
        let index = self.seen.lock().expect("the lock").len();
        self.seen.lock().expect("the lock").push(index);
        if index == self.fail_at {
            Err("injected failure".to_owned())
        } else {
            Ok(operation.description())
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn execution_stops_at_the_first_failure(
        count in 1usize..=20,
        fail_at in 0usize..=20,
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("a runtime");
        let operations = (0..count)
            .map(|index| ai_host::tools::plan::PlanOperationArgs::Trash {
                source: format!("f{index}"),
            })
            .collect();
        let plan = parse(PlanId::from_bytes([3; 16]), &scope(), operations).expect("a valid plan");
        let mut gate = PermissionGate::new(scope(), Mode::Assist);
        let card = gate.offer(plan);
        let approved = gate
            .approve(card.id, ApprovalDecision::Approve)
            .expect("the offered plan");
        let executor = Failing {
            fail_at,
            seen: Mutex::new(Vec::new()),
        };

        let outcomes = runtime.block_on(execute(&approved, &executor));
        prop_assert_eq!(outcomes.len(), count);

        if fail_at < count {
            prop_assert_eq!(executor.seen.lock().expect("the lock").len(), fail_at + 1);
            for (index, outcome) in outcomes.iter().enumerate() {
                if index < fail_at {
                    prop_assert!(matches!(outcome, PlanOutcome::Done(_)));
                } else if index == fail_at {
                    let failed = matches!(outcome, PlanOutcome::Failed { .. });
                    prop_assert!(failed);
                } else {
                    prop_assert!(matches!(outcome, PlanOutcome::NotRun));
                }
            }
        } else {
            prop_assert_eq!(executor.seen.lock().expect("the lock").len(), count);
            prop_assert!(outcomes.iter().all(|outcome| matches!(outcome, PlanOutcome::Done(_))));
        }
    }
}
