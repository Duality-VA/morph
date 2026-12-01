//! Chat e2e scenario: one Turn streams an answer and is saved
//! (Requirements 8.2, 11.2, 11.4, 27.2).
//!
//! Task 12.8.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use ai_host::{
    ConnectionSecret, ModelFacts, ProviderClient, ProviderResult, ProviderStream, ProviderTurn,
    ToolEnvironment, ToolSpec, TurnCancellation,
};
use engine_core::RootKind;
use engine_fs_local::testing::{FakePlatform, FixtureChange};
use morph::message::Msg;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen};
use view_model::assistant::{
    ApprovalDecision, Capability, MessageRole, MessageStatus, Provider, TimelineItem,
};
use view_model::attachment::{AttachmentKind, ImageType, InputSupport};
use view_model::selection::Selection as ViewSelection;

use crate::support::driver::HeadlessDriver;
use crate::support::{fake_path, open_path, store_id};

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

fn fake() -> Arc<FakeModel> {
    Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::Text("Hello ".to_owned()),
            FakeScriptItem::Text("**world**".to_owned()),
            FakeScriptItem::Finish,
        ],
        discovery(),
    ))
}

/// A scripted provider that keeps the `ProviderTurn`s it ran, so a test can
/// read the prompt and the attachments without a network client. Each Turn
/// gets its own script: `FakeModel` replays a whole script on every run, so a
/// shared script would call the same tool again in the next Turn.
struct RecordingProvider {
    scripts: Mutex<VecDeque<Vec<FakeScriptItem>>>,
    inputs: InputSupport,
    turns: Arc<Mutex<Vec<ProviderTurn>>>,
}

#[async_trait::async_trait]
impl ProviderClient for RecordingProvider {
    async fn test_connection(
        &self,
        _connection: &ConnectionSecret,
    ) -> ProviderResult<ModelDiscovery> {
        Ok(discovery())
    }

    async fn model_facts(&self, _connection: &ConnectionSecret, _model: &str) -> ModelFacts {
        ModelFacts {
            efforts: Vec::new(),
            inputs: self.inputs.clone(),
        }
    }

    fn run_turn(
        &self,
        request: ProviderTurn,
        tools: Vec<ToolSpec>,
        environment: Arc<dyn ToolEnvironment>,
        cancellation: TurnCancellation,
    ) -> Box<dyn ProviderStream> {
        self.turns
            .lock()
            .expect("the turn log is not poisoned")
            .push(request.clone());
        let script = self
            .scripts
            .lock()
            .expect("the script queue is not poisoned")
            .pop_front()
            .expect("a script for every Turn");
        FakeModel::new(script, discovery()).run_turn(request, tools, environment, cancellation)
    }
}

fn recording(
    script: Vec<FakeScriptItem>,
    inputs: InputSupport,
    turns: Arc<Mutex<Vec<ProviderTurn>>>,
) -> Arc<dyn ProviderClient> {
    recording_per_turn(vec![script], inputs, turns)
}

fn recording_per_turn(
    scripts: Vec<Vec<FakeScriptItem>>,
    inputs: InputSupport,
    turns: Arc<Mutex<Vec<ProviderTurn>>>,
) -> Arc<dyn ProviderClient> {
    Arc::new(RecordingProvider {
        scripts: Mutex::new(scripts.into()),
        inputs,
        turns,
    })
}

fn captured(turns: &Arc<Mutex<Vec<ProviderTurn>>>) -> Vec<ProviderTurn> {
    turns.lock().expect("the turn log is not poisoned").clone()
}

fn list_call() -> FakeScriptItem {
    FakeScriptItem::ToolCall {
        tool: "list_folder".to_owned(),
        arguments: "{}".to_owned(),
        label: Some("Listing the folder".to_owned()),
        capability: Capability::ReadListing,
    }
}

fn idle(state: &morph::state::AppState) -> bool {
    !state.frame.assistant.chat.running && state.assistant.turn.is_none()
}

