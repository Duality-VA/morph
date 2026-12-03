//! What the transcript shows while the assistant works and after it is done.
//!
//! The status line never goes blank, steps appear in the order they ran, New
//! chat works from every screen, and the transcript follows new content only
//! while the reader has not scrolled away.

use std::time::Instant;

use view_host::frame::assistant::{PanelEffect, PanelMessage, PanelScreen, PanelState, TurnEnd};
use view_host::frame::message::FrameMessage;
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::{Effect, reduce as reduce_frame};
use view_model::assistant::{
    Connection, ConnectionId, MessageRole, Provider, Step, StepId, StepOutcome, TimelineItem,
    TurnId,
};

fn connection() -> Connection {
    Connection {
        id: ConnectionId::from_bytes([1; 16]),
        label: "Work".to_owned(),
        provider: Provider::OpenCodeGo,
        base_url: String::new(),
        model_id: "deepseek-v4.1-flash".to_owned(),
    }
}

fn chat() -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        ..PanelState::default()
    };
    state
        .assistant
        .chat
        .set_connections(vec![connection()], Some(connection().id));
    state
}

fn reduce(state: &mut FrameState, message: PanelMessage) -> Vec<PanelEffect> {
    view_host::frame::assistant::reduce(state, message)
}

fn step(id: u8, tool: &str, label: &str) -> Step {
    Step {
        id: StepId::from_bytes([id; 16]),
        tool: tool.to_owned(),
        label: label.to_owned(),
        input: String::new(),
        outcome: StepOutcome::Running,
        reasoning: String::new(),
        duration_ms: 0,
    }
}

fn finish(state: &mut FrameState, id: u8) {
    reduce(
        state,
        PanelMessage::TurnStepFinished {
            id: StepId::from_bytes([id; 16]),
            outcome: StepOutcome::Succeeded {
                output: "ok".to_owned(),
            },
            duration_ms: 3,
        },
    );
}

fn start(state: &mut FrameState) {
    reduce(
        state,
        PanelMessage::ComposerChanged("make a plugin".to_owned()),
    );
    reduce(state, PanelMessage::SendPressed);
    reduce(
        state,
        PanelMessage::TurnStarted {
            turn: TurnId::from_bytes([9; 16]),
        },
    );
}

#[test]
fn the_status_line_names_the_last_action_until_the_next_one_replaces_it() {
    let mut state = chat();
    start(&mut state);
    assert_eq!(
        state.assistant.chat.status.as_deref(),
        Some("Thinking\u{2026}")
    );

    reduce(
        &mut state,
        PanelMessage::TurnStepStarted(step(1, "list_folder", "Listing folder")),
    );
    assert_eq!(
        state.assistant.chat.status.as_deref(),
        Some("Listing folder\u{2026}")
    );

    // A step that ends, and a "no label" update from the Shell, change nothing:
    // the line must not flash and then go blank.
    finish(&mut state, 1);
    reduce(&mut state, PanelMessage::TurnStatus(None));
    assert_eq!(
        state.assistant.chat.status.as_deref(),
        Some("Listing folder\u{2026}")
    );

    reduce(
        &mut state,
        PanelMessage::TurnStepStarted(step(2, "read_file", "Reading api.txt")),
    );
    assert_eq!(
        state.assistant.chat.status.as_deref(),
        Some("Reading api.txt\u{2026}")
    );

    reduce(&mut state, PanelMessage::TurnText("Here".to_owned()));
    assert_eq!(
        state.assistant.chat.status.as_deref(),
        Some("Writing\u{2026}")
    );

    reduce(
        &mut state,
        PanelMessage::TurnEnded {
            end: TurnEnd::Complete,
            duration_ms: 1_000,
        },
    );
    assert_eq!(
        state.assistant.chat.status, None,
        "an idle chat shows no indicator"
    );
}

#[test]
fn steps_stay_where_they_ran_between_the_text_around_them() {
    let mut state = chat();
    start(&mut state);
    reduce(
        &mut state,
        PanelMessage::TurnText("I'll look first.".to_owned()),
    );
    reduce(
        &mut state,
        PanelMessage::TurnStepStarted(step(1, "list_folder", "Listing folder")),
    );
    finish(&mut state, 1);
    reduce(
        &mut state,
        PanelMessage::TurnStepStarted(step(2, "read_file", "Reading api.txt")),
    );
    finish(&mut state, 2);
    reduce(&mut state, PanelMessage::TurnText("Found it.".to_owned()));
    reduce(
        &mut state,
        PanelMessage::TurnEnded {
            end: TurnEnd::Complete,
            duration_ms: 51_000,
        },
    );

    let kinds: Vec<&str> = state
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .map(|item| match item {
            TimelineItem::Message(message) if message.role == MessageRole::User => "user",
            TimelineItem::Message(_) => "assistant",
            TimelineItem::StepSummary(_) => "steps",
            _ => "other",
        })
        .collect();
    assert_eq!(kinds, ["user", "assistant", "steps", "assistant"]);

    // The provider still sees one assistant message with both paragraphs.
    let answers: Vec<&str> = state
        .assistant
        .chat
        .conversation
        .messages
        .iter()
        .filter(|message| message.role == MessageRole::Assistant)
        .map(|message| message.text.as_str())
        .collect();
    assert_eq!(answers, ["I'll look first.\n\nFound it."]);
}

