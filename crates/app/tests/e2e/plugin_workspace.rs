//! The CP2 workspace through the Update_Function (Requirements 13 to 15, 18, 19).
//!
//! Task 2.13: New plugin, Open, Fork to edit, the header's Save with an
//! approved card, Revert, Close project, and a Starter_Prompt that becomes a
//! project when the scripted model calls `create_plugin`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use ai_host::{
    ConnectionSecret, ProviderClient, ProviderResult, ProviderStream, ProviderTurn,
    ToolEnvironment, ToolSpec, TurnCancellation,
};
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen, ProjectMessage};
use view_model::assistant::{ApprovalDecision, Capability, Mode, Provider, TimelineItem};
use view_model::project::ProjectStatus;

use crate::support::driver::HeadlessDriver;
use crate::support::open_path;

const WAIT: Duration = Duration::from_secs(20);

fn discovery() -> ModelDiscovery {
    ModelDiscovery {
        models: vec![ModelOption {
            id: "alpha-model".to_owned(),
            context_window: Some(32_000),
            reasoning: Some(true),
            price: None,
        }],
        listing_supported: true,
        suggested_default: Some("alpha-model".to_owned()),
    }
}

/// A scripted provider with one script per Turn, so a scenario can span
/// several Messages without replaying the first Turn's tool calls.
struct PerTurnProvider {
    scripts: Mutex<VecDeque<Vec<FakeScriptItem>>>,
}

#[async_trait::async_trait]
impl ProviderClient for PerTurnProvider {
    async fn test_connection(
        &self,
        _connection: &ConnectionSecret,
    ) -> ProviderResult<ModelDiscovery> {
        Ok(discovery())
    }

    fn run_turn(
        &self,
        request: ProviderTurn,
        tools: Vec<ToolSpec>,
        environment: Arc<dyn ToolEnvironment>,
        cancellation: TurnCancellation,
    ) -> Box<dyn ProviderStream> {
        let script = self
            .scripts
            .lock()
            .expect("the script queue is not poisoned")
            .pop_front()
            .expect("a script for every Turn");
        FakeModel::new(script, discovery()).run_turn(request, tools, environment, cancellation)
    }
}

fn per_turn(scripts: Vec<Vec<FakeScriptItem>>) -> Arc<dyn ProviderClient> {
    Arc::new(PerTurnProvider {
        scripts: Mutex::new(scripts.into()),
    })
}

fn ask(driver: &mut HeadlessDriver, message: &str) {
    send(driver, PanelMessage::ComposerChanged(message.to_owned()));
    send(driver, PanelMessage::SendPressed);
    driver
        .wait_until(|state| !state.frame.assistant.chat.running && state.assistant.turn.is_none());
}

fn send(driver: &mut HeadlessDriver, message: PanelMessage) {
    driver.send(Msg::Frame(FrameMessage::Assistant(message)));
}

fn project(driver: &mut HeadlessDriver, message: ProjectMessage) {
    send(driver, PanelMessage::Project(message));
}

/// A Shell over a real temporary directory with the panel open on the
/// Plugin_Landing of that folder.
fn workspace() -> HeadlessDriver {
    let mut driver = HeadlessDriver::temp_dir().expect("a driver");
    driver.boot();
    let folder = engine_core::VfsPath::new(
        engine_core::ProviderId::new(morph::engine::PROVIDER_ID),
        driver.data_root(),
    )
    .expect("an absolute folder");
    open_path(&mut driver, &folder);
    send(&mut driver, PanelMessage::Toggle);
    driver.state_mut().frame.assistant.screen = PanelScreen::Chat;
    driver
        .state_mut()
        .frame
        .assistant
        .chat
        .set_connections(vec![], None);
    send(&mut driver, PanelMessage::ModeChanged(Mode::Plugin));
    driver
}

fn screen(driver: &HeadlessDriver) -> PanelScreen {
    driver.state().frame.assistant.screen
}

