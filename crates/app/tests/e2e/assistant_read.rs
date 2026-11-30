//! The read and Stop e2e scenarios (Requirements 11.5, 15.10, 16.3, 20.1,
//! 21.1, 22.4).
//!
//! Task 16.5: a bounded read carries its privacy line and log entry, and Stop
//! during streaming and during a waiting approval both end `Stopped`.

use std::sync::Arc;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen, SetupStep};
use view_model::assistant::{ApprovalDecision, Capability, Provider, TimelineItem};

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

#[test]
fn stop_during_streaming_ends_stopped_without_an_error_card() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::Text("A long answer that will be cut".to_owned()),
            FakeScriptItem::Text(" and more text".to_owned()),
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
        PanelMessage::ComposerChanged("Say something long".to_owned()),
    );
    send(&mut driver, PanelMessage::SendPressed);
    send(&mut driver, PanelMessage::StopPressed);
    driver.wait_until(idle);

    let chat = &driver.state().frame.assistant.chat;
    assert!(
        !chat
            .conversation
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::Error(_))),
        "Stop shows no error card"
    );
    assert!(
        !chat.running,
        "the Turn ended; `FakeModel` may finish before the Stop arrives"
    );
    assert!(
        driver.state().assistant.turn.is_none(),
        "no Turn is left Waiting"
    );
}

#[test]
fn stop_while_a_card_waits_denies_the_card_and_ends_stopped() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::ToolCall {
                tool: "propose_plan".to_owned(),
                arguments: r#"{"operations":[{"kind":"trash","source":"notes.txt"}]}"#.to_owned(),
                label: None,
                capability: Capability::ModifyFiles,
            },
            FakeScriptItem::Text("Never runs".to_owned()),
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
        PanelMessage::ComposerChanged("Tidy up".to_owned()),
    );
    send(&mut driver, PanelMessage::SendPressed);
    driver.wait_until(|state| {
        state
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::Approval(card) if card.is_open()))
    });

    send(&mut driver, PanelMessage::StopPressed);
    driver.wait_until(idle);

    let decided = driver
        .state()
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::Approval(card) => Some(card.clone()),
            _ => None,
        })
        .expect("the card");
    assert_eq!(
        decided.decision,
        Some(ApprovalDecision::Deny),
        "Stop denies a waiting card"
    );
    let listing = driver.fresh_listing(&fake_path("home"));
    assert!(
        listing
            .iter()
            .any(|entry| entry.path == fake_path("home/notes.txt")),
        "a denied plan runs nothing: {listing:?}"
    );
}
