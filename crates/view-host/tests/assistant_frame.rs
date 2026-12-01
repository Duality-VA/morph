//! Iced-test geometry for the assistant panel (Requirement 3 and 4).
//!
//! Checkpoint 1's evidence: docked bounds at the default window, overlay bounds
//! at 900 px with a 360 px sidebar, unchanged frame geometry, notifications
//! left of the panel, the diagnostics drawer clipped to the view region and the
//! toolbar control's pressed state.

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use iced::widget::text;
use iced_test::core::{Settings, Size};
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::assistant::{
    ContextItem, HistoryRow, PanelMessage, PanelPopover, PanelScreen, PanelState,
};
use view_host::frame::diagnostics::DiagnosticRow;
use view_host::frame::message::FrameMessage;
use view_host::frame::notify::NotificationSpec;
use view_host::frame::state::{
    DisplaySettings, FocusRegion, FrameState, ListingSummary, Location, LocationPath, PathStyle,
    Place, PlaceKind, Writability,
};
use view_host::frame::toolbar;
use view_host::frame::view;
use view_model::assistant::{Connection, ConnectionId, ConversationId, Mode, Provider};
use view_model::attachment::{AttachmentKind, ImageType};
use view_model::tokens::Tone;

const TITLE: &str = "Connect a model to use the assistant";

fn path() -> LocationPath {
    LocationPath {
        style: PathStyle::Unix,
        root: "/".to_owned(),
        segments: vec!["home".to_owned(), "ana".to_owned()],
    }
}

fn state(open: bool, sidebar: u16) -> FrameState {
    let path = path();
    let mut state = FrameState::new(DisplaySettings::default());
    state.settings.sidebar_width = view_host::SidebarWidth::clamped(sidebar);
    state.home = Some(path.clone());
    state.places = vec![Place::from_parts(PlaceKind::Home, path.clone(), "Home")];
    state.pane.location = Some(Location {
        path,
        writability: Writability::Writable,
    });
    state.pane.listing = ListingSummary {
        item_count: 1,
        ..Default::default()
    };
    state.focus = FocusRegion::ViewArea;
    state.assistant = PanelState {
        open,
        screen: PanelScreen::Empty,
        ..PanelState::default()
    };
    state
}

fn simulator<'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    size: (f32, f32),
) -> Simulator<'a, FrameMessage> {
    Simulator::with_size(
        Settings::default(),
        Size::new(size.0, size.1),
        view(state, assets, text("view area").into(), |message| message),
    )
}

fn title_bounds(state: &FrameState, assets: &Assets, size: (f32, f32)) -> iced::Rectangle {
    let mut ui = simulator(state, assets, size);
    ui.find(TITLE).expect("the Empty_State title").bounds()
}

const WINDOW: (f32, f32) = (1200.0, 760.0);
const DAY_MS: i64 = 86_400_000;

fn chat_state(screen: PanelScreen) -> FrameState {
    let mut state = state(true, 220);
    state.assistant.screen = screen;
    let id = ConnectionId::from_bytes([7; 16]);
    state.assistant.chat.set_connections(
        vec![Connection {
            id,
            label: "Work".to_owned(),
            provider: Provider::OpenAi,
            base_url: "https://secret.example.invalid/v1".to_owned(),
            model_id: "model-secret".to_owned(),
        }],
        Some(id),
    );
    state
}

fn item(name: &str, kind: Option<AttachmentKind>, size: Option<u64>) -> ContextItem {
    ContextItem {
        key: name.to_owned(),
        name: name.to_owned(),
        is_folder: kind.is_none(),
        size,
        kind,
    }
}

fn history_row(title: &str, changed_at_ms: i64) -> HistoryRow {
    HistoryRow {
        id: Some(ConversationId::from_bytes([9; 16])),
        title: title.to_owned(),
        mode: Mode::Assist,
        changed_at_ms,
        damaged: false,
        project: None,
    }
}

#[test]
fn the_panel_docks_at_the_stored_width_at_the_default_window() {
    let assets = Assets::load().expect("assets load");
    let state = state(true, 220);

    let title = title_bounds(&state, &assets, (1200.0, 760.0));
    // The panel docks at its stored width, so its column starts at
    // 1200 - 460 = 740 and the empty state centers its title inside it.
    assert!(
        (820.0..=950.0).contains(&title.x),
        "docked panel title starts at {}",
        title.x
    );
    assert!(
        title.x + title.width <= 1200.0,
        "the panel stays inside the window"
    );
}

#[test]
fn the_panel_overlays_at_900_px_with_a_360_px_sidebar() {
    let assets = Assets::load().expect("assets load");
    let state = state(true, 360);

    let title = title_bounds(&state, &assets, (900.0, 560.0));
    // The overlay is exactly the minimum width, so its column starts at
    // 900 - PANEL_MIN_WIDTH and the empty state centers its title inside it.
    let start = 900.0 - f32::from(view_host::frame::assistant::PANEL_MIN_WIDTH);
    assert!(
        (start..=start + 150.0).contains(&title.x),
        "overlay panel title starts at {}",
        title.x
    );
    assert!(
        title.x + title.width <= 900.0,
        "the overlay stays inside the window"
    );
}

