//! Failure e2e scenario: every provider failure becomes its card, with manual
//! Retry only (Requirements 23.2 to 23.10).
//!
//! Task 12.9.

use std::sync::Arc;

use ai_host::agent::error_card;
use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption, ProviderError};
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen};
use view_model::assistant::{ErrorAction, Provider, TimelineItem};

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path};

fn fake(error: ProviderError) -> Arc<FakeModel> {
    Arc::new(FakeModel::new(
        vec![FakeScriptItem::Failure(error)],
        ModelDiscovery {
            models: vec![ModelOption {
                id: "alpha-model".to_owned(),
                context_window: Some(32_000),
                reasoning: Some(true),
                price: None,
            }],
            listing_supported: true,
            suggested_default: Some("alpha-model".to_owned()),
        },
    ))
}

fn send(driver: &mut HeadlessDriver, message: PanelMessage) {
    driver.send(Msg::Frame(FrameMessage::Assistant(message)));
}

fn connect(driver: &mut HeadlessDriver) {
    send(driver, PanelMessage::Toggle);
    send(driver, PanelMessage::Connect);
    send(driver, PanelMessage::SetupChooseProvider(Provider::OpenAi));
    send(
        driver,
        PanelMessage::SetupSecretInput("sk-failure-secret".to_owned()),
    );
    send(driver, PanelMessage::SetupTestRequested);
    driver.wait_until(|state| {
        state.frame.assistant.screen == PanelScreen::Chat
            && state.frame.assistant.chat.active.is_some()
    });
}

fn failures() -> Vec<ProviderError> {
    vec![
        ProviderError::Unreachable {
            provider: Provider::OpenAi,
        },
        ProviderError::Authentication,
        ProviderError::RateLimit {
            retry_after_seconds: Some(5),
        },
        ProviderError::ContextOverflow,
        ProviderError::ToolsUnsupported,
        ProviderError::IncompleteStream,
    ]
}

#[test]
fn every_failure_shows_its_card_and_retries_only_when_asked() {
    for failure in failures() {
        let mut driver = HeadlessDriver::fake().expect("a driver");
        driver.use_assistant_provider(fake(failure.clone()));
        driver.use_memory_key_store();
        driver.boot();
        open_path(&mut driver, &fake_path("home"));
        connect(&mut driver);

        send(
            &mut driver,
            PanelMessage::ComposerChanged("do it".to_owned()),
        );
        send(&mut driver, PanelMessage::SendPressed);

        let expected = error_card(failure.clone());
        driver.wait_until(|state| {
            state.frame.assistant.chat.conversation.timeline.iter().any(
                |item| matches!(item, TimelineItem::Error(card) if card.title == expected.title),
            )
        });

        let card = driver
            .state()
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .rev()
            .find_map(|item| match item {
                TimelineItem::Error(card) => Some(card.clone()),
                _ => None,
            })
            .expect("the error card");
        assert_eq!(card.actions, expected.actions, "{failure:?}");

        // The card arrives before the runtime's Ended event. Wait for the Turn
        // to finish before checking that a Tick does not start another one.
        driver.wait_until(|state| {
            !state.frame.assistant.chat.running && state.assistant.turn.is_none()
        });

        let before = driver
            .state()
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .len();
        driver.send(Msg::Lifecycle(morph::message::Lifecycle::Tick(
            std::time::Instant::now(),
        )));
        assert_eq!(
            driver
                .state()
                .frame
                .assistant
                .chat
                .conversation
                .timeline
                .len(),
            before,
            "no automatic retry for {failure:?}"
        );
        assert!(driver.state().assistant.turn.is_none());

        // The Retry control starts exactly one new run when the card offers
        // it; the cards that offer another recovery do not retry by themselves.
        if card.actions.contains(&ErrorAction::Retry) {
            send(&mut driver, PanelMessage::CardAction(ErrorAction::Retry));
            driver.wait_until(|state| {
                state
                    .frame
                    .assistant
                    .chat
                    .conversation
                    .timeline
                    .iter()
                    .filter(|item| matches!(item, TimelineItem::Error(_)))
                    .count()
                    >= 2
            });
        }
    }
}
