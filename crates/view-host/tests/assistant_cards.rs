//! Approval_Card tests (Requirements 17.3, 17.8, 18.4, 21.1, 19.3).
//!
//! Task 16.3: each decision button, a stale and a replayed `DecisionId`, the
//! decided state, per-operation outcomes, the grant audit card and `Revoke`.
//! The later tests drive the dock and the transcript through the public
//! reducer and a headless frame, without touching process-local state.

use iced::widget::text;
use iced_test::core::{Settings, Size};
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::assistant::state::CardPart;
use view_host::frame::assistant::{
    KeyOutcome, PanelEffect, PanelFocus, PanelMessage, PanelScreen, PanelState,
};
use view_host::frame::keymap::{KeyChord, KeyName, Mods};
use view_host::frame::message::FrameMessage;
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::frame::view;
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, ApprovalRow, Capability, Connection, ConnectionId, DecisionId,
    Provider, TimelineItem,
};

fn panel() -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        ..PanelState::default()
    };
    state
}

fn card(id: u8) -> ApprovalCard {
    ApprovalCard {
        id: DecisionId::from_bytes([id; 16]),
        title: "Approve this plan (1 operations)".to_owned(),
        rows: vec![ApprovalRow {
            description: "Move old.log to the Trash".to_owned(),
            outside: None,
            ..Default::default()
        }],
        decision: None,
        outcomes: Vec::new(),
    }
}

fn timeline_card(state: &FrameState) -> &ApprovalCard {
    state
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::Approval(card) => Some(card),
            _ => None,
        })
        .expect("an approval card")
}

/// The footer of the dock: drawn only when a card waits above the composer.
const DOCK_HINT: &str = "↑↓ choose  ·  Enter confirm  ·  1–4 pick";

fn connected_panel() -> FrameState {
    let mut state = panel();
    view_host::frame::assistant::reduce(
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
        Size::new(1200.0, 760.0),
        view(state, assets, text("view area").into(), |message| message),
    )
}

fn dock_visible(state: &FrameState, assets: &Assets) -> bool {
    simulator(state, assets).find(DOCK_HINT).is_ok()
}

#[test]
fn each_decision_button_resolves_the_card() {
    for decision in [
        ApprovalDecision::Approve,
        ApprovalDecision::ApproveForSession,
        ApprovalDecision::ApproveForFolder,
        ApprovalDecision::Deny,
    ] {
        let mut state = panel();
        view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
        let effects = view_host::frame::assistant::reduce(
            &mut state,
            PanelMessage::CardDecision {
                id: DecisionId::from_bytes([1; 16]),
                decision,
            },
        );
        assert_eq!(
            effects,
            vec![PanelEffect::CardDecision {
                id: DecisionId::from_bytes([1; 16]),
                decision
            }],
            "{decision:?}"
        );
        assert_eq!(timeline_card(&state).decision, Some(decision));
    }
}

#[test]
fn a_stale_decision_does_nothing() {
    let mut state = panel();
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    let effects = view_host::frame::assistant::reduce(
        &mut state,
        PanelMessage::CardDecision {
            id: DecisionId::from_bytes([9; 16]),
            decision: ApprovalDecision::Approve,
        },
    );
    assert!(effects.is_empty(), "a stale id must not resolve a card");
    assert!(timeline_card(&state).is_open());
}

#[test]
fn a_replayed_decision_does_nothing() {
    let mut state = panel();
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    let first = view_host::frame::assistant::reduce(
        &mut state,
        PanelMessage::CardDecision {
            id: DecisionId::from_bytes([1; 16]),
            decision: ApprovalDecision::Deny,
        },
    );
    assert_eq!(first.len(), 1);
    let second = view_host::frame::assistant::reduce(
        &mut state,
        PanelMessage::CardDecision {
            id: DecisionId::from_bytes([1; 16]),
            decision: ApprovalDecision::Approve,
        },
    );
    assert!(second.is_empty(), "a replayed decision must do nothing");
    assert_eq!(timeline_card(&state).decision, Some(ApprovalDecision::Deny));
}

#[test]
fn an_outcome_update_replaces_the_card_with_the_same_id() {
    let mut state = panel();
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    let mut decided = card(1);
    decided.decision = Some(ApprovalDecision::Approve);
    decided.outcomes = vec!["ok: Moved to the Trash".to_owned()];
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(decided));

    let count = state
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .filter(|item| matches!(item, TimelineItem::Approval(_)))
        .count();
    assert_eq!(count, 1, "the update must not add a second card");
    let card = timeline_card(&state);
    assert_eq!(card.decision, Some(ApprovalDecision::Approve));
    assert_eq!(card.outcomes, vec!["ok: Moved to the Trash".to_owned()]);
}