fn header_status(driver: &HeadlessDriver) -> Option<ProjectStatus> {
    driver
        .state()
        .frame
        .assistant
        .project
        .as_ref()
        .map(|header| header.status)
}

fn create(driver: &mut HeadlessDriver, name: &str) {
    project(driver, ProjectMessage::NewPlugin);
    project(driver, ProjectMessage::NewNameEdited(name.to_owned()));
    project(driver, ProjectMessage::ConfirmNew);
    assert!(
        driver.wait_until_within(WAIT, |state| state.frame.assistant.project.is_some()),
        "the project did not open: {:?}",
        driver.state().frame.assistant.landing.error
    );
}

#[test]
fn new_plugin_creates_a_project_and_close_returns_to_the_landing() {
    let mut driver = workspace();
    assert_eq!(screen(&driver), PanelScreen::PluginLanding);

    create(&mut driver, "Receipts");
    assert_eq!(screen(&driver), PanelScreen::Project);
    let header = driver
        .state()
        .frame
        .assistant
        .project
        .clone()
        .expect("a header");
    assert_eq!(header.id, "receipts");
    assert_eq!(header.name, "Receipts");
    assert_eq!(header.status, ProjectStatus::Draft);
    assert!(!header.ever_saved);
    assert!(driver.state().assistant.project.session.open.is_some());

    project(&mut driver, ProjectMessage::Close);
    assert_eq!(screen(&driver), PanelScreen::PluginLanding);
    assert!(driver.state().assistant.project.session.open.is_none());
    assert!(driver.state().frame.assistant.project.is_none());
}

#[test]
fn the_header_save_asks_through_a_card_and_an_approval_saves() {
    let mut driver = workspace();
    create(&mut driver, "Receipts");

    project(&mut driver, ProjectMessage::Save);
    assert!(
        driver.wait_until_within(WAIT, |state| state.assistant.project.panel_commit.is_some()),
        "the Save card never appeared"
    );
    let card = driver
        .state()
        .frame
        .assistant
        .open_card()
        .cloned()
        .expect("the Save card is open in the dock");
    assert_eq!(card.title, "Save plugin receipts");
    assert_eq!(
        card.options(),
        vec![ApprovalDecision::Approve, ApprovalDecision::Deny]
    );

    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Approve,
        },
    );
    assert!(
        driver.wait_until_within(WAIT, |state| {
            state
                .frame
                .assistant
                .project
                .as_ref()
                .is_some_and(|header| header.status == ProjectStatus::Saved)
        }),
        "the header never showed Saved, status {:?}",
        header_status(&driver)
    );
    assert!(driver.state().assistant.project.panel_commit.is_none());
}

#[test]
fn a_denied_header_save_writes_nothing_and_stays_a_draft() {
    let mut driver = workspace();
    create(&mut driver, "Receipts");

    project(&mut driver, ProjectMessage::Save);
    assert!(driver.wait_until_within(WAIT, |state| state.assistant.project.panel_commit.is_some()));
    let card = driver
        .state()
        .frame
        .assistant
        .open_card()
        .cloned()
        .expect("the Save card");
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Deny,
        },
    );
    assert!(driver.state().assistant.project.panel_commit.is_none());
    assert_eq!(header_status(&driver), Some(ProjectStatus::Draft));
    assert!(
        !driver
            .state()
            .config_dir
            .user_plugins
            .join("receipts")
            .exists(),
        "a denied Save installs nothing"
    );
}

