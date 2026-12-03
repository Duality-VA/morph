//! The Plugin_Landing and the Project_Screen (Requirements 13 to 15 and 19).
//!
//! Task 2.9 to 2.11: every landing and project transition is driven by
//! messages without a window, and the screens are rendered to check what they
//! show.

use iced::{Element, Size};
use iced_test::core::Settings;
use iced_test::simulator::Simulator;
use view_host::Assets;
use view_host::frame::assistant::{
    LandingDialog, PanelEffect, PanelFocus, PanelMessage, PanelScreen, PanelState, ProjectConfirm,
    ProjectControls, ProjectMessage, reduce,
};
use view_host::frame::message::FrameMessage;
use view_host::frame::state::{DisplaySettings, FrameState};
use view_host::frame::view;
use view_model::assistant::{Connection, ConnectionId, Mode, Provider};
use view_model::project::{
    PluginLoad, PluginOrigin, PluginRow, ProjectHeader, ProjectStatus, STARTER_PROMPTS, Starter,
};

fn connection() -> Connection {
    Connection {
        id: ConnectionId::from_bytes([1; 16]),
        label: "Work".to_owned(),
        provider: Provider::OpenAi,
        base_url: String::new(),
        model_id: "alpha-model".to_owned(),
    }
}

fn panel(connected: bool) -> FrameState {
    let mut state = FrameState::new(DisplaySettings::default());
    state.assistant = PanelState {
        open: true,
        screen: PanelScreen::Chat,
        focus: PanelFocus::Outside,
        ..PanelState::default()
    };
    if connected {
        state
            .assistant
            .chat
            .set_connections(vec![connection()], Some(connection().id));
    }
    state
}

fn row(id: &str, name: &str, origin: PluginOrigin) -> PluginRow {
    PluginRow {
        id: id.to_owned(),
        name: name.to_owned(),
        description: None,
        origin,
        load: PluginLoad::Loaded,
        view_titles: vec![format!("{name} view")],
        has_draft: false,
        unsaved: false,
        permissions: Vec::new(),
    }
}

fn header(status: ProjectStatus, ever_saved: bool) -> ProjectHeader {
    ProjectHeader {
        id: "bills".to_owned(),
        name: "Bills".to_owned(),
        status,
        errors: 0,
        ever_saved,
    }
}

fn project(state: &mut FrameState, message: ProjectMessage) -> Vec<PanelEffect> {
    reduce(state, PanelMessage::Project(message))
}

/// A connected panel in Plugin mode on the landing, with three plugins.
fn landing() -> FrameState {
    let mut state = panel(true);
    reduce(&mut state, PanelMessage::ModeChanged(Mode::Plugin));
    project(
        &mut state,
        ProjectMessage::PluginRowsChanged(vec![
            row("notes", "Notes", PluginOrigin::Bundled),
            row("bills", "Bills", PluginOrigin::Generated),
            row("zeta", "zeta view", PluginOrigin::Yours),
        ]),
    );
    state
}

/// The landing, then a project opened on it.
fn opened(status: ProjectStatus, ever_saved: bool) -> FrameState {
    let mut state = landing();
    project(
        &mut state,
        ProjectMessage::ProjectOpened(header(status, ever_saved)),
    );
    state
}

fn simulator<'a>(state: &'a FrameState, assets: &'a Assets) -> Simulator<'a, FrameMessage> {
    Simulator::with_size(
        Settings::default(),
        Size::new(1200.0, 900.0),
        view(
            state,
            assets,
            Element::new(iced::widget::text("view area")),
            |message| message,
        ),
    )
}

// ---- Mode boundaries ----

#[test]
fn switching_to_plugin_mode_shows_the_landing_and_back_hides_it() {
    let mut state = panel(true);
    assert_eq!(state.assistant.screen, PanelScreen::Chat);

    reduce(&mut state, PanelMessage::ModeChanged(Mode::Plugin));
    assert_eq!(state.assistant.screen, PanelScreen::PluginLanding);

    reduce(&mut state, PanelMessage::ModeChanged(Mode::Assist));
    assert_eq!(state.assistant.screen, PanelScreen::Chat);
}

#[test]
fn switching_to_assist_closes_the_open_project() {
    let mut state = opened(ProjectStatus::Draft, false);
    assert_eq!(state.assistant.screen, PanelScreen::Project);

    reduce(&mut state, PanelMessage::ModeChanged(Mode::Assist));
    assert_eq!(state.assistant.screen, PanelScreen::Chat);
    assert!(state.assistant.project.is_none());

    // Coming back shows the landing, not the closed project.
    reduce(&mut state, PanelMessage::ModeChanged(Mode::Plugin));
    assert_eq!(state.assistant.screen, PanelScreen::PluginLanding);
}

