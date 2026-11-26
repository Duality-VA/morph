//! Headless smoke tests for the real Iced frame.

use iced::widget::text;
use iced_test::core::{Settings, Size};
use iced_test::simulator::Simulator;

use view_host::Assets;
use view_host::frame::message::FrameMessage;
use view_host::frame::state::{
    DisplaySettings, FrameState, ListingSummary, Location, LocationPath, PathStyle, Place,
    PlaceKind, Writability,
};
use view_host::frame::toolbar::ToolbarControl;
use view_host::frame::view;
use view_model::palette::ThemeChoice;
use view_model::tokens::FontScale;

fn home() -> LocationPath {
    LocationPath {
        style: PathStyle::Unix,
        root: "/".to_owned(),
        segments: vec!["home".to_owned(), "ana".to_owned()],
    }
}

fn state() -> FrameState {
    let path = home();
    let mut state = FrameState::new(DisplaySettings::default());
    state.home = Some(path.clone());
    state.places = vec![Place::from_parts(PlaceKind::Home, path.clone(), "Home")];
    state.pane.location = Some(Location {
        path,
        writability: Writability::Writable,
    });
    state.pane.listing = ListingSummary { item_count: 1 };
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

#[test]
fn the_frame_builds_at_the_minimum_size_and_finds_its_text() {
    let assets = Assets::load().expect("assets load");
    let state = state();
    let mut ui = simulator(&state, &assets, (900.0, 560.0));

    assert!(ui.find("Home").is_ok(), "Home should be visible");
    assert!(
        ui.find("1 item").is_ok(),
        "the status item count should be visible"
    );
}

#[test]
fn the_frame_builds_in_both_themes_and_every_font_scale() {
    let assets = Assets::load().expect("assets load");

    for theme in [ThemeChoice::Light, ThemeChoice::Dark] {
        for percent in FontScale::STEPS {
            let mut state = state();
            state.settings.theme = theme;
            state.settings.font_scale = FontScale::new(percent).expect("step");
            let mut ui = simulator(&state, &assets, (900.0, 560.0));

            assert!(ui.find("Home").is_ok(), "{theme:?} at {percent} %");
            assert!(ui.find("1 item").is_ok(), "{theme:?} at {percent} %");
        }
    }
}

#[test]
fn an_enabled_toolbar_control_yields_its_message() {
    let assets = Assets::load().expect("assets load");
    let state = state();
    let mut ui = simulator(&state, &assets, (1200.0, 760.0));

    assert!(
        ui.click("New folder").is_ok(),
        "the labelled New folder control should be clickable"
    );
    let messages = ui.into_messages().collect::<Vec<_>>();
    assert!(
        messages.contains(&FrameMessage::Toolbar(ToolbarControl::NewFolder)),
        "expected New folder, got {messages:?}"
    );
}

#[test]
fn a_disabled_toolbar_control_yields_nothing() {
    let assets = Assets::load().expect("assets load");
    let state = state();
    let mut ui = simulator(&state, &assets, (1200.0, 760.0));

    assert!(
        ui.click("Cut").is_ok(),
        "the disabled control is still drawn"
    );
    let messages = ui.into_messages().collect::<Vec<_>>();
    assert!(messages.is_empty(), "disabled Cut produced {messages:?}");
}
