//! Iced-test geometry for the assistant panel (Requirement 3 and 4).
//!
//! Checkpoint 1's evidence: docked bounds at the default window, overlay bounds
//! at 900 px with a 360 px sidebar, unchanged frame geometry, notifications
//! left of the panel, the diagnostics drawer clipped to the view region and the
//! toolbar control's pressed state.

use std::time::Instant;

use iced::widget::text;
use iced_test::core::{Settings, Size};
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::assistant::{PanelScreen, PanelState};
use view_host::frame::diagnostics::DiagnosticRow;
use view_host::frame::message::FrameMessage;
use view_host::frame::notify::NotificationSpec;
use view_host::frame::state::{
    DisplaySettings, FocusRegion, FrameState, ListingSummary, Location, LocationPath, PathStyle,
    Place, PlaceKind, Writability,
};
use view_host::frame::toolbar;
use view_host::frame::view;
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
    state.pane.listing = ListingSummary { item_count: 1 };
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

#[test]
fn the_panel_docks_at_the_stored_width_at_the_default_window() {
    let assets = Assets::load().expect("assets load");
    let state = state(true, 220);

    let title = title_bounds(&state, &assets, (1200.0, 760.0));
    // 1200 - 380 = 820. The empty state centers its column in the panel.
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
    // 900 - 300 = 600. The overlay is exactly 300 px wide.
    assert!(
        (600.0..=750.0).contains(&title.x),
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

    for selector in ["Home", "Filter…", "New folder", "1 item"] {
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
        bounds.y < f32::from(view_host::frame::metrics::TOOLBAR_HEIGHT),
        "the first Assistant text is the toolbar control, at {bounds:?}"
    );
}
