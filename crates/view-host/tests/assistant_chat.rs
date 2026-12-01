//! Chat transition tests for the assistant panel (Requirements 9 and 12).
//!
//! Task 11.7 drives the composer, Stop, New chat, the mode switch, the model
//! dropdown, Step expansion, error-card buttons and link messages without a
//! window.

use view_host::frame::assistant::{PanelEffect, PanelMessage, PanelScreen, PanelState, TurnEnd};
use view_host::frame::state::{DisplaySettings, FrameState};
use view_model::assistant::{
    Connection, ConnectionId, ErrorAction, ErrorCard, MessageRole, Mode, Step, StepId, StepOutcome,
    TimelineItem, TurnId,
};

fn connection(label: &str, id: u8) -> Connection {
    Connection {
        id: ConnectionId::from_bytes([id; 16]),
        label: label.to_owned(),
        provider: view_model::assistant::Provider::OpenAi,
        base_url: String::new(),
        model_id: "alpha-model".to_owned(),
    }
}

fn chat(connections: Vec<Connection>, active: Option<u8>) -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        ..PanelState::default()
    };
    let active = active.map(|id| ConnectionId::from_bytes([id; 16]));
    state.assistant.chat.set_connections(connections, active);
    state
}

fn single() -> FrameState {
    chat(vec![connection("Work", 1)], Some(1))
}

fn reduce(state: &mut FrameState, message: PanelMessage) -> Vec<PanelEffect> {
    view_host::frame::assistant::reduce(state, message)
}

fn step(id: u8, label: &str) -> Step {
    Step {
        id: StepId::from_bytes([id; 16]),
        tool: "read_file".to_owned(),
        label: label.to_owned(),
        input: "{\"path\":\"notes.md\"}".to_owned(),
        outcome: StepOutcome::Running,
        reasoning: "because".to_owned(),
        duration_ms: 0,
    }
}

#[test]
fn enter_sends_trimmed_text_and_clears_the_composer() {
    let mut state = single();
    reduce(
        &mut state,
        PanelMessage::ComposerChanged("  summarise this  ".to_owned()),
    );
    let effects = reduce(&mut state, PanelMessage::ComposerSubmitted);

    // Sending starts the Turn and brings the new message into view.
    assert_eq!(
        effects,
        vec![
            PanelEffect::SendTurn {
                text: "summarise this".to_owned()
            },
            PanelEffect::Widget(view_host::Effect::SnapTranscript),
        ]
    );
    assert!(state.assistant.composer.is_empty());
    assert!(state.assistant.chat.running);
    assert_eq!(state.assistant.chat.conversation.messages.len(), 1);
    assert_eq!(
        state.assistant.chat.conversation.messages[0].role,
        MessageRole::User
    );
}

#[test]
fn send_is_disabled_for_blank_text_and_while_a_turn_runs() {
    let mut state = single();
    reduce(
        &mut state,
        PanelMessage::ComposerChanged("   \n ".to_owned()),
    );
    assert!(reduce(&mut state, PanelMessage::SendPressed).is_empty());

    reduce(
        &mut state,
        PanelMessage::ComposerChanged("hello".to_owned()),
    );
    reduce(&mut state, PanelMessage::SendPressed);
    assert!(state.assistant.chat.running);

    reduce(&mut state, PanelMessage::ComposerChanged("next".to_owned()));
    assert!(
        reduce(&mut state, PanelMessage::SendPressed).is_empty(),
        "a running turn ignores Send"
    );
    assert_eq!(state.assistant.composer, "next");
}

#[test]
fn enter_during_a_turn_keeps_the_typed_text() {
    let mut state = single();
    state.assistant.chat.running = true;
    reduce(
        &mut state,
        PanelMessage::ComposerChanged("keep me".to_owned()),
    );
    assert!(reduce(&mut state, PanelMessage::ComposerSubmitted).is_empty());
    assert_eq!(state.assistant.composer, "keep me");
}

#[test]
fn shift_enter_inserts_a_newline() {
    let mut state = single();
    reduce(&mut state, PanelMessage::ComposerChanged("one".to_owned()));
    reduce(&mut state, PanelMessage::ComposerNewline);
    assert_eq!(state.assistant.composer, "one\n");
}

