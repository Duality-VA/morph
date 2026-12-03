//! Headless tests for every primitive and for focus surviving a re-render.

use std::collections::BTreeMap;
use std::time::Instant;

use iced::keyboard::{Key, key::Named};
use iced_test::core::{Settings, Size};
use iced_test::simulator::{Simulator, tap_key, typewrite};
use view_host::Assets;
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::view_area::model::{ListingPhase, ViewSource};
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
        sizing: Default::default(),
    }
}

fn column(children: Vec<ViewNode>) -> ViewNode {
    ViewNode::Column(Layout {
        gap: Some(view_model::tokens::Space::Xs),
        align: Align::Start,
        padding: Some(view_model::tokens::Space::Sm),
        children,
        ..Layout::default()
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
            ..Layout::default()
        }),
        ViewNode::Container {
            padding: Some(view_model::tokens::Space::Xs),
            tone: view_model::tokens::SurfaceTone::Raised,
            border: true,
            child: Box::new(text("Boxed", Tone::Default)),
            size: Default::default(),
            align_x: None,
            align_y: None,
            max_width: None,
            radius: Default::default(),
        },
        ViewNode::Scrollable {
            id: Some(id("scroller")),
            direction: ScrollDirection::Vertical,
            child: Box::new(text("Scrolled", Tone::Default)),
            size: Default::default(),
        },
        ViewNode::Spacer { grow: false },
        ViewNode::Divider,
        ViewNode::Icon {
            asset: None,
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
            size: Default::default(),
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
            ..TableSpec::default()
        }),
    ])
}

fn source() -> ViewSource {
    ViewSource {
        plugin: view_host::frame::state::PluginRef::new("demo"),
        plugin_name: "Demo plugin".to_owned(),
        view_title: "Demo view".to_owned(),
    }
}

fn area_with(definition: ViewNode) -> ViewArea {
    let now = Instant::now();
    let mut area = ViewArea::new(now);
    area.set_listing(ListingPhase::Complete);
    area.set_definition(definition, source());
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
    area.set_definition(
        column(vec![
            text("A different title", Tone::Default),
            ViewNode::Input {
                id: id("search"),
                value: "seed".to_owned(),
                placeholder: None,
                on_change: Some(action("changed")),
                on_submit: None,
            },
        ]),
        source(),
    );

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

#[test]
fn icons_progress_dividers_and_spacers_take_layout_space() {
    let assets = Assets::load().expect("assets");
    let frame = content_frame();
    let map = |message: ViewAreaMessage| message;

    let reference = column(vec![
        text("Top", Tone::Default),
        text("Bottom", Tone::Default),
    ]);
    let decorated = column(vec![
        text("Top", Tone::Default),
        ViewNode::Icon {
            asset: None,
            name: view_model::icon::IconName::Star,
            tone: Tone::Warning,
            size: TextSize::Xl,
        },
        ViewNode::Progress {
            value: Fraction::from_f64(0.5).expect("finite"),
            tone: Tone::Accent,
        },
        ViewNode::Divider,
        ViewNode::Spacer { grow: false },
        text("Bottom", Tone::Default),
    ]);

    let bottom_below_top = |definition: ViewNode| {
        let area = area_with(definition);
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            area.view(&frame, &assets, &map, None),
        );
        let top = ui.find("Top").expect("top text").bounds();
        let bottom = ui.find("Bottom").expect("bottom text").bounds();
        bottom.y - top.y
    };

    let plain = bottom_below_top(reference);
    let rich = bottom_below_top(decorated);

    // The icon (xl), the progress bar, the divider, the md spacer and their
    // gaps must all push the bottom text clearly below the two-text case;
    // dropping any of them fails this.
    assert!(
        rich > plain + 40.0,
        "decorated distance {rich} must exceed the plain {plain} by more than 40 px"
    );
}

