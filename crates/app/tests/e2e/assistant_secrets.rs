//! Property 7: setup secrets never enter panel or persisted data.
//!
//! Feature: ai-panel, Property 7: Setup secrets never enter panel or persisted
//! data
//! **Validates: Requirements 7.14, 8.2**
//!
//! Task 16.6. The key is typed into the Shell, saved to the Key_Store, and must
//! never appear in the panel's state, the Settings_File, the Chat_Store or the
//! Tool_Log.

use std::sync::Arc;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use morph::message::Msg;
use proptest::prelude::*;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen, SetupStep};
use view_model::assistant::Provider;

use crate::support::driver::HeadlessDriver;

fn discovery() -> ModelDiscovery {
    ModelDiscovery {
        models: vec![ModelOption {
            id: "alpha-model".to_owned(),
            context_window: Some(32_000),
            reasoning: Some(false),
            price: None,
        }],
        listing_supported: true,
        suggested_default: Some("alpha-model".to_owned()),
    }
}

fn send(driver: &mut HeadlessDriver, message: PanelMessage) {
    driver.send(Msg::Frame(FrameMessage::Assistant(message)));
}

/// Every file under `root`, concatenated.
fn files_under(root: &std::path::Path) -> String {
    let mut text = String::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return text;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            text.push_str(&files_under(&path));
        } else if let Ok(bytes) = std::fs::read(&path) {
            text.push_str(&String::from_utf8_lossy(&bytes));
        }
    }
    text
}

/// The panel's whole state as text, for the leak check.
fn debug_frame(state: &morph::state::AppState) -> String {
    format!("{:?}", state.frame)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4))]

    #[test]
    fn a_typed_key_never_reaches_the_panel_or_a_saved_file(
        tail in "[A-Za-z0-9]{20,40}",
    ) {
        let secret = format!("sk-{tail}");
        let mut driver = HeadlessDriver::fake().expect("a driver");
        driver.use_assistant_provider(Arc::new(FakeModel::new(
            vec![
                FakeScriptItem::Text("An answer.".to_owned()),
                FakeScriptItem::Finish,
            ],
            discovery(),
        )));
        driver.use_memory_key_store();
        driver.boot();

        send(&mut driver, PanelMessage::Toggle);
        send(&mut driver, PanelMessage::Connect);
        send(&mut driver, PanelMessage::SetupChooseProvider(Provider::OpenAi));
        send(&mut driver, PanelMessage::SetupSecretInput(secret.clone()));
        send(&mut driver, PanelMessage::SetupTestRequested);
        driver.wait_until(|state| {
            state
                .frame
                .assistant
                .setup
                .as_ref()
                .is_some_and(|setup| setup.step == SetupStep::Model)
        });
        // While Setup is open the shell holds the draft, the panel does not.
        prop_assert!(!debug_frame(driver.state()).contains(&secret));
        send(&mut driver, PanelMessage::SetupSaveRequested);
        driver.wait_until(|state| {
            state.frame.assistant.screen == PanelScreen::Chat
                && state.frame.assistant.chat.active.is_some()
        });

        // The draft is gone and the panel never saw it.
        prop_assert!(driver.state().assistant.secret.is_none());
        prop_assert!(!debug_frame(driver.state()).contains(&secret));

        // A Turn saves the conversation; no file may carry the key.
        send(&mut driver, PanelMessage::ComposerChanged("Hello".to_owned()));
        send(&mut driver, PanelMessage::SendPressed);
        driver.wait_until(|state| {
            !state.frame.assistant.chat.running && state.assistant.turn.is_none()
        });

        let settings = std::fs::read_to_string(
            driver.config_root().join("settings.toml"),
        )
        .unwrap_or_default();
        prop_assert!(!settings.contains(&secret));
        let data = files_under(driver.data_root());
        prop_assert!(!data.contains(&secret), "a saved file carries the key");
    }
}
