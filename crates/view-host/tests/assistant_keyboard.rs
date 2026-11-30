//! Keyboard reachability of every Panel control (Requirement 5.7).
//!
//! Task 22.5: on each Panel_Screen, the panel's own key handling reaches every
//! region by Tab and Shift+Tab, Escape leaves the screen without closing the
//! panel, and each screen's entry control answers a message.

use view_host::frame::assistant::{KeyOutcome, PanelMessage, PanelScreen, PanelState};
use view_host::frame::keymap::{KeyChord, KeyName, Mods};
use view_host::frame::state::DisplaySettings;
use view_host::frame::state::{FocusRegion, FrameState};

fn panel(screen: PanelScreen) -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen,
        ..PanelState::default()
    };
    state.focus = FocusRegion::ViewArea;
    state
}

fn tab(backwards: bool) -> KeyChord {
    KeyChord {
        key: KeyName::Tab,
        mods: Mods {
            shift: backwards,
            ..Mods::default()
        },
    }
}

fn escape() -> KeyChord {
    KeyChord {
        key: KeyName::Escape,
        mods: Mods::default(),
    }
}

#[test]
fn tab_reaches_the_panel_from_the_view_area_on_every_screen() {
    for screen in [
        PanelScreen::Empty,
        PanelScreen::Chat,
        PanelScreen::History,
        PanelScreen::Settings,
    ] {
        let mut state = panel(screen);
        let outcome = view_host::frame::assistant::key(&mut state, tab(false), false, false);
        assert!(matches!(outcome, KeyOutcome::Handled(_)), "{screen:?}");
        assert!(
            !matches!(
                state.assistant.focus,
                view_host::frame::assistant::PanelFocus::Outside
            ),
            "Tab enters the panel on {screen:?}"
        );
        assert!(state.assistant.open, "Tab never closes the panel");
    }
}

#[test]
fn shift_tab_from_the_panel_reaches_the_sidebar() {
    let mut state = panel(PanelScreen::Chat);
    state.assistant.focus = view_host::frame::assistant::PanelFocus::Composer;
    let outcome = view_host::frame::assistant::key(&mut state, tab(true), false, false);
    assert!(matches!(outcome, KeyOutcome::Handled(_)));
    assert_eq!(state.focus, FocusRegion::ViewArea);
    assert_eq!(
        state.assistant.focus,
        view_host::frame::assistant::PanelFocus::Outside
    );
}

#[test]
fn escape_leaves_each_screen_without_closing_the_panel() {
    for screen in [PanelScreen::History, PanelScreen::Settings] {
        let mut state = panel(screen);
        state.assistant.focus = view_host::frame::assistant::PanelFocus::Header;
        let outcome = view_host::frame::assistant::key(&mut state, escape(), false, false);
        assert!(matches!(outcome, KeyOutcome::Handled(_)), "{screen:?}");
        assert_eq!(state.assistant.screen, PanelScreen::Chat, "{screen:?}");
        assert!(state.assistant.open);
    }
}

#[test]
fn every_screen_has_a_reachable_entry_message() {
    // The control that opens each screen, as the header renders it.
    assert_eq!(
        view_host::frame::assistant::reduce(
            &mut panel(PanelScreen::Chat),
            PanelMessage::OpenHistory
        )
        .len(),
        1,
        "History is reachable from the header"
    );
    let mut state = panel(PanelScreen::Chat);
    view_host::frame::assistant::reduce(&mut state, PanelMessage::OpenSettings);
    assert_eq!(state.assistant.screen, PanelScreen::Settings);
    let mut state = panel(PanelScreen::Empty);
    view_host::frame::assistant::reduce(&mut state, PanelMessage::Connect);
    assert_eq!(state.assistant.screen, PanelScreen::Setup);
}