fn ask(driver: &mut HeadlessDriver, message: &str) {
    send(driver, PanelMessage::ComposerChanged(message.to_owned()));
    send(driver, PanelMessage::SendPressed);
    driver.wait_until(idle);
}

fn ready_driver(provider: Arc<dyn ProviderClient>) -> HeadlessDriver {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(provider);
    driver.use_memory_key_store();
    driver.boot();
    open_path(&mut driver, &fake_path("home"));
    connect(&mut driver);
    driver
}

/// Selects exactly the entries with these names through the Shell's
/// selection helper, so the host and the Shell agree on the set.
fn select(driver: &mut HeadlessDriver, names: &[&str]) {
    let ids: Vec<_> = names
        .iter()
        .map(|name| {
            store_id(driver, name).unwrap_or_else(|| panic!("no visible entry named {name}"))
        })
        .collect();
    let next = ViewSelection::from_parts(ids, None, None);
    let commands = morph::update::selection::apply(driver.state_mut(), next);
    driver.run_commands(commands);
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
        PanelMessage::SetupSecretInput("sk-chat-secret".to_owned()),
    );
    send(driver, PanelMessage::SetupTestRequested);
    driver.wait_until(|state| {
        state.frame.assistant.screen == PanelScreen::Chat
            && state.frame.assistant.chat.active.is_some()
    });
}

#[test]
fn one_turn_streams_an_answer_and_the_conversation_is_saved() {
    let mut driver = HeadlessDriver::fake().expect("a driver");
    driver.use_assistant_provider(fake());
    driver.use_memory_key_store();
    driver.boot();
    open_path(&mut driver, &fake_path("home"));
    connect(&mut driver);

    send(
        &mut driver,
        PanelMessage::ComposerChanged("Say hello".to_owned()),
    );
    send(&mut driver, PanelMessage::SendPressed);

    driver.wait_until(|state| {
        state
            .frame
            .assistant
            .chat
            .conversation
            .messages
            .iter()
            .any(|message| {
                message.role == MessageRole::Assistant
                    && message.text == "Hello **world**"
                    && message.status == MessageStatus::Complete
            })
    });

    let conversation = &driver.state().frame.assistant.chat.conversation;
    assert_eq!(
        conversation.messages[0].role,
        MessageRole::User,
        "the user message came first"
    );
    assert_eq!(conversation.messages[0].text, "Say hello");

    let chats = driver.data_root().join("chats");
    driver.wait_until(|_| {
        std::fs::read_dir(&chats)
            .map(|entries| entries.flatten().next().is_some())
            .unwrap_or(false)
    });
    let file = std::fs::read_dir(&chats)
        .expect("the chats directory")
        .flatten()
        .next()
        .expect("a saved chat")
        .path();
    let body = std::fs::read_to_string(&file).expect("the chat file");
    assert!(body.contains("Hello "));
    assert!(
        !body.contains("sk-chat-secret"),
        "the chat file never holds the key"
    );
}

/// The model is told the earlier result is unchanged, so the second Turn can
/// answer from it. The scripted second Turn makes no tool call, and no second
/// Step appears in the transcript.
#[test]
fn a_second_turn_reuses_an_unchanged_result_without_a_repeated_tool_call() {
    let turns = Arc::new(Mutex::new(Vec::new()));
    let mut driver = ready_driver(recording_per_turn(
        vec![
            vec![
                list_call(),
                FakeScriptItem::Text("Two entries.".to_owned()),
                FakeScriptItem::Finish,
            ],
            vec![
                FakeScriptItem::Text("Still two.".to_owned()),
                FakeScriptItem::Finish,
            ],
        ],
        InputSupport::default(),
        turns.clone(),
    ));

    ask(&mut driver, "List the folder");
    assert_eq!(
        driver.state().assistant.memory.entries().len(),
        1,
        "the listing was kept"
    );
    assert_eq!(captured(&turns).len(), 1);

    ask(&mut driver, "And now?");
    let turns = captured(&turns);
    assert_eq!(turns.len(), 2, "both turns reached the provider");
    assert!(
        turns[1].instructions.contains("[unchanged] list_folder"),
        "the second prompt carries the earlier result: {}",
        turns[1].instructions
    );
    let listing_steps: usize = driver
        .state()
        .frame
        .assistant
        .chat
        .conversation
        .timeline
        .iter()
        .map(|item| match item {
            TimelineItem::StepSummary(summary) => summary
                .steps
                .iter()
                .filter(|step| step.tool == "list_folder")
                .count(),
            _ => 0,
        })
        .sum();
    assert_eq!(listing_steps, 1, "the listing was not called again");
}

