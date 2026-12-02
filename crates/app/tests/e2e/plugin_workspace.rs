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
use view_model::assistant::{
    ApprovalDecision, Capability, Mode, Provider, StepOutcome, TimelineItem,
};
use view_model::project::ProjectStatus;

use crate::support::driver::HeadlessDriver;
use crate::support::open_path;

/// Model turns and Draft reloads share the machine with the whole suite; a
/// loaded run can need more than 20 s before a card appears.
const WAIT: Duration = Duration::from_secs(60);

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

const BILLS_SCRAPER: &str = r#"
local LABELS = {
    vendor = { "vendor", "supplier", "from" },
    amount = { "amount due", "total due", "total", "amount" },
    due = { "due date", "payment due", "due" },
}

local function value_after(sheet, labels)
    for _, row in ipairs(sheet.rows) do
        for c = 1, sheet.columns - 1 do
            local cell = row[c]
            if type(cell) == "string" then
                local text = string.lower(cell)
                for _, label in ipairs(labels) do
                    if string.find(text, label, 1, true) == 1 and row[c + 1] ~= nil then
                        return row[c + 1]
                    end
                end
            end
        end
    end
    return nil
end

local function number_of(value)
    if type(value) == "number" then return value end
    if type(value) == "string" then return tonumber((string.gsub(value, ",", ""))) end
    return nil
end

return {
    views = {
        {
            id = "bills",
            title = "Bills",
            icon = "table",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table {
                    columns = {
                        { label = "Vendor", field = "fields.vendor" },
                        { label = "Amount", field = "fields.amount", format = "money" },
                        { label = "Due", field = "fields.due", format = "date" },
                    },
                }
            end,
            scrape = {
                version = 1,
                fields = { vendor = "text", amount = "number", due = "time" },
                wants = function(entry) return entry.kind == "file" end,
                run = function(entry)
                    local result = doc.read(entry.id, { sheets = { 1 }, max_rows = 60 })
                    if result == nil or result.kind ~= "spreadsheet" or result.tables[1] == nil then
                        return nil
                    end
                    local sheet = result.tables[1]
                    local due = value_after(sheet, LABELS.due)
                    return {
                        vendor = value_after(sheet, LABELS.vendor),
                        amount = number_of(value_after(sheet, LABELS.amount)),
                        due = type(due) == "string" and doc.parse_date(due) or nil,
                    }
                end,
            },
        },
    },
}
"#;

