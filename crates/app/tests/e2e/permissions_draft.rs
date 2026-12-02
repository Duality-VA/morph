//! The draft and Save Permission flow (Requirement 47.3, 47.4, DD-29).
//!
//! Task 5.19: a Draft that declares `hidden_entries` asks once through a draft
//! Permission card, the answer is remembered, and the Edit_Report tells the
//! model what still waits. The Save card lists the Permission lines and its
//! approval records the grant. The Fake_Model drives the two Turns.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use ai_host::{
    ConnectionSecret, ProviderClient, ProviderResult, ProviderStream, ProviderTurn,
    ToolEnvironment, ToolSpec, TurnCancellation,
};
use morph::message::Msg;
use plugin_host::Permission;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen, ProjectMessage};
use view_model::assistant::{ApprovalDecision, Capability, Mode, StepOutcome, TimelineItem};
use view_model::project::ProjectStatus;

use crate::support::driver::HeadlessDriver;
use crate::support::open_path;

/// Model turns and Draft reloads share the machine with the whole suite.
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

fn create_item() -> FakeScriptItem {
    FakeScriptItem::ToolCall {
        tool: "create_plugin".to_owned(),
        arguments: r#"{"id":"items-view","name":"Items","starter":"table"}"#.to_owned(),
        label: Some("Creating the plugin".to_owned()),
        capability: Capability::EditDraft,
    }
}

fn declare_hidden() -> FakeScriptItem {
    FakeScriptItem::ToolCall {
        tool: "set_manifest".to_owned(),
        arguments: r#"{"permissions":["hidden_entries"]}"#.to_owned(),
        label: Some("Declaring the permission".to_owned()),
        capability: Capability::EditDraft,
    }
}

/// A scripted provider with one script per Turn.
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

fn send(driver: &mut HeadlessDriver, message: PanelMessage) {
    driver.send(Msg::Frame(FrameMessage::Assistant(message)));
}

fn ask(driver: &mut HeadlessDriver, message: &str) {
    send(driver, PanelMessage::ComposerChanged(message.to_owned()));
    send(driver, PanelMessage::SendPressed);
    driver
        .wait_until(|state| !state.frame.assistant.chat.running && state.assistant.turn.is_none());
}

fn project(driver: &mut HeadlessDriver, message: ProjectMessage) {
    send(driver, PanelMessage::Project(message));
}

/// A Shell over a real temporary directory, connected to the Fake_Model, with
/// a `table` project that then declares `hidden_entries`.
fn declaring_driver(scripts: Vec<Vec<FakeScriptItem>>) -> HeadlessDriver {
    let mut driver = HeadlessDriver::temp_dir().expect("a driver");
    driver.use_assistant_provider(per_turn(scripts));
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
        PanelMessage::SetupChooseProvider(view_model::assistant::Provider::OpenAi),
    );
    send(
        &mut driver,
        PanelMessage::SetupSecretInput("sk-permission-secret".to_owned()),
    );
    send(&mut driver, PanelMessage::SetupTestRequested);
    driver.wait_until(|state| {
        state.frame.assistant.screen == PanelScreen::Chat
            && state.frame.assistant.chat.active.is_some()
    });
    send(&mut driver, PanelMessage::ModeChanged(Mode::Plugin));
    driver
}

fn grant(driver: &HeadlessDriver) -> bool {
    let id = plugin_host::manifest::PluginId::parse("items-view").expect("an id");
    driver
        .state()
        .grants
        .get(&id, Permission::HiddenEntries)
        .is_some()
}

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

fn permission_card(driver: &HeadlessDriver) -> view_model::assistant::ApprovalCard {
    driver
        .state()
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .rev()
        .find_map(|item| match item {
            TimelineItem::Approval(card)
                if card.title.starts_with("Allow draft items-view to ") && card.is_open() =>
            {
                Some(card.clone())
            }
            _ => None,
        })
        .expect("the draft permission card")
}

