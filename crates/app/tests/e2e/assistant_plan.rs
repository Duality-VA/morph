//! Assist Plan e2e scenario (Requirements 15.5, 17.2, 17.4, 17.6, 31.3).
//!
//! Task 16.4: the Fake_Model proposes a Plan under the recording engine. The
//! card's rows are the parsed operations, `Deny` runs nothing, and `Approve`
//! runs the operations in order through the Engine.

use std::sync::Arc;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use ai_host::tools::plan;
use morph::message::Msg;
use tokio::sync::oneshot;
use tokio::sync::oneshot::error::TryRecvError;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen};
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, Capability, DecisionId, PlanId, Provider, TimelineItem, TurnId,
};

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

/// Feeds a card through the Shell's Approval route and returns the channel the
/// Turn waits on. A scenario can then force any `DecisionId`, including one
/// already used by an earlier Turn.
fn ask(
    driver: &mut HeadlessDriver,
    turn: TurnId,
    card: ApprovalCard,
) -> oneshot::Receiver<ApprovalDecision> {
    let (reply, answer) = oneshot::channel();
    driver.send(Msg::AssistantApprovalRequest { turn, card, reply });
    answer
}

fn proposed_card(id: DecisionId, source: &str) -> ApprovalCard {
    let plan = plan::parse(
        PlanId::from_bytes([21; 16]),
        &fake_path("home"),
        vec![plan::PlanOperationArgs::Trash {
            source: source.to_owned(),
        }],
    )
    .expect("a plan");
    plan::card(&plan, id)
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
    let approved_id = proposed.id;
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: approved_id,
            decision: ApprovalDecision::Approve,
        },
    );
    // Wait for the decided card itself, not merely for the Turn to end: on a
    // busy machine the idling check can win the race against the event that
    // writes the decision and its outcomes.
    driver.wait_until(|state| {
        state
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .any(|item| {
                matches!(item, TimelineItem::Approval(card)
                    if card.id == approved_id
                        && card.decision == Some(ApprovalDecision::Approve))
            })
    });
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

#[test]
fn a_reused_decision_id_does_not_replace_another_turns_card() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.boot();
    open_path(&mut driver, &fake_path("home"));
    send(&mut driver, PanelMessage::Toggle);

    let first_turn = TurnId::from_bytes([31; 16]);
    let second_turn = TurnId::from_bytes([32; 16]);
    let shared_id = DecisionId::from_bytes([33; 16]);

    // Two consecutive Turns: the second asks with the id the first already used.
    driver.state_mut().assistant.turn = Some(first_turn);
    let mut first_answer = ask(
        &mut driver,
        first_turn,
        proposed_card(shared_id, "notes.txt"),
    );

    // A granted Plan shows an already-decided audit card between the two.
    let granted = plan::parse(
        PlanId::from_bytes([34; 16]),
        &fake_path("home"),
        vec![plan::PlanOperationArgs::Trash {
            source: "old.txt".to_owned(),
        }],
    )
    .expect("a granted plan");
    let audit = plan::grant_card(&granted, fake_path("home"));
    let mut audit_answer = ask(&mut driver, first_turn, audit.clone());

    driver.state_mut().assistant.turn = Some(second_turn);
    let mut second_answer = ask(
        &mut driver,
        second_turn,
        proposed_card(shared_id, "report.txt"),
    );

    let cards: Vec<&ApprovalCard> = driver
        .state()
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .filter_map(|item| match item {
            TimelineItem::Approval(card) => Some(card),
            _ => None,
        })
        .collect();
    assert_eq!(
        cards.len(),
        3,
        "each Turn and the audit keep their own timeline row: {cards:?}"
    );
    assert_eq!(cards[0].id, shared_id);
    assert_eq!(cards[0].rows[0].subject.as_deref(), Some("notes.txt"));
    assert!(cards[0].is_open(), "the first Turn still waits");
    assert_eq!(cards[1].id, audit.id);
    assert_eq!(cards[1].title, audit.title);
    assert_eq!(cards[1].decision, Some(ApprovalDecision::Approve));
    assert_eq!(cards[2].id, shared_id);
    assert_eq!(cards[2].rows[0].subject.as_deref(), Some("report.txt"));
    assert!(cards[2].is_open(), "the second Turn still waits");

    let pending = &driver.state().assistant.cards;
    assert_eq!(
        pending.len(),
        2,
        "one live sender for the shared id and one for the audit"
    );
    assert!(pending.contains_key(&shared_id));
    assert!(pending.contains_key(&audit.id));
    assert_eq!(
        first_answer.try_recv(),
        Err(TryRecvError::Closed),
        "the older sender lost the shared id and was dropped"
    );
    assert_eq!(
        second_answer.try_recv(),
        Err(TryRecvError::Empty),
        "the newer sender still waits"
    );
    assert_eq!(
        audit_answer.try_recv(),
        Err(TryRecvError::Empty),
        "the audit sender still waits"
    );
}
