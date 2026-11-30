//! Setup e2e scenario: fake provider test, then an immediate save with a memory
//! Key_Store (Requirements 7.12, 8.2).
//!
//! Task 12.8.

use std::sync::Arc;

use ai_host::provider::FakeModel;
use ai_host::{KeyStore, ModelDiscovery, ModelOption};
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{Catalog, PanelMessage, PanelScreen};
use view_model::assistant::Provider;

use crate::support::driver::HeadlessDriver;

fn fake() -> Arc<FakeModel> {
    Arc::new(FakeModel::new(
        Vec::new(),
        ModelDiscovery {
            models: vec![
                ModelOption {
                    id: "alpha-model".to_owned(),
                    context_window: Some(32_000),
                    reasoning: Some(true),
                    price: Some("$1/M".to_owned()),
                },
                ModelOption {
                    id: "beta-model".to_owned(),
                    context_window: None,
                    reasoning: None,
                    price: None,
                },
            ],
            listing_supported: true,
            suggested_default: Some("beta-model".to_owned()),
        },
    ))
}

fn send(driver: &mut HeadlessDriver, message: PanelMessage) {
    driver.send(Msg::Frame(FrameMessage::Assistant(message)));
}

#[test]
fn setup_tests_lists_and_saves_a_connection_without_storing_its_key() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(fake());
    let store = driver.use_memory_key_store();
    driver.boot();

    assert!(
        driver.state().assistant.handle.is_some(),
        "the runtime started"
    );

    send(&mut driver, PanelMessage::Toggle);
    send(&mut driver, PanelMessage::Connect);
    send(
        &mut driver,
        PanelMessage::SetupChooseProvider(Provider::OpenAi),
    );
    send(
        &mut driver,
        PanelMessage::SetupSecretInput("sk-test-secret-value".to_owned()),
    );
    send(&mut driver, PanelMessage::SetupTestRequested);

    // A listing provider saves straight after its test, with the suggested
    // default, and the picker reuses the listed models.
    driver.wait_until(|state| {
        state.frame.assistant.screen == PanelScreen::Chat
            && state.frame.assistant.chat.active.is_some()
    });
    let chat = &driver.state().frame.assistant.chat;
    let connection = chat.active_connection().expect("the saved connection");
    assert_eq!(connection.model_id, "beta-model");
    assert!(matches!(
        chat.catalogs.get(&connection.id),
        Some(Catalog::Loaded(models)) if models.len() == 2
    ));

    let active = driver
        .state()
        .frame
        .assistant
        .chat
        .active
        .expect("an active connection");
    let saved = driver
        .runtime()
        .handle()
        .block_on(store.get(&active))
        .expect("the memory store read")
        .expect("a key");
    assert_eq!(saved.expose_secret(), "sk-test-secret-value");

    let text = std::fs::read_to_string(driver.config_root().join("settings.toml"))
        .expect("the settings file");
    assert!(text.contains("[[assistant.connections]]"));
    assert!(text.contains("active_connection"));
    assert!(text.contains("beta-model"));
    assert!(
        !text.contains("sk-test-secret-value") && !text.contains("api_key"),
        "the key must never reach the settings file: {text}"
    );

    let parsed = morph::settings::parse(&text).expect("the file parses");
    assert_eq!(parsed.assistant.connections.len(), 1);
    assert_eq!(
        parsed.assistant.active_connection.as_deref(),
        Some(morph::assistant::settings::id_text(active).as_str())
    );
}

#[test]
fn the_model_picker_lists_with_the_saved_key_and_stores_the_choice() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(fake());
    driver.use_memory_key_store();
    driver.boot();

    send(&mut driver, PanelMessage::Toggle);
    send(&mut driver, PanelMessage::Connect);
    send(
        &mut driver,
        PanelMessage::SetupChooseProvider(Provider::OpenAi),
    );
    send(
        &mut driver,
        PanelMessage::SetupSecretInput("sk-test-secret-value".to_owned()),
    );
    send(&mut driver, PanelMessage::SetupTestRequested);
    driver.wait_until(|state| state.frame.assistant.chat.active.is_some());
    let id = driver
        .state()
        .frame
        .assistant
        .chat
        .active
        .expect("an active connection");

    // Forget the catalog the save kept, so opening the picker lists again
    // through the Key_Store.
    driver.state_mut().frame.assistant.chat.catalogs.clear();
    send(&mut driver, PanelMessage::ModelPickerToggled);
    driver.wait_until(|state| {
        matches!(
            state.frame.assistant.chat.catalogs.get(&id),
            Some(Catalog::Loaded(models)) if models.len() == 2
        )
    });

    send(
        &mut driver,
        PanelMessage::ModelSearchChanged("ALPHA".to_owned()),
    );
    send(
        &mut driver,
        PanelMessage::ModelChosen {
            connection: id,
            model: "alpha-model".to_owned(),
        },
    );
    assert!(driver.state().frame.assistant.popover.is_none());
    driver.wait_until(|state| {
        std::fs::read_to_string(state.config_dir.settings_file.clone())
            .is_ok_and(|text| text.contains("alpha-model"))
    });
}
