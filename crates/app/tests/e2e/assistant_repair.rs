//! Plugin-repair e2e scenario (Requirements 24.11, 25.7, 26.6).
//!
//! Task 20.6. The Fake_Model proposes the same plugin id twice. The first
//! `init.lua` does not load, so the Plugin_Host diagnostics come back to the
//! model as the Tool result; the second proposal repairs the install with
//! `Replace`, adds no second Approval_Card, and replaces the `Failed` runtime
//! plugin with the loaded one.
//!
//! This scenario needs a real directory, because `prepare_plugin` reads one.

use std::sync::Arc;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use engine_core::{ProviderId, VfsPath};
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen, SetupStep};
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, Capability, Mode, Provider, Step, StepOutcome, TimelineItem,
};

use crate::support::driver::HeadlessDriver;

/// The plugin id both proposals use.
const ID: &str = "fixture-cards";

fn discovery() -> ModelDiscovery {
    ModelDiscovery {
        models: vec![ModelOption {
            id: "alpha-model".to_owned(),
            context_window: Some(32_000),
            reasoning: Some(false),
            price: None,
        }],
        listing_supported: true,
        suggested_default: Some("alpha-model".to_owned()),
    }
}

/// The manifest, which both proposals write unchanged.
fn manifest() -> String {
    concat!(
        "id = \"fixture-cards\"\n",
        "name = \"Fixture cards\"\n",
        "version = \"0.1.0\"\n",
        "api_version = \"1\"\n",
        "entry = \"init.lua\"\n",
    )
    .to_owned()
}

/// The first `init.lua`: a syntax error, so its load fails.
fn broken_entry() -> String {
    concat!(
        "return {\n",
        "    views = {\n",
        "        {\n",
        "            id = \"cards\",\n",
        "            title = \"Cards\",\n",
        "            matches = function(ctx) return 1 end,\n",
        "            init = function(ctx) return {} end,\n",
        "            render = function(state, data) return nil end,\n",
        "        },\n",
        "    },\n",
    )
    .to_owned()
}

/// The corrected `init.lua` the Repair_Attempt writes.
fn repaired_entry() -> String {
    format!("{}}}", broken_entry())
}

/// One `propose_plugin` call's arguments, with `entry` as `init.lua`.
fn arguments(entry: &str) -> String {
    let manifest = manifest();
    format!(
        r#"{{"id":"{ID}","files":[{{"path":"plugin.toml","content":{manifest:?}}},{{"path":"init.lua","content":{entry:?}}}],"views":[{{"id":"cards","title":"Cards"}}]}}"#
    )
}

fn send(driver: &mut HeadlessDriver, message: PanelMessage) {
    driver.send(Msg::Frame(FrameMessage::Assistant(message)));
}

fn connect(driver: &mut HeadlessDriver) {
    send(driver, PanelMessage::Toggle);
    send(driver, PanelMessage::Connect);
    send(driver, PanelMessage::SetupChooseProvider(Provider::OpenAi));
    send(
        driver,
        PanelMessage::SetupSecretInput("sk-repair-secret".to_owned()),
    );
    send(driver, PanelMessage::SetupTestRequested);
    driver.wait_until(|state| {
        state
            .frame
            .assistant
            .setup
            .as_ref()
            .is_some_and(|setup| setup.step == SetupStep::Model)
    });
    send(driver, PanelMessage::SetupSaveRequested);
    driver.wait_until(|state| {
        state.frame.assistant.screen == PanelScreen::Chat
            && state.frame.assistant.chat.active.is_some()
    });
}

/// The newest open Approval_Card.
fn open_card(driver: &HeadlessDriver) -> Option<ApprovalCard> {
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
            TimelineItem::Approval(card) if card.is_open() => Some(card.clone()),
            _ => None,
        })
}

fn idle(state: &morph::state::AppState) -> bool {
    !state.frame.assistant.chat.running && state.assistant.turn.is_none()
}

/// Every Step the Turn recorded, in dispatch order.
fn steps(timeline: &[TimelineItem]) -> Vec<Step> {
    timeline
        .iter()
        .flat_map(|item| match item {
            TimelineItem::StepSummary(summary) => summary.steps.clone(),
            _ => Vec::new(),
        })
        .collect()
}

