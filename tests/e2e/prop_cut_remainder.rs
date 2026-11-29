//! Property 8: the cut-paste Clipboard remainder (task 16.6).
//!
//! Optional: the required example tests of task 16.10 and the scenario of task
//! 22.6 cover Requirements 16.5 and 16.6 too.
//!
//! **Validates: Requirements 16.5, 16.6**

use engine_core::{CompletedItem, OperationSummary, ProviderId, VfsPath};
use morph::update::clipboard::cut_remainder;
use proptest::prelude::*;

fn path(index: u8) -> VfsPath {
    VfsPath::new(
        ProviderId::new("cut"),
        std::env::temp_dir().join(format!("morph-cut-{index}")),
    )
    .expect("an absolute path")
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    // Feature: app-shell, Property 8: Cut-paste clipboard remainder
    #[test]
    fn the_remainder_is_exactly_the_uncompleted_paths(
        clipboard in prop::collection::vec(0u8..10, 0..8),
        completed in prop::collection::vec(0u8..10, 0..8),
        failed in 0u64..3,
    ) {
        let cancelled = false;
        let paths: Vec<VfsPath> = clipboard.iter().map(|index| path(*index)).collect();
        let summary = OperationSummary {
            completed: completed
                .iter()
                .map(|index| CompletedItem {
                    source: path(*index),
                    result: None,
                })
                .collect(),
            failed,
            skipped: 0,
            cancelled,
        };

        let remainder = cut_remainder(&paths, &summary);

        if failed == 0 && !cancelled {
            prop_assert!(remainder.is_empty(), "a clean cut clears the Clipboard");
        } else {
            let expected: Vec<VfsPath> = paths
                .iter()
                .filter(|candidate| {
                    !summary
                        .completed
                        .iter()
                        .any(|item| &item.source == *candidate)
                })
                .cloned()
                .collect();
            prop_assert_eq!(remainder, expected);
        }
    }

    #[test]
    fn a_cancelled_paste_keeps_the_uncompleted_paths(
        clipboard in prop::collection::vec(0u8..10, 0..8),
        completed in prop::collection::vec(0u8..10, 0..8),
    ) {
        let paths: Vec<VfsPath> = clipboard.iter().map(|index| path(*index)).collect();
        let summary = OperationSummary {
            completed: completed
                .iter()
                .map(|index| CompletedItem {
                    source: path(*index),
                    result: None,
                })
                .collect(),
            failed: 0,
            skipped: 0,
            cancelled: true,
        };

        let remainder = cut_remainder(&paths, &summary);

        let expected: Vec<VfsPath> = paths
            .iter()
            .filter(|candidate| {
                !summary
                    .completed
                    .iter()
                    .any(|item| &item.source == *candidate)
            })
            .cloned()
            .collect();
        prop_assert_eq!(remainder, expected);
    }
}
