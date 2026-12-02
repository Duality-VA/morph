//! `Grant` and `Revoke` on the Plugin_Landing rows (Requirements 47.6 and 47.7,
//! task 5.27).

use iced::widget::text;
use iced_test::core::{Settings, Size};
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::assistant::{
    PanelEffect, PanelFocus, PanelMessage, PanelScreen, PanelState, ProjectMessage, reduce,
};
use view_host::frame::dialog::{Dialog, DialogMessage};
use view_host::frame::message::{Effect, FrameMessage, HostRequest};
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::frame::view;
use view_model::assistant::Mode;
use view_model::project::{PermissionRow, PermissionState, PluginLoad, PluginOrigin, PluginRow};

const DESCRIPTION: &str =
    "Read hidden files and folders, such as .git, inside the folders you open";

fn row(id: &str, state: Option<PermissionState>) -> PluginRow {
    PluginRow {
        id: id.to_owned(),
        name: id.to_owned(),
        description: None,
        origin: PluginOrigin::Yours,
        load: PluginLoad::Loaded,
        view_titles: vec!["Projects".to_owned()],
        has_draft: false,
        unsaved: false,
        permissions: state
            .map(|state| PermissionRow {
                permission: "hidden_entries".to_owned(),
                description: DESCRIPTION.to_owned(),
                state,
            })
            .into_iter()
            .collect(),
    }
}

fn landing(rows: Vec<PluginRow>) -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        focus: PanelFocus::Outside,
        ..PanelState::default()
    };
    reduce(&mut state, PanelMessage::ModeChanged(Mode::Plugin));
    reduce(
        &mut state,
        PanelMessage::Project(ProjectMessage::PluginRowsChanged(rows)),
    );
    state
}

fn project(state: &mut FrameState, message: ProjectMessage) -> Vec<PanelEffect> {
    reduce(state, PanelMessage::Project(message))
}

fn grant(plugin: &str) -> ProjectMessage {
    ProjectMessage::Grant {
        plugin: plugin.to_owned(),
        permission: "hidden_entries".to_owned(),
    }
}

fn revoke(plugin: &str) -> ProjectMessage {
    ProjectMessage::Revoke {
        plugin: plugin.to_owned(),
        permission: "hidden_entries".to_owned(),
    }
}

fn simulator<'a>(state: &'a FrameState, assets: &'a Assets) -> Simulator<'a, FrameMessage> {
    Simulator::with_size(
        Settings::default(),
        Size::new(1200.0, 900.0),
        view(state, assets, text("view area").into(), |message| message),
    )
}

#[test]
fn a_pending_permission_shows_what_it_asks_and_a_grant_control() {
    let assets = Assets::load().expect("assets");
    let state = landing(vec![row("projects", Some(PermissionState::Pending))]);
    let mut ui = simulator(&state, &assets);
    assert!(
        ui.find(format!("Asks to: {DESCRIPTION}").as_str()).is_ok(),
        "the pending line"
    );
    assert!(ui.find("Grant").is_ok());
    assert!(ui.find("Revoke").is_err());
}

#[test]
fn a_granted_permission_is_listed_with_revoke() {
    let assets = Assets::load().expect("assets");
    let state = landing(vec![row("projects", Some(PermissionState::Granted))]);
    let mut ui = simulator(&state, &assets);
    assert!(ui.find(format!("Allowed: {DESCRIPTION}").as_str()).is_ok());
    assert!(ui.find("Revoke").is_ok());
    assert!(ui.find("Grant").is_err());
}

#[test]
fn a_row_without_permissions_has_no_permission_lines() {
    let assets = Assets::load().expect("assets");
    let state = landing(vec![row("plain", None)]);
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Grant").is_err());
    assert!(ui.find("Revoke").is_err());
}

