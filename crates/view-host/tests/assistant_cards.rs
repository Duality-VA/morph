//! Approval_Card tests (Requirements 17.3, 17.8, 18.4, 21.1, 19.3).
//!
//! Task 16.3: each decision button, a stale and a replayed `DecisionId`, the
//! decided state, per-operation outcomes, the grant audit card and `Revoke`.

use view_host::frame::assistant::{
    KeyOutcome, PanelEffect, PanelFocus, PanelMessage, PanelScreen, PanelState,
};
use view_host::frame::keymap::{KeyChord, KeyName, Mods};
use view_host::frame::state::{DisplaySettings, FrameState};
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, ApprovalRow, Capability, DecisionId, TimelineItem,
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
fn a_plugin_install_offers_only_approve_and_deny() {
    let mut install = card(1);
    install.title = "Install plugin photo-tags".to_owned();
    assert_eq!(
        install.options(),
        vec![ApprovalDecision::Approve, ApprovalDecision::Deny]
    );
    assert_eq!(card(1).options().len(), 4);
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
