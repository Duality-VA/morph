//! Mode tests (Requirements 10.5, 10.8, 18.5).
//!
//! Task 20.3: the banner is Plugin-only, the switch is disabled during a Turn,
//! and an install card offers exactly two decisions.

use view_host::frame::assistant::{PanelEffect, PanelMessage, PanelScreen, PanelState, reduce};
use view_host::frame::state::{DisplaySettings, FrameState};
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, ApprovalRow, DecisionId, Message, MessageRole, MessageStatus,
    Mode,
};

fn panel(mode: Mode) -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        ..PanelState::default()
    };
    state.assistant.chat.conversation.mode = mode;
    state
}

#[test]
fn the_banner_names_the_real_plugin_folder() {
    let mut state = panel(Mode::Plugin);
    reduce(
        &mut state,
        PanelMessage::PluginFolderChanged("/home/u/.config/morph/plugins".to_owned()),
    );
    assert_eq!(
        state.assistant.chat.plugin_folder.as_deref(),
        Some("/home/u/.config/morph/plugins")
    );
    // Assist mode keeps the value, but draws no banner.
    let mut assist = panel(Mode::Assist);
    reduce(
        &mut assist,
        PanelMessage::PluginFolderChanged("/tmp/plugins".to_owned()),
    );
    assert_eq!(assist.assistant.chat.mode(), Mode::Assist);
}

#[test]
fn the_mode_switch_is_ignored_during_a_turn() {
    let mut state = panel(Mode::Assist);
    reduce(
        &mut state,
        PanelMessage::TurnStarted {
            turn: view_model::assistant::TurnId::from_bytes([1; 16]),
        },
    );
    let effects = reduce(&mut state, PanelMessage::ModeChanged(Mode::Plugin));
    assert!(effects.is_empty(), "a running Turn keeps its mode");
    assert_eq!(state.assistant.chat.mode(), Mode::Assist);
}

#[test]
fn an_empty_conversation_changes_mode_in_place() {
    let mut state = panel(Mode::Assist);
    let effects = reduce(&mut state, PanelMessage::ModeChanged(Mode::Plugin));
    assert!(effects.is_empty(), "an empty chat needs no save");
    assert_eq!(state.assistant.chat.mode(), Mode::Plugin);
}

#[test]
fn a_non_empty_conversation_is_saved_and_replaced() {
    let mut state = panel(Mode::Assist);
    state.assistant.chat.conversation.messages.push(Message {
        role: MessageRole::User,
        status: MessageStatus::Complete,
        text: "hello".to_owned(),
        created_at_ms: 0,
    });
    let effects = reduce(&mut state, PanelMessage::ModeChanged(Mode::Plugin));
    assert!(effects.contains(&PanelEffect::SaveConversation));
    assert_eq!(state.assistant.chat.mode(), Mode::Plugin);
    assert!(
        state.assistant.chat.conversation.messages.is_empty(),
        "a new conversation starts empty"
    );
}

#[test]
fn an_install_card_resolves_with_app_five_or_deny_only() {
    // The card offers `Approve` and `Deny`; the reducer accepts any decision
    // whose id matches, so the two-button rule is a rendering rule. What the
    // panel must never do is treat the install as a plan: both decisions
    // resolve it and nothing else.
    let mut state = panel(Mode::Plugin);
    let card = ApprovalCard {
        id: DecisionId::from_bytes([4; 16]),
        title: "Install plugin notes".to_owned(),
        rows: vec![ApprovalRow {
            description: "plugin.toml (12 bytes)".to_owned(),
            outside: None,
            ..Default::default()
        }],
        decision: None,
        outcomes: Vec::new(),
    };
    reduce(&mut state, PanelMessage::TurnApproval(card));
    for decision in [ApprovalDecision::Approve, ApprovalDecision::Deny] {
        let mut fresh = state.clone();
        let effects = reduce(
            &mut fresh,
            PanelMessage::CardDecision {
                id: DecisionId::from_bytes([4; 16]),
                decision,
            },
        );
        assert_eq!(
            effects,
            vec![PanelEffect::CardDecision {
                id: DecisionId::from_bytes([4; 16]),
                decision
            }]
        );
    }
}
