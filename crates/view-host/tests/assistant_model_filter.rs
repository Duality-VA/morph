//! Property 6: model filtering is case-insensitive substring filtering.
//!
//! Task 11.4; complements the filter example of task 11.2.

use proptest::prelude::*;
use view_host::frame::assistant::SetupState;
use view_model::assistant::{ModelRow, Provider};

fn model() -> impl Strategy<Value = ModelRow> {
    "[A-Za-z0-9:._-]{0,20}".prop_map(|id| ModelRow {
        id,
        context_window: None,
        reasoning: None,
        price: None,
    })
}

fn query() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        Just("MODEL".to_owned()),
        Just("gpt".to_owned()),
        "[A-Za-z0-9:._-]{0,12}",
    ]
}

// Feature: ai-panel, Property 6: Model filtering is case-insensitive substring filtering
proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn model_filtering_is_case_insensitive_substring_filtering(
        models in prop::collection::vec(model(), 0..24),
        query in query(),
    ) {
        let mut setup = SetupState::provider_step();
        setup.choose(Provider::OpenAi);
        setup.models = models.clone();
        setup.model_search = query.clone();

        let visible = setup.visible_models();
        let expected: Vec<&ModelRow> = models
            .iter()
            .filter(|model| model.id.to_lowercase().contains(&query.to_lowercase()))
            .collect();

        prop_assert_eq!(visible.clone(), expected);
        prop_assert!(visible.len() <= models.len());
        for model in visible {
            prop_assert!(model.id.to_lowercase().contains(&query.to_lowercase()));
        }
    }
}