#[test]
fn a_grant_audit_card_arrives_already_decided() {
    let mut state = panel();
    let mut audit = card(2);
    audit.title = "Approved by your grant for /tmp/work".to_owned();
    audit.decision = Some(ApprovalDecision::Approve);
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(audit));
    let card = timeline_card(&state);
    assert!(card.title.starts_with("Approved by your grant"));
    assert!(!card.is_open(), "the audit card offers no button");
}

#[test]
fn revoke_emits_the_revoke_effect() {
    let mut state = panel();
    let effects = view_host::frame::assistant::reduce(
        &mut state,
        PanelMessage::RevokeGrant {
            capability: Capability::ModifyFiles,
            folder: "/tmp/work".to_owned(),
        },
    );
    assert_eq!(
        effects,
        vec![PanelEffect::RevokeGrant {
            capability: Capability::ModifyFiles,
            folder: "/tmp/work".to_owned()
        }]
    );
}

#[test]
fn the_permissions_and_privacy_sections_take_their_rows() {
    use view_host::frame::assistant::{GrantRow, PrivacyRow};
    let mut state = panel();
    view_host::frame::assistant::reduce(
        &mut state,
        PanelMessage::GrantsChanged(vec![GrantRow {
            capability: Capability::ModifyFiles,
            folder: "/tmp/work".to_owned(),
            persisted: true,
        }]),
    );
    view_host::frame::assistant::reduce(
        &mut state,
        PanelMessage::PrivacyChanged {
            records: vec![PrivacyRow {
                line: "/tmp/work/a.txt · 10 bytes".to_owned(),
                bytes: 10,
                path: Some("/tmp/work/a.txt".to_owned()),
                connection: "Work".to_owned(),
                conversation: "Notes".to_owned(),
            }],
            total_bytes: 10,
        },
    );
    assert_eq!(state.assistant.settings.grants.len(), 1);
    assert_eq!(state.assistant.settings.privacy.len(), 1);
    assert_eq!(state.assistant.settings.privacy_total, 10);
}

fn press(key: KeyName) -> KeyChord {
    KeyChord {
        key,
        mods: Mods::default(),
    }
}

fn handled(outcome: KeyOutcome) -> Vec<PanelEffect> {
    match outcome {
        KeyOutcome::Handled(effects) => effects,
        KeyOutcome::Pass => panic!("the key should have been handled by the card"),
    }
}

fn id1() -> DecisionId {
    DecisionId::from_bytes([1; 16])
}

#[test]
fn a_card_takes_the_keyboard_only_from_someone_already_in_the_panel() {
    let mut in_view = panel();
    in_view.assistant.focus = PanelFocus::Outside;
    view_host::frame::assistant::reduce(&mut in_view, PanelMessage::TurnApproval(card(1)));
    assert_eq!(in_view.assistant.focus, PanelFocus::Outside);

    let mut typing = panel();
    typing.assistant.focus = PanelFocus::Composer;
    view_host::frame::assistant::reduce(&mut typing, PanelMessage::TurnApproval(card(1)));
    assert_eq!(typing.assistant.focus, PanelFocus::Card(id1()));
}

#[test]
fn arrows_move_the_highlight_and_enter_takes_it() {
    let mut state = panel();
    state.assistant.focus = PanelFocus::Composer;
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));

    // Down once is the second answer; Enter takes it.
    handled(view_host::frame::assistant::key(
        &mut state,
        press(KeyName::ArrowDown),
        false,
        false,
    ));
    assert_eq!(state.assistant.card_cursor, 1);
    let effects = handled(view_host::frame::assistant::key(
        &mut state,
        press(KeyName::Enter),
        false,
        false,
    ));
    assert!(effects.contains(&PanelEffect::CardDecision {
        id: id1(),
        decision: ApprovalDecision::ApproveForSession,
    }));
    assert_eq!(
        timeline_card(&state).decision,
        Some(ApprovalDecision::ApproveForSession)
    );
    // The answer given, the composer has the keyboard back.
    assert_eq!(state.assistant.focus, PanelFocus::Composer);
}

#[test]
fn the_highlight_wraps_in_both_directions() {
    let mut state = panel();
    state.assistant.focus = PanelFocus::Composer;
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    handled(view_host::frame::assistant::key(
        &mut state,
        press(KeyName::ArrowUp),
        false,
        false,
    ));
    assert_eq!(
        state.assistant.card_cursor, 3,
        "up from the first is the last"
    );
    handled(view_host::frame::assistant::key(
        &mut state,
        press(KeyName::ArrowDown),
        false,
        false,
    ));
    assert_eq!(state.assistant.card_cursor, 0);
}

#[test]
fn a_digit_takes_that_answer_and_the_last_is_deny() {
    let mut state = panel();
    state.assistant.focus = PanelFocus::Composer;
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    let effects = handled(view_host::frame::assistant::key(
        &mut state,
        press(KeyName::Char('4')),
        false,
        false,
    ));
    assert!(effects.contains(&PanelEffect::CardDecision {
        id: id1(),
        decision: ApprovalDecision::Deny,
    }));
}

