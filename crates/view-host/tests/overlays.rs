//! Headless tests for view-area states, dialogs, notifications and the drawer.

use std::time::{Duration, Instant};

use iced_test::core::{Settings, Size};
use iced_test::simulator::Simulator;
use view_host::frame::diagnostics::DiagnosticRow;
use view_host::frame::dialog::{DialogMessage, DialogRequest};
use view_host::frame::message::{FrameMessage, HostRequest, HostUpdate};
use view_host::frame::notify::{DetailLine, NotificationSpec};
use view_host::frame::state::{
    DisplaySettings, FrameState, ListingSummary, Location, LocationPath, OperationLabel,
    OperationStatus, PathStyle, Place, PlaceKind, PluginRef, Writability,
};
use view_host::theme::color;
use view_host::view_area::model::{ActiveView, ListingPhase, ViewFailure};
use view_host::view_area::{ViewArea, ViewAreaMessage};
use view_host::{Assets, reduce};
use view_model::node::{Align, Layout, ViewNode};
use view_model::palette::ThemeChoice;
use view_model::tokens::{TextSize, Tone, Weight};

#[derive(Debug, Clone, PartialEq)]
enum TestMessage {
    Frame(FrameMessage),
    View(ViewAreaMessage),
}

fn path() -> LocationPath {
    LocationPath {
        style: PathStyle::Unix,
        root: "/".to_owned(),
        segments: vec!["home".to_owned(), "ana".to_owned()],
    }
}

fn frame_state() -> FrameState {
    let mut frame = FrameState::new(DisplaySettings::default());
    frame.pane.location = Some(Location {
        path: path(),
        writability: Writability::Writable,
    });
    frame.pane.listing = ListingSummary {
        item_count: 3,
        ..Default::default()
    };
    frame.home = Some(path());
    frame.places = vec![Place::from_parts(PlaceKind::Home, path(), "Home")];
    frame
}

fn text(value: &str) -> ViewNode {
    ViewNode::Text {
        value: value.to_owned(),
        size: TextSize::Md,
        tone: Tone::Default,
        weight: Weight::Regular,
        wrap: false,
        sizing: Default::default(),
    }
}

fn button() -> ViewNode {
    ViewNode::Button {
        label: Some("Behind".to_owned()),
        icon: None,
        style: view_model::node::ButtonStyle::Primary,
        on_press: Some(
            view_model::action::Action::new(std::collections::BTreeMap::from([(
                view_model::action::ActionKey::Name("type".to_owned()),
                view_model::action::ActionValue::String("behind".to_owned()),
            )]))
            .expect("valid action"),
        ),
        size: Default::default(),
    }
}

fn area_with(definition: ViewNode) -> ViewArea {
    let now = Instant::now();
    let mut area = ViewArea::new(now);
    area.set_listing(ListingPhase::Complete);
    area.set_definition(
        definition,
        view_host::view_area::model::ViewSource {
            plugin: PluginRef::new("demo"),
            plugin_name: "Demo plugin".to_owned(),
            view_title: "Demo view".to_owned(),
        },
    );
    area
}

fn simple_area() -> ViewArea {
    area_with(ViewNode::Column(Layout {
        gap: None,
        align: Align::Start,
        padding: None,
        children: vec![text("Hello"), button()],
        ..Layout::default()
    }))
}

fn failure() -> ViewFailure {
    ViewFailure {
        plugin: PluginRef::new("notes"),
        plugin_name: "Notes".to_owned(),
        view_title: "All notes".to_owned(),
        reason: "The plugin panicked".to_owned(),
    }
}

fn view_message(message: ViewAreaMessage) -> TestMessage {
    TestMessage::View(message)
}

fn render<'a>(
    frame: &'a FrameState,
    assets: &'a Assets,
    area: &'a ViewArea,
) -> Simulator<'a, TestMessage> {
    let map: &'static dyn Fn(ViewAreaMessage) -> TestMessage = &view_message;
    let area_element = area.view(frame, assets, map, None);
    Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        view_host::view(frame, assets, area_element, TestMessage::Frame),
    )
}