#[test]
fn the_mode_switch_is_disabled_while_a_turn_runs() {
    let mut state = opened(ProjectStatus::Draft, false);
    state.assistant.chat.running = true;
    reduce(&mut state, PanelMessage::ModeChanged(Mode::Assist));
    assert_eq!(state.assistant.screen, PanelScreen::Project);
    assert_eq!(state.assistant.chat.mode(), Mode::Plugin);
}

// ---- New plugin ----

#[test]
fn new_plugin_asks_for_a_name_and_a_starter_then_creates() {
    let mut state = landing();
    project(&mut state, ProjectMessage::NewPlugin);
    assert_eq!(
        state.assistant.landing.dialog,
        Some(LandingDialog::NewPlugin {
            name: String::new(),
            starter: Starter::Table,
        })
    );

    // An empty name creates nothing.
    assert!(project(&mut state, ProjectMessage::ConfirmNew).is_empty());
    assert!(state.assistant.landing.dialog.is_some());

    project(
        &mut state,
        ProjectMessage::NewNameEdited("  Receipts  ".to_owned()),
    );
    project(&mut state, ProjectMessage::StarterChosen(Starter::Cards));
    let effects = project(&mut state, ProjectMessage::ConfirmNew);
    assert_eq!(
        effects,
        vec![PanelEffect::CreateProject {
            name: "Receipts".to_owned(),
            starter: Starter::Cards,
        }]
    );
    assert!(state.assistant.landing.dialog.is_none());
}

#[test]
fn cancel_closes_the_new_dialog_without_an_effect() {
    let mut state = landing();
    project(&mut state, ProjectMessage::NewPlugin);
    assert!(project(&mut state, ProjectMessage::CancelDialog).is_empty());
    assert!(state.assistant.landing.dialog.is_none());
}

// ---- Open and Fork ----

#[test]
fn open_asks_the_shell_to_open_a_listed_plugin_only() {
    let mut state = landing();
    assert_eq!(
        project(&mut state, ProjectMessage::Open("bills".to_owned())),
        vec![PanelEffect::OpenProject("bills".to_owned())]
    );
    assert!(project(&mut state, ProjectMessage::Open("missing".to_owned())).is_empty());
}

#[test]
fn fork_is_prefilled_with_the_first_free_copy_id() {
    let mut state = landing();
    project(&mut state, ProjectMessage::Fork("notes".to_owned()));
    assert_eq!(
        state.assistant.landing.dialog,
        Some(LandingDialog::Fork {
            source: "notes".to_owned(),
            new_id: "notes-copy".to_owned(),
        })
    );

    // With `notes-copy` taken, the next free id is offered.
    project(
        &mut state,
        ProjectMessage::PluginRowsChanged(vec![
            row("notes", "Notes", PluginOrigin::Bundled),
            row("notes-copy", "Notes copy", PluginOrigin::Generated),
        ]),
    );
    project(&mut state, ProjectMessage::Fork("notes".to_owned()));
    assert_eq!(
        state.assistant.landing.dialog,
        Some(LandingDialog::Fork {
            source: "notes".to_owned(),
            new_id: "notes-copy-2".to_owned(),
        })
    );
}

#[test]
fn confirming_a_fork_checks_the_id_then_forks() {
    let mut state = landing();
    project(&mut state, ProjectMessage::Fork("notes".to_owned()));

    for bad in ["", "Has Caps", "-lead", "trail-", "bills"] {
        project(&mut state, ProjectMessage::ForkIdEdited(bad.to_owned()));
        assert!(
            project(&mut state, ProjectMessage::ConfirmFork).is_empty(),
            "{bad:?} must be refused"
        );
        assert!(state.assistant.landing.error.is_some(), "{bad:?}");
        assert!(state.assistant.landing.dialog.is_some(), "{bad:?}");
    }

    project(
        &mut state,
        ProjectMessage::ForkIdEdited("my-notes".to_owned()),
    );
    assert!(state.assistant.landing.error.is_none());
    assert_eq!(
        project(&mut state, ProjectMessage::ConfirmFork),
        vec![PanelEffect::ForkProject {
            source: "notes".to_owned(),
            new_id: "my-notes".to_owned(),
        }]
    );
    assert!(state.assistant.landing.dialog.is_none());
}