#[test]
fn opening_the_panel_changes_no_toolbar_path_sidebar_or_status_geometry() {
    let assets = Assets::load().expect("assets load");
    let closed = state(false, 220);
    let open = state(true, 220);

    let mut closed_ui = simulator(&closed, &assets, (1200.0, 760.0));
    let mut open_ui = simulator(&open, &assets, (1200.0, 760.0));

    // The filter box is gone: Ctrl+F turns the breadcrumb bar itself into the
    // search field, so `Home` is what covers the path bar here.
    for selector in ["Home", "New folder", "1 item"] {
        let closed_bounds = closed_ui
            .find(selector)
            .unwrap_or_else(|_| panic!("{selector} in the closed frame"))
            .bounds();
        let open_bounds = open_ui
            .find(selector)
            .unwrap_or_else(|_| panic!("{selector} in the open frame"))
            .bounds();
        assert_eq!(
            closed_bounds, open_bounds,
            "{selector} must not move when the panel opens"
        );
    }
}

#[test]
fn notifications_sit_left_of_the_panel_and_diagnostics_stay_in_the_view() {
    let assets = Assets::load().expect("assets load");
    let mut state = state(true, 220);
    let now = Instant::now();
    state.notifications.push(NotificationSpec {
        text: "Moved 3 items to Trash".to_owned(),
        tone: Tone::Success,
        details: Vec::new(),
        raised_at: now,
    });
    state.diagnostics.open = true;
    state.diagnostics.set_rows(vec![DiagnosticRow {
        plugin: None,
        plugin_label: "Notes".to_owned(),
        view: None,
        phase: None,
        message: "The plugin panicked once".to_owned(),
        time_ms: 1,
    }]);

    let mut ui = simulator(&state, &assets, (1200.0, 760.0));
    let title = ui.find(TITLE).expect("the Empty_State title").bounds();
    let panel_left = title.x - 18.0;

    let notification = ui
        .find("Moved 3 items to Trash")
        .expect("the notification")
        .bounds();
    assert!(
        notification.x + notification.width <= panel_left,
        "notification at {notification:?} overlaps the panel starting at {panel_left}"
    );

    let diagnostic = ui
        .find("The plugin panicked once")
        .expect("the diagnostics row")
        .bounds();
    assert!(
        diagnostic.x + diagnostic.width <= panel_left,
        "diagnostic at {diagnostic:?} is outside the view region ending at {panel_left}"
    );
}

#[test]
fn the_toolbar_assistant_control_is_pressed_while_open() {
    let assets = Assets::load().expect("assets load");
    let open = state(true, 220);
    let closed = state(false, 220);

    assert!(toolbar::assistant_active(&open));
    assert!(!toolbar::assistant_active(&closed));
    assert_eq!(toolbar::assistant_tooltip(), "Assistant (Ctrl+Shift+A)");
    assert_eq!(toolbar::ASSISTANT_LABEL, "Assistant");

    let mut ui = simulator(&open, &assets, (1200.0, 760.0));
    let control = ui.find("Assistant").expect("the toolbar control");
    let bounds = control.bounds();
    assert!(
        // The toolbar sits directly under the custom title bar.
        bounds.y
            < f32::from(
                view_host::frame::metrics::TITLE_BAR_HEIGHT
                    + view_host::frame::metrics::TOOLBAR_HEIGHT
            ),
        "the first Assistant text is the toolbar control, at {bounds:?}"
    );
}

#[test]
fn selection_chip_names_one_entry_and_reports_the_attached_count() {
    let assets = Assets::load().expect("assets load");
    let mut state = chat_state(PanelScreen::Chat);
    state.assistant.context_items = vec![item("notes.txt", Some(AttachmentKind::Text), Some(64))];

    let mut ui = simulator(&state, &assets, WINDOW);
    ui.find("notes.txt")
        .expect("one selected entry is named on the chip");
    assert!(
        ui.find("1 selected").is_err(),
        "a single entry is named, not counted"
    );
    ui.find("\u{b7} 1 attached")
        .expect("the chip reports its one sent attachment");
}

#[test]
fn selection_chip_counts_many_entries_and_the_sent_ones() {
    let assets = Assets::load().expect("assets load");
    let mut state = chat_state(PanelScreen::Chat);
    state.assistant.context_items = vec![
        item("notes.txt", Some(AttachmentKind::Text), Some(64)),
        item("more.txt", Some(AttachmentKind::Text), Some(64)),
        item("pictures", None, None),
    ];

    let mut ui = simulator(&state, &assets, WINDOW);
    ui.find("3 selected").expect("the count replaces the name");
    ui.find("\u{b7} 2 attached")
        .expect("only the two sent entries are attached");
    assert!(
        ui.find("notes.txt").is_err(),
        "the chip does not name one of many entries"
    );
    drop(ui);

    // The view's selection count wins when it exceeds the bounded context list.
    state.pane.selection.count = 5;
    let mut ui = simulator(&state, &assets, WINDOW);
    ui.find("5 selected")
        .expect("the chip follows the status bar count");
    ui.click("5 selected").expect("the chip is clickable");
    let messages: Vec<_> = ui.into_messages().collect();
    assert!(
        messages.contains(&FrameMessage::Assistant(PanelMessage::ContextToggled)),
        "clicking the chip opens the context list: {messages:?}"
    );
}

