//! Property 24: Plan and Grant limits are enforced at their boundaries.
//!
//! Feature: ai-panel, Property 24: Plan and Grant limits are enforced at their
//! boundaries
//! **Validates: Requirements 17.1, 17.10**

use ai_host::permission::{Grant, GrantLifetime, PermissionGate};
use ai_host::tools::plan::{MAX_PLAN_OPERATIONS, PlanError, card_rows, parse};
use engine_core::{ProviderId, VfsPath};
use proptest::prelude::*;
use view_model::assistant::{Capability, Mode, PlanId};

fn scope() -> VfsPath {
    VfsPath::new(
        ProviderId::new("local"),
        std::env::temp_dir().join("morph-ai-work"),
    )
    .expect("absolute")
}

/// A large directory offered as one batch of `create_file` rows (PD-16).
#[test]
fn a_two_hundred_and_fifty_file_batch_is_refused_by_the_plan_cap() {
    let mut names: Vec<String> = (0..250)
        .map(|index| format!("file-{index:03}.txt"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 250, "the batch has 250 distinct names");
    let mut unique = names.clone();
    unique.dedup();
    assert_eq!(
        unique.len(),
        names.len(),
        "sorting must not hide duplicates"
    );

    let operations = names
        .into_iter()
        .map(|name| ai_host::tools::plan::PlanOperationArgs::CreateFile {
            parent: ".".to_owned(),
            name,
            content: "batch".to_owned(),
        })
        .collect();
    assert_eq!(
        parse(PlanId::from_bytes([3; 16]), &scope(), operations),
        Err(PlanError::TooMany),
        "one card stays reviewable, however many files were found"
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn a_plan_is_accepted_exactly_up_to_two_hundred_operations(count in 0usize..=202) {
        let operations = (0..count)
            .map(|index| ai_host::tools::plan::PlanOperationArgs::Trash {
                source: format!("f{index}"),
            })
            .collect();
        let result = parse(PlanId::from_bytes([1; 16]), &scope(), operations);
        if count == 0 {
            prop_assert_eq!(result, Err(PlanError::Empty));
        } else if count > MAX_PLAN_OPERATIONS {
            prop_assert_eq!(result, Err(PlanError::TooMany));
        } else {
            prop_assert!(result.is_ok());
        }
    }

    #[test]
    fn outside_items_are_exactly_the_ones_that_are_not_within_the_scope(
        outside_count in 0usize..5,
    ) {
        let mut operations = Vec::new();
        for index in 0..outside_count {
            operations.push(ai_host::tools::plan::PlanOperationArgs::Trash {
                source: format!(
                    "{}",
                    std::env::temp_dir()
                        .join("morph-ai-other")
                        .join(index.to_string())
                        .display()
                ),
            });
        }
        for index in 0..3 {
            operations.push(ai_host::tools::plan::PlanOperationArgs::Trash {
                source: format!("inside{index}"),
            });
        }
        let plan = parse(PlanId::from_bytes([2; 16]), &scope(), operations).expect("a valid plan");
        let rows = card_rows(&plan);
        let marked = rows.iter().filter(|row| row.outside.is_some()).count();
        prop_assert_eq!(marked, outside_count);
    }

    #[test]
    fn an_always_folder_grant_is_only_the_scope(_seed in any::<u8>()) {
        let mut gate = PermissionGate::new(scope(), Mode::Assist);
        gate.grant(Grant {
            lifetime: GrantLifetime::Folder,
            capability: Capability::ModifyFiles,
            folder: scope(),
        });
        let grants = gate.grants();
        prop_assert_eq!(grants.len(), 1);
        prop_assert_eq!(&grants[0].folder, &scope());
    }
}