#[test]
fn stop_emits_the_request_only_while_a_turn_runs() {
    let mut state = single();
    assert!(reduce(&mut state, PanelMessage::StopPressed).is_empty());
    state.assistant.chat.running = true;
    assert_eq!(
        reduce(&mut state, PanelMessage::StopPressed),
        vec![PanelEffect::StopTurn]
    );
}

#[test]
fn new_chat_saves_the_old_conversation_and_focuses_the_composer() {
    let mut state = single();
    reduce(&mut state, PanelMessage::ComposerChanged("hi".to_owned()));
    reduce(&mut state, PanelMessage::SendPressed);
    let old = state.assistant.chat.conversation.id;

    let effects = reduce(&mut state, PanelMessage::NewChat);
    assert!(effects.contains(&PanelEffect::SaveConversation));
    assert_ne!(state.assistant.chat.conversation.id, old);
    assert!(state.assistant.chat.conversation.messages.is_empty());
    assert_eq!(
        state.assistant.focus,
        view_host::frame::assistant::PanelFocus::Composer
    );
}

#[test]
fn changing_mode_in_an_empty_conversation_mutates_it() {
    let mut state = single();
    reduce(&mut state, PanelMessage::ModeChanged(Mode::Plugin));
    assert_eq!(state.assistant.chat.mode(), Mode::Plugin);
    assert!(state.assistant.chat.conversation.messages.is_empty());
}

#[test]
fn changing_mode_in_a_non_empty_conversation_starts_a_new_one() {
    let mut state = single();
    reduce(&mut state, PanelMessage::ComposerChanged("hi".to_owned()));
    reduce(&mut state, PanelMessage::SendPressed);
    reduce(
        &mut state,
        PanelMessage::TurnEnded {
            end: TurnEnd::Complete,
            duration_ms: 5,
        },
    );
    let old = state.assistant.chat.conversation.id;

    let effects = reduce(&mut state, PanelMessage::ModeChanged(Mode::Plugin));
    assert!(effects.contains(&PanelEffect::SaveConversation));
    assert_eq!(state.assistant.chat.mode(), Mode::Plugin);
    assert_ne!(state.assistant.chat.conversation.id, old);
    assert!(state.assistant.chat.conversation.messages.is_empty());
}

#[test]
fn the_model_dropdown_changes_the_active_connection_or_opens_setup() {
    let mut state = chat(vec![connection("Work", 1), connection("Home", 2)], Some(1));
    let effects = reduce(
        &mut state,
        PanelMessage::ConnectionChosen(Some(ConnectionId::from_bytes([2; 16]))),
    );
    assert_eq!(
        effects,
        vec![PanelEffect::SetActiveConnection(ConnectionId::from_bytes(
            [2; 16]
        ))]
    );
    assert_eq!(
        state.assistant.chat.active,
        Some(ConnectionId::from_bytes([2; 16]))
    );

    reduce(&mut state, PanelMessage::ConnectionChosen(None));
    assert_eq!(state.assistant.screen, PanelScreen::Setup);
    assert_eq!(
        state.assistant.setup.as_ref().map(|setup| setup.step),
        Some(view_host::frame::assistant::SetupStep::Provider)
    );
}

#[test]
fn a_step_summary_expands_to_steps_and_then_to_details() {
    let mut state = single();
    reduce(&mut state, PanelMessage::ComposerChanged("hi".to_owned()));
    reduce(&mut state, PanelMessage::SendPressed);
    reduce(
        &mut state,
        PanelMessage::TurnStarted {
            turn: TurnId::from_bytes([9; 16]),
        },
    );
    reduce(
        &mut state,
        PanelMessage::TurnStepStarted(step(1, "Reading notes.md")),
    );
    reduce(
        &mut state,
        PanelMessage::TurnStepFinished {
            id: StepId::from_bytes([1; 16]),
            outcome: StepOutcome::Succeeded {
                output: "contents".to_owned(),
            },
            duration_ms: 1_200,
        },
    );
    reduce(&mut state, PanelMessage::TurnText("Done".to_owned()));
    reduce(
        &mut state,
        PanelMessage::TurnEnded {
            end: TurnEnd::Complete,
            duration_ms: 3_200,
        },
    );

    let summary = state
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::StepSummary(summary) => Some(summary.clone()),
            _ => None,
        })
        .expect("a Step_Summary");
    assert_eq!(summary.label(), "\u{25b8} 1 steps \u{b7} 3.2 s");

    // Each Turn's summary opens on its own: a second chat's steps do not
    // follow the first one's toggle.
    let position = state
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .position(|item| matches!(item, TimelineItem::StepSummary(_)))
        .expect("the summary's position");
    assert!(!state.assistant.chat.expanded_summaries.contains(&position));
    reduce(&mut state, PanelMessage::StepSummaryToggled(position));
    assert!(state.assistant.chat.expanded_summaries.contains(&position));
    assert!(
        !state
            .assistant
            .chat
            .expanded_summaries
            .contains(&(position + 1))
    );
    reduce(&mut state, PanelMessage::StepSummaryToggled(position));
    assert!(!state.assistant.chat.expanded_summaries.contains(&position));

    reduce(
        &mut state,
        PanelMessage::StepToggled(StepId::from_bytes([1; 16])),
    );
    assert!(
        state
            .assistant
            .chat
            .expanded_steps
            .contains(&StepId::from_bytes([1; 16]))
    );
}