#[test]
fn every_view_area_state_renders_in_both_themes() {
    let assets = Assets::load().expect("assets");
    let now = Instant::now();

    for theme in [ThemeChoice::Light, ThemeChoice::Dark] {
        let mut base = frame_state();
        base.settings.theme = theme;

        let no_match = {
            let mut frame = base.clone();
            frame.pane.filter = "txt".to_owned();
            frame.pane.listing.item_count = 0;
            frame
        };
        let empty = {
            let mut frame = base.clone();
            frame.pane.listing.item_count = 0;
            frame
        };

        let cases: Vec<(FrameState, ViewArea, &str)> = vec![
            (
                base.clone(),
                {
                    let mut area = ViewArea::new(now);
                    area.set_listing(ListingPhase::Pending { since: now });
                    area
                },
                "Home",
            ),
            (
                base.clone(),
                {
                    let mut area = ViewArea::new(now);
                    area.set_listing(ListingPhase::Pending { since: now });
                    area.update(ViewAreaMessage::Tick(now + Duration::from_secs(1)), false);
                    area
                },
                "Loading…",
            ),
            (
                empty,
                {
                    let mut area = ViewArea::new(now);
                    area.set_listing(ListingPhase::Complete);
                    area
                },
                "This folder is empty",
            ),
            (
                no_match,
                {
                    let mut area = ViewArea::new(now);
                    area.set_listing(ListingPhase::Complete);
                    area
                },
                "No items match \"txt\"",
            ),
            (
                base.clone(),
                {
                    let mut area = ViewArea::new(now);
                    area.set_listing(ListingPhase::Failed(
                        engine_core::error::EngineError::Cancelled,
                    ));
                    area
                },
                "Opening this folder was cancelled",
            ),
            (
                base.clone(),
                {
                    let mut area = ViewArea::new(now);
                    area.set_listing(ListingPhase::Complete);
                    area.set_view(ActiveView::Failed(failure()));
                    area
                },
                "Notes",
            ),
            (
                base.clone(),
                {
                    let mut area = ViewArea::new(now);
                    area.set_listing(ListingPhase::Complete);
                    area.set_view(ActiveView::NoViews {
                        plugin_dir: Some("/plugins".to_owned()),
                    });
                    area
                },
                "No views available for this folder",
            ),
            (
                base.clone(),
                area_with(text("Hello content")),
                "Hello content",
            ),
        ];

        for (frame, area, expected) in cases {
            let mut ui = render(&frame, &assets, &area);
            assert!(ui.find(expected).is_ok(), "{theme:?}: missing {expected:?}");
        }
    }
}

#[test]
fn every_dialog_renders_in_both_themes() {
    let assets = Assets::load().expect("assets");
    let requests = [
        (
            DialogRequest::NewFolder {
                name: "New folder".to_owned(),
            },
            "Create",
        ),
        (
            DialogRequest::Rename {
                name: "report.pdf".to_owned(),
                is_folder: false,
            },
            "Rename",
        ),
        (
            DialogRequest::DeletePermanently {
                count: 1,
                names: vec!["a".to_owned()],
            },
            "Delete permanently",
        ),
        (
            DialogRequest::NoTrash {
                count: 2,
                names: vec!["a".to_owned(), "b".to_owned()],
            },
            "This location has no Trash",
        ),
    ];

    for theme in [ThemeChoice::Light, ThemeChoice::Dark] {
        for (request, expected) in &requests {
            let mut frame = frame_state();
            frame.settings.theme = theme;
            let _ = reduce(
                &mut frame,
                FrameMessage::Host(HostUpdate::OpenDialog(request.clone())),
            );
            let area = simple_area();
            let mut ui = render(&frame, &assets, &area);
            assert!(
                ui.find(*expected).is_ok(),
                "{theme:?}: missing {expected:?}"
            );
        }
    }
}