#[test]
fn choosing_the_other_select_option_emits_its_value() {
    let assets = Assets::load().expect("assets");
    let frame = content_frame();
    let definition = column(vec![
        text("Top", Tone::Default),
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
    ]);
    let mut area = area_with(definition);
    let map = |message: ViewAreaMessage| message;

    let select = iced::widget::Id::from("morph.view.choice");
    let bounds = {
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            area.view(&frame, &assets, &map, None),
        );
        ui.find(select.clone()).expect("select").bounds()
    };

    // Clicking an option of the open menu. A bare click is not enough: the
    // menu keeps the current option hovered until the cursor moves inside it,
    // so the click is preceded by an explicit cursor move onto the option's
    // row. Row height equals the closed control's height, and the menu opens
    // below it, so option `index` sits at `bottom + (index + 0.5) * height`.
    let choose = |index: usize| {
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            area.view(&frame, &assets, &map, None),
        );
        assert!(ui.click(select.clone()).is_ok());

        let option = iced::Point::new(
            bounds.x + bounds.width / 2.0,
            bounds.y + bounds.height + (index as f32 + 0.5) * bounds.height,
        );
        ui.point_at(option);
        ui.simulate([iced::Event::Mouse(iced::mouse::Event::CursorMoved {
            position: option,
        })]);
        ui.simulate(iced_test::simulator::click());

        ui.into_messages().collect::<Vec<_>>()
    };

    // Option 0 is Alpha in Definition order, option 1 is Beta; choosing Beta
    // must emit Beta's own value, not a re-echo of the current "a".
    let messages = (choose(0), choose(1));
    let mut values = Vec::new();
    for message in messages.0.into_iter().chain(messages.1) {
        if let ViewAreaOutput::Action(action) = area.update(message, false)
            && action.action_type() == "selected"
        {
            let value = action
                .fields()
                .get(&ActionKey::Name("value".to_owned()))
                .cloned();
            if let Some(ActionValue::String(value)) = value {
                values.push(value);
            }
        }
    }

    assert_eq!(values, vec!["a".to_owned(), "b".to_owned()]);
}

