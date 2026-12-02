//! Uri_Actions and Open_With_Actions in the frame and the view area
//! (Requirements 37.4, 37.5, 49.4, 49.5 and 49.7, tasks 6.15 to 6.19).

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use iced::widget::text;
use iced_test::core::{Settings, Size};
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::dialog::{Dialog, DialogMessage, DialogRequest};
use view_host::frame::keymap::{KeyChord, KeyName, Mods};
use view_host::frame::message::{
    Effect, FrameMessage, HostRequest, HostUpdate, NotificationMessage,
};
use view_host::frame::notify::{NotificationAction, NotificationSpec};
use view_host::frame::state::{DisplaySettings, FrameState, PluginRef};
use view_host::frame::status::{open_with_text, uri_text};
use view_host::template::RoleLookup;
use view_host::view_area::action_tip_text;
use view_host::view_area::model::{ListingPhase, ViewSource};
use view_host::view_area::{ViewArea, ViewAreaMessage};
use view_model::action::{Action, ActionKey, ActionValue, HostAction, Role, SessionId};
use view_model::node::{ButtonStyle, Layout, ViewNode};
use view_model::tokens::Tone;

fn frame() -> FrameState {
    FrameState::new(DisplaySettings::default())
}

fn simulator<'a>(state: &'a FrameState, assets: &'a Assets) -> Simulator<'a, FrameMessage> {
    Simulator::with_size(
        Settings::default(),
        Size::new(900.0, 560.0),
        view_host::view(state, assets, text("view area").into(), |message| message),
    )
}

fn open_uri_dialog(state: &mut FrameState, uri: &str) {
    view_host::reduce(
        state,
        FrameMessage::Host(HostUpdate::OpenDialog(DialogRequest::OpenUri {
            plugin_name: "Games".to_owned(),
            uri: uri.to_owned(),
        })),
    );
}

// ---- 6.16: the confirmation dialog and the status note ----

#[test]
fn the_open_link_dialog_names_the_plugin_and_shows_the_whole_uri() {
    let assets = Assets::load().expect("assets");
    let uri = format!("https://example.org/{}", "a".repeat(300));
    let mut state = frame();
    open_uri_dialog(&mut state, &uri);

    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Open link?").is_ok());
    assert!(ui.find("Games wants to open:").is_ok());
    assert!(
        ui.find(uri.as_str()).is_ok(),
        "the full URI, not a cut copy"
    );
    assert!(ui.find("Open").is_ok());
    assert!(ui.find("Cancel").is_ok());
}

#[test]
fn open_asks_the_shell_once_and_cancel_asks_nothing() {
    let mut state = frame();
    open_uri_dialog(&mut state, "https://example.org/x");
    let cancelled = view_host::reduce(&mut state, FrameMessage::Dialog(DialogMessage::Cancel));
    assert!(state.dialog.is_none());
    assert!(cancelled.is_empty(), "{cancelled:?}");

    open_uri_dialog(&mut state, "https://example.org/x");
    let confirmed = view_host::reduce(&mut state, FrameMessage::Dialog(DialogMessage::Submit));
    assert_eq!(
        confirmed,
        vec![Effect::Request(HostRequest::ConfirmOpenUri)]
    );
}

#[test]
fn escape_cancels_the_open_link_dialog() {
    let mut state = frame();
    open_uri_dialog(&mut state, "https://example.org/x");
    let effects = view_host::reduce(
        &mut state,
        FrameMessage::Key {
            chord: KeyChord {
                key: KeyName::Escape,
                mods: Mods::default(),
            },
            repeat: false,
            captured: false,
        },
    );
    assert!(state.dialog.is_none());
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, Effect::Request(HostRequest::ConfirmOpenUri))),
        "{effects:?}"
    );
}

#[test]
fn clicking_open_in_the_dialog_submits_it() {
    let assets = Assets::load().expect("assets");
    let mut state = frame();
    open_uri_dialog(&mut state, "https://example.org/x");
    let mut ui = simulator(&state, &assets);
    ui.click("Open").expect("the confirm button");
    let produced: Vec<FrameMessage> = ui.into_messages().collect();
    assert!(
        produced.contains(&FrameMessage::Dialog(DialogMessage::Submit)),
        "{produced:?}"
    );
}

