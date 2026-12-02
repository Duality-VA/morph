//! The Permission cards: the draft card and the Save card's Permission section
//! (Requirements 47.3 and 47.4, task 5.26).

use iced::widget::text;
use iced_test::core::{Settings, Size};
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::assistant::{PanelEffect, PanelMessage, PanelScreen, PanelState, reduce};
use view_host::frame::message::FrameMessage;
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::frame::view;
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, ApprovalRow, Connection, ConnectionId, DecisionId, Provider,
    TimelineItem,
};

const DESCRIPTION: &str =
    "Read hidden files and folders, such as .git, inside the folders you open";

fn panel() -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        ..PanelState::default()
    };
    reduce(
        &mut state,
        PanelMessage::ConnectionsChanged {
            connections: vec![Connection {
                id: ConnectionId::from_bytes([1; 16]),
                label: "Work".to_owned(),
                provider: Provider::OpenAi,
                base_url: String::new(),
                model_id: "alpha-model".to_owned(),
            }],
            active: Some(ConnectionId::from_bytes([1; 16])),
        },
    );
    state
}

fn simulator<'a>(state: &'a FrameState, assets: &'a Assets) -> Simulator<'a, FrameMessage> {
    Simulator::with_size(
        Settings::default(),
        Size::new(1200.0, 900.0),
        view(state, assets, text("view area").into(), |message| message),
    )
}

fn draft_card(id: u8) -> ApprovalCard {
    ApprovalCard {
        id: DecisionId::from_bytes([id; 16]),
        title: format!("Allow draft projects to {DESCRIPTION}"),
        rows: vec![ApprovalRow {
            description: "permission hidden_entries".to_owned(),
            verb: Some("Allow".to_owned()),
            subject: Some("hidden_entries".to_owned()),
            ..Default::default()
        }],
        decision: None,
        outcomes: Vec::new(),
    }
}

fn file_row(verb: &str, subject: &str, size: &str) -> ApprovalRow {
    ApprovalRow {
        description: format!("{} {subject} ({size})", verb.to_lowercase()),
        verb: Some(verb.to_owned()),
        subject: Some(subject.to_owned()),
        detail: Some(size.to_owned()),
        ..Default::default()
    }
}

fn permission_row(granted: bool) -> ApprovalRow {
    ApprovalRow {
        description: if granted {
            format!("allowed: {DESCRIPTION}")
        } else {
            format!("asks to {DESCRIPTION}")
        },
        verb: Some(if granted { "Allowed" } else { "Allow" }.to_owned()),
        subject: Some("hidden_entries".to_owned()),
        ..Default::default()
    }
}

fn save_card(id: u8, permissions: Vec<ApprovalRow>) -> ApprovalCard {
    let mut rows = vec![
        ApprovalRow {
            description: "/plugins/projects".to_owned(),
            verb: Some("Save to".to_owned()),
            subject: Some("/plugins/projects".to_owned()),
            ..Default::default()
        },
        file_row("Add", "init.lua", "812 bytes"),
    ];
    rows.extend(permissions);
    ApprovalCard {
        id: DecisionId::from_bytes([id; 16]),
        title: "Save plugin projects".to_owned(),
        rows,
        decision: None,
        outcomes: Vec::new(),
    }
}

#[test]
fn the_draft_card_asks_with_approve_and_deny_and_only_those() {
    let assets = Assets::load().expect("assets");
    let mut state = panel();
    reduce(&mut state, PanelMessage::TurnApproval(draft_card(1)));
    let mut ui = simulator(&state, &assets);

    assert!(
        ui.find(format!("Allow draft projects to {DESCRIPTION}").as_str())
            .is_ok(),
        "the title names the plugin and the Permission"
    );
    assert!(ui.find("Approve").is_ok());
    assert!(ui.find("Deny").is_ok());
    assert!(ui.find("Approve for this session").is_err());
    assert!(ui.find("Always for this folder").is_err());
    // The row would only repeat the title.
    assert!(ui.find("permission hidden_entries").is_err());
}