#[test]
fn a_failed_load_is_repaired_with_replace_and_no_second_card() {
    let mut driver = HeadlessDriver::temp_dir().expect("a real-directory driver");
    driver.use_assistant_provider(Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::ToolCall {
                tool: "propose_plugin".to_owned(),
                arguments: arguments(&broken_entry()),
                label: Some("Writing the plugin".to_owned()),
                capability: Capability::WritePlugin,
            },
            FakeScriptItem::ToolCall {
                tool: "propose_plugin".to_owned(),
                arguments: arguments(&repaired_entry()),
                label: Some("Repairing the plugin".to_owned()),
                capability: Capability::WritePlugin,
            },
            FakeScriptItem::Text("Repaired.".to_owned()),
            FakeScriptItem::Finish,
        ],
        discovery(),
    )));
    driver.use_memory_key_store();
    driver.boot();

    // A real folder to look at, next to the temporary configuration directory.
    let work = driver.config_root().join("work");
    std::fs::create_dir_all(&work).expect("the work folder");
    std::fs::write(work.join("a.txt"), b"a").expect("a file");
    let scope =
        VfsPath::new(ProviderId::new(morph::engine::PROVIDER_ID), &work).expect("an absolute path");
    crate::support::open_path(&mut driver, &scope);
    connect(&mut driver);

    send(&mut driver, PanelMessage::ModeChanged(Mode::Plugin));
    assert_eq!(driver.state().frame.assistant.chat.mode(), Mode::Plugin);
    send(
        &mut driver,
        PanelMessage::ComposerChanged("Show my receipts as cards".to_owned()),
    );
    send(&mut driver, PanelMessage::SendPressed);

    // The first proposal asks once, and the user approves it once.
    driver.wait_until(|state| {
        state
            .frame
            .assistant
            .chat
            .conversation
            .timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::Approval(card) if card.is_open()))
    });
    let card = open_card(&driver).expect("the install card");
    assert_eq!(card.title, format!("Install plugin {ID}"));
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Approve,
        },
    );
    driver.wait_until(idle);

    // The repair replaced the file the failed install wrote: `CreateNew` would
    // have refused and ended the Turn with a failure instead.
    let root = driver.config_root().join("plugins").join(ID);
    assert_eq!(
        std::fs::read_to_string(root.join("init.lua")).expect("the repaired entry"),
        repaired_entry(),
        "the Repair_Attempt rewrote init.lua with `Replace`"
    );

    let timeline = driver
        .state()
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .clone();

    // The failed load's diagnostics came back to the model as the Tool result.
    let steps = steps(&timeline);
    let proposals: Vec<&Step> = steps
        .iter()
        .filter(|step| step.tool == "propose_plugin")
        .collect();
    assert_eq!(
        proposals.len(),
        2,
        "the install and its one Repair_Attempt: {proposals:#?}"
    );
    match &proposals[0].outcome {
        StepOutcome::Failed { error } => assert!(
            error.contains("init.lua"),
            "the first load's diagnostics name the entry: {error}"
        ),
        other => panic!("the first load failed, so its Step reports the diagnostics: {other:?}"),
    }
    match &proposals[1].outcome {
        StepOutcome::Succeeded { output } => assert!(
            output.contains("Cards"),
            "the replacement registered its view: {output}"
        ),
        other => panic!("the repair loaded the corrected files: {other:?}"),
    }

    // One decision for the install; the repair asked for none.
    let cards: Vec<&ApprovalCard> = timeline
        .iter()
        .filter_map(|item| match item {
            TimelineItem::Approval(card) => Some(card),
            _ => None,
        })
        .collect();
    assert_eq!(
        cards.len(),
        1,
        "the Repair_Attempt added no second Approval_Card: {cards:#?}"
    );
    assert_eq!(cards[0].decision, Some(ApprovalDecision::Approve));

    // The replaced plugin reports success and offers its view.
    let success = timeline.iter().find_map(|item| match item {
        TimelineItem::Success(card) => Some(card.clone()),
        _ => None,
    });
    let success = success.expect("the repaired plugin reports success");
    assert_eq!(success.title, format!("Plugin {ID} installed"));
    assert!(!success.actions.is_empty(), "the view has a button");
    let offered: Vec<String> = driver
        .state()
        .offered
        .iter()
        .map(|offered| offered.address.as_str().to_owned())
        .collect();
    assert!(
        offered.iter().any(|address| address.contains(ID)),
        "the repaired view is offered: {offered:?}"
    );

    // One failed attempt is not the final failure (Requirement 24.12).
    assert!(
        !timeline
            .iter()
            .any(|item| matches!(item, TimelineItem::Error(_))),
        "a repaired install ends without an error card"
    );
}