#[test]
fn the_status_note_cuts_a_long_uri_and_expires_after_five_seconds() {
    assert_eq!(uri_text("steam://run/12345"), "Opening steam://run/12345");
    let long = format!("https://example.org/{}", "b".repeat(200));
    let cut = uri_text(&long);
    assert_eq!(cut.chars().count(), 120);
    assert!(cut.ends_with('\u{2026}'));
    assert!(cut.starts_with("Opening https://example.org/"));

    let mut state = frame();
    let raised = Instant::now();
    view_host::reduce(
        &mut state,
        FrameMessage::Host(HostUpdate::StatusNote {
            text: uri_text("steam://run/1"),
            raised_at: raised,
        }),
    );
    assert!(state.status_note.is_some());
    view_host::reduce(
        &mut state,
        FrameMessage::Tick(raised + Duration::from_secs(4)),
    );
    assert!(state.status_note.is_some(), "still shown at four seconds");
    view_host::reduce(
        &mut state,
        FrameMessage::Tick(raised + Duration::from_secs(5)),
    );
    assert!(state.status_note.is_none(), "gone at five seconds");
}

#[test]
fn the_status_bar_draws_the_note() {
    let assets = Assets::load().expect("assets");
    let mut state = frame();
    view_host::reduce(
        &mut state,
        FrameMessage::Host(HostUpdate::StatusNote {
            text: open_with_text("proj-a", "zed"),
            raised_at: Instant::now(),
        }),
    );
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Opening proj-a in zed").is_ok());
}

// ---- 6.18: the Open_With dialog and the notification ----

fn open_with_dialog(state: &mut FrameState) {
    view_host::reduce(
        state,
        FrameMessage::Host(HostUpdate::OpenDialog(DialogRequest::OpenWith {
            plugin_name: "Projects".to_owned(),
            entry_name: "proj-a".to_owned(),
            display: "zed".to_owned(),
            program: "/usr/bin/zed".to_owned(),
        })),
    );
}

#[test]
fn the_open_with_dialog_names_the_plugin_entry_and_application() {
    let assets = Assets::load().expect("assets");
    let mut state = frame();
    open_with_dialog(&mut state);
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Open in zed?").is_ok());
    assert!(
        ui.find("Projects wants to open proj-a with zed (/usr/bin/zed)")
            .is_ok()
    );
    assert!(ui.find("Open").is_ok());
    assert!(ui.find("Cancel").is_ok());
}

#[test]
fn open_with_confirm_and_cancel_follow_the_same_rules() {
    let mut state = frame();
    open_with_dialog(&mut state);
    assert!(matches!(state.dialog, Some(Dialog::OpenWith(_))));
    assert!(view_host::reduce(&mut state, FrameMessage::Dialog(DialogMessage::Cancel)).is_empty());
    assert!(state.dialog.is_none());

    open_with_dialog(&mut state);
    assert_eq!(
        view_host::reduce(&mut state, FrameMessage::Dialog(DialogMessage::Submit)),
        vec![Effect::Request(HostRequest::ConfirmOpenWith)]
    );
}

#[test]
fn a_notification_control_raises_its_request_and_dismisses_the_notification() {
    let assets = Assets::load().expect("assets");
    let mut state = frame();
    view_host::reduce(
        &mut state,
        FrameMessage::Host(HostUpdate::NotifyWithAction {
            spec: NotificationSpec {
                text: "No application is configured for editor".to_owned(),
                tone: Tone::Warning,
                details: Vec::new(),
                raised_at: Instant::now(),
            },
            action: NotificationAction {
                label: "Settings".to_owned(),
                request: HostRequest::OpenSettingsFolder,
            },
        }),
    );
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("No application is configured for editor").is_ok());
    ui.click("Settings").expect("the control");
    let produced: Vec<FrameMessage> = ui.into_messages().collect();
    let id = state.notifications.iter().next().expect("one").id;
    assert!(
        produced.contains(&FrameMessage::Notification(NotificationMessage::Act(id))),
        "{produced:?}"
    );

    let effects = view_host::reduce(
        &mut state,
        FrameMessage::Notification(NotificationMessage::Act(id)),
    );
    assert_eq!(
        effects,
        vec![Effect::Request(HostRequest::OpenSettingsFolder)]
    );
    assert!(state.notifications.is_empty());
}