#[test]
fn a_saved_project_reopens_from_the_landing_and_forks_to_a_copy() {
    let mut driver = workspace();
    create(&mut driver, "Receipts");
    project(&mut driver, ProjectMessage::Save);
    assert!(driver.wait_until_within(WAIT, |state| state.assistant.project.panel_commit.is_some()));
    let card = driver
        .state()
        .frame
        .assistant
        .open_card()
        .cloned()
        .expect("card");
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Approve,
        },
    );
    assert!(driver.wait_until_within(WAIT, |state| {
        state
            .frame
            .assistant
            .project
            .as_ref()
            .is_some_and(|header| header.status == ProjectStatus::Saved)
    }));
    project(&mut driver, ProjectMessage::Close);
    assert_eq!(screen(&driver), PanelScreen::PluginLanding);

    // The saved plugin is on the landing, as a Generated plugin.
    assert!(
        driver.wait_until_within(WAIT, |state| {
            state
                .frame
                .assistant
                .landing
                .rows
                .iter()
                .any(|row| row.id == "receipts")
        }),
        "the saved plugin is listed"
    );

    project(&mut driver, ProjectMessage::Open("receipts".to_owned()));
    assert!(
        driver.wait_until_within(WAIT, |state| state.frame.assistant.project.is_some()),
        "Open did not open the project: {:?}",
        driver.state().frame.assistant.landing.error
    );
    assert_eq!(screen(&driver), PanelScreen::Project);
    project(&mut driver, ProjectMessage::Close);

    project(&mut driver, ProjectMessage::Fork("receipts".to_owned()));
    project(&mut driver, ProjectMessage::ConfirmFork);
    assert!(
        driver.wait_until_within(WAIT, |state| {
            state
                .frame
                .assistant
                .project
                .as_ref()
                .is_some_and(|header| header.id == "receipts-copy")
        }),
        "the fork did not open: {:?}",
        driver.state().frame.assistant.landing.error
    );
}

#[test]
fn switching_to_assist_closes_the_open_project() {
    let mut driver = workspace();
    create(&mut driver, "Receipts");
    send(&mut driver, PanelMessage::ModeChanged(Mode::Assist));
    assert_eq!(screen(&driver), PanelScreen::Chat);
    assert!(driver.state().assistant.project.session.open.is_none());
    assert!(driver.state().frame.assistant.project.is_none());

    send(&mut driver, PanelMessage::ModeChanged(Mode::Plugin));
    assert_eq!(screen(&driver), PanelScreen::PluginLanding);
}

#[test]
fn a_starter_prompt_becomes_a_project_when_the_model_calls_create_plugin() {
    let model = Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::ToolCall {
                tool: "create_plugin".to_owned(),
                arguments: r#"{"id":"folders","name":"Folders","starter":"table"}"#.to_owned(),
                label: Some("Creating the plugin".to_owned()),
                capability: Capability::EditDraft,
            },
            FakeScriptItem::Text("Created.".to_owned()),
            FakeScriptItem::Finish,
        ],
        ModelDiscovery {
            models: vec![ModelOption {
                id: "alpha-model".to_owned(),
                context_window: Some(32_000),
                reasoning: Some(true),
                price: None,
            }],
            listing_supported: true,
            suggested_default: Some("alpha-model".to_owned()),
        },
    ));
    let mut driver = HeadlessDriver::temp_dir().expect("a driver");
    driver.use_assistant_provider(model);
    driver.use_memory_key_store();
    driver.boot();
    let folder = engine_core::VfsPath::new(
        engine_core::ProviderId::new(morph::engine::PROVIDER_ID),
        driver.data_root(),
    )
    .expect("an absolute folder");
    open_path(&mut driver, &folder);
    send(&mut driver, PanelMessage::Toggle);
    send(&mut driver, PanelMessage::Connect);
    send(
        &mut driver,
        PanelMessage::SetupChooseProvider(Provider::OpenAi),
    );
    send(
        &mut driver,
        PanelMessage::SetupSecretInput("sk-plugin-secret".to_owned()),
    );
    send(&mut driver, PanelMessage::SetupTestRequested);
    driver.wait_until(|state| {
        state.frame.assistant.screen == PanelScreen::Chat
            && state.frame.assistant.chat.active.is_some()
    });
    send(&mut driver, PanelMessage::ModeChanged(Mode::Plugin));
    assert_eq!(screen(&driver), PanelScreen::PluginLanding);

    project(&mut driver, ProjectMessage::StarterPrompt(0));
    assert_eq!(screen(&driver), PanelScreen::Chat);
    assert!(driver.wait_until_within(WAIT, |state| state.frame.assistant.project.is_some()));
    assert_eq!(screen(&driver), PanelScreen::Project);
    assert_eq!(
        driver
            .state()
            .frame
            .assistant
            .project
            .as_ref()
            .map(|header| header.id.as_str()),
        Some("folders")
    );
    let first = driver
        .state()
        .frame
        .assistant
        .chat
        .conversation
        .messages
        .first()
        .map(|message| message.text.clone());
    assert_eq!(
        first.as_deref(),
        Some(view_model::project::STARTER_PROMPTS[0])
    );
    assert!(
        driver
            .state()
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::Project(_)))
    );
}

