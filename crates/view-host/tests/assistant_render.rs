//! Full-frame rendering tests for assistant cards and Markdown (Requirement 13).
//!
//! A card with a long plan is rendered through the same `view` used by the
//! window, with a connected chat, so a layout panic in the capped row list
//! would fail here rather than in front of the user.

use iced::{Element, Size};
use iced_test::core::Settings;
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::assistant::state::CardPart;
use view_host::frame::assistant::{PanelFocus, PanelMessage, PanelScreen, PanelState, reduce};
use view_host::frame::message::FrameMessage;
use view_host::frame::state::{
    DisplaySettings, FocusRegion, FrameState, Location, LocationPath, PathStyle, Writability,
};
use view_host::frame::view;
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, ApprovalRow, Connection, ConnectionId, DecisionId, Provider,
    TimelineItem,
};

const WINDOW: (f32, f32) = (1200.0, 760.0);

fn connection() -> Connection {
    Connection {
        id: ConnectionId::from_bytes([1; 16]),
        label: "Work".to_owned(),
        provider: Provider::OpenAi,
        base_url: String::new(),
        model_id: "alpha-model".to_owned(),
    }
}

fn chat() -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.pane.location = Some(Location {
        path: LocationPath {
            style: PathStyle::Unix,
            root: "/".to_owned(),
            segments: vec!["home".to_owned(), "ana".to_owned()],
        },
        writability: Writability::Writable,
    });
    state.focus = FocusRegion::ViewArea;
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        focus: PanelFocus::Outside,
        ..PanelState::default()
    };
    state
        .assistant
        .chat
        .set_connections(vec![connection()], Some(connection().id));
    state
}

fn simulator<'a>(state: &'a FrameState, assets: &'a Assets) -> Simulator<'a, FrameMessage> {
    Simulator::with_size(
        Settings::default(),
        Size::new(WINDOW.0, WINDOW.1),
        view(
            state,
            assets,
            Element::new(iced::widget::text("view area")),
            |message| message,
        ),
    )
}

#[test]
fn a_card_with_two_hundred_rows_renders_without_panic() {
    let assets = Assets::load().expect("assets");
    let id = DecisionId::from_bytes([7; 16]);
    let rows = (0..200)
        .map(|index| ApprovalRow {
            description: format!("Row {index}"),
            ..ApprovalRow::default()
        })
        .collect();
    let mut state = chat();
    state
        .assistant
        .chat
        .conversation
        .timeline
        .push(TimelineItem::Approval(ApprovalCard {
            id,
            title: "Approve two hundred rows".to_owned(),
            rows,
            decision: Some(ApprovalDecision::Approve),
            outcomes: Vec::new(),
        }));
    reduce(
        &mut state,
        PanelMessage::CardPartToggled {
            id,
            part: CardPart::Proposal,
        },
    );

    let mut ui = simulator(&state, &assets);
    let title = ui
        .find("Approve two hundred rows")
        .expect("the answered card is on screen");
    assert!(title.visible_bounds().is_some());
    let first = ui.find("Row 0").expect("the first row is drawn");
    let last = ui.find("Row 199").expect("the last row is drawn");
    assert!(first.bounds().width > 0.0);
    assert!(last.bounds().width > 0.0);

    let produced: Vec<FrameMessage> = ui.into_messages().collect();
    assert!(
        !produced.iter().any(|message| matches!(
            message,
            FrameMessage::Assistant(PanelMessage::LinkPressed(_))
        )),
        "rendering must not navigate: {produced:?}"
    );
}