#[test]
fn a_notification_with_details_and_the_drawer_render() {
    let assets = Assets::load().expect("assets");

    for theme in [ThemeChoice::Light, ThemeChoice::Dark] {
        let mut frame = frame_state();
        frame.settings.theme = theme;
        let now = Instant::now();
        let id = frame.notifications.push(NotificationSpec {
            text: "Copied 2 items".to_owned(),
            tone: Tone::Success,
            details: vec![DetailLine {
                path: "docs/a.txt".to_owned(),
                reason: "Permission denied".to_owned(),
            }],
            raised_at: now,
        });
        frame.notifications.toggle(id);
        frame.diagnostics.open = true;
        frame.diagnostics.set_rows(vec![DiagnosticRow {
            plugin: Some(PluginRef::new("notes")),
            plugin_label: "Notes".to_owned(),
            view: Some("All notes".to_owned()),
            phase: Some("render".to_owned()),
            message: "a diagnostic message".to_owned(),
            time_ms: 0,
        }]);

        let area = simple_area();
        let mut ui = render(&frame, &assets, &area);
        for needle in [
            "Copied 2 items",
            "Details",
            "docs/a.txt — Permission denied",
            "Diagnostics",
            "Retry Notes",
            "a diagnostic message",
        ] {
            assert!(ui.find(needle).is_ok(), "{theme:?}: missing {needle:?}");
        }
    }
}

#[test]
fn the_view_failed_buttons_emit_their_messages() {
    let assets = Assets::load().expect("assets");
    let frame = frame_state();
    let now = Instant::now();
    let mut area = ViewArea::new(now);
    area.set_listing(ListingPhase::Complete);
    area.set_view(ActiveView::Failed(failure()));

    let messages = {
        let mut ui = render(&frame, &assets, &area);
        assert!(ui.click("Retry").is_ok());
        assert!(ui.click("Use default explorer").is_ok());
        assert!(ui.click("Details").is_ok());
        ui.into_messages().collect::<Vec<_>>()
    };

    assert!(messages.contains(&TestMessage::View(ViewAreaMessage::Retry)));
    assert!(messages.contains(&TestMessage::View(ViewAreaMessage::UseDefaultExplorer)));
    assert!(messages.contains(&TestMessage::View(ViewAreaMessage::Details)));

    let mut outputs = Vec::new();
    for message in messages {
        if let TestMessage::View(message) = message {
            outputs.push(area.update(message, false));
        }
    }
    assert!(
        outputs.contains(&view_host::view_area::ViewAreaOutput::Request(
            HostRequest::RetryPlugin(PluginRef::new("notes"))
        ))
    );
    assert!(
        outputs.contains(&view_host::view_area::ViewAreaOutput::Request(
            HostRequest::UseDefaultExplorer
        ))
    );
    assert!(
        outputs.contains(&view_host::view_area::ViewAreaOutput::Frame(
            FrameMessage::OpenDiagnostics
        ))
    );
}

#[test]
fn clicking_create_in_the_new_folder_dialog_submits_it() {
    let assets = Assets::load().expect("assets");
    let mut frame = frame_state();
    let _ = reduce(
        &mut frame,
        FrameMessage::Host(HostUpdate::OpenDialog(DialogRequest::NewFolder {
            name: "Holiday photos".to_owned(),
        })),
    );
    let area = simple_area();
    let messages = {
        let mut ui = render(&frame, &assets, &area);
        assert!(ui.click("Create").is_ok(), "the Create button is clickable");
        ui.into_messages().collect::<Vec<_>>()
    };

    assert_eq!(
        messages,
        vec![TestMessage::Frame(FrameMessage::Dialog(
            view_host::frame::dialog::DialogMessage::Submit
        ))],
        "the Create button must emit exactly one dialog Submit"
    );
}

#[test]
fn clicking_create_works_at_the_real_window_size_without_views() {
    let assets = Assets::load().expect("assets");
    let mut frame = frame_state();
    let _ = reduce(
        &mut frame,
        FrameMessage::Host(HostUpdate::OpenDialog(DialogRequest::NewFolder {
            name: "Holiday photos".to_owned(),
        })),
    );
    let now = Instant::now();
    let mut area = ViewArea::new(now);
    area.set_listing(ListingPhase::Complete);
    area.set_view(ActiveView::NoViews {
        plugin_dir: Some("/home/v/.config/morph/plugins".to_owned()),
    });

    let map: &'static dyn Fn(ViewAreaMessage) -> TestMessage = &view_message;
    let area_element = area.view(&frame, &assets, map, None);
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(1024.0, 699.0),
        view_host::view(&frame, &assets, area_element, TestMessage::Frame),
    );

    assert!(ui.find("Create").is_ok(), "the dialog is on screen");
    assert!(ui.click("Create").is_ok(), "the Create button is clickable");
    let messages = ui.into_messages().collect::<Vec<_>>();
    assert!(
        messages.contains(&TestMessage::Frame(FrameMessage::Dialog(
            view_host::frame::dialog::DialogMessage::Submit
        ))),
        "the Create button must emit a dialog Submit, got {messages:?}"
    );
}