/// One card asks for the draft's Permission, and approving it records the
/// grant; the Edit_Report named the waiting Permission to the model.
#[test]
fn a_draft_permission_card_asks_once_and_an_approval_grants_it() {
    let mut driver = declaring_driver(vec![
        vec![
            create_item(),
            FakeScriptItem::Text("Created.".to_owned()),
            FakeScriptItem::Finish,
        ],
        vec![
            declare_hidden(),
            FakeScriptItem::Text("Declared.".to_owned()),
            FakeScriptItem::Finish,
        ],
    ]);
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
    driver
        .wait_until(|state| !state.frame.assistant.chat.running && state.assistant.turn.is_none());

    ask(&mut driver, "Declare the hidden Entries permission.");
    assert!(!grant(&driver), "no grant exists before the answer");

    let card = permission_card(&driver);
    assert!(
        card.title.contains("Read hidden files and folders"),
        "{}",
        card.title
    );
    assert_eq!(
        card.options(),
        vec![ApprovalDecision::Approve, ApprovalDecision::Deny]
    );
    assert!(step_outputs(&driver).iter().any(|output| {
        output.contains("permission hidden_entries: waiting for the user's approval")
    }));

    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Approve,
        },
    );
    assert!(grant(&driver), "the approval recorded no grant");
    assert!(
        !driver
            .state()
            .assistant
            .project
            .permission_cards
            .contains_key(&card.id),
        "the answered card stays in the waiting map"
    );
}

/// Denying keeps the Permission ungranted and no second card appears for the
/// same declaration.
#[test]
fn a_denied_draft_permission_is_not_asked_again() {
    let mut driver = declaring_driver(vec![
        vec![
            create_item(),
            FakeScriptItem::Text("Created.".to_owned()),
            FakeScriptItem::Finish,
        ],
        vec![
            declare_hidden(),
            FakeScriptItem::Text("Declared.".to_owned()),
            FakeScriptItem::Finish,
        ],
        vec![
            declare_hidden(),
            FakeScriptItem::Text("Still declared.".to_owned()),
            FakeScriptItem::Finish,
        ],
    ]);
    project(&mut driver, ProjectMessage::StarterPrompt(0));
    assert!(driver.wait_until_within(WAIT, |state| {
        state
            .frame
            .assistant
            .project
            .as_ref()
            .is_some_and(|header| header.id == "items-view")
    }));
    driver
        .wait_until(|state| !state.frame.assistant.chat.running && state.assistant.turn.is_none());

    ask(&mut driver, "Declare the hidden Entries permission.");
    let card = permission_card(&driver);
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Deny,
        },
    );
    assert!(!grant(&driver));
    assert!(
        driver
            .state()
            .assistant
            .project
            .denied_permissions
            .contains(&Permission::HiddenEntries)
    );

    ask(&mut driver, "Declare it again.");
    assert!(
        driver
            .state()
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .all(|item| !matches!(item, TimelineItem::Approval(card) if card.is_open() && card.title.starts_with("Allow draft items-view"))),
        "a denied Permission was asked again"
    );
    assert!(!grant(&driver));
}

/// The Save card lists the declared Permission, and approving it records the
/// grant before the Draft is installed (Requirement 47.3).
#[test]
fn a_save_card_lists_the_permission_and_its_approval_grants_it() {
    let mut driver = declaring_driver(vec![
        vec![
            create_item(),
            FakeScriptItem::Text("Created.".to_owned()),
            FakeScriptItem::Finish,
        ],
        vec![
            declare_hidden(),
            FakeScriptItem::Text("Declared.".to_owned()),
            FakeScriptItem::Finish,
        ],
    ]);
    project(&mut driver, ProjectMessage::StarterPrompt(0));
    assert!(driver.wait_until_within(WAIT, |state| {
        state
            .frame
            .assistant
            .project
            .as_ref()
            .is_some_and(|header| header.id == "items-view")
    }));
    driver
        .wait_until(|state| !state.frame.assistant.chat.running && state.assistant.turn.is_none());
    ask(&mut driver, "Declare the hidden Entries permission.");

    project(&mut driver, ProjectMessage::Save);
    assert!(
        driver.wait_until_within(WAIT, |state| state
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::Approval(card) if card.is_open() && card.title == "Save plugin items-view"))),
        "the Save card never appeared"
    );
    let save = driver
        .state()
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .rev()
        .find_map(|item| match item {
            TimelineItem::Approval(card)
                if card.is_open() && card.title == "Save plugin items-view" =>
            {
                Some(card.clone())
            }
            _ => None,
        })
        .expect("the Save card");
    assert!(
        save.rows
            .iter()
            .any(|row| row.verb.as_deref() == Some("Allow")
                && row.subject.as_deref() == Some("hidden_entries")),
        "the Save card did not list the pending Permission: {:?}",
        save.rows
    );

    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: save.id,
            decision: ApprovalDecision::Approve,
        },
    );
    assert!(grant(&driver), "approving the Save recorded no grant");
    assert!(driver.wait_until_within(WAIT, |state| {
        state
            .frame
            .assistant
            .project
            .as_ref()
            .is_some_and(|header| header.status == ProjectStatus::Saved)
    }));
}
