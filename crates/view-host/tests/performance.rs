//! The ignored performance checks for a 5,000-node Definition.
//!
//! Requirement 21.1 budgets the element build (`ViewArea::view`). The
//! `layout_5000_nodes_under_budget` check measures the other half the view
//! area pays: `UserInterface::build`, which runs the OverflowGuard's record
//! and measurement passes. Requirement 8.4 (amended) allows at most two
//! layouts, so this check uses twice the element-build budget.

use std::hint::black_box;
use std::time::{Duration, Instant};

use view_host::Assets;
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::view_area::model::{ListingPhase, ViewSource};
use view_host::view_area::{ViewArea, ViewAreaMessage};
use view_model::node::{Align, Layout, ViewNode};
use view_model::tokens::{TextSize, Tone, Weight};

fn source() -> ViewSource {
    ViewSource {
        plugin: view_host::frame::state::PluginRef::new("demo"),
        plugin_name: "Demo plugin".to_owned(),
        view_title: "Demo view".to_owned(),
    }
}

fn text(value: &str) -> ViewNode {
    ViewNode::Text {
        value: value.to_owned(),
        size: TextSize::Sm,
        tone: Tone::Default,
        weight: Weight::Regular,
        wrap: false,
        sizing: Default::default(),
    }
}

fn row() -> ViewNode {
    ViewNode::Row(Layout {
        gap: Some(view_model::tokens::Space::Xs),
        align: Align::Center,
        padding: None,
        children: vec![
            text("a row of text"),
            ViewNode::Icon {
                asset: None,
                name: view_model::icon::IconName::File,
                tone: Tone::Muted,
                size: TextSize::Sm,
            },
            ViewNode::Badge {
                label: "10 kB".to_owned(),
                tone: Tone::Accent,
            },
            ViewNode::Button {
                label: Some("Open".to_owned()),
                icon: None,
                style: view_model::node::ButtonStyle::Ghost,
                on_press: None,
                size: Default::default(),
            },
        ],
        ..Layout::default()
    })
}

fn definition() -> ViewNode {
    // One root + 999 rows of five nodes (the row plus four children) = 4,996 nodes.
    ViewNode::Column(Layout {
        gap: Some(view_model::tokens::Space::Xs),
        align: Align::Start,
        padding: Some(view_model::tokens::Space::Sm),
        children: (0..999).map(|_| row()).collect(),
        ..Layout::default()
    })
}

fn area_with_definition() -> ViewArea {
    let now = Instant::now();
    let mut area = ViewArea::new(now);
    area.set_listing(ListingPhase::Complete);
    let applied = area.set_definition(definition(), source());
    assert!(applied.notes.is_empty(), "the fixture must fit the limits");
    area
}

fn content_frame() -> FrameState {
    let mut frame = FrameState::new(DisplaySettings::default());
    frame.pane.listing.item_count = 1;
    frame
}

#[test]
#[ignore = "release-only performance budget, run with cargo nextest run -p view-host --release --run-ignored all"]
fn render_5000_nodes_under_budget() {
    let assets = Assets::load().expect("assets");
    let frame = content_frame();
    let area = area_with_definition();
    let map = |message: ViewAreaMessage| message;

    let mut durations = Vec::with_capacity(100);
    for _ in 0..100 {
        let start = Instant::now();
        let element = area.view(&frame, &assets, &map, None);
        black_box(&element);
        durations.push(start.elapsed());
    }

    durations.sort();
    let median = durations[durations.len() / 2];
    eprintln!("median ViewArea::view time for 4,996 nodes: {median:?}");
    assert!(
        median <= Duration::from_millis(8),
        "median {median:?} exceeds the 8 ms budget"
    );
}

#[test]
#[ignore = "release-only performance budget, run with cargo nextest run -p view-host --release --run-ignored all"]
fn layout_5000_nodes_under_budget() {
    use iced::advanced::renderer::Headless;
    use iced_test::futures::futures::executor::block_on;
    use iced_test::renderer::Renderer;
    use iced_test::runtime::user_interface;

    let assets = Assets::load().expect("assets");
    let frame = content_frame();
    let area = area_with_definition();
    let map = |message: ViewAreaMessage| message;

    let mut renderer = block_on(Renderer::new(
        iced::Font::with_name("Fira Sans"),
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("headless renderer");

    let mut durations = Vec::with_capacity(100);
    let mut cache = user_interface::Cache::default();
    for _ in 0..100 {
        let element = area.view(&frame, &assets, &map, None);
        let start = Instant::now();
        let ui = user_interface::UserInterface::build(
            element,
            iced::Size::new(900.0, 560.0),
            cache,
            &mut renderer,
        );
        durations.push(start.elapsed());
        cache = ui.into_cache();
    }

    durations.sort();
    let median = durations[durations.len() / 2];
    eprintln!("median layout time for 4,996 nodes (guard: record + measurement): {median:?}");
    // Requirement 8.4 (amended) allows two layouts, so this is the 8 ms
    // element-build budget doubled.
    assert!(
        median <= Duration::from_millis(16),
        "median {median:?} exceeds the 16 ms budget for two layouts"
    );
}