#[test]
fn typing_then_clicking_create_submits_the_dialog() {
    let assets = Assets::load().expect("assets");
    let mut frame = frame_state();
    let _ = reduce(
        &mut frame,
        FrameMessage::Host(HostUpdate::OpenDialog(DialogRequest::NewFolder {
            name: "New folder".to_owned(),
        })),
    );
    let area = simple_area();
    let messages = {
        let mut ui = render(&frame, &assets, &area);
        // Click the field so it takes focus, then type a new name and press
        // Create, exactly as a person does.
        assert!(
            ui.click(iced::widget::Id::from("morph.dialog-name"))
                .is_ok(),
            "the name field is clickable"
        );
        ui.typewrite("holiday-photos");
        assert!(ui.click("Create").is_ok(), "the Create button is clickable");
        ui.into_messages().collect::<Vec<_>>()
    };

    assert!(
        messages.iter().any(|message| matches!(
            message,
            TestMessage::Frame(FrameMessage::Dialog(DialogMessage::NameChanged(text)))
                if text.ends_with("holiday-photos")
        )),
        "typing reaches the dialog, got {messages:?}"
    );
    assert!(
        matches!(
            messages.last(),
            Some(TestMessage::Frame(FrameMessage::Dialog(
                DialogMessage::Submit
            )))
        ),
        "Create submits after typing, got {messages:?}"
    );
}

#[test]
fn a_dialog_blocks_the_toolbar_and_the_view_area() {
    let assets = Assets::load().expect("assets");
    let mut frame = frame_state();
    let _ = reduce(
        &mut frame,
        FrameMessage::Host(HostUpdate::OpenDialog(DialogRequest::NewFolder {
            name: "New folder".to_owned(),
        })),
    );
    let area = simple_area();
    let map: &'static dyn Fn(ViewAreaMessage) -> TestMessage = &view_message;
    let area_element = area.view(&frame, &assets, map, None);
    // The labelled toolbar (including the Assistant control) needs 1200 px.
    let mut ui = Simulator::with_size(
        Settings::default(),
        Size::new(1200.0, 760.0),
        view_host::view(&frame, &assets, area_element, TestMessage::Frame),
    );

    // The toolbar is icons only now, so the clickable text left is the path
    // bar's crumbs and the sidebar's places: neither may react.
    let _ = ui.click("Home");
    let messages = ui.into_messages().collect::<Vec<_>>();

    assert!(
        !messages.iter().any(|message| matches!(
            message,
            TestMessage::Frame(FrameMessage::CrumbPressed { .. })
                | TestMessage::Frame(FrameMessage::PlacePressed { .. })
        )),
        "the frame must not react to a press under the dialog, got {messages:?}"
    );
    assert!(
        !messages
            .iter()
            .any(|message| matches!(message, TestMessage::View(ViewAreaMessage::Pressed { .. }))),
        "the view area must not react, got {messages:?}"
    );
}

#[test]
fn the_operation_text_and_cancel_button_work() {
    let assets = Assets::load().expect("assets");
    let mut frame = frame_state();
    frame.operation = Some(OperationStatus {
        kind: OperationLabel::Copy,
        items_total: 2,
        items_done: 1,
        bytes_total: 0,
        bytes_done: 0,
    });
    frame.queued_operations = 2;
    let area = simple_area();
    let mut ui = render(&frame, &assets, &area);

    assert!(ui.find("Copying 2 items 50 % · +2 queued").is_ok());
    assert!(
        ui.click(iced::widget::Id::from("morph.cancel-operation"))
            .is_ok()
    );
    let messages = ui.into_messages().collect::<Vec<_>>();
    assert!(messages.contains(&TestMessage::Frame(FrameMessage::CancelOperation)));
}

/// Keeps the palette conversion helper exercised so an unused import fails the
/// gate rather than lingering.
#[test]
fn the_theme_helper_is_available() {
    let assets = Assets::load().expect("assets");
    let _ = color(assets.light.get(view_model::tokens::ColorToken::Background));
}

