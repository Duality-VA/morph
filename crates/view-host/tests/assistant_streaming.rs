//! Property 12: streaming accumulation is prefix-correct.
//!
//! Task 11.9; validates Requirements 11.2 and 12.6.

use proptest::prelude::*;
use view_host::frame::assistant::{PanelMessage, PanelState};
use view_host::frame::state::{DisplaySettings, FrameState};
use view_model::assistant::TurnId;

fn chunks() -> impl Strategy<Value = Vec<String>> {
    prop::collection::vec("[a-zA-Z0-9 ,.!?\\n#*`_-]{0,24}", 0..20)
}

fn assistant_text(state: &PanelState) -> String {
    state
        .chat
        .conversation
        .messages
        .iter()
        .filter(|message| message.role == view_model::assistant::MessageRole::Assistant)
        .map(|message| message.text.clone())
        .collect()
}

// Feature: ai-panel, Property 12: Streaming accumulation is prefix-correct
proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn streaming_accumulation_is_prefix_correct(chunks in chunks()) {
        let mut frame = FrameState::new(DisplaySettings::default());
        let state = &mut frame.assistant;
        state.chat.set_connections(
            vec![view_model::assistant::Connection {
                id: view_model::assistant::ConnectionId::from_bytes([1; 16]),
                label: "Work".to_owned(),
                provider: view_model::assistant::Provider::OpenAi,
                base_url: String::new(),
                model_id: "alpha-model".to_owned(),
            }],
            Some(view_model::assistant::ConnectionId::from_bytes([1; 16])),
        );
        state.chat.start_turn(TurnId::from_bytes([2; 16]), 0);

        let mut expected = String::new();
        let mut previous = String::new();
        for chunk in chunks {
            view_host::frame::assistant::reduce(
                &mut frame,
                PanelMessage::TurnText(chunk.clone()),
            );
            expected.push_str(&chunk);

            let actual = assistant_text(&frame.assistant);
            prop_assert_eq!(&actual, &expected);
            prop_assert!(actual.starts_with(&previous), "the old text stays a prefix");
            let _ = view_model::markdown::parse(&actual);
            previous = actual;
        }
    }
}
