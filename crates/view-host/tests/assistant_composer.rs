//! Property 10: composer submission is enabled exactly for valid idle input.
//!
//! Task 11.8; validates Requirements 9.9 and 9.12.

use proptest::prelude::*;
use view_host::frame::assistant::{PanelEffect, PanelMessage, PanelScreen, PanelState};
use view_host::frame::state::{DisplaySettings, FrameState};
use view_model::assistant::{Connection, ConnectionId, Provider};

fn text() -> impl Strategy<Value = String> {
    prop_oneof![
        Just(String::new()),
        Just("   ".to_owned()),
        Just("\n\t ".to_owned()),
        "[a-zA-Z0-9 .,!?\n\t]{0,40}",
    ]
}

fn connection() -> Connection {
    Connection {
        id: ConnectionId::from_bytes([1; 16]),
        label: "Work".to_owned(),
        provider: Provider::OpenAi,
        base_url: String::new(),
        model_id: "alpha-model".to_owned(),
    }
}

// Feature: ai-panel, Property 10: Composer submission is enabled exactly for valid idle input
proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn composer_submission_is_enabled_exactly_for_valid_idle_input(
        text in text(),
        running in any::<bool>(),
        has_connection in any::<bool>(),
    ) {
        let mut state = FrameState::new(DisplaySettings::default());
        state.assistant = PanelState {
            open: true,
            screen: PanelScreen::Chat,
            ..PanelState::default()
        };
        state.assistant.composer = text.clone();
        state.assistant.chat.running = running;
        if has_connection {
            state.assistant.chat.set_connections(
                vec![connection()],
                Some(ConnectionId::from_bytes([1; 16])),
            );
        }

        let expected = !running && has_connection && !text.trim().is_empty();
        prop_assert_eq!(state.assistant.can_send(), expected);

        let effects = view_host::frame::assistant::reduce(
            &mut state,
            PanelMessage::SendPressed,
        );
        prop_assert_eq!(!effects.is_empty(), expected);
        if expected {
            prop_assert_eq!(
                effects,
                vec![
                    PanelEffect::SendTurn { text: text.trim().to_owned() },
                    PanelEffect::Widget(view_host::Effect::SnapTranscript),
                ]
            );
            prop_assert!(state.assistant.composer.is_empty());
            prop_assert!(state.assistant.chat.running);
        } else {
            prop_assert_eq!(state.assistant.composer, text);
        }
    }
}
