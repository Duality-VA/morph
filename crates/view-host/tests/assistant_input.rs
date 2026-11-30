//! Pointer and keyboard routing between the view area and the assistant panel.
//!
//! The panel owns the keyboard exactly while the last press landed on it, so a
//! key typed in the composer never reaches the view (Requirement 5.5). Enter in
//! the composer sends (Requirement 9.9). The divider drag survives the frame
//! being rebuilt after each message (Requirement 4.2).

use std::time::Instant;

use iced::advanced::widget::Tree;
use iced::advanced::{Clipboard, Layout, Shell, Widget, layout, mouse, renderer};
use iced::widget::text_editor::{Action, Edit, Motion};
use iced::{Element, Event, Length, Point, Rectangle, Size, Theme, keyboard};
use iced_test::core::Settings;
use iced_test::simulator::{self, Simulator};
use view_host::Assets;
use view_host::frame::assistant::{
    ComposerAction, PanelFocus, PanelMessage, PanelScreen, PanelState, reduce,
};
use view_host::frame::message::FrameMessage;
use view_host::frame::state::{
    DisplaySettings, FocusRegion, FrameState, Location, LocationPath, PathStyle, Writability,
};
use view_host::frame::view;
use view_model::assistant::{Connection, ConnectionId, Provider};

const WINDOW: (f32, f32) = (1200.0, 760.0);

/// A view area that reports every key it receives as a `Tick`.
struct KeyProbe;

impl Widget<FrameMessage, Theme, iced::Renderer> for KeyProbe {
    fn size(&self) -> Size<Length> {
        Size::new(Length::Fill, Length::Fill)
    }

    fn layout(
        &mut self,
        _tree: &mut Tree,
        _renderer: &iced::Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        layout::Node::new(limits.max())
    }

    fn draw(
        &self,
        _tree: &Tree,
        _renderer: &mut iced::Renderer,
        _theme: &Theme,
        _style: &renderer::Style,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _viewport: &Rectangle,
    ) {
    }

    fn update(
        &mut self,
        _tree: &mut Tree,
        event: &Event,
        _layout: Layout<'_>,
        _cursor: mouse::Cursor,
        _renderer: &iced::Renderer,
        _clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, FrameMessage>,
        _viewport: &Rectangle,
    ) {
        if let Event::Keyboard(keyboard::Event::KeyPressed { .. }) = event {
            shell.publish(FrameMessage::Tick(Instant::now()));
        }
    }
}

fn connection() -> Connection {
    Connection {
        id: ConnectionId::from_bytes([1; 16]),
        label: "Work".to_owned(),
        provider: Provider::OpenAi,
        base_url: String::new(),
        model_id: "alpha-model".to_owned(),
    }
}

fn chat(focus: PanelFocus) -> FrameState {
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
        focus,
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
        view(state, assets, Element::new(KeyProbe), |message| message),
    )
}

fn messages(ui: Simulator<'_, FrameMessage>) -> Vec<FrameMessage> {
    ui.into_messages().collect()
}

fn reached_view(messages: &[FrameMessage]) -> bool {
    messages
        .iter()
        .any(|message| matches!(message, FrameMessage::Tick(_)))
}

fn click_at(ui: &mut Simulator<'_, FrameMessage>, point: Point) {
    ui.point_at(point);
    let _ = ui.simulate(simulator::click());
}

#[test]
fn keys_reach_the_view_only_while_the_panel_does_not_hold_focus() {
    let assets = Assets::load().expect("assets load");

    let outside = chat(PanelFocus::Outside);
    let mut ui = simulator(&outside, &assets);
    let _ = ui.tap_key(keyboard::key::Named::Enter);
    assert!(
        reached_view(&messages(ui)),
        "an unfocused panel passes keys on"
    );

    for focus in [PanelFocus::Composer, PanelFocus::Header] {
        let inside = chat(focus);
        let mut ui = simulator(&inside, &assets);
        let _ = ui.tap_key(keyboard::key::Named::Enter);
        let _ = ui.typewrite("hi");
        assert!(
            !reached_view(&messages(ui)),
            "{focus:?}: a focused panel keeps keys from the view"
        );
    }
}