#[test]
fn the_landing_rows_are_sorted_by_name_then_id() {
    let mut state = panel(true);
    project(
        &mut state,
        ProjectMessage::PluginRowsChanged(vec![
            row("b-id", "Same", PluginOrigin::Yours),
            row("z", "alpha", PluginOrigin::Yours),
            row("a-id", "Same", PluginOrigin::Yours),
        ]),
    );
    let ids: Vec<_> = state
        .assistant
        .landing
        .rows
        .iter()
        .map(|row| row.id.as_str())
        .collect();
    assert_eq!(ids, ["z", "a-id", "b-id"]);
}

// ---- Starter prompts ----

#[test]
fn a_starter_prompt_sends_itself_as_the_first_message_of_a_new_chat() {
    let mut state = landing();
    let effects = project(&mut state, ProjectMessage::StarterPrompt(0));

    assert_eq!(
        effects
            .iter()
            .filter(|effect| matches!(effect, PanelEffect::SendTurn { .. }))
            .collect::<Vec<_>>(),
        vec![&PanelEffect::SendTurn {
            text: STARTER_PROMPTS[0].to_owned()
        }]
    );
    assert_eq!(state.assistant.screen, PanelScreen::Chat);
    assert_eq!(state.assistant.chat.mode(), Mode::Plugin);
    assert_eq!(state.assistant.chat.conversation.messages.len(), 1);
    assert_eq!(
        state.assistant.chat.conversation.messages[0].text,
        STARTER_PROMPTS[0]
    );
}

#[test]
fn a_starter_prompt_without_a_connection_shows_the_empty_state() {
    let assets = Assets::load().expect("assets");
    let mut state = panel(false);
    // The landing needs no Connection; reaching it only needs Plugin mode.
    state.assistant.chat.conversation.mode = Mode::Plugin;
    state.assistant.screen = PanelScreen::PluginLanding;

    let effects = project(&mut state, ProjectMessage::StarterPrompt(1));
    assert!(
        !effects
            .iter()
            .any(|effect| matches!(effect, PanelEffect::SendTurn { .. })),
        "nothing is sent without a Connection"
    );
    assert_eq!(state.assistant.screen, PanelScreen::Chat);
    let mut ui = simulator(&state, &assets);
    assert!(
        ui.find("Connect").is_ok(),
        "the Empty_State's Connect button"
    );
}

#[test]
fn an_out_of_range_prompt_and_a_running_turn_do_nothing() {
    let mut state = landing();
    assert!(project(&mut state, ProjectMessage::StarterPrompt(99)).is_empty());
    state.assistant.chat.running = true;
    assert!(project(&mut state, ProjectMessage::StarterPrompt(0)).is_empty());
    assert_eq!(state.assistant.screen, PanelScreen::PluginLanding);
}

// ---- Project screen ----

#[test]
fn a_project_opening_shows_the_project_screen_and_closing_returns_to_the_landing() {
    let mut state = landing();
    project(
        &mut state,
        ProjectMessage::ProjectOpened(header(ProjectStatus::Draft, false)),
    );
    assert_eq!(state.assistant.screen, PanelScreen::Project);
    assert_eq!(
        state.assistant.project.as_ref().map(|h| h.name.as_str()),
        Some("Bills")
    );

    let effects = project(&mut state, ProjectMessage::Close);
    assert!(effects.contains(&PanelEffect::CloseProject));
    assert_eq!(state.assistant.screen, PanelScreen::PluginLanding);
    assert!(state.assistant.project.is_none());
}

#[test]
fn a_prompt_chat_becomes_the_project_screen_when_a_project_opens() {
    let mut state = landing();
    project(&mut state, ProjectMessage::StarterPrompt(2));
    assert_eq!(state.assistant.screen, PanelScreen::Chat);

    project(
        &mut state,
        ProjectMessage::ProjectChanged(Some(header(ProjectStatus::Draft, false))),
    );
    assert_eq!(state.assistant.screen, PanelScreen::Project);
    // The chat is kept: it is now the project's conversation.
    assert_eq!(state.assistant.chat.conversation.messages.len(), 1);
}

#[test]
fn the_shell_closing_the_project_returns_to_the_landing() {
    let mut state = opened(ProjectStatus::Saved, true);
    project(&mut state, ProjectMessage::ProjectChanged(None));
    assert_eq!(state.assistant.screen, PanelScreen::PluginLanding);
}