#[test]
fn an_open_diagnostics_drawer_has_its_retry_strip() {
    let assets = Assets::load().expect("assets");
    let mut frame = frame_state();
    frame.diagnostics.open = true;
    frame.diagnostics.set_rows(vec![
        DiagnosticRow {
            plugin: Some(PluginRef::new("notes")),
            plugin_label: "Notes".to_owned(),
            view: None,
            phase: None,
            message: "first".to_owned(),
            time_ms: 100,
        },
        DiagnosticRow {
            plugin: Some(PluginRef::new("other")),
            plugin_label: "Other".to_owned(),
            view: None,
            phase: None,
            message: "second".to_owned(),
            time_ms: 200,
        },
    ]);
    let area = simple_area();
    let mut ui = render(&frame, &assets, &area);
    assert!(ui.find("Retry Other").is_ok());
    assert!(ui.find("Retry Notes").is_ok());
}

#[test]
fn an_empty_drawer_says_no_diagnostics() {
    let assets = Assets::load().expect("assets");
    let mut frame = frame_state();
    frame.diagnostics.open = true;
    let area = simple_area();
    let mut ui = render(&frame, &assets, &area);
    assert!(ui.find("No diagnostics").is_ok());
}

#[test]
fn the_clear_filter_button_reaches_the_frame() {
    let assets = Assets::load().expect("assets");
    let mut frame = frame_state();
    frame.pane.filter = "txt".to_owned();
    frame.pane.listing.item_count = 0;

    let now = Instant::now();
    let mut area = ViewArea::new(now);
    area.set_listing(ListingPhase::Complete);

    let messages = {
        let mut ui = render(&frame, &assets, &area);
        assert!(ui.find("No items match \"txt\"").is_ok());
        assert!(ui.click("Clear filter").is_ok());
        ui.into_messages().collect::<Vec<_>>()
    };

    assert!(messages.contains(&TestMessage::View(ViewAreaMessage::ClearFilter)));
    assert_eq!(
        area.update(ViewAreaMessage::ClearFilter, false),
        view_host::view_area::ViewAreaOutput::Frame(FrameMessage::ClearFilter)
    );
}

#[test]
fn the_open_plugin_folder_button_reaches_the_host() {
    let assets = Assets::load().expect("assets");
    let frame = frame_state();
    let now = Instant::now();
    let mut area = ViewArea::new(now);
    area.set_listing(ListingPhase::Complete);
    area.set_view(ActiveView::NoViews {
        plugin_dir: Some("/plugins".to_owned()),
    });

    let messages = {
        let mut ui = render(&frame, &assets, &area);
        assert!(ui.find("No views available for this folder").is_ok());
        assert!(ui.find("/plugins").is_ok());
        assert!(ui.click("Open plugin folder").is_ok());
        ui.into_messages().collect::<Vec<_>>()
    };

    assert!(messages.contains(&TestMessage::View(ViewAreaMessage::OpenPluginDirectory)));
    assert_eq!(
        area.update(ViewAreaMessage::OpenPluginDirectory, false),
        view_host::view_area::ViewAreaOutput::Request(HostRequest::OpenPluginDirectory)
    );
}

#[test]
fn a_partial_listing_draws_the_two_pixel_progress_line() {
    let assets = Assets::load().expect("assets");

    let content_y = |phase: ListingPhase| {
        let frame = frame_state();
        let now = Instant::now();
        let mut area = ViewArea::new(now);
        area.set_listing(phase);
        area.set_definition(
            text("Content row"),
            view_host::view_area::model::ViewSource {
                plugin: PluginRef::new("demo"),
                plugin_name: "Demo plugin".to_owned(),
                view_title: "Demo view".to_owned(),
            },
        );
        let mut ui = render(&frame, &assets, &area);
        ui.find("Content row").expect("content text").bounds().y
    };

    // A partial listing reserves the 2 px accent line above the content; a
    // complete one does not, so the same Definition sits 2 px higher.
    let partial = content_y(ListingPhase::Partial);
    let complete = content_y(ListingPhase::Complete);
    assert!(
        (partial - complete - 2.0).abs() < 0.01,
        "the progress line must shift the content by exactly 2 px: partial {partial}, complete {complete}"
    );
}
