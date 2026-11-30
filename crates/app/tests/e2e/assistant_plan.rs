//! Assist Plan e2e scenario (Requirements 15.5, 17.2, 17.4, 17.6, 31.3).
//!
//! Task 16.4: the Fake_Model proposes a Plan under the recording engine. The
//! card's rows are the parsed operations, `Deny` runs nothing, and `Approve`
//! runs the operations in order through the Engine.

use std::sync::Arc;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen, SetupStep};
use view_model::assistant::{ApprovalDecision, Capability, Provider, TimelineItem};

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path};

fn model() -> Arc<FakeModel> {
    Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::ToolCall {
                tool: "propose_plan".to_owned(),
                arguments: r#"{"operations":[{"kind":"trash","source":"notes.txt"}]}"#.to_owned(),
                label: Some("Trashing the notes".to_owned()),
                capability: Capability::ModifyFiles,
            },
            FakeScriptItem::Text("Prepared.".to_owned()),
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
        PanelMessage::SetupSecretInput("sk-plan-secret".to_owned()),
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

/// The newest open Approval_Card.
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

fn propose(driver: &mut HeadlessDriver) {
    send(
        driver,
        PanelMessage::ComposerChanged("Please tidy up".to_owned()),
    );
    send(driver, PanelMessage::SendPressed);
    driver.wait_until(|state| {
        state
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .rev()
            .any(|item| matches!(item, TimelineItem::Approval(card) if card.is_open()))
    });
}

#[test]
fn an_approved_plan_runs_its_operations_and_a_denied_one_runs_nothing() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(model());
    driver.use_memory_key_store();
    driver.boot();
    open_path(&mut driver, &fake_path("home"));
    connect(&mut driver);

    // Deny first: the model proposes one Trash and nothing may change.
    propose(&mut driver);
    let proposed = open_card(&driver).expect("the plan card");
    assert_eq!(proposed.rows.len(), 1, "one row per parsed operation");
    assert!(
        proposed.rows[0].description.contains("notes.txt"),
        "the row is the parsed operation: {}",
        proposed.rows[0].description
    );
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: proposed.id,
            decision: ApprovalDecision::Deny,
        },
    );
    driver.wait_until(idle);

    let notes = fake_path("home/notes.txt");
    let listing = driver.fresh_listing(&fake_path("home"));
    assert!(
        listing.iter().any(|entry| entry.path == notes),
        "a denied plan runs nothing: {listing:?}"
    );

    // Approve a second proposal in the next Turn: the file leaves.
    propose(&mut driver);
    let proposed = open_card(&driver).expect("the second plan card");
    assert_ne!(
        proposed.id,
        view_model::assistant::DecisionId::from_bytes([0; 16])
    );
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: proposed.id,
            decision: ApprovalDecision::Approve,
        },
    );
    driver.wait_until(idle);

    let listing = driver.fresh_listing(&fake_path("home"));
    assert!(
        !listing.iter().any(|entry| entry.path == notes),
        "the approved Trash removed the file: {listing:?}"
    );

    let decided = driver
        .state()
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .rev()
        .find_map(|item| match item {
            TimelineItem::Approval(card) => Some(card.clone()),
            _ => None,
        })
        .expect("the decided card");
    assert_eq!(decided.decision, Some(ApprovalDecision::Approve));
    assert!(
        !decided.outcomes.is_empty(),
        "each operation reports an outcome"
    );
}