#[test]
fn controls_follow_the_status_and_the_running_turn() {
    let draft = header(ProjectStatus::Draft, false);
    let unsaved = header(ProjectStatus::UnsavedChanges, true);
    let saved = header(ProjectStatus::Saved, true);

    let c = ProjectControls::of(&draft, false);
    assert!(c.save && !c.revert && c.close && c.discard);
    let c = ProjectControls::of(&unsaved, false);
    assert!(c.save && c.revert && c.close && !c.discard);
    let c = ProjectControls::of(&saved, false);
    assert!(!c.save && !c.revert && c.close && !c.discard);

    for header in [&draft, &unsaved, &saved] {
        let c = ProjectControls::of(header, true);
        assert!(!c.save && !c.revert && !c.close && !c.discard);
    }
    // Revert needs a Saved_Plugin to go back to (Requirement 10.7).
    let never_saved_dirty = ProjectHeader {
        status: ProjectStatus::UnsavedChanges,
        ..header_of_never_saved()
    };
    assert!(!ProjectControls::of(&never_saved_dirty, false).revert);
}

fn header_of_never_saved() -> ProjectHeader {
    header(ProjectStatus::Draft, false)
}

#[test]
fn save_runs_only_when_the_controls_allow_it() {
    let mut state = opened(ProjectStatus::UnsavedChanges, true);
    assert_eq!(
        project(&mut state, ProjectMessage::Save),
        vec![PanelEffect::SaveProject]
    );

    state.assistant.chat.running = true;
    assert!(project(&mut state, ProjectMessage::Save).is_empty());

    state.assistant.chat.running = false;
    project(
        &mut state,
        ProjectMessage::ProjectChanged(Some(header(ProjectStatus::Saved, true))),
    );
    assert!(project(&mut state, ProjectMessage::Save).is_empty());
}

#[test]
fn revert_asks_first_and_cancel_changes_nothing() {
    let mut state = opened(ProjectStatus::UnsavedChanges, true);
    assert!(project(&mut state, ProjectMessage::Revert).is_empty());
    assert_eq!(
        state.assistant.project_confirm,
        Some(ProjectConfirm::Revert)
    );

    project(&mut state, ProjectMessage::CancelDialog);
    assert_eq!(state.assistant.project_confirm, None);
    // A confirmation nobody asked for does nothing.
    assert!(project(&mut state, ProjectMessage::ConfirmRevert).is_empty());

    project(&mut state, ProjectMessage::Revert);
    assert_eq!(
        project(&mut state, ProjectMessage::ConfirmRevert),
        vec![PanelEffect::RevertProject]
    );
    assert_eq!(state.assistant.project_confirm, None);
}

#[test]
fn discard_is_offered_only_for_a_never_saved_project_and_asks_first() {
    let mut saved = opened(ProjectStatus::UnsavedChanges, true);
    assert!(project(&mut saved, ProjectMessage::Discard).is_empty());
    assert_eq!(saved.assistant.project_confirm, None);

    let mut draft = opened(ProjectStatus::Draft, false);
    assert!(project(&mut draft, ProjectMessage::Discard).is_empty());
    assert_eq!(
        draft.assistant.project_confirm,
        Some(ProjectConfirm::Discard)
    );
    assert_eq!(
        project(&mut draft, ProjectMessage::ConfirmDiscard),
        vec![PanelEffect::DiscardProject]
    );
}

#[test]
fn close_is_refused_while_a_turn_runs() {
    let mut state = opened(ProjectStatus::Draft, false);
    state.assistant.chat.running = true;
    assert!(project(&mut state, ProjectMessage::Close).is_empty());
    assert_eq!(state.assistant.screen, PanelScreen::Project);
}

#[test]
fn a_refusal_is_kept_for_the_screen_to_show() {
    let mut state = opened(ProjectStatus::Draft, false);
    project(
        &mut state,
        ProjectMessage::ProjectRefused("notes is bundled and read-only".to_owned()),
    );
    assert_eq!(
        state.assistant.landing.error.as_deref(),
        Some("notes is bundled and read-only")
    );
}

#[test]
fn the_error_count_opens_and_closes_the_diagnostics_list() {
    let mut state = opened(ProjectStatus::Draft, false);
    assert!(!state.assistant.diagnostics_open);
    project(&mut state, ProjectMessage::ShowDiagnostics);
    assert!(state.assistant.diagnostics_open);
    project(&mut state, ProjectMessage::ShowDiagnostics);
    assert!(!state.assistant.diagnostics_open);
}