/// A watcher event, like any other change to the open folder, puts the kept
/// result in `changed` state for the next Turn.
#[test]
fn a_watcher_event_marks_the_earlier_result_changed() {
    let turns = Arc::new(Mutex::new(Vec::new()));
    let mut driver = ready_driver(recording_per_turn(
        vec![
            vec![
                list_call(),
                FakeScriptItem::Text("Two entries.".to_owned()),
                FakeScriptItem::Finish,
            ],
            vec![
                FakeScriptItem::Text("It changed.".to_owned()),
                FakeScriptItem::Finish,
            ],
        ],
        InputSupport::default(),
        turns.clone(),
    ));

    ask(&mut driver, "List the folder");
    driver.apply(&FixtureChange::Write {
        path: PathBuf::from("home/notes.txt"),
        bytes: b"new notes".to_vec(),
    });
    driver.wait_for_watch_events(1);
    ask(&mut driver, "And now?");

    let turns = captured(&turns);
    assert_eq!(turns.len(), 2);
    assert!(
        turns[1].instructions.contains("[changed] list_folder"),
        "the watcher invalidated the result: {}",
        turns[1].instructions
    );
}

/// An approved Plan announces its touched paths before its outcomes, so a
/// result about the same folder is marked changed in the next Turn.
#[test]
fn an_approved_plan_marks_the_earlier_result_changed() {
    let turns = Arc::new(Mutex::new(Vec::new()));
    let mut driver = ready_driver(recording_per_turn(
        vec![
            vec![
                list_call(),
                FakeScriptItem::ToolCall {
                    tool: "propose_plan".to_owned(),
                    arguments:
                        r#"{"operations":[{"kind":"create_folder","parent":"","name":"planned"}]}"#
                            .to_owned(),
                    label: Some("Planning".to_owned()),
                    capability: Capability::ModifyFiles,
                },
                FakeScriptItem::Text("Done.".to_owned()),
                FakeScriptItem::Finish,
            ],
            vec![
                FakeScriptItem::Text("It changed.".to_owned()),
                FakeScriptItem::Finish,
            ],
        ],
        InputSupport::default(),
        turns.clone(),
    ));

    send(
        &mut driver,
        PanelMessage::ComposerChanged("List and plan".to_owned()),
    );
    send(&mut driver, PanelMessage::SendPressed);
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
    let card = driver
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
        .expect("the plan card");
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Approve,
        },
    );
    driver.wait_until(idle);
    assert_eq!(captured(&turns).len(), 1, "the plan was one Turn");
    let entries = driver.state().assistant.memory.entries().to_vec();
    assert_eq!(entries.len(), 1, "the listing was kept");
    assert!(
        driver.state().assistant.memory.journal_changed(&entries[0]),
        "the plan marked the listing changed"
    );

    ask(&mut driver, "And now?");
    let turns = captured(&turns);
    assert_eq!(turns.len(), 2);
    assert!(
        turns[1].instructions.contains("[changed] list_folder"),
        "the plan invalidated the result: {}",
        turns[1].instructions
    );
}