#[test]
fn new_chat_from_history_shows_the_new_chat() {
    let mut state = chat();
    start(&mut state);
    reduce(&mut state, PanelMessage::TurnText("Hello".to_owned()));
    reduce(
        &mut state,
        PanelMessage::TurnEnded {
            end: TurnEnd::Complete,
            duration_ms: 10,
        },
    );

    for screen in [PanelScreen::History, PanelScreen::Settings] {
        state.assistant.screen = screen;
        reduce(&mut state, PanelMessage::NewChat);
        assert_eq!(state.assistant.screen, PanelScreen::Chat, "{screen:?}");
        assert!(state.assistant.chat.conversation.messages.is_empty());
        // Put a message back so the next round has something to clear.
        reduce(
            &mut state,
            PanelMessage::ComposerChanged("again".to_owned()),
        );
        reduce(&mut state, PanelMessage::SendPressed);
    }
}

#[test]
fn the_transcript_follows_new_text_only_until_the_reader_scrolls_up() {
    let mut state = chat();
    start(&mut state);
    let snap = vec![PanelEffect::Widget(Effect::SnapTranscript)];
    assert_eq!(
        reduce(&mut state, PanelMessage::TurnText("a".to_owned())),
        snap
    );

    // At the bottom of 2000 px of content, then the reader drags up.
    reduce(
        &mut state,
        PanelMessage::TranscriptScrolled {
            offset: 1_500,
            max: 1_500,
        },
    );
    assert!(state.assistant.chat.autoscroll);
    reduce(
        &mut state,
        PanelMessage::TranscriptScrolled {
            offset: 900,
            max: 1_500,
        },
    );
    assert!(!state.assistant.chat.autoscroll);
    assert!(reduce(&mut state, PanelMessage::TurnText("b".to_owned())).is_empty());
    assert!(
        state.assistant.chat.new_messages,
        "a hint offers the way back"
    );

    // Content that grows under a still reader is not a scroll.
    reduce(
        &mut state,
        PanelMessage::TranscriptScrolled {
            offset: 900,
            max: 2_400,
        },
    );
    assert!(!state.assistant.chat.autoscroll);

    // Back at the bottom resumes following and clears the hint.
    reduce(
        &mut state,
        PanelMessage::TranscriptScrolled {
            offset: 2_390,
            max: 2_400,
        },
    );
    assert!(state.assistant.chat.autoscroll);
    assert!(!state.assistant.chat.new_messages);
}

#[test]
fn the_indicator_animates_only_while_a_turn_runs() {
    let mut state = chat();
    reduce_frame(&mut state, FrameMessage::Tick(Instant::now()));
    assert_eq!(
        state.assistant.chat.anim, 0,
        "an idle chat does not animate"
    );

    start(&mut state);
    reduce_frame(&mut state, FrameMessage::Tick(Instant::now()));
    reduce_frame(&mut state, FrameMessage::Tick(Instant::now()));
    assert_eq!(state.assistant.chat.anim, 2);
}

#[test]
fn a_step_the_turn_ended_first_is_not_left_running() {
    let mut state = chat();
    start(&mut state);
    reduce(
        &mut state,
        PanelMessage::TurnStepStarted(step(1, "api_reference", "Reading the API reference")),
    );
    reduce(
        &mut state,
        PanelMessage::TurnEnded {
            end: TurnEnd::Incomplete,
            duration_ms: 1_000,
        },
    );

    let summary = state
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .find_map(|item| match item {
            TimelineItem::StepSummary(summary) => Some(summary),
            _ => None,
        })
        .expect("a step summary");
    assert_eq!(summary.steps[0].outcome, StepOutcome::NotRun);
}

#[test]
fn each_turns_summary_expands_on_its_own() {
    let mut state = chat();
    for turn in 0..2u8 {
        start(&mut state);
        reduce(
            &mut state,
            PanelMessage::TurnStepStarted(step(turn + 1, "find", "Searching")),
        );
        finish(&mut state, turn + 1);
        reduce(&mut state, PanelMessage::TurnText("done".to_owned()));
        reduce(
            &mut state,
            PanelMessage::TurnEnded {
                end: TurnEnd::Complete,
                duration_ms: 2_000,
            },
        );
    }
    let positions: Vec<usize> = state
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .enumerate()
        .filter(|(_, item)| matches!(item, TimelineItem::StepSummary(_)))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(positions.len(), 2);

    reduce(&mut state, PanelMessage::StepSummaryToggled(positions[0]));
    assert!(
        state
            .assistant
            .chat
            .expanded_summaries
            .contains(&positions[0])
    );
    assert!(
        !state
            .assistant
            .chat
            .expanded_summaries
            .contains(&positions[1])
    );
}