/// Feeds one redraw to the view area's interface and collects the messages
/// its widgets publish.
fn redraw_publishes(area: &ViewArea, frame: &FrameState, assets: &Assets) -> Vec<ViewAreaMessage> {
    use iced::advanced::renderer::Headless;
    use iced_test::renderer::Renderer;
    use iced_test::runtime::{UserInterface, user_interface};

    let map = |message: ViewAreaMessage| message;
    let mut renderer = iced_test::futures::futures::executor::block_on(Renderer::new(
        iced::Font::with_name("Fira Sans"),
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("headless renderer");

    let mut messages = Vec::new();
    let mut clipboard = iced::advanced::clipboard::Null;

    let mut ui = UserInterface::build(
        area.view(frame, assets, &map, None),
        Size::new(900.0, 560.0),
        user_interface::Cache::default(),
        &mut renderer,
    );
    ui.update(
        &[iced::Event::Window(iced::window::Event::RedrawRequested(
            std::time::Instant::now(),
        ))],
        iced::mouse::Cursor::Unavailable,
        &mut renderer,
        &mut clipboard,
        &mut messages,
    );

    messages
}

#[test]
fn an_over_tall_definition_reports_overflow() {
    let assets = Assets::load().expect("assets");
    let frame = content_frame();

    // Forty rows at roughly 21 px cannot fit the 560-px view area.
    let tall = column(vec![text("row", Tone::Default); 40]);
    let mut area = area_with(tall);
    let generation = area.generation();

    let messages = redraw_publishes(&area, &frame, &assets);
    assert!(messages.contains(&ViewAreaMessage::Overflowed {
        generation,
        overflowed: true
    }));

    // The note reaches the application once per Definition.
    let outputs: Vec<_> = messages
        .into_iter()
        .filter_map(|message| match message {
            ViewAreaMessage::Overflowed { .. } => Some(area.update(message, false)),
            _ => None,
        })
        .collect();
    assert!(matches!(outputs.as_slice(), [ViewAreaOutput::Note(_)]));
}

#[test]
fn a_nested_scrollable_is_not_reported_as_overflow() {
    let assets = Assets::load().expect("assets");
    let frame = content_frame();

    // A header plus a scrollable that holds far more rows than fit: the
    // scrollable owns the excess, so nothing is clipped.
    let rows = column(vec![text("row", Tone::Default); 40]);
    let definition = column(vec![
        text("Header", Tone::Default),
        ViewNode::Scrollable {
            id: Some(id("scroller")),
            direction: ScrollDirection::Vertical,
            child: Box::new(rows),
            size: Default::default(),
        },
    ]);
    let area = area_with(definition);
    let generation = area.generation();

    let messages = redraw_publishes(&area, &frame, &assets);
    let overflow: Vec<_> = messages
        .into_iter()
        .filter(|message| matches!(message, ViewAreaMessage::Overflowed { .. }))
        .collect();
    assert_eq!(
        overflow,
        vec![ViewAreaMessage::Overflowed {
            generation,
            overflowed: false
        }]
    );

    // A fitting Definition never reports overflow either.
    let fitting = area_with(every_primitive());
    let messages = redraw_publishes(&fitting, &frame, &assets);
    assert!(messages.contains(&ViewAreaMessage::Overflowed {
        generation: fitting.generation(),
        overflowed: false
    }));
    assert!(!messages.contains(&ViewAreaMessage::Overflowed {
        generation: fitting.generation(),
        overflowed: true
    }));
}

#[test]
fn the_scroll_restore_task_lands_on_the_view_widget_id() {
    use iced::advanced::renderer::Headless;
    use iced_test::futures::futures::StreamExt;
    use iced_test::renderer::Renderer;
    use iced_test::runtime::{Action, task, user_interface};
    use iced_test::selector::Target;

    let assets = Assets::load().expect("assets");
    let frame = content_frame();
    let rows = column(vec![text("row", Tone::Default); 40]);
    let area = area_with(column(vec![ViewNode::Scrollable {
        id: Some(id("list")),
        direction: ScrollDirection::Vertical,
        child: Box::new(rows),
        size: Default::default(),
    }]));
    let map = |message: ViewAreaMessage| message;

    let mut renderer = iced_test::futures::futures::executor::block_on(Renderer::new(
        iced::Font::with_name("Fira Sans"),
        iced::Pixels(16.0),
        Some("tiny-skia"),
    ))
    .expect("headless renderer");

    let mut ui = user_interface::UserInterface::build(
        area.view(&frame, &assets, &map, None),
        Size::new(900.0, 560.0),
        user_interface::Cache::default(),
        &mut renderer,
    );

    // Apply the task the application returns for a moved scrollable, the way
    // the Iced runtime would: every widget action it carries runs against the
    // built interface.
    let task: iced::Task<()> = view_host::view_area::restore_task(vec![
        view_host::view_area::memory::RestoreOp::ScrollTo {
            id: id("list"),
            x: 0.0,
            y: 42.0,
        },
    ]);
    let stream = task::into_stream(task).expect("the restore task carries widget actions");
    let actions = iced_test::futures::futures::executor::block_on(stream.collect::<Vec<_>>());

    let mut applied = 0;
    for action in actions {
        if let Action::Widget(mut operation) = action {
            ui.operate(&renderer, &mut *operation);
            applied += 1;
        }
    }
    assert_eq!(applied, 1, "a ScrollTo restore is one widget operation");

    let mut find = iced_test::selector::Selector::find(iced::widget::Id::from("morph.view.list"));
    ui.operate(
        &renderer,
        &mut iced::advanced::widget::operation::black_box(&mut find),
    );
    use iced::advanced::widget::Operation;
    let target = match find.finish() {
        iced::advanced::widget::operation::Outcome::Some(Some(target)) => target,
        other => panic!("the scrollable must answer to its morph.view.<id> widget id: {other:?}"),
    };
    match target {
        Target::Scrollable {
            content_bounds,
            translation,
            ..
        } => {
            assert!(
                content_bounds.height > 560.0,
                "the fixture must be scrollable, content is {content_bounds:?}"
            );
            assert_eq!(
                translation.y, 42.0,
                "the restore op must scroll the widget id to the recorded offset"
            );
        }
        other => panic!("expected a scrollable target, got {other:?}"),
    }
}