#[test]
fn a_press_on_the_panel_claims_focus_and_a_press_on_the_view_releases_it() {
    let assets = Assets::load().expect("assets load");

    // The docked panel spans x 820..1200 at the default width of 380 px.
    let outside = chat(PanelFocus::Outside);
    let mut ui = simulator(&outside, &assets);
    click_at(&mut ui, Point::new(1000.0, 300.0));
    assert!(
        messages(ui).contains(&FrameMessage::Assistant(PanelMessage::PointerPressed {
            inside: true
        }))
    );

    let inside = chat(PanelFocus::Composer);
    let mut ui = simulator(&inside, &assets);
    click_at(&mut ui, Point::new(400.0, 300.0));
    assert!(
        messages(ui).contains(&FrameMessage::Assistant(PanelMessage::PointerPressed {
            inside: false
        }))
    );

    let mut state = chat(PanelFocus::Composer);
    reduce(&mut state, PanelMessage::PointerPressed { inside: false });
    assert_eq!(state.assistant.focus, PanelFocus::Outside);
    reduce(&mut state, PanelMessage::PointerPressed { inside: true });
    assert!(state.assistant.focus.is_inside());
}

#[test]
fn enter_in_the_composer_sends_and_does_not_reach_the_view() {
    let assets = Assets::load().expect("assets load");
    let state = chat(PanelFocus::Composer);
    let mut ui = simulator(&state, &assets);

    ui.click(iced::widget::Id::new("morph.assistant.composer"))
        .expect("the composer is on screen");
    let _ = ui.tap_key(keyboard::key::Named::Enter);
    let messages = messages(ui);

    assert!(
        messages.contains(&FrameMessage::Assistant(PanelMessage::ComposerSubmitted)),
        "Enter submits: {messages:?}"
    );
    assert!(!reached_view(&messages));
}

#[test]
fn a_divider_drag_continues_after_the_frame_is_rebuilt() {
    let assets = Assets::load().expect("assets load");
    // The frame is rebuilt after `DividerPressed`; the new widget must still
    // know the drag from the state.
    let mut state = chat(PanelFocus::Outside);
    state.assistant.dragging = true;
    let mut ui = simulator(&state, &assets);
    let _ = ui.simulate([
        Event::Mouse(mouse::Event::CursorMoved {
            position: Point::new(700.0, 300.0),
        }),
        Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)),
    ]);
    let messages = messages(ui);

    assert!(
        messages.contains(&FrameMessage::Assistant(PanelMessage::DividerMoved {
            width: 500
        })),
        "the pointer 500 px from the right edge sets 500 px: {messages:?}"
    );
    assert!(messages.contains(&FrameMessage::Assistant(PanelMessage::DragEnded)));
}

#[test]
fn composer_edits_apply_at_the_cursor() {
    let mut state = chat(PanelFocus::Composer);
    let edit = |state: &mut FrameState, action: Action| {
        reduce(state, PanelMessage::ComposerAction(ComposerAction(action)));
    };

    edit(&mut state, Action::Edit(Edit::Insert('h')));
    edit(&mut state, Action::Edit(Edit::Insert('i')));
    edit(&mut state, Action::Move(Motion::Left));
    edit(&mut state, Action::Edit(Edit::Insert('x')));
    // A click only moves the cursor; it never adds text.
    edit(&mut state, Action::Click(Point::ORIGIN));
    assert_eq!(state.assistant.composer, "hxi");

    edit(&mut state, Action::Move(Motion::End));
    edit(&mut state, Action::Edit(Edit::Backspace));
    assert_eq!(state.assistant.composer, "hx");
    assert_eq!(state.assistant.focus, PanelFocus::Composer);
}