#[test]
fn plugin_project_add_column_count_save() {
    let create = FakeScriptItem::ToolCall {
        tool: "create_plugin".to_owned(),
        arguments: r#"{"id":"items-view","name":"Items","starter":"table"}"#.to_owned(),
        label: Some("Creating the plugin".to_owned()),
        capability: Capability::EditDraft,
    };
    let patch = FakeScriptItem::ToolCall {
        tool: "patch_plugin_file".to_owned(),
        arguments: concat!(
            r#"{"path":"init.lua","edits":[{"search":"{ label = \"Size\", field = \"size\" },","#,
            r#""replace":"{ label = \"Size\", field = \"size\", folders = \"count\" },\n                        { label = \"Items\", field = \"child_count\" },"}]}"#,
        )
        .to_owned(),
        label: Some("Adding the item counts".to_owned()),
        capability: Capability::EditDraft,
    };
    let save = FakeScriptItem::ToolCall {
        tool: "save_plugin".to_owned(),
        arguments: "{}".to_owned(),
        label: Some("Saving the plugin".to_owned()),
        capability: Capability::WritePlugin,
    };
    let provider = per_turn(vec![
        vec![
            create,
            FakeScriptItem::Text("Created.".to_owned()),
            FakeScriptItem::Finish,
        ],
        vec![
            patch,
            FakeScriptItem::Text("Updated.".to_owned()),
            FakeScriptItem::Finish,
        ],
        vec![
            save,
            FakeScriptItem::Text("Saved.".to_owned()),
            FakeScriptItem::Finish,
        ],
    ]);

    let mut driver = HeadlessDriver::temp_dir().expect("a driver");
    driver.use_assistant_provider(provider);
    driver.use_memory_key_store();
    driver.boot();
    let folder = engine_core::VfsPath::new(
        engine_core::ProviderId::new(morph::engine::PROVIDER_ID),
        driver.data_root(),
    )
    .expect("an absolute folder");
    open_path(&mut driver, &folder);
    send(&mut driver, PanelMessage::Toggle);
    send(&mut driver, PanelMessage::Connect);
    send(
        &mut driver,
        PanelMessage::SetupChooseProvider(Provider::OpenAi),
    );
    send(
        &mut driver,
        PanelMessage::SetupSecretInput("sk-items-secret".to_owned()),
    );
    send(&mut driver, PanelMessage::SetupTestRequested);
    driver.wait_until(|state| {
        state.frame.assistant.screen == PanelScreen::Chat
            && state.frame.assistant.chat.active.is_some()
    });
    send(&mut driver, PanelMessage::ModeChanged(Mode::Plugin));

    // Turn 1: the Starter_Prompt creates the project from `table`.
    project(&mut driver, ProjectMessage::StarterPrompt(0));
    assert!(
        driver.wait_until_within(WAIT, |state| state
            .frame
            .assistant
            .project
            .as_ref()
            .is_some_and(|header| header.id == "items-view")),
        "the project never opened"
    );
    driver.wait_until(|state| !state.frame.assistant.chat.running);

    let draft = driver
        .state()
        .assistant
        .project
        .session
        .open
        .as_ref()
        .expect("an open project")
        .draft_dir
        .as_path()
        .join("init.lua");
    let first = std::fs::read_to_string(&draft).expect("the draft");
    assert!(first.contains("field = \"kind\""), "{first}");

    // Turn 2: one patch sets the count on the size column and adds Items.
    ask(&mut driver, "Show the folder item counts.");
    let second = std::fs::read_to_string(&draft).expect("the draft");
    assert!(
        second.contains("field = \"size\", folders = \"count\""),
        "{second}"
    );
    assert!(second.contains("field = \"child_count\""), "{second}");

    // Turn 3: save_plugin asks through the Save card; approving installs it.
    send(
        &mut driver,
        PanelMessage::ComposerChanged("Save the plugin.".to_owned()),
    );
    send(&mut driver, PanelMessage::SendPressed);
    assert!(
        driver.wait_until_within(WAIT, |state| state.frame.assistant.open_card().is_some()),
        "the Save card never appeared"
    );
    let card = driver
        .state()
        .frame
        .assistant
        .open_card()
        .cloned()
        .expect("the Save card is open");
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Approve,
        },
    );
    assert!(
        driver.wait_until_within(WAIT, |state| state
            .frame
            .assistant
            .project
            .as_ref()
            .is_some_and(|header| header.status == ProjectStatus::Saved)),
        "the project never showed Saved, {:?}",
        header_status(&driver)
    );
    assert!(
        driver
            .state()
            .config_dir
            .user_plugins
            .join("items-view")
            .join("init.lua")
            .exists(),
        "the saved plugin is missing"
    );
    assert!(
        driver
            .state()
            .offered
            .iter()
            .any(|view| view.address.as_str() == "items-view.table"),
        "the saved view is not offered"
    );
    assert!(
        driver.vfs_calls_on_driving_thread().is_empty(),
        "the update thread made engine calls"
    );
}