#[test]
fn enter_is_not_taken_while_the_focus_is_elsewhere() {
    let mut state = panel();
    state.assistant.focus = PanelFocus::Outside;
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    let outcome = view_host::frame::assistant::key(&mut state, press(KeyName::Enter), false, false);
    assert!(matches!(outcome, KeyOutcome::Pass));
    assert!(timeline_card(&state).is_open(), "nothing was approved");
}

#[test]
fn a_held_enter_does_not_answer_twice() {
    let mut state = panel();
    state.assistant.focus = PanelFocus::Composer;
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    let outcome = view_host::frame::assistant::key(&mut state, press(KeyName::Enter), true, false);
    assert!(matches!(outcome, KeyOutcome::Pass));
    assert!(timeline_card(&state).is_open());
}

#[test]
fn save_delete_and_discard_cards_offer_only_approve_and_deny() {
    for title in [
        "Save plugin photo-tags",
        "Delete plugin photo-tags",
        "Discard draft photo-tags",
    ] {
        let mut project = card(1);
        project.title = title.to_owned();
        assert_eq!(
            project.options(),
            vec![ApprovalDecision::Approve, ApprovalDecision::Deny],
            "{title}"
        );
    }
    assert_eq!(card(1).options().len(), 4);
}

fn file_row(verb: &str, subject: &str, detail: Option<&str>) -> ApprovalRow {
    ApprovalRow {
        description: format!("{verb} {subject}"),
        verb: Some(verb.to_owned()),
        subject: Some(subject.to_owned()),
        detail: detail.map(str::to_owned),
        ..Default::default()
    }
}

#[test]
fn a_save_card_lists_the_folder_and_each_file_with_its_size() {
    let assets = Assets::load().expect("assets");
    let mut save = card(1);
    save.title = "Save plugin photo-tags".to_owned();
    save.rows = vec![
        file_row("Save to", "/home/ana/plugins/photo-tags", None),
        file_row("Add", "views/grid.lua", Some("812 bytes")),
        file_row("Change", "init.lua", Some("1204 bytes")),
        file_row("Remove", "views/old.lua", None),
    ];
    let mut state = connected_panel();
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(save));

    let mut ui = simulator(&state, &assets);
    for text in [
        "/home/ana/plugins/photo-tags",
        "views/grid.lua",
        "812 bytes",
        "init.lua",
        "1204 bytes",
        "views/old.lua",
    ] {
        assert!(ui.find(text).is_ok(), "{text} in the Save card");
    }
    for label in ["Approve", "Deny"] {
        assert!(ui.find(label).is_ok(), "{label} on the Save card");
    }
    assert!(ui.find("Approve for this session").is_err());
}

#[test]
fn a_delete_card_names_the_folder_and_offers_two_answers() {
    let assets = Assets::load().expect("assets");
    let mut delete = card(1);
    delete.title = "Delete plugin photo-tags".to_owned();
    delete.rows = vec![file_row("Trash", "/home/ana/plugins/photo-tags", None)];
    let mut state = connected_panel();
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(delete));

    let mut ui = simulator(&state, &assets);
    assert!(ui.find("/home/ana/plugins/photo-tags").is_ok());
    assert!(ui.find("Approve").is_ok());
    assert!(ui.find("Deny").is_ok());
    assert!(ui.find("Always for this folder").is_err());
}

#[test]
fn verb_counts_keep_the_order_the_verbs_first_appear() {
    let mut plan = card(1);
    let row = |verb: &str| ApprovalRow {
        description: verb.to_owned(),
        verb: Some(verb.to_owned()),
        ..Default::default()
    };
    plan.rows = vec![
        row("Create folder"),
        row("Move"),
        row("Move"),
        row("Create folder"),
    ];
    assert_eq!(
        plan.verb_counts(),
        vec![("Create folder".to_owned(), 2), ("Move".to_owned(), 2)]
    );
}

