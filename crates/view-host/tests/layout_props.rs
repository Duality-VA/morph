//! The layout props drawn through Iced (Requirement 26, task 3.29).

use std::num::NonZeroU8;

use iced_test::core::{Settings, Size};
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::view_area::model::{ListingPhase, ViewSource};
use view_host::view_area::{ViewArea, ViewAreaMessage};
use view_model::layout::{CornerRadius, Length, MaxWidth, Sizing};
use view_model::node::{Align, Layout, ScrollDirection, ViewNode};
use view_model::tokens::{SurfaceTone, TextSize, Tone, Weight};

fn text(value: &str) -> ViewNode {
    ViewNode::Text {
        value: value.to_owned(),
        size: TextSize::Md,
        tone: Tone::Default,
        weight: Weight::Regular,
        wrap: false,
        sizing: Sizing::default(),
    }
}

fn portion(share: u8) -> Length {
    Length::Portion(NonZeroU8::new(share).expect("a share"))
}

fn source() -> ViewSource {
    ViewSource {
        plugin: view_host::frame::state::PluginRef::new("layout"),
        plugin_name: "Layout".to_owned(),
        view_title: "Layout".to_owned(),
    }
}

fn draw(definition: ViewNode, find: &[&str]) -> Vec<(String, iced::Rectangle)> {
    let assets = Assets::load().expect("assets");
    let mut frame = FrameState::new(DisplaySettings::default());
    frame.pane.listing.item_count = 3;
    let mut area = ViewArea::new(std::time::Instant::now());
    area.set_listing(ListingPhase::Complete);
    area.set_definition(definition, source());
    let map = |message: ViewAreaMessage| message;
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        area.view(&frame, &assets, &map, None),
    );
    find.iter()
        .map(|needle| {
            let found = ui
                .find(*needle)
                .unwrap_or_else(|_| panic!("{needle} is drawn"));
            ((*needle).to_owned(), found.bounds())
        })
        .collect()
}

fn bounds<'a>(found: &'a [(String, iced::Rectangle)], needle: &str) -> &'a iced::Rectangle {
    &found
        .iter()
        .find(|(name, _)| name == needle)
        .expect("a found text")
        .1
}

#[test]
fn a_row_with_align_x_center_and_fill_width_centres_its_content() {
    let plain = draw(
        ViewNode::Row(Layout {
            children: vec![text("mid")],
            ..Layout::default()
        }),
        &["mid"],
    );
    let centred = draw(
        ViewNode::Row(Layout {
            children: vec![text("mid")],
            size: Sizing {
                width: Length::Fill,
                height: Length::Shrink,
            },
            align_x: Some(Align::Center),
            ..Layout::default()
        }),
        &["mid"],
    );
    assert!(bounds(&plain, "mid").x < 40.0);
    let x = bounds(&centred, "mid").x;
    assert!((380.0..520.0).contains(&x), "centred at {x}");
}

#[test]
fn a_row_with_align_x_end_and_fill_width_sits_at_the_end() {
    let found = draw(
        ViewNode::Row(Layout {
            children: vec![text("end")],
            size: Sizing {
                width: Length::Fill,
                height: Length::Shrink,
            },
            align_x: Some(Align::End),
            ..Layout::default()
        }),
        &["end"],
    );
    assert!(bounds(&found, "end").x > 800.0);
}

#[test]
fn align_x_on_a_shrinking_row_is_drawn_at_the_start() {
    let found = draw(
        ViewNode::Row(Layout {
            children: vec![text("start")],
            align_x: Some(Align::Center),
            ..Layout::default()
        }),
        &["start"],
    );
    assert!(bounds(&found, "start").x < 40.0);
}

#[test]
fn a_column_with_align_y_end_and_fill_height_sits_at_the_bottom() {
    let found = draw(
        ViewNode::Column(Layout {
            children: vec![text("low")],
            size: Sizing {
                width: Length::Shrink,
                height: Length::Fill,
            },
            align_y: Some(Align::End),
            ..Layout::default()
        }),
        &["low"],
    );
    assert!(bounds(&found, "low").y > 300.0);
}