#[test]
fn an_error_card_offers_its_actions() {
    let mut state = single();
    let card = ErrorCard {
        title: "Authentication failed".to_owned(),
        message: "check the API key".to_owned(),
        actions: vec![ErrorAction::EnterKey, ErrorAction::EditConnection],
    };
    reduce(&mut state, PanelMessage::TurnError(card));
    assert!(matches!(
        state.assistant.chat.conversation.timeline.last(),
        Some(TimelineItem::Error(_))
    ));
    assert_eq!(
        reduce(&mut state, PanelMessage::CardAction(ErrorAction::EnterKey)),
        vec![PanelEffect::CardAction(ErrorAction::EnterKey)]
    );
}

#[test]
fn only_web_schemes_are_openable() {
    assert!(view_host::frame::assistant::is_openable_link(
        "http://example.test"
    ));
    assert!(view_host::frame::assistant::is_openable_link(
        "https://example.test/x"
    ));
    for target in [
        "ftp://example.test",
        "file:///tmp/a",
        "javascript:alert(1)",
        "notes.md",
    ] {
        assert!(!view_host::frame::assistant::is_openable_link(target));
    }
}

#[test]
fn links_emit_opener_requests() {
    let mut state = single();
    for target in ["http://example.test", "https://example.test/a"] {
        assert_eq!(
            reduce(&mut state, PanelMessage::LinkPressed(target.to_owned())),
            vec![PanelEffect::OpenUrl(target.to_owned())]
        );
    }
    assert_eq!(
        reduce(
            &mut state,
            PanelMessage::FileLinkPressed("notes.md".to_owned())
        ),
        vec![PanelEffect::OpenFile("notes.md".to_owned())]
    );
}

#[test]
fn stopped_and_incomplete_messages_keep_their_marks() {
    for (end, mark) in [
        (
            TurnEnd::Stopped,
            view_model::assistant::MessageStatus::Stopped,
        ),
        (
            TurnEnd::Incomplete,
            view_model::assistant::MessageStatus::Incomplete,
        ),
    ] {
        let mut state = single();
        reduce(
            &mut state,
            PanelMessage::TurnStarted {
                turn: TurnId::from_bytes([3; 16]),
            },
        );
        reduce(&mut state, PanelMessage::TurnText("part".to_owned()));
        reduce(
            &mut state,
            PanelMessage::TurnEnded {
                end,
                duration_ms: 10,
            },
        );
        let message = state
            .assistant
            .chat
            .conversation
            .messages
            .iter()
            .find(|message| message.role == MessageRole::Assistant)
            .expect("an assistant message");
        assert_eq!(message.status, mark);
        assert_eq!(message.text, "part");
    }
}

#[test]
fn an_empty_connection_list_shows_the_empty_state() {
    let state = chat(Vec::new(), None);
    assert!(!state.assistant.chat.has_connection());
}

#[test]
fn autoscroll_turns_off_after_the_user_scrolls_up() {
    let mut state = single();
    reduce(&mut state, PanelMessage::TranscriptScrolledUp);
    assert!(!state.assistant.chat.autoscroll);
    reduce(&mut state, PanelMessage::TurnText("new".to_owned()));
    assert!(state.assistant.chat.new_messages);
    reduce(&mut state, PanelMessage::ScrollToBottom);
    assert!(state.assistant.chat.autoscroll);
    assert!(!state.assistant.chat.new_messages);
}