// ---- 6.15 and 6.19: tooltips ----

struct Roles(Option<&'static str>);

impl RoleLookup for Roles {
    fn label(&self, _role: Role) -> Option<&str> {
        self.0
    }
}

fn host_action(kind: &str, extra: &[(&str, &str)]) -> Action {
    let mut fields = BTreeMap::new();
    fields.insert(
        ActionKey::Name("type".to_owned()),
        ActionValue::String(kind.to_owned()),
    );
    for (key, value) in extra {
        fields.insert(
            ActionKey::Name((*key).to_owned()),
            ActionValue::String((*value).to_owned()),
        );
    }
    Action::new(fields).expect("an action")
}

#[test]
fn a_link_button_tooltip_is_the_full_uri() {
    let uri = format!("https://example.org/{}", "c".repeat(300));
    let action = HostAction::OpenUri { uri: uri.clone() }.to_action();
    assert_eq!(action_tip_text(&action, &Roles(None)), Some(uri));
}

#[test]
fn an_open_with_tooltip_names_the_application_or_says_none_is_configured() {
    let action = HostAction::OpenWith {
        id: SessionId::new("e1"),
        role: Role::Editor,
    }
    .to_action();
    assert_eq!(
        action_tip_text(&action, &Roles(Some("zed"))).as_deref(),
        Some("Open in zed")
    );
    assert_eq!(
        action_tip_text(&action, &Roles(None)).as_deref(),
        Some("No editor configured")
    );
}

#[test]
fn other_buttons_get_no_tooltip() {
    assert_eq!(
        action_tip_text(&host_action("notes.open", &[]), &Roles(None)),
        None
    );
    assert_eq!(
        action_tip_text(&host_action("host.open", &[("id", "e1")]), &Roles(None)),
        None
    );
}

fn button(action: Action) -> ViewNode {
    ViewNode::Button {
        label: Some("Launch".to_owned()),
        icon: None,
        style: ButtonStyle::Primary,
        on_press: Some(action),
        size: Default::default(),
    }
}

#[test]
fn a_button_with_a_tooltip_still_draws_and_presses() {
    let assets = Assets::load().expect("assets");
    for action in [
        HostAction::OpenUri {
            uri: "steam://run/1".to_owned(),
        }
        .to_action(),
        HostAction::OpenWith {
            id: SessionId::new("e1"),
            role: Role::Editor,
        }
        .to_action(),
    ] {
        let mut area = ViewArea::new(Instant::now());
        area.set_listing(ListingPhase::Complete);
        area.set_definition(
            ViewNode::Column(Layout {
                children: vec![button(action)],
                ..Layout::default()
            }),
            ViewSource {
                plugin: PluginRef::new("games"),
                plugin_name: "Games".to_owned(),
                view_title: "Games".to_owned(),
            },
        );
        let mut frame = frame();
        frame.pane.listing.item_count = 3;
        let map = |message: ViewAreaMessage| message;
        let mut ui = Simulator::with_size(
            Settings::default(),
            Size::new(900.0, 560.0),
            area.view_with_lookups(
                &frame,
                &assets,
                &map,
                None,
                &view_host::template::NO_THUMBS,
                &Roles(Some("zed")),
            ),
        );
        ui.click("Launch").expect("the button");
        let produced: Vec<ViewAreaMessage> = ui.into_messages().collect();
        assert!(
            produced
                .iter()
                .any(|message| matches!(message, ViewAreaMessage::Pressed { .. })),
            "{produced:?}"
        );
    }
}