#[test]
fn portions_share_the_row_in_proportion() {
    let part = |label: &str, share: u8| ViewNode::Container {
        padding: None,
        tone: SurfaceTone::None,
        border: false,
        child: Box::new(text(label)),
        size: Sizing {
            width: portion(share),
            height: Length::Shrink,
        },
        align_x: None,
        align_y: None,
        max_width: None,
        radius: None,
    };
    let found = draw(
        ViewNode::Row(Layout {
            children: vec![part("one", 1), part("three", 3)],
            size: Sizing {
                width: Length::Fill,
                height: Length::Shrink,
            },
            ..Layout::default()
        }),
        &["one", "three"],
    );
    // Four shares across 900 px: the second part starts a quarter in.
    let second = bounds(&found, "three").x;
    assert!((200.0..260.0).contains(&second), "starts at {second}");
}

#[test]
fn max_width_caps_a_column_and_a_row() {
    let wide = |label: &str| ViewNode::Container {
        padding: None,
        tone: SurfaceTone::None,
        border: false,
        child: Box::new(text(label)),
        size: Sizing {
            width: Length::Fill,
            height: Length::Shrink,
        },
        align_x: Some(Align::End),
        align_y: None,
        max_width: None,
        radius: None,
    };
    for is_row in [false, true] {
        let layout = Layout {
            children: vec![wide("capped")],
            size: Sizing {
                width: Length::Fill,
                height: Length::Shrink,
            },
            max_width: Some(MaxWidth::Sm),
            ..Layout::default()
        };
        let definition = if is_row {
            ViewNode::Row(layout)
        } else {
            ViewNode::Column(layout)
        };
        let found = draw(definition, &["capped"]);
        let right_edge = bounds(&found, "capped").x + bounds(&found, "capped").width;
        assert!(right_edge <= 330.0, "row={is_row}: ends at {right_edge}");
    }
}

#[test]
fn a_fill_width_inside_a_horizontal_scrollable_is_drawn_not_stretched() {
    let found = draw(
        ViewNode::Scrollable {
            id: None,
            direction: ScrollDirection::Horizontal,
            child: Box::new(ViewNode::Row(Layout {
                children: vec![text("scrolled")],
                size: Sizing {
                    width: Length::Fill,
                    height: Length::Shrink,
                },
                align_x: Some(Align::End),
                ..Layout::default()
            })),
            size: Sizing::default(),
        },
        &["scrolled"],
    );
    // The scroll axis has no spare width, so nothing is pushed to the end.
    assert!(bounds(&found, "scrolled").x < 100.0);
}

#[test]
fn a_corner_radius_token_reaches_the_container_style() {
    let assets = Assets::load().expect("assets");
    let radius_of = |token: Option<CornerRadius>| {
        let style = view_host::theme::container_tone_rounded(
            assets.light,
            SurfaceTone::Raised,
            true,
            token,
        )(&iced::Theme::Light);
        style.border.radius
    };
    let corner = |value: f32| iced::border::Radius::from(value);
    assert_eq!(radius_of(Some(CornerRadius::None)), corner(0.0));
    assert_eq!(radius_of(Some(CornerRadius::Sm)), corner(4.0));
    assert_eq!(radius_of(Some(CornerRadius::Md)), corner(6.0));
    // No token keeps today's border.
    assert_eq!(
        radius_of(None),
        view_host::theme::container_tone(assets.light, SurfaceTone::Raised, true)(
            &iced::Theme::Light
        )
        .border
        .radius
    );
}

fn fill_both() -> Sizing {
    Sizing {
        width: Length::Fill,
        height: Length::Fill,
    }
}

#[test]
fn a_growing_spacer_in_a_filling_column_pushes_the_last_child_to_the_bottom() {
    let found = draw(
        ViewNode::Column(Layout {
            size: fill_both(),
            children: vec![text("top"), ViewNode::Spacer { grow: true }, text("bottom")],
            ..Layout::default()
        }),
        &["top", "bottom"],
    );
    assert!(bounds(&found, "top").y < 40.0);
    assert!(
        bounds(&found, "bottom").y > 500.0,
        "{:?}",
        bounds(&found, "bottom")
    );
}

#[test]
fn a_growing_spacer_in_a_filling_row_pushes_the_last_child_to_the_end() {
    let found = draw(
        ViewNode::Row(Layout {
            size: fill_both(),
            children: vec![text("left"), ViewNode::Spacer { grow: true }, text("right")],
            ..Layout::default()
        }),
        &["left", "right"],
    );
    assert!(bounds(&found, "left").x < 40.0);
    assert!(
        bounds(&found, "right").x > 800.0,
        "{:?}",
        bounds(&found, "right")
    );
}