#[test]
fn revert_asks_first_then_restores_the_saved_files() {
    let mut driver = workspace();
    create(&mut driver, "Receipts");
    project(&mut driver, ProjectMessage::Save);
    assert!(driver.wait_until_within(WAIT, |state| state.assistant.project.panel_commit.is_some()));
    let card = driver
        .state()
        .frame
        .assistant
        .open_card()
        .cloned()
        .expect("card");
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Approve,
        },
    );
    assert!(driver.wait_until_within(WAIT, |state| {
        state
            .frame
            .assistant
            .project
            .as_ref()
            .is_some_and(|header| header.status == ProjectStatus::Saved)
    }));

    // Change the Draft behind the Shell's back, as an edit would.
    let draft = driver
        .state()
        .assistant
        .project
        .session
        .open
        .as_ref()
        .expect("an open project")
        .draft_dir
        .as_path()
        .join("README.md");
    let saved = std::fs::read_to_string(&draft).unwrap_or_default();
    std::fs::write(&draft, "changed after the save\n").expect("write the draft");
    driver.state_mut().assistant.project.draft_hash = Some("edited".to_owned());
    let status = morph::assistant::project::status_of(driver.state());
    assert_eq!(status, ProjectStatus::UnsavedChanges);
    driver.state_mut().assistant.project.status = Some(status);
    driver.send(Msg::Lifecycle(morph::message::Lifecycle::Focused));
    assert_eq!(header_status(&driver), Some(ProjectStatus::UnsavedChanges));

    // Pressing Revert only asks.
    project(&mut driver, ProjectMessage::Revert);
    assert_eq!(
        std::fs::read_to_string(&draft).expect("the draft"),
        "changed after the save\n"
    );
    assert_eq!(
        driver.state().frame.assistant.project_confirm,
        Some(view_host::frame::assistant::ProjectConfirm::Revert)
    );
    project(&mut driver, ProjectMessage::ConfirmRevert);
    assert!(
        driver.wait_until_within(WAIT, |_| {
            std::fs::read_to_string(&draft).unwrap_or_default() == saved
        }),
        "the draft was not restored: {:?}, saved {:?}, now {:?}",
        driver.state().frame.assistant.settings.error,
        saved,
        std::fs::read_to_string(&draft)
    );
}