#[test]
fn grant_asks_first_and_grants_nothing_until_the_dialog_confirms() {
    let mut state = landing(vec![row("projects", Some(PermissionState::Pending))]);
    let effects = project(&mut state, grant("projects"));
    assert!(effects.is_empty(), "pressing Grant only opens the dialog");
    assert!(matches!(state.dialog, Some(Dialog::GrantPermission(_))));

    // Cancel closes it and nothing was granted.
    let cancelled = view_host::reduce(&mut state, FrameMessage::Dialog(DialogMessage::Cancel));
    assert!(state.dialog.is_none());
    assert!(
        !cancelled
            .iter()
            .any(|effect| matches!(effect, Effect::Request(HostRequest::GrantPermission { .. }))),
        "{cancelled:?}"
    );

    // Confirm sends the grant request once.
    project(&mut state, grant("projects"));
    let confirmed = view_host::reduce(&mut state, FrameMessage::Dialog(DialogMessage::Submit));
    assert_eq!(
        confirmed,
        vec![Effect::Request(HostRequest::GrantPermission {
            plugin: "projects".to_owned(),
            permission: "hidden_entries".to_owned(),
        })]
    );
}

#[test]
fn the_grant_dialog_names_the_plugin_and_the_permission() {
    let assets = Assets::load().expect("assets");
    let mut state = landing(vec![row("projects", Some(PermissionState::Pending))]);
    project(&mut state, grant("projects"));
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Allow projects to use a Permission?").is_ok());
    assert!(ui.find("projects asks to:").is_ok());
    assert!(ui.find(DESCRIPTION).is_ok());
    // The confirm control and Cancel.
    let found_grant = ui.find("Grant").is_ok();
    assert!(found_grant, "the dialog's own Grant button");
    assert!(ui.find("Cancel").is_ok());
}

#[test]
fn grant_ignores_a_permission_the_row_does_not_list_or_already_has() {
    let mut state = landing(vec![
        row("projects", Some(PermissionState::Granted)),
        row("plain", None),
    ]);
    assert!(project(&mut state, grant("projects")).is_empty());
    assert!(project(&mut state, grant("plain")).is_empty());
    assert!(project(&mut state, grant("missing")).is_empty());
    assert!(state.dialog.is_none());
}

#[test]
fn revoke_removes_the_grant_and_the_refreshed_row_loses_the_line() {
    let mut state = landing(vec![row("projects", Some(PermissionState::Granted))]);
    assert_eq!(
        project(&mut state, revoke("projects")),
        vec![PanelEffect::RevokePermission {
            plugin: "projects".to_owned(),
            permission: "hidden_entries".to_owned(),
        }]
    );

    // The Shell answers with the rebuilt rows: the line is pending again.
    project(
        &mut state,
        ProjectMessage::PluginRowsChanged(vec![row("projects", Some(PermissionState::Pending))]),
    );
    let assets = Assets::load().expect("assets");
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Revoke").is_err());
    assert!(ui.find("Grant").is_ok());
}

#[test]
fn revoke_needs_a_granted_line() {
    let mut state = landing(vec![row("projects", Some(PermissionState::Pending))]);
    assert!(project(&mut state, revoke("projects")).is_empty());
    assert!(project(&mut state, revoke("missing")).is_empty());
}

#[test]
fn clicking_the_row_controls_sends_their_messages() {
    let assets = Assets::load().expect("assets");
    let state = landing(vec![row("projects", Some(PermissionState::Pending))]);
    let mut ui = simulator(&state, &assets);
    ui.click("Grant").expect("the grant control");
    let produced: Vec<FrameMessage> = ui.into_messages().collect();
    assert!(
        produced.contains(&FrameMessage::Assistant(PanelMessage::Project(grant(
            "projects"
        )))),
        "{produced:?}"
    );

    let state = landing(vec![row("projects", Some(PermissionState::Granted))]);
    let mut ui = simulator(&state, &assets);
    ui.click("Revoke").expect("the revoke control");
    let produced: Vec<FrameMessage> = ui.into_messages().collect();
    assert!(
        produced.contains(&FrameMessage::Assistant(PanelMessage::Project(revoke(
            "projects"
        )))),
        "{produced:?}"
    );
}
