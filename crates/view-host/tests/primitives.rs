//! Headless tests for every primitive and for focus surviving a re-render.

use std::collections::BTreeMap;
use std::time::Instant;

use iced::keyboard::{Key, key::Named};
use iced_test::core::{Settings, Size};
use iced_test::simulator::{Simulator, tap_key, typewrite};
use view_host::Assets;
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::view_area::model::ListingPhase;
use view_host::view_area::{ViewArea, ViewAreaMessage, ViewAreaOutput};
use view_model::action::{Action, ActionKey, ActionValue};
use view_model::field::ElementId;
use view_model::field::Fraction;
use view_model::node::{Align, ButtonStyle, Layout, ScrollDirection, SelectOption, ViewNode};
use view_model::template::TableSpec;
use view_model::tokens::{TextSize, Tone, Weight};

fn action(name: &str) -> Action {
    Action::new(BTreeMap::from([(
        ActionKey::Name("type".to_owned()),
        ActionValue::String(name.to_owned()),
    )]))
    .expect("valid action")
}

fn id(name: &str) -> ElementId {
    ElementId::new(name).expect("valid id")
}

fn text(value: &str, tone: Tone) -> ViewNode {
    ViewNode::Text {
        value: value.to_owned(),
        size: TextSize::Md,
        tone,
        weight: Weight::Regular,
        wrap: false,
    }
}

fn column(children: Vec<ViewNode>) -> ViewNode {
    ViewNode::Column(Layout {
        gap: Some(view_model::tokens::Space::Xs),
        align: Align::Start,
        padding: Some(view_model::tokens::Space::Sm),
        children,
    })
}

fn every_primitive() -> ViewNode {
    column(vec![
        text("Hello", Tone::Default),
        ViewNode::Row(Layout {
            gap: Some(view_model::tokens::Space::Xs),
            align: Align::Center,
            padding: None,
            children: vec![text("Row A", Tone::Muted), text("Row B", Tone::Accent)],
        }),
        ViewNode::Container {
            padding: Some(view_model::tokens::Space::Xs),
            tone: view_model::tokens::SurfaceTone::Raised,
            border: true,
            child: Box::new(text("Boxed", Tone::Default)),
        },
        ViewNode::Scrollable {
            id: Some(id("scroller")),
            direction: ScrollDirection::Vertical,
            child: Box::new(text("Scrolled", Tone::Default)),
        },
        ViewNode::Spacer { grow: false },
        ViewNode::Divider,
        ViewNode::Icon {
            name: view_model::icon::IconName::Star,
            tone: Tone::Warning,
            size: TextSize::Md,
        },
        ViewNode::Badge {
            label: "New".to_owned(),
            tone: Tone::Success,
        },
        ViewNode::Progress {
            value: Fraction::from_f64(0.5).expect("finite"),
            tone: Tone::Accent,
        },
        ViewNode::Button {
            label: Some("Press me".to_owned()),
            icon: Some(view_model::icon::IconName::Check),
            style: ButtonStyle::Primary,
            on_press: Some(action("pressed")),
        },
        ViewNode::Input {
            id: id("search"),
            value: "seed".to_owned(),
            placeholder: Some("Search…".to_owned()),
            on_change: Some(action("changed")),
            on_submit: Some(action("submitted")),
        },
        ViewNode::Toggle {
            id: id("flag"),
            label: "Enable".to_owned(),
            value: false,
            on_toggle: Some(action("toggled")),
        },
        ViewNode::Select {
            id: id("choice"),
            options: vec![
                SelectOption {
                    value: "a".to_owned(),
                    label: "Alpha".to_owned(),
                },
                SelectOption {
                    value: "b".to_owned(),
                    label: "Beta".to_owned(),
                },
            ],
            value: Some("a".to_owned()),
            on_select: Some(action("selected")),
        },
        ViewNode::Table(TableSpec {
            columns: Vec::new(),
            sort: None,
            groups: None,
            folders_first: false,
        }),
    ])
}

fn area_with(definition: ViewNode) -> ViewArea {
    let now = Instant::now();
    let mut area = ViewArea::new(now);
    area.set_listing(ListingPhase::Complete);
    area.set_definition(definition);
    area
}

fn content_frame() -> FrameState {
    let mut frame = FrameState::new(DisplaySettings::default());
    frame.pane.listing.item_count = 3;
    frame
}

#[test]
fn every_primitive_renders() {
    let assets = Assets::load().expect("assets");
    let frame = content_frame();
    let area = area_with(every_primitive());
    let map = |message: ViewAreaMessage| message;
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        area.view(&frame, &assets, &map, None),
    );

    for needle in [
        "Hello",
        "Row A",
        "Row B",
        "Boxed",
        "Scrolled",
        "New",
        "Press me",
        "seed",
        "Enable",
        "Table template",
    ] {
        assert!(ui.find(needle).is_ok(), "missing {needle:?}");
    }
}