#[test]
fn the_dock_is_shown_only_for_an_open_card_on_the_chat_screen() {
    let assets = Assets::load().expect("assets");
    let mut state = connected_panel();
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    assert!(state.assistant.open_card().is_some());
    assert!(dock_visible(&state, &assets), "a waiting card must dock");

    view_host::frame::assistant::reduce(
        &mut state,
        PanelMessage::CardDecision {
            id: id1(),
            decision: ApprovalDecision::Approve,
        },
    );
    assert!(state.assistant.open_card().is_none());
    assert!(
        !dock_visible(&state, &assets),
        "a decided card leaves the dock"
    );

    let mut history = connected_panel();
    view_host::frame::assistant::reduce(&mut history, PanelMessage::TurnApproval(card(1)));
    view_host::frame::assistant::reduce(&mut history, PanelMessage::OpenHistory);
    assert_eq!(history.assistant.screen, PanelScreen::History);
    assert!(!dock_visible(&history, &assets), "History has no dock");
    view_host::frame::assistant::reduce(&mut history, PanelMessage::Escape);
    assert!(dock_visible(&history, &assets), "Chat brings the dock back");

    let mut closed = connected_panel();
    view_host::frame::assistant::reduce(&mut closed, PanelMessage::TurnApproval(card(1)));
    view_host::frame::assistant::reduce(&mut closed, PanelMessage::Toggle);
    assert!(!closed.assistant.open);
    assert!(
        !dock_visible(&closed, &assets),
        "a closed panel has no dock"
    );
}

#[test]
fn a_plan_dock_offers_four_answers_and_a_save_dock_two() {
    let assets = Assets::load().expect("assets");
    let mut state = connected_panel();
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    assert_eq!(timeline_card(&state).options().len(), 4);
    let mut ui = simulator(&state, &assets);
    for label in [
        "Approve",
        "Approve for this session",
        "Always for this folder",
        "Deny",
    ] {
        assert!(ui.find(label).is_ok(), "{label} in the plan dock");
    }

    let mut install = card(1);
    install.title = "Save plugin photo-tags".to_owned();
    let mut installed = connected_panel();
    view_host::frame::assistant::reduce(&mut installed, PanelMessage::TurnApproval(install));
    assert_eq!(
        timeline_card(&installed).options(),
        vec![ApprovalDecision::Approve, ApprovalDecision::Deny]
    );
    let mut ui = simulator(&installed, &assets);
    for label in ["Approve", "Deny"] {
        assert!(ui.find(label).is_ok(), "{label} in the save dock");
    }
    for label in ["Approve for this session", "Always for this folder"] {
        assert!(ui.find(label).is_err(), "{label} has no meaning for a save");
    }
}

#[test]
fn a_pending_card_puts_only_its_waiting_note_in_the_transcript() {
    let assets = Assets::load().expect("assets");
    let mut state = connected_panel();
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    assert!(timeline_card(&state).is_open());

    let note = format!("{} · waiting for your answer below", card(1).title);
    let mut ui = simulator(&state, &assets);
    assert!(ui.find(note.as_str()).is_ok(), "the waiting note");
    assert!(
        ui.find("✓ 0 succeeded").is_err(),
        "a waiting card has no result part"
    );
    assert!(
        ui.find("✗ 0 failed").is_err(),
        "a waiting card has no result part"
    );
}

#[test]
fn an_answered_card_counts_done_failed_and_not_run() {
    let assets = Assets::load().expect("assets");
    let mut state = connected_panel();
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    let mut decided = card(1);
    decided.decision = Some(ApprovalDecision::Approve);
    decided.outcomes = vec![
        "ok: Moved a.jpg".to_owned(),
        "failed: no space".to_owned(),
        "not run".to_owned(),
        "ok: Moved b.jpg".to_owned(),
    ];
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(decided));

    let card = timeline_card(&state);
    assert_eq!(card.decision, Some(ApprovalDecision::Approve));
    assert_eq!(card.outcomes.len(), 4);
    let mut ui = simulator(&state, &assets);
    for label in ["✓ 2 succeeded", "✗ 1 failed", "1 not run"] {
        assert!(ui.find(label).is_ok(), "{label} in the result part");
    }
    assert!(ui.find(DOCK_HINT).is_err(), "the card is no longer waiting");
}

#[test]
fn card_part_toggled_opens_and_closes_each_part_for_its_card() {
    let mut state = panel();
    view_host::frame::assistant::reduce(&mut state, PanelMessage::TurnApproval(card(1)));
    view_host::frame::assistant::reduce(
        &mut state,
        PanelMessage::CardDecision {
            id: id1(),
            decision: ApprovalDecision::Approve,
        },
    );

    for part in [CardPart::Proposal, CardPart::Result] {
        assert!(!state.assistant.card_part_open(id1(), part));
        let effects = view_host::frame::assistant::reduce(
            &mut state,
            PanelMessage::CardPartToggled { id: id1(), part },
        );
        assert!(effects.is_empty());
        assert!(state.assistant.card_part_open(id1(), part));
        assert!(
            !state
                .assistant
                .card_part_open(DecisionId::from_bytes([9; 16]), part),
            "a toggle belongs to one card"
        );

        let effects = view_host::frame::assistant::reduce(
            &mut state,
            PanelMessage::CardPartToggled { id: id1(), part },
        );
        assert!(effects.is_empty());
        assert!(!state.assistant.card_part_open(id1(), part));
    }
    assert!(state.assistant.opened_card_parts.is_empty());
}