fn step_outputs(driver: &HeadlessDriver) -> Vec<String> {
    driver
        .state()
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .filter_map(|item| match item {
            TimelineItem::StepSummary(summary) => Some(&summary.steps),
            _ => None,
        })
        .flatten()
        .filter_map(|step| match &step.outcome {
            StepOutcome::Succeeded { output } => Some(output.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn peek_file_and_the_bills_scraper_read_spreadsheets() {
    let mut driver = HeadlessDriver::temp_dir().expect("a driver");
    let root = driver.data_root();
    let demo = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/fixtures/demo");
    for name in ["bill-01-northwind.xlsx", "bill-06-bluepeak.xlsx"] {
        std::fs::copy(demo.join("bills").join(name), root.join(name)).expect("a bill");
    }
    std::fs::copy(
        demo.join("office").join("random.xyz"),
        root.join("random.xyz"),
    )
    .expect("the unknown file");

    let create = FakeScriptItem::ToolCall {
        tool: "create_plugin".to_owned(),
        arguments: r#"{"id":"bills-view","name":"Bills","starter":"table"}"#.to_owned(),
        label: Some("Creating the plugin".to_owned()),
        capability: Capability::EditDraft,
    };
    let write = FakeScriptItem::ToolCall {
        tool: "write_plugin_file".to_owned(),
        arguments: serde_json::json!({
            "path": "init.lua",
            "content": BILLS_SCRAPER,
        })
        .to_string(),
        label: Some("Writing the bills scraper".to_owned()),
        capability: Capability::EditDraft,
    };
    let peek_bill = FakeScriptItem::ToolCall {
        tool: "peek_file".to_owned(),
        arguments: r#"{"path":"bill-01-northwind.xlsx"}"#.to_owned(),
        label: Some("Reading the bill".to_owned()),
        capability: Capability::ReadContents,
    };
    let peek_unknown = FakeScriptItem::ToolCall {
        tool: "peek_file".to_owned(),
        arguments: r#"{"path":"random.xyz"}"#.to_owned(),
        label: Some("Reading the unknown file".to_owned()),
        capability: Capability::ReadContents,
    };
    let scraper = FakeScriptItem::ToolCall {
        tool: "test_scraper".to_owned(),
        arguments: r#"{"paths":["bill-01-northwind.xlsx","bill-06-bluepeak.xlsx"]}"#.to_owned(),
        label: Some("Testing the scraper".to_owned()),
        capability: Capability::ReadContents,
    };
    let provider = per_turn(vec![
        vec![
            create,
            FakeScriptItem::Text("Created.".to_owned()),
            FakeScriptItem::Finish,
        ],
        vec![
            write,
            FakeScriptItem::Text("Written.".to_owned()),
            FakeScriptItem::Finish,
        ],
        vec![
            peek_bill,
            peek_unknown,
            scraper,
            FakeScriptItem::Text("Read.".to_owned()),
            FakeScriptItem::Finish,
        ],
    ]);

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
        PanelMessage::SetupSecretInput("sk-bills-secret".to_owned()),
    );
    send(&mut driver, PanelMessage::SetupTestRequested);
    driver.wait_until(|state| {
        state.frame.assistant.screen == PanelScreen::Chat
            && state.frame.assistant.chat.active.is_some()
    });
    // The panel's stored context is refreshed after the navigation, so the
    // Turn's scope is the opened folder rather than the Home root.
    open_path(&mut driver, &folder);
    send(&mut driver, PanelMessage::ModeChanged(Mode::Plugin));

    project(&mut driver, ProjectMessage::StarterPrompt(0));
    assert!(
        driver.wait_until_within(WAIT, |state| state
            .frame
            .assistant
            .project
            .as_ref()
            .is_some_and(|header| header.id == "bills-view")),
        "the project never opened"
    );
    driver
        .wait_until(|state| !state.frame.assistant.chat.running && state.assistant.turn.is_none());
    ask(&mut driver, "Write the scraper.");
    assert!(
        driver.wait_until_within(WAIT, |state| state
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::StepSummary(summary) if summary.steps.iter().any(|step| step.tool == "write_plugin_file" && !matches!(step.outcome, StepOutcome::Running))))),
        "the write never finished"
    );
    driver
        .wait_until(|state| !state.frame.assistant.chat.running && state.assistant.turn.is_none());

    ask(&mut driver, "Peek a bill and test the scraper.");
    assert!(
        driver.wait_until_within(WAIT, |state| state
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::StepSummary(summary) if summary.steps.iter().any(|step| step.tool == "test_scraper" && !matches!(step.outcome, StepOutcome::Running))))),
        "the scraper report never finished"
    );
    driver
        .wait_until(|state| !state.frame.assistant.chat.running && state.assistant.turn.is_none());

    let outputs = step_outputs(&driver);
    let peek = outputs
        .iter()
        .find(|output| output.contains("kind: spreadsheet"))
        .expect("the bill preview");
    assert!(peek.contains("Northwind Paper Co."), "{peek}");
    assert!(peek.contains("1250.50"), "{peek}");
    let unknown = outputs
        .iter()
        .find(|output| output.contains("kind: unknown"))
        .expect("the unknown preview");
    assert!(unknown.contains("ext = xyz"), "{unknown}");
    let scrape = outputs
        .iter()
        .find(|output| output.contains("wants="))
        .expect("the scraper report");
    assert!(scrape.contains("Northwind Paper Co."), "{scrape}");
    assert!(scrape.contains("1250.5"), "{scrape}");
    assert!(scrape.contains("due="), "{scrape}");
    assert!(
        !scrape.contains("returned no fields"),
        "the scraper read nothing: {scrape}"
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
