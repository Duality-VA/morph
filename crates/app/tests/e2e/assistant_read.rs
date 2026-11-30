//! The read e2e scenario (Requirements 15.10, 20.1, 21.1).
//!
//! Task 16.5, first half: a bounded read carries its Privacy_Log record and the
//! Settings Privacy section shows it. The two Stop scenarios live in
//! `assistant_stop.rs`.

use std::sync::Arc;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen, SetupStep};
use view_model::assistant::{Capability, Provider, TimelineItem};

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path};

fn discovery() -> ModelDiscovery {
    ModelDiscovery {
        models: vec![ModelOption {
            id: "alpha-model".to_owned(),
            context_window: Some(32_000),
            reasoning: Some(true),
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
        PanelMessage::SetupSecretInput("sk-read-secret".to_owned()),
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

#[test]
fn a_bounded_read_reaches_the_model_and_records_its_privacy_line() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::ToolCall {
                tool: "read_file".to_owned(),
                arguments: r#"{"path":"notes.txt"}"#.to_owned(),
                label: Some("Reading the notes".to_owned()),
                capability: Capability::ReadContents,
            },
            FakeScriptItem::Text("The notes say hello.".to_owned()),
            FakeScriptItem::Finish,
        ],
        discovery(),
    )));
    driver.use_memory_key_store();
    driver.boot();
    open_path(&mut driver, &fake_path("home"));
    connect(&mut driver);

    send(
        &mut driver,
        PanelMessage::ComposerChanged("What do the notes say?".to_owned()),
    );
    send(&mut driver, PanelMessage::SendPressed);
    driver.wait_until(idle);

    // The Step reports the read and the answer streamed.
    let timeline = &driver.state().frame.assistant.chat.conversation.timeline;
    assert!(
        timeline.iter().any(|item| matches!(
            item,
            TimelineItem::StepSummary(summary)
                if summary.steps.iter().any(|step| step.tool == "read_file")
        )),
        "the read became a Step"
    );
    assert!(
        driver
            .state()
            .frame
            .assistant
            .chat
            .conversation
            .messages
            .iter()
            .any(|message| message.text.contains("The notes say hello.")),
        "the answer streamed"
    );

    // The Privacy_Log recorded the content that left the machine.
    let records = driver.state().assistant.privacy.records();
    assert_eq!(records.len(), 1, "one content-bearing send");
    assert_eq!(records[0].bytes, 5, "the size of `notes`");
    assert!(records[0].connection_label.contains("OpenAI"));
    assert!(driver.state().assistant.privacy.total_bytes() >= 5);

    // The Settings Privacy section shows it.
    send(&mut driver, PanelMessage::OpenSettings);
    assert_eq!(driver.state().frame.assistant.settings.privacy.len(), 1);
    send(&mut driver, PanelMessage::Escape);
}