#[test]
fn history_returns_to_the_screen_it_came_from() {
    let mut state = opened(ProjectStatus::Draft, false);
    reduce(&mut state, PanelMessage::OpenHistory);
    assert_eq!(state.assistant.screen, PanelScreen::History);
    reduce(&mut state, PanelMessage::Escape);
    assert_eq!(state.assistant.screen, PanelScreen::Project);

    let mut landing = landing();
    reduce(&mut landing, PanelMessage::OpenSettings);
    reduce(&mut landing, PanelMessage::Escape);
    assert_eq!(landing.assistant.screen, PanelScreen::PluginLanding);
}

#[test]
fn new_chat_keeps_the_project_conversation() {
    let mut state = opened(ProjectStatus::Draft, false);
    let id = state.assistant.chat.conversation.id;
    reduce(&mut state, PanelMessage::NewChat);
    assert_eq!(state.assistant.screen, PanelScreen::Project);
    assert_eq!(state.assistant.chat.conversation.id, id);
}

// ---- Drawing ----

#[test]
fn the_landing_lists_the_actions_the_prompts_and_each_plugin() {
    let assets = Assets::load().expect("assets");
    let mut state = landing();
    project(
        &mut state,
        ProjectMessage::PluginRowsChanged(vec![
            row("notes", "Notes", PluginOrigin::Bundled),
            PluginRow {
                has_draft: true,
                ..row("bills", "Bills", PluginOrigin::Generated)
            },
            PluginRow {
                load: PluginLoad::Failed,
                ..row("broken", "Broken", PluginOrigin::Yours)
            },
        ]),
    );
    let mut ui = simulator(&state, &assets);

    assert!(ui.find("New plugin").is_ok());
    for prompt in STARTER_PROMPTS {
        assert!(ui.find(prompt).is_ok(), "{prompt}");
    }
    for text in [
        "Notes",
        "notes",
        "Bundled",
        "Fork to edit",
        "Bills",
        "bills",
        "Generated",
        "Draft",
        "Broken",
        "Failed",
        "Yours",
    ] {
        assert!(ui.find(text).is_ok(), "{text} on the landing");
    }
    // A Failed plugin keeps `Open` so it can be repaired (Requirement 13.7).
    assert!(ui.find("Open").is_ok());
}

#[test]
fn a_landing_row_shows_the_manifest_description_when_there_is_one() {
    let assets = Assets::load().expect("assets");
    let mut state = landing();
    project(
        &mut state,
        ProjectMessage::PluginRowsChanged(vec![
            PluginRow {
                description: Some("Browse any folder in three layouts.".to_owned()),
                ..row("explorer", "Explorer", PluginOrigin::Bundled)
            },
            row("plain", "Plain", PluginOrigin::Yours),
        ]),
    );
    let mut ui = simulator(&state, &assets);

    assert!(ui.find("Browse any folder in three layouts.").is_ok());
}

#[test]
fn the_landing_is_usable_without_a_connection() {
    let assets = Assets::load().expect("assets");
    let mut state = panel(false);
    state.assistant.chat.conversation.mode = Mode::Plugin;
    state.assistant.screen = PanelScreen::PluginLanding;
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("New plugin").is_ok());
}

#[test]
fn the_new_and_fork_dialogs_are_drawn() {
    let assets = Assets::load().expect("assets");
    let mut state = landing();
    project(&mut state, ProjectMessage::NewPlugin);
    {
        let mut ui = simulator(&state, &assets);
        for text in [
            "Table", "Tree", "Grid", "Cards", "Blank", "Create", "Cancel",
        ] {
            assert!(ui.find(text).is_ok(), "{text} in the New dialog");
        }
    }
    project(&mut state, ProjectMessage::CancelDialog);
    project(&mut state, ProjectMessage::Fork("notes".to_owned()));
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Fork").is_ok());
    assert!(ui.find("notes-copy").is_ok());
}

#[test]
fn clicking_open_sends_the_open_message() {
    let assets = Assets::load().expect("assets");
    let state = landing();
    let mut ui = simulator(&state, &assets);
    ui.click("Fork to edit").expect("the bundled row's action");
    let produced: Vec<FrameMessage> = ui.into_messages().collect();
    assert!(
        produced.iter().any(|message| *message
            == FrameMessage::Assistant(PanelMessage::Project(ProjectMessage::Fork(
                "notes".to_owned()
            )))),
        "{produced:?}"
    );
}

