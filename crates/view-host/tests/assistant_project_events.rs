//! Project_Event rows in the Chat timeline (Requirements 16.1, 16.3, 16.5).
//!
//! Task 1.47: an edit row expands to its diff and collapses again, and the
//! rows stay on screen while the Step_Summary beside them is collapsed.

use iced::{Element, Size};
use iced_test::core::Settings;
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::assistant::{
    PanelFocus, PanelMessage, PanelScreen, PanelState, ProjectMessage, reduce,
};
use view_host::frame::message::FrameMessage;
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::frame::view;
use view_model::assistant::{Connection, ConnectionId, Provider, StepSummary, TimelineItem};
use view_model::project::{ProjectEvent, ProjectEventKind};

const DIFF: &str = "--- init.lua\n+++ init.lua\n@@ -1,1 +1,1 @@\n-old_line()\n+new_line()";

fn connection() -> Connection {
    Connection {
        id: ConnectionId::from_bytes([1; 16]),
        label: "Work".to_owned(),
        provider: Provider::OpenAi,
        base_url: String::new(),
        model_id: "alpha-model".to_owned(),
    }
}

fn event(kind: ProjectEventKind, text: &str, diff: Option<&str>) -> TimelineItem {
    TimelineItem::Project(ProjectEvent {
        kind,
        text: text.to_owned(),
        diff: diff.map(str::to_owned),
        at_ms: 0,
    })
}

/// Timeline: 0 = created, 1 = edit with a diff, 2 = step summary.
fn state() -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        focus: PanelFocus::Outside,
        ..PanelState::default()
    };
    let chat = &mut state.assistant.chat;
    chat.set_connections(vec![connection()], Some(connection().id));
    chat.conversation.timeline = vec![
        event(
            ProjectEventKind::Created,
            "Created project items-view",
            None,
        ),
        event(
            ProjectEventKind::Edited,
            "Edited init.lua +1 \u{2212}1",
            Some(DIFF),
        ),
        TimelineItem::StepSummary(StepSummary {
            steps: Vec::new(),
            duration_ms: 1200,
        }),
    ];
    state
}

fn simulator<'a>(state: &'a FrameState, assets: &'a Assets) -> Simulator<'a, FrameMessage> {
    Simulator::with_size(
        Settings::default(),
        Size::new(1200.0, 760.0),
        view(
            state,
            assets,
            Element::new(iced::widget::text("view area")),
            |message| message,
        ),
    )
}

fn press(position: usize) -> PanelMessage {
    PanelMessage::Project(ProjectMessage::EventPressed(position))
}

#[test]
fn an_edit_event_expands_and_collapses() {
    let mut state = state();
    assert!(state.assistant.chat.expanded_events.is_empty());

    reduce(&mut state, press(1));
    assert!(state.assistant.chat.expanded_events.contains(&1));
    reduce(&mut state, press(1));
    assert!(state.assistant.chat.expanded_events.is_empty());
}

#[test]
fn an_event_without_a_diff_does_not_expand() {
    let mut state = state();
    reduce(&mut state, press(0));
    reduce(&mut state, press(7));
    assert!(state.assistant.chat.expanded_events.is_empty());
}

#[test]
fn the_diff_is_drawn_only_while_the_row_is_open() {
    let assets = Assets::load().expect("assets");
    let mut state = state();

    {
        let mut ui = simulator(&state, &assets);
        assert!(ui.find("Edited init.lua +1 \u{2212}1").is_ok());
        assert!(ui.find("+new_line()").is_err());
    }

    reduce(&mut state, press(1));
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("-old_line()").is_ok());
    assert!(ui.find("+new_line()").is_ok());
}

#[test]
fn pressing_the_row_sends_its_position() {
    let assets = Assets::load().expect("assets");
    let state = state();
    let mut ui = simulator(&state, &assets);
    ui.click("Edited init.lua +1 \u{2212}1").expect("the row");
    let produced: Vec<FrameMessage> = ui.into_messages().collect();
    assert!(
        produced
            .iter()
            .any(|message| *message == FrameMessage::Assistant(press(1))),
        "{produced:?}"
    );
}

#[test]
fn events_stay_visible_while_the_step_summary_is_collapsed() {
    let assets = Assets::load().expect("assets");
    let mut state = state();
    reduce(&mut state, PanelMessage::StepSummaryToggled(2));
    reduce(&mut state, PanelMessage::StepSummaryToggled(2));
    assert!(!state.assistant.chat.expanded_summaries.contains(&2));

    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Created project items-view").is_ok());
    assert!(ui.find("Edited init.lua +1 \u{2212}1").is_ok());
}

#[test]
fn the_plugin_mode_empty_state_says_it_edits_a_draft_and_asks_before_saving() {
    let assets = Assets::load().expect("assets");
    let mut state = state();
    state.assistant.chat.conversation.timeline.clear();
    reduce(
        &mut state,
        PanelMessage::ModeChanged(view_model::assistant::Mode::Plugin),
    );
    reduce(
        &mut state,
        PanelMessage::Project(ProjectMessage::ProjectOpened(
            view_model::project::ProjectHeader {
                id: "bills".to_owned(),
                name: "Bills".to_owned(),
                status: view_model::project::ProjectStatus::Draft,
                errors: 0,
                ever_saved: false,
            },
        )),
    );

    let mut ui = simulator(&state, &assets);
    assert!(
        ui.find("The assistant edits a draft plugin and asks before saving it.")
            .is_ok()
    );
    assert!(ui.find("Send diagnostics").is_err());
}
