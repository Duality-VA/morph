//! History e2e scenario (Requirements 27.1, 27.4, 27.5, 27.8).
//!
//! Task 22.4: save, reopen, rename and delete; file contents are omitted and
//! keys are redacted on disk.

use std::sync::Arc;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use morph::message::Msg;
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

fn connect(driver: &mut HeadlessDriver) {
    send(driver, PanelMessage::Toggle);
    send(driver, PanelMessage::Connect);
    send(driver, PanelMessage::SetupChooseProvider(Provider::OpenAi));
    send(
        driver,
        PanelMessage::SetupSecretInput("sk-history-secret".to_owned()),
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

fn idle(state: &morph::state::AppState) -> bool {
    !state.frame.assistant.chat.running && state.assistant.turn.is_none()
}

fn chats(driver: &HeadlessDriver) -> Vec<std::path::PathBuf> {
    let root = driver.data_root().join("chats");
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().and_then(|value| value.to_str()) == Some("json"))
        .collect()
}

#[test]
fn a_saved_conversation_is_redacted_reopened_renamed_and_deleted() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::Text("The answer mentions sk-abcdefghijklmnopqrst".to_owned()),
            FakeScriptItem::Finish,
        ],
        discovery(),
    )));
    driver.use_memory_key_store();
    driver.boot();
    connect(&mut driver);

    send(
        &mut driver,
        PanelMessage::ComposerChanged("Remember the shopping list".to_owned()),
    );
    send(&mut driver, PanelMessage::SendPressed);
    driver.wait_until(idle);

    // The chat is on disk, with the secret redacted.
    let saved = chats(&driver);
    assert_eq!(saved.len(), 1, "one saved conversation");
    let text = std::fs::read_to_string(&saved[0]).expect("the chat file");
    assert!(
        !text.contains("sk-abcdefghijklmnopqrst"),
        "the saved file must not carry the key"
    );
    assert!(text.contains("[redacted]"), "the key was redacted: {text}");
    assert!(
        text.contains("Remember the shopping list"),
        "the user's message is saved"
    );

    // History lists it.
    send(&mut driver, PanelMessage::OpenHistory);
    driver.wait_until(|state| !state.frame.assistant.history.rows.is_empty());
    assert_eq!(driver.state().frame.assistant.history.rows.len(), 1);
    let id = driver.state().frame.assistant.history.rows[0]
        .id
        .expect("a readable row");

    // Rename it.
    send(
        &mut driver,
        PanelMessage::HistoryRename {
            id,
            title: "Shopping".to_owned(),
        },
    );
    driver.wait_until(|state| {
        state
            .frame
            .assistant
            .history
            .rows
            .first()
            .is_some_and(|row| row.title == "Shopping")
    });

    // Reopen it and check the conversation came back.
    send(&mut driver, PanelMessage::HistoryOpen(id));
    driver.wait_until(|state| state.frame.assistant.screen == PanelScreen::Chat);
    assert!(
        driver
            .state()
            .frame
            .assistant
            .chat
            .conversation
            .messages
            .iter()
            .any(|message| message.text.contains("Remember the shopping list")),
        "the reopened conversation carries its messages"
    );

    // Delete it: two presses, the first asks for confirmation.
    send(&mut driver, PanelMessage::OpenHistory);
    driver.wait_until(|state| !state.frame.assistant.history.rows.is_empty());
    send(&mut driver, PanelMessage::HistoryDelete(id));
    assert_eq!(driver.state().frame.assistant.history.confirming, Some(id));
    send(&mut driver, PanelMessage::HistoryDelete(id));
    driver.wait_until(|state| state.frame.assistant.history.rows.is_empty());

    // The rows are empty; the directory must be too. The message names what is
    // left, because a leftover whose name is not a UUID would be invisible to
    // `ChatStore::list` and would only show up here.
    let left = chats(&driver);
    let listing: Vec<String> = left
        .iter()
        .map(|path| {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("<non-utf8>");
            let bytes = std::fs::read(path).unwrap_or_default();
            let head: String =
                String::from_utf8_lossy(&bytes[..bytes.len().min(60)]).replace('\n', " ");
            let stem = path
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or_default();
            let looks_like_uuid = stem.len() == 36 && stem.split('-').count() == 5;
            format!(
                "{name} (uuid={looks_like_uuid}, {} bytes, {head:?})",
                bytes.len()
            )
        })
        .collect();
    assert!(
        left.is_empty(),
        "the file is gone; left in {}: {listing:?}",
        driver.data_root().join("chats").display()
    );
}
