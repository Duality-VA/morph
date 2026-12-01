//! Markdown projection tests (Requirement 13).
//!
//! The table checks read the widget tree produced by the real projection; link
//! checks click the panel in a connected chat state. Span styling is asserted
//! by the pure tests next to `push_spans`, because Iced's rich text does not
//! expose its spans to `iced_test` selectors.

use iced::advanced::widget::Tree;
use iced::{Element, Size};
use iced_test::core::Settings;
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::assistant::markdown;
use view_host::frame::assistant::{PanelFocus, PanelMessage, PanelScreen, PanelState};
use view_host::frame::message::FrameMessage;
use view_host::frame::state::{
    DisplaySettings, FocusRegion, FrameState, Location, LocationPath, PathStyle, Writability,
};
use view_host::frame::view;
use view_model::assistant::{
    Connection, ConnectionId, Inline, MarkdownBlock, MarkdownDoc, Message, MessageRole,
    MessageStatus, Provider, TimelineItem,
};

const WINDOW: (f32, f32) = (1200.0, 760.0);

fn text(value: &str) -> Vec<Inline> {
    vec![Inline::Text(value.to_owned())]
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

fn assistant_message(state: &mut FrameState, source: &str) {
    state
        .assistant
        .chat
        .conversation
        .timeline
        .push(TimelineItem::Message(Message {
            role: MessageRole::Assistant,
            status: MessageStatus::Complete,
            text: source.to_owned(),
            created_at_ms: 0,
        }));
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

fn messages(ui: Simulator<'_, FrameMessage>) -> Vec<FrameMessage> {
    ui.into_messages().collect()
}

/// Iced's container is transparent in the widget tree, so the blocks column
/// has the table as its single child and the table owns one tree per cell.
fn only_child(tree: &Tree) -> &Tree {
    assert_eq!(tree.children.len(), 1, "expected one child in the tree");
    &tree.children[0]
}

fn cell_count(
    state: &FrameState,
    assets: &Assets,
    header: Vec<Vec<Inline>>,
    rows: Vec<Vec<Vec<Inline>>>,
) -> usize {
    let doc = MarkdownDoc::new(vec![MarkdownBlock::Table { header, rows }]);
    let element = markdown::blocks(state, assets.light, &doc);
    let tree = Tree::new(element.as_widget());
    only_child(&tree).children.len()
}

#[test]
fn a_table_has_one_cell_per_header_and_one_per_body_row() {
    let assets = Assets::load().expect("assets");
    let state = chat();
    let header = vec![text("Name"), text("Path"), text("Size")];
    let rows = vec![
        vec![text("one"), text("/one"), text("1")],
        vec![text("two"), text("/two"), text("2")],
    ];

    assert_eq!(
        cell_count(&state, &assets, header.clone(), Vec::new()),
        3,
        "a header-only table draws its three cells"
    );
    assert_eq!(
        cell_count(&state, &assets, header, rows),
        9,
        "three columns and two rows draw nine cells"
    );
}

#[test]
fn a_ragged_row_draws_an_empty_cell() {
    let assets = Assets::load().expect("assets");
    let state = chat();
    let header = vec![text("Name"), text("Path"), text("Size")];
    let rows = vec![vec![text("only"), text("/only")]];
    let doc = MarkdownDoc::new(vec![MarkdownBlock::Table {
        header: header.clone(),
        rows: rows.clone(),
    }]);

    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(480.0, 200.0),
        markdown::blocks(&state, assets.light, &doc),
    );
    let missing = ui
        .find("")
        .expect("the missing cell is drawn as empty text");
    let bounds = missing.bounds();
    assert!(bounds.height > 0.0, "the empty cell has a row height");
    assert!(
        bounds.x > 160.0,
        "the blank cell occupies the third column: {bounds:?}"
    );
    assert_eq!(
        cell_count(&state, &assets, header, rows),
        6,
        "the short row still occupies all three columns"
    );
}

#[test]
fn web_links_in_the_chat_are_clickable() {
    let assets = Assets::load().expect("assets");

    for (label, target) in [
        ("Docs", "https://example.test/guide"),
        ("Local host", "http://localhost:8080"),
    ] {
        let mut state = chat();
        assistant_message(&mut state, &format!("[{label}]({target})"));
        let mut ui = simulator(&state, &assets);

        assert!(ui.find(label).is_ok(), "{label} is rendered");
        assert!(ui.click(label).is_ok(), "{label} is clickable");
        let produced = messages(ui);
        assert!(
            produced.contains(&FrameMessage::Assistant(PanelMessage::LinkPressed(
                target.to_owned()
            ))),
            "{label} must open {target}: {produced:?}"
        );
    }
}

#[test]
fn non_web_links_in_the_chat_stay_plain_text() {
    let assets = Assets::load().expect("assets");

    for (label, target) in [
        ("Script", "javascript:alert"),
        ("File", "file:///etc/passwd"),
        ("Relative", "notes/a.md"),
        ("Upper", "HTTP://example.test"),
    ] {
        let mut state = chat();
        assistant_message(&mut state, &format!("[{label}]({target})"));
        let mut ui = simulator(&state, &assets);

        let found = ui
            .find(label)
            .unwrap_or_else(|_| panic!("{label} is rendered"));
        assert!(found.visible_bounds().is_some());
        assert!(ui.click(label).is_ok());
        let produced = messages(ui);
        assert!(
            !produced.iter().any(|message| matches!(
                message,
                FrameMessage::Assistant(PanelMessage::LinkPressed(_))
            )),
            "{label} must not open {target}: {produced:?}"
        );
    }
}