/// Memory belongs to one Conversation. Starting a new chat drops the earlier
/// results, so a Turn in the new chat gets no reused answer.
#[test]
fn a_new_conversation_clears_the_remembered_results() {
    let turns = Arc::new(Mutex::new(Vec::new()));
    let mut driver = ready_driver(recording_per_turn(
        vec![
            vec![
                list_call(),
                FakeScriptItem::Text("Two entries.".to_owned()),
                FakeScriptItem::Finish,
            ],
            vec![
                FakeScriptItem::Text("Fresh start.".to_owned()),
                FakeScriptItem::Finish,
            ],
        ],
        InputSupport::default(),
        turns.clone(),
    ));

    ask(&mut driver, "List the folder");
    assert_eq!(driver.state().assistant.memory.entries().len(), 1);
    send(&mut driver, PanelMessage::NewChat);
    ask(&mut driver, "Fresh start");

    let turns = captured(&turns);
    assert_eq!(turns.len(), 2);
    assert!(
        !turns[1]
            .instructions
            .contains("Earlier results in this conversation"),
        "the new chat starts without the old results: {}",
        turns[1].instructions
    );
}

const PHOTO: &[u8] = b"fake-png-bytes";

fn photo_driver(provider: Arc<dyn ProviderClient>) -> HeadlessDriver {
    let platform = FakePlatform::builder()
        .dir("home")
        .file("home/photo.png", PHOTO)
        .add_root("home", None, RootKind::Home)
        .build();
    let mut driver = HeadlessDriver::over_platform(platform, Vec::new()).expect("a driver");
    driver.use_assistant_provider(provider);
    driver.use_memory_key_store();
    driver.boot();
    open_path(&mut driver, &fake_path("home"));
    driver.wait_until(|state| {
        state
            .store
            .entries()
            .iter()
            .any(|entry| entry.name == "photo.png")
    });
    connect(&mut driver);
    driver
}

/// A picture is attached only when the chosen model says it reads images.
/// The model that cannot read it gets no bytes and is told why in the
/// selection note carried by the prompt.
#[test]
fn an_image_reaches_only_a_model_that_reads_images() {
    let readable = Arc::new(Mutex::new(Vec::new()));
    let mut driver = photo_driver(recording(
        vec![
            FakeScriptItem::Text("I see it.".to_owned()),
            FakeScriptItem::Finish,
        ],
        InputSupport {
            images: vec![ImageType::Png],
            ..InputSupport::default()
        },
        readable.clone(),
    ));
    driver.wait_until(|state| {
        state
            .frame
            .assistant
            .inputs
            .images
            .contains(&ImageType::Png)
    });
    select(&mut driver, &["photo.png"]);
    ask(&mut driver, "What is this?");

    let turns = captured(&readable);
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].attachments.len(), 1);
    assert_eq!(turns[0].attachments[0].name, "photo.png");
    assert_eq!(
        turns[0].attachments[0].kind,
        AttachmentKind::Image(ImageType::Png)
    );
    assert_eq!(turns[0].attachments[0].bytes, PHOTO);
    let records = driver.state().assistant.privacy.records();
    assert_eq!(records.len(), 1, "the picture is one Privacy record");
    assert_eq!(records[0].bytes, PHOTO.len() as u64);

    let silent = Arc::new(Mutex::new(Vec::new()));
    let mut driver = photo_driver(recording(
        vec![
            FakeScriptItem::Text("I cannot see it.".to_owned()),
            FakeScriptItem::Finish,
        ],
        InputSupport::default(),
        silent.clone(),
    ));
    select(&mut driver, &["photo.png"]);
    ask(&mut driver, "What is this?");

    let turns = captured(&silent);
    assert_eq!(turns.len(), 1);
    assert!(
        turns[0].attachments.is_empty(),
        "a model that does not read images gets no bytes"
    );
    assert!(
        turns[0]
            .instructions
            .contains("photo.png  [not supported: this model does not read images]"),
        "the selection note says why: {}",
        turns[0].instructions
    );
    assert!(
        driver.state().assistant.privacy.records().is_empty(),
        "nothing was sent"
    );
}