#[test]
fn approve_and_deny_on_the_draft_card_emit_their_decisions() {
    for decision in [ApprovalDecision::Approve, ApprovalDecision::Deny] {
        let mut state = panel();
        reduce(&mut state, PanelMessage::TurnApproval(draft_card(1)));
        let effects = reduce(
            &mut state,
            PanelMessage::CardDecision {
                id: DecisionId::from_bytes([1; 16]),
                decision,
            },
        );
        assert!(
            effects.contains(&PanelEffect::CardDecision {
                id: DecisionId::from_bytes([1; 16]),
                decision,
            }),
            "{decision:?}: {effects:?}"
        );
        let answered =
            state
                .assistant
                .chat
                .conversation
                .timeline
                .iter()
                .find_map(|item| match item {
                    TimelineItem::Approval(card) => Some(card.decision),
                    _ => None,
                });
        assert_eq!(answered, Some(Some(decision)));
    }
}

#[test]
fn clicking_the_draft_card_buttons_sends_the_decision() {
    let assets = Assets::load().expect("assets");
    let mut state = panel();
    reduce(&mut state, PanelMessage::TurnApproval(draft_card(2)));
    for (label, decision) in [
        ("Approve", ApprovalDecision::Approve),
        ("Deny", ApprovalDecision::Deny),
    ] {
        let mut ui = simulator(&state, &assets);
        ui.click(label).expect("the answer is drawn");
        let produced: Vec<FrameMessage> = ui.into_messages().collect();
        assert!(
            produced.contains(&FrameMessage::Assistant(PanelMessage::CardDecision {
                id: DecisionId::from_bytes([2; 16]),
                decision,
            })),
            "{label}: {produced:?}"
        );
    }
}

#[test]
fn a_waiting_draft_card_does_not_stop_the_composer() {
    let mut state = panel();
    reduce(&mut state, PanelMessage::TurnApproval(draft_card(1)));
    reduce(
        &mut state,
        PanelMessage::ComposerChanged("keep going".to_owned()),
    );
    assert!(state.assistant.can_send(), "the card does not block a Turn");
}

#[test]
fn a_save_card_lists_what_the_plugin_asks_for_and_what_is_allowed() {
    let assets = Assets::load().expect("assets");
    let mut state = panel();
    reduce(
        &mut state,
        PanelMessage::TurnApproval(save_card(3, vec![permission_row(false)])),
    );
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("This plugin asks to:").is_ok());
    assert!(
        ui.find(format!("\u{2022} {DESCRIPTION}").as_str()).is_ok(),
        "the pending line"
    );
    assert!(ui.find("init.lua").is_ok(), "the files stay listed");
    assert!(ui.find("Approve").is_ok());
    assert!(ui.find("Deny").is_ok());
    assert!(ui.find("Approve for this session").is_err());

    let mut granted = panel();
    reduce(
        &mut granted,
        PanelMessage::TurnApproval(save_card(4, vec![permission_row(true)])),
    );
    let mut ui = simulator(&granted, &assets);
    assert!(
        ui.find(format!("Allowed: {DESCRIPTION}").as_str()).is_ok(),
        "the granted line"
    );
    assert!(
        ui.find("This plugin asks to:").is_err(),
        "nothing is pending"
    );
}

#[test]
fn a_save_card_without_permissions_has_no_section() {
    let assets = Assets::load().expect("assets");
    let mut state = panel();
    reduce(&mut state, PanelMessage::TurnApproval(save_card(5, vec![])));
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("This plugin asks to:").is_err());
    assert!(ui.find("init.lua").is_ok());
}

#[test]
fn an_answered_save_card_still_shows_its_permission_section() {
    let assets = Assets::load().expect("assets");
    let mut state = panel();
    reduce(
        &mut state,
        PanelMessage::TurnApproval(save_card(6, vec![permission_row(false)])),
    );
    reduce(
        &mut state,
        PanelMessage::CardDecision {
            id: DecisionId::from_bytes([6; 16]),
            decision: ApprovalDecision::Approve,
        },
    );
    reduce(
        &mut state,
        PanelMessage::CardPartToggled {
            id: DecisionId::from_bytes([6; 16]),
            part: view_host::frame::assistant::state::CardPart::Proposal,
        },
    );
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("This plugin asks to:").is_ok());
}