#[test]
fn the_header_shows_name_status_errors_and_the_buttons() {
    let assets = Assets::load().expect("assets");
    let mut state = opened(ProjectStatus::UnsavedChanges, true);
    project(
        &mut state,
        ProjectMessage::ProjectChanged(Some(ProjectHeader {
            errors: 2,
            ..header(ProjectStatus::UnsavedChanges, true)
        })),
    );
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Bills").is_ok());
    assert!(ui.find("\u{b7} Unsaved changes").is_ok());
    for button in ["Save", "Revert", "Close project"] {
        assert!(ui.find(button).is_ok(), "{button}");
    }
    assert!(ui.find("2 errors \u{25b8}").is_ok());
    // A saved-once project has nothing to discard.
    assert!(ui.find("Discard draft").is_err());
}

#[test]
fn a_never_saved_project_offers_discard() {
    let assets = Assets::load().expect("assets");
    let state = opened(ProjectStatus::Draft, false);
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("\u{b7} Draft").is_ok());
    assert!(ui.find("0 errors \u{25b8}").is_ok());
    assert!(ui.find("Discard draft").is_ok());
}

#[test]
fn the_diagnostics_list_shows_each_structured_diagnostic() {
    let assets = Assets::load().expect("assets");
    let mut state = opened(ProjectStatus::Draft, false);
    project(
        &mut state,
        ProjectMessage::DiagnosticsChanged(vec![
            "error views/table.lua:12 render: ')' expected near 'end'".to_owned(),
        ]),
    );
    {
        let mut ui = simulator(&state, &assets);
        assert!(
            ui.find("error views/table.lua:12 render: ')' expected near 'end'")
                .is_err(),
            "the list is closed until the count is pressed"
        );
    }
    project(&mut state, ProjectMessage::ShowDiagnostics);
    let mut ui = simulator(&state, &assets);
    assert!(
        ui.find("error views/table.lua:12 render: ')' expected near 'end'")
            .is_ok()
    );
}

#[test]
fn the_revert_confirmation_is_drawn_in_the_header() {
    let assets = Assets::load().expect("assets");
    let mut state = opened(ProjectStatus::UnsavedChanges, true);
    project(&mut state, ProjectMessage::Revert);
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Replace the draft with the saved version?").is_ok());
}

#[test]
fn a_project_conversation_row_in_history_names_its_plugin() {
    use view_host::frame::assistant::HistoryRow;
    use view_model::assistant::ConversationId;
    let assets = Assets::load().expect("assets");
    let mut state = panel(true);
    state.assistant.screen = PanelScreen::History;
    state.assistant.history.rows = vec![HistoryRow {
        id: Some(ConversationId::from_bytes([3; 16])),
        title: "Make a bills view".to_owned(),
        mode: Mode::Plugin,
        changed_at_ms: 0,
        damaged: false,
        project: Some("bills".to_owned()),
    }];
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Make a bills view").is_ok());
    assert!(ui.find("Plugin \u{b7} bills").is_ok());
}

#[test]
fn the_view_switcher_marks_a_draft_view() {
    use view_host::frame::state::{Popover, ViewChoice, ViewChoiceId};
    use view_model::icon::IconName;
    let assets = Assets::load().expect("assets");
    let mut state = panel(true);
    state.assistant.open = false;
    state.popover = Some(Popover::ViewSwitcher);
    state.view_modal_plugin = Some("bills".to_owned());
    state.pane.views = vec![
        ViewChoice {
            id: ViewChoiceId::new("default-explorer.tree"),
            plugin: "default-explorer".to_owned(),
            plugin_name: "Default Explorer".to_owned(),
            plugin_description: Some("Browse any folder".to_owned()),
            title: "Tree".to_owned(),
            icon: view_model::icon::ViewIcon::Host(IconName::Folder),
            active: false,
            draft: false,
        },
        ViewChoice {
            id: ViewChoiceId::new("bills.table"),
            plugin: "bills".to_owned(),
            plugin_name: "Bills".to_owned(),
            plugin_description: None,
            title: "Bills table".to_owned(),
            icon: view_model::icon::ViewIcon::Host(IconName::Folder),
            active: false,
            draft: true,
        },
    ];
    let mut ui = simulator(&state, &assets);
    assert!(ui.find("Bills table").is_ok());
    assert!(ui.find("Draft").is_ok(), "the draft view shows Draft");
}