#[test]
fn context_picker_spells_out_each_verdict() {
    let assets = Assets::load().expect("assets load");
    let mut state = chat_state(PanelScreen::Chat);
    state.assistant.popover = Some(PanelPopover::Context);
    let mut items: Vec<_> = (0..8)
        .map(|index| {
            item(
                &format!("file-{index}.txt"),
                Some(AttachmentKind::Text),
                Some(64),
            )
        })
        .collect();
    items.push(item("pictures", None, None));
    items.push(item(
        "photo.png",
        Some(AttachmentKind::Image(ImageType::Png)),
        Some(64),
    ));
    items.push(item(
        "huge.txt",
        Some(AttachmentKind::Text),
        Some(300 * 1024),
    ));
    items.push(item("overflow.txt", Some(AttachmentKind::Text), Some(64)));
    state.assistant.context_items = items;

    let mut ui = simulator(&state, &assets, WINDOW);
    ui.find("Selected in the view (12)")
        .expect("the picker lists every context entry");
    for (label, description) in [
        ("attached", "sent"),
        ("by path", "folder"),
        (
            "not supported: this model does not read images",
            "unsupported kind",
        ),
        ("too large to attach (over 256 KiB)", "oversize file"),
        ("limit of attachments reached", "over the limit"),
    ] {
        ui.find(label)
            .unwrap_or_else(|_| panic!("the {description} verdict reads {label:?}"));
    }
}

#[test]
fn effort_picker_uses_the_catalog_levels_and_their_hints() {
    let assets = Assets::load().expect("assets load");
    let mut state = chat_state(PanelScreen::Chat);
    state.assistant.popover = Some(PanelPopover::Effort);
    state.assistant.efforts = vec![
        "low".to_owned(),
        "custom-effort".to_owned(),
        "high".to_owned(),
    ];
    state.assistant.effort = "stale".to_owned();

    let mut ui = simulator(&state, &assets, WINDOW);
    for level in ["Reasoning effort", "low", "custom-effort", "high"] {
        ui.find(level)
            .unwrap_or_else(|_| panic!("{level} from the catalog in the picker"));
    }
    ui.find("Quick, light reasoning").expect("the low hint");
    ui.find("Deeper reasoning").expect("the high hint");
    assert!(
        ui.find("Provider default").is_err(),
        "no default level is invented when the catalog has levels"
    );
    assert!(
        ui.find("stale").is_err(),
        "a stale choice falls back to the first catalog level"
    );

    ui.click("high").expect("the high row is clickable");
    let messages: Vec<_> = ui.into_messages().collect();
    assert!(
        messages.contains(&FrameMessage::Assistant(PanelMessage::EffortChosen(
            "high".to_owned()
        ))),
        "the row chooses its catalog level: {messages:?}"
    );
}

#[test]
fn history_groups_rows_by_age_in_order() {
    let assets = Assets::load().expect("assets load");
    let mut state = chat_state(PanelScreen::History);
    let now = i64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock is after the epoch")
            .as_millis(),
    )
    .expect("epoch milliseconds fit in i64");
    state.assistant.history.rows = vec![
        history_row("Today one", now - 60 * 60 * 1000),
        history_row("Today two", now - 2 * 60 * 60 * 1000),
        history_row("Week one", now - 2 * DAY_MS),
        history_row("Old one", 0),
    ];

    let mut ui = simulator(&state, &assets, WINDOW);
    let mut top = |label: &str| -> f32 {
        ui.find(label)
            .unwrap_or_else(|_| panic!("{label} in the History screen"))
            .bounds()
            .y
    };
    assert!(top("Today") < top("Today one"));
    assert!(top("Today one") < top("Today two"));
    assert!(top("Today two") < top("Last 7 days"));
    assert!(top("Last 7 days") < top("Week one"));
    assert!(top("Week one") < top("Older"));
    assert!(top("Older") < top("Old one"));
}

#[test]
fn connection_row_shows_only_the_configured_name() {
    let assets = Assets::load().expect("assets load");
    let state = chat_state(PanelScreen::Settings);

    let mut ui = simulator(&state, &assets, WINDOW);
    ui.find("Work").expect("the connection's friendly name");
    ui.find("Active").expect("the active connection marker");
    assert!(
        ui.find("https://secret.example.invalid/v1").is_err(),
        "the row does not show the stored URL"
    );
    assert!(
        ui.find("model-secret").is_err(),
        "the row does not show the model id"
    );
    assert!(
        ui.find("OpenAI").is_err(),
        "the row does not repeat the provider's name"
    );
}
