//! Threading scenario (Requirements 31.1, 31.2, 31.3).
//!
//! Task 20.5: one Plugin-mode Turn proposes a plugin and one Assist Turn runs a
//! Plan. Every `Vfs`, store, key and provider call must happen away from the
//! thread that drives the Update_Function; the recording engine fails the test
//! when it does not (`HeadlessDriver::settle` asserts it after every message).

use std::sync::Arc;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen, SetupStep};
use view_model::assistant::{ApprovalDecision, Capability, Mode, Provider, TimelineItem};

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path};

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
        PanelMessage::SetupSecretInput("sk-threading-secret".to_owned()),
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

fn open_card(driver: &HeadlessDriver) -> Option<view_model::assistant::ApprovalCard> {
    driver
        .state()
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .rev()
        .find_map(|item| match item {
            TimelineItem::Approval(card) if card.is_open() => Some(card.clone()),
            _ => None,
        })
}

fn idle(state: &morph::state::AppState) -> bool {
    !state.frame.assistant.chat.running && state.assistant.turn.is_none()
}

#[test]
fn a_plan_and_a_plugin_install_keep_every_effect_off_the_update_thread() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::ToolCall {
                tool: "propose_plan".to_owned(),
                arguments:
                    r#"{"operations":[{"kind":"create_folder","parent":"","name":"sorted"}]}"#
                        .to_owned(),
                label: Some("Creating a folder".to_owned()),
                capability: Capability::ModifyFiles,
            },
            FakeScriptItem::Text("Done.".to_owned()),
            FakeScriptItem::Finish,
        ],
        discovery(),
    )));
    driver.use_memory_key_store();
    driver.boot();
    open_path(&mut driver, &fake_path("home"));
    connect(&mut driver);

    // One Assist Turn with an approved Plan.
    send(
        &mut driver,
        PanelMessage::ComposerChanged("Sort this".to_owned()),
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
    let card = open_card(&driver).expect("the plan card");
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Approve,
        },
    );
    driver.wait_until(idle);
    assert!(
        driver
            .fresh_listing(&fake_path("home"))
            .iter()
            .any(|entry| entry.display_name == "sorted"),
        "the plan ran on the engine"
    );

    // One Plugin Turn with an approved install: the write happens on the
    // runtime, and the load diagnostics come back to the model.
    let mut plugins = HeadlessDriver::fake().expect("a driver");
    plugins.use_assistant_provider(Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::ToolCall {
                tool: "propose_plugin".to_owned(),
                arguments: concat!(
                    r#"{"id":"threading-fixture","files":["#,
                    r#"{"path":"plugin.toml","content":"id = \"threading-fixture\"\nname = \"Threading\"\nversion = \"0.1.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n"},"#,
                    r#"{"path":"init.lua","content":"return { views = {} }\n"}],"#,
                    r#""views":[{"id":"cards","title":"Cards"}]}"#
                )
                .to_owned(),
                label: Some("Installing".to_owned()),
                capability: Capability::WritePlugin,
            },
            FakeScriptItem::Text("Installed.".to_owned()),
            FakeScriptItem::Finish,
        ],
        discovery(),
    )));
    plugins.use_memory_key_store();
    plugins.boot();
    open_path(&mut plugins, &fake_path("home"));
    connect(&mut plugins);
    send(&mut plugins, PanelMessage::ModeChanged(Mode::Plugin));
    assert_eq!(plugins.state().frame.assistant.chat.mode(), Mode::Plugin);
    send(
        &mut plugins,
        PanelMessage::ComposerChanged("Make me a view".to_owned()),
    );
    send(&mut plugins, PanelMessage::SendPressed);
    plugins.wait_until(|state| {
        state
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::Approval(card) if card.is_open()))
    });
    let card = open_card(&plugins).expect("the install card");
    assert!(card.title.starts_with("Install plugin"));
    send(
        &mut plugins,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Approve,
        },
    );
    plugins.wait_until(idle);

    // `settle` already asserted that no engine call happened on the driving
    // thread; this makes the claim explicit for both drivers.
    assert!(driver.vfs_calls_on_driving_thread().is_empty());
    assert!(plugins.vfs_calls_on_driving_thread().is_empty());
    assert!(
        !driver.vfs_log().calls().is_empty(),
        "the plan reached the engine"
    );
}