#[test]
fn every_interaction_emits_its_action() {
    let assets = Assets::load().expect("assets");
    let frame = content_frame();
    let mut area = area_with(every_primitive());
    let map = |message: ViewAreaMessage| message;

    let messages = {
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            area.view(&frame, &assets, &map, None),
        );

        assert!(ui.click("Press me").is_ok());
        assert!(ui.click("seed").is_ok());
        ui.typewrite("x");
        ui.tap_key(Key::Named(Named::Enter));
        assert!(ui.click("Enable").is_ok());

        let select = iced::widget::Id::from("morph.view.choice");
        let target = ui.find(select.clone()).expect("select id");
        let bounds = target.bounds();
        assert!(ui.click(select).is_ok());
        ui.point_at(iced::Point::new(
            bounds.x + bounds.width / 2.0,
            bounds.y - 12.0,
        ));
        ui.simulate(iced_test::simulator::click());

        ui.into_messages().collect::<Vec<_>>()
    };

    let mut actions = Vec::new();
    for message in messages {
        if let ViewAreaOutput::Action(action) = area.update(message, false) {
            actions.push(action);
        }
    }

    let find = |kind: &str| {
        actions
            .iter()
            .find(|action| action.action_type() == kind)
            .unwrap_or_else(|| panic!("missing {kind} in {actions:?}"))
            .clone()
    };

    let value = |action: &Action| {
        action
            .fields()
            .get(&ActionKey::Name("value".to_owned()))
            .cloned()
    };

    assert_eq!(find("pressed").action_type(), "pressed");
    assert_eq!(
        value(&find("changed")),
        Some(ActionValue::String("seedx".to_owned()))
    );
    assert_eq!(
        value(&find("submitted")),
        Some(ActionValue::String("seedx".to_owned()))
    );
    assert_eq!(value(&find("toggled")), Some(ActionValue::Bool(true)));
    assert_eq!(
        value(&find("selected")),
        Some(ActionValue::String("a".to_owned()))
    );
}

#[test]
fn a_rerender_keeps_focus_and_cursor() {
    use iced::advanced::renderer::Headless;
    use iced::advanced::widget::operation::focusable;
    use iced::{Font, Pixels};
    use iced_test::renderer::Renderer;
    use iced_test::runtime::{UserInterface, user_interface};

    let assets = Assets::load().expect("assets");
    let frame = content_frame();

    let definition = column(vec![
        text("Title", Tone::Default),
        ViewNode::Input {
            id: id("search"),
            value: "seed".to_owned(),
            placeholder: None,
            on_change: Some(action("changed")),
            on_submit: None,
        },
    ]);

    let mut area = area_with(definition.clone());
    let map = |message: ViewAreaMessage| message;
    let size = Size::new(900.0, 560.0);
    let mut renderer = iced_test::futures::futures::executor::block_on(Renderer::new(
        Font::with_name("Fira Sans"),
        Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("headless renderer");

    let mut messages = Vec::new();
    let mut clipboard = iced::advanced::clipboard::Null;
    let mut cache = user_interface::Cache::default();

    {
        let mut ui = UserInterface::build(
            area.view(&frame, &assets, &map, None),
            size,
            cache,
            &mut renderer,
        );
        ui.operate(
            &renderer,
            &mut focusable::focus::<()>(iced::widget::Id::from("morph.view.search")),
        );
        ui.update(
            &typewrite("a").collect::<Vec<_>>(),
            iced::mouse::Cursor::Unavailable,
            &mut renderer,
            &mut clipboard,
            &mut messages,
        );
        ui.update(
            &tap_key(Key::Named(Named::ArrowLeft), None).collect::<Vec<_>>(),
            iced::mouse::Cursor::Unavailable,
            &mut renderer,
            &mut clipboard,
            &mut messages,
        );
        cache = ui.into_cache();
    }

    for message in messages.drain(..) {
        let _ = area.update(message, false);
    }

    // A Definition that changes only a property value elsewhere.
    area.set_definition(column(vec![
        text("A different title", Tone::Default),
        ViewNode::Input {
            id: id("search"),
            value: "seed".to_owned(),
            placeholder: None,
            on_change: Some(action("changed")),
            on_submit: None,
        },
    ]));

    let mut ui = UserInterface::build(
        area.view(&frame, &assets, &map, None),
        size,
        cache,
        &mut renderer,
    );
    ui.update(
        &typewrite("b").collect::<Vec<_>>(),
        iced::mouse::Cursor::Unavailable,
        &mut renderer,
        &mut clipboard,
        &mut messages,
    );

    let edited = messages
        .iter()
        .filter_map(|message| match message {
            ViewAreaMessage::Edited {
                value: view_host::view_area::drafts::DraftValue::Text(text),
                ..
            } => Some(text.clone()),
            _ => None,
        })
        .next_back()
        .expect("an edit message");

    assert_eq!(
        edited, "seedba",
        "the second character must be inserted at the earlier cursor position"
    );
}
