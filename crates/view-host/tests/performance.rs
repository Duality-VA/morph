//! The ignored performance check for a 5,000-node Definition.

use std::hint::black_box;
use std::time::Instant;

use view_host::Assets;
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::view_area::model::ListingPhase;
use view_host::view_area::{ViewArea, ViewAreaMessage};
use view_model::node::{Align, Layout, ViewNode};
use view_model::tokens::{TextSize, Tone, Weight};

fn text(value: &str) -> ViewNode {
    ViewNode::Text {
        value: value.to_owned(),
        size: TextSize::Sm,
        tone: Tone::Default,
        weight: Weight::Regular,
        wrap: false,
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
            },
        ],
    })
}

fn definition() -> ViewNode {
    // One root + 999 rows of five nodes (the row plus four children) = 4,996 nodes.
    ViewNode::Column(Layout {
        gap: Some(view_model::tokens::Space::Xs),
        align: Align::Start,
        padding: Some(view_model::tokens::Space::Sm),
        children: (0..999).map(|_| row()).collect(),
    })
}

#[test]
#[ignore = "release-only performance budget, run with --release -- --ignored"]
fn render_5000_nodes_under_budget() {
    let assets = Assets::load().expect("assets");
    let mut frame = FrameState::new(DisplaySettings::default());
    frame.pane.listing.item_count = 1;

    let now = Instant::now();
    let mut area = ViewArea::new(now);
    area.set_listing(ListingPhase::Complete);
    let applied = area.set_definition(
        definition(),
        view_host::view_area::model::ViewSource {
            plugin: view_host::frame::state::PluginRef::new("demo"),
            plugin_name: "Demo plugin".to_owned(),
            view_title: "Demo view".to_owned(),
        },
    );
    assert!(applied.notes.is_empty(), "the fixture must fit the limits");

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
        median <= std::time::Duration::from_millis(8),
        "median {median:?} exceeds the 8 ms budget"
    );
}
