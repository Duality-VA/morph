//! Chat e2e scenario: one Turn streams an answer and is saved
//! (Requirements 8.2, 11.2, 11.4, 27.2).
//!
//! Task 12.8.

use std::sync::Arc;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen, SetupStep};
use view_model::assistant::{MessageRole, MessageStatus, Provider};

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path};

fn fake() -> Arc<FakeModel> {
    Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::Text("Hello ".to_owned()),
            FakeScriptItem::Text("**world**".to_owned()),
            FakeScriptItem::Finish,
        ],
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
        PanelMessage::SetupSecretInput("sk-chat-secret".to_owned()),
    );
    send(driver, PanelMessage::SetupTestRequested);
    driver.wait_until(|state| {
        state
            .frame
            .assistant
            .setup
            .as_ref()
            .is_some_and(|setup| setup.step == SetupStep::Model)
    });
    send(driver, PanelMessage::SetupSaveRequested);
    driver.wait_until(|state| {
        state.frame.assistant.screen == PanelScreen::Chat
            && state.frame.assistant.chat.active.is_some()
    });
}

#[test]
fn one_turn_streams_an_answer_and_the_conversation_is_saved() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(fake());
    driver.use_memory_key_store();
    driver.boot();
    open_path(&mut driver, &fake_path("home"));
    connect(&mut driver);

    send(
        &mut driver,
        PanelMessage::ComposerChanged("Say hello".to_owned()),
    );
    send(&mut driver, PanelMessage::SendPressed);

    driver.wait_until(|state| {
        state
            .frame
            .assistant
            .chat
            .conversation
            .messages
            .iter()
            .any(|message| {
                message.role == MessageRole::Assistant
                    && message.text == "Hello **world**"
                    && message.status == MessageStatus::Complete
            })
    });

    let conversation = &driver.state().frame.assistant.chat.conversation;
    assert_eq!(
        conversation.messages[0].role,
        MessageRole::User,
        "the user message came first"
    );
    assert_eq!(conversation.messages[0].text, "Say hello");

    let chats = driver.data_root().join("chats");
    driver.wait_until(|_| {
        std::fs::read_dir(&chats)
            .map(|entries| entries.flatten().next().is_some())
            .unwrap_or(false)
    });
    let file = std::fs::read_dir(&chats)
        .expect("the chats directory")
        .flatten()
        .next()
        .expect("a saved chat")
        .path();
    let body = std::fs::read_to_string(&file).expect("the chat file");
    assert!(body.contains("Hello "));
    assert!(
        !body.contains("sk-chat-secret"),
        "the chat file never holds the key"
    );
}
