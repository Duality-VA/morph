//! Property 14: expanded Step output obeys its display bound.
//!
//! Task 11.10; validates Requirement 12.8.

use proptest::prelude::*;
use view_host::frame::assistant::{STEP_OUTPUT_LIMIT, step_output_text, truncate_step_output};

fn output() -> impl Strategy<Value = String> {
    prop::collection::vec(
        prop_oneof![
            any::<char>(),
            Just('a'),
            Just('\u{1f600}'),
            Just('\u{00e9}'),
            Just('\n'),
        ],
        0..3000,
    )
    .prop_map(|chars| chars.into_iter().collect())
}

// Feature: ai-panel, Property 14: Expanded Step output obeys its display bound
proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn expanded_step_output_obeys_its_display_bound(output in output()) {
        let cut = truncate_step_output(&output, STEP_OUTPUT_LIMIT);
        prop_assert!(cut.shown.len() <= STEP_OUTPUT_LIMIT);
        prop_assert!(cut.shown.len() + cut.omitted == output.len());
        prop_assert!(output.starts_with(&cut.shown));
        prop_assert!(output.is_char_boundary(cut.shown.len()));

        let line = step_output_text(&output);
        if cut.omitted == 0 {
            prop_assert_eq!(&line, &output);
        } else {
            prop_assert_eq!(line, format!("{}\n{} more bytes not shown", cut.shown, cut.omitted));
        }

        // The bound is exact when the input is longer than it.
        if output.len() > STEP_OUTPUT_LIMIT {
            prop_assert!(cut.omitted > 0);
            prop_assert!(cut.shown.len() >= STEP_OUTPUT_LIMIT - 3);
        }
    }
}
