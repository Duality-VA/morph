//! Property 13: Step status and summaries are consistent.
//!
//! Feature: ai-panel, Property 13: Step status and summaries are consistent
//! **Validates: Requirements 12.1, 12.2, 12.3**

use ai_host::agent::step_label;
use proptest::prelude::*;
use view_model::assistant::{Step, StepId, StepOutcome, StepSummary};

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_valid_model_label_is_kept_and_every_label_is_bounded(
        tool in "[a-z_]{1,20}",
        label in "\\PC{0,120}",
    ) {
        let selected = step_label(&tool, Some(&label));
        prop_assert!(!selected.is_empty());
        prop_assert!(selected.chars().count() <= 60);

        let trimmed = label.trim();
        let trimmed_len = trimmed.chars().count();
        if (1..=60).contains(&trimmed_len) {
            prop_assert_eq!(selected, trimmed);
        }
        // The fallback is deterministic.
        prop_assert_eq!(step_label(&tool, None), step_label(&tool, None));
    }

    #[test]
    fn the_summary_counts_exactly_the_steps_and_formats_one_decimal(
        count in 0usize..=32,
        duration_ms in 0u64..=200_000,
    ) {
        let steps: Vec<Step> = (0..count)
            .map(|index| Step {
                id: StepId::from_bytes([index as u8; 16]),
                tool: "read_file".to_owned(),
                label: "Reading".to_owned(),
                input: String::new(),
                outcome: StepOutcome::Running,
                reasoning: String::new(),
                duration_ms,
            })
            .collect();
        let summary = StepSummary { steps, duration_ms };
        let label = summary.label();
        prop_assert_eq!(
            label,
            format!("\u{25b8} {count} steps \u{b7} {:.1} s", duration_ms as f64 / 1000.0)
        );
    }
}
