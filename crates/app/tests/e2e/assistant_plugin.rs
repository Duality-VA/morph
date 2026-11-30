//! Plugin-install e2e scenario (checkpoint 4 evidence; Requirements 24.5,
//! 24.7, 24.8, 24.9, 26.4).
//!
//! Task 20.4. The Fake_Model proposes a package whose source this test owns:
//! nothing is read from the repository's `plugins/` directory. Approving the
//! install card writes the package into the temporary User_Plugin_Directory,
//! the Shell hands the folder to `Runtime::add_plugin`, and the plugin's views
//! join the offered list without a restart. Pressing `Switch to <view>` on the
//! success card makes that view the active one.
//!
//! This is the one scenario that needs the real filesystem: the Shell validates
//! an approved install with `plugin_host::prepare_plugin`, which reads a real
//! directory.

use std::sync::Arc;

use ai_host::provider::{FakeModel, FakeScriptItem, ModelDiscovery, ModelOption};
use engine_core::{ProviderId, VfsPath};
use morph::message::Msg;
use morph::state::PluginPhase;
use view_host::FrameMessage;
use view_host::frame::assistant::{PanelMessage, PanelScreen, SetupStep};
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, Capability, Mode, Provider, SuccessActionKind, SuccessCard,
    TimelineItem,
};

use crate::support::driver::HeadlessDriver;
use crate::support::open_path;

/// The plugin id, which is also the folder name inside the User_Plugin_Directory.
const PLUGIN_ID: &str = "fixture-cards";
/// The view the plugin offers with the lower score, so it is offered but not
/// the one the runtime makes active.
const CARDS_ADDRESS: &str = "fixture-cards.cards";
/// The view the plugin offers with the higher score, which the runtime makes
/// active as soon as the plugin is loaded.
const TABLE_ADDRESS: &str = "fixture-cards.table";

/// The package the test owns: a manifest and the entry that declares two views.
struct Package {
    manifest: String,
    entry: String,
}

fn package() -> Package {
    Package {
        manifest: concat!(
            "id = \"fixture-cards\"\n",
            "name = \"Fixture cards\"\n",
            "version = \"0.1.0\"\n",
            "api_version = \"1\"\n",
            "entry = \"init.lua\"\n",
        )
        .to_owned(),
        // Two views with different scores: `choose` makes the highest score
        // active, so `cards` is offered and still not active, which is what
        // makes the success card's `Switch to Cards` button observable.
        entry: concat!(
            "return {\n",
            "    views = {\n",
            "        {\n",
            "            id = \"cards\",\n",
            "            title = \"Cards\",\n",
            "            matches = function(ctx) return 20 end,\n",
            "            init = function(ctx) return {} end,\n",
            "            render = function(state, data) return nil end,\n",
            "        },\n",
            "        {\n",
            "            id = \"table\",\n",
            "            title = \"Table\",\n",
            "            matches = function(ctx) return 80 end,\n",
            "            init = function(ctx) return {} end,\n",
            "            render = function(state, data) return nil end,\n",
            "        },\n",
            "    },\n",
            "}\n",
        )
        .to_owned(),
    }
}

/// One JSON string literal for `text`.
///
/// The scripted call carries its arguments as JSON text, so the package has to
/// be escaped for JSON rather than for Rust.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// The `propose_plugin` arguments for `package`.
fn arguments(package: &Package) -> String {
    format!(
        concat!(
            r#"{{"id":{id},"files":["#,
            r#"{{"path":"plugin.toml","content":{manifest}}},"#,
            r#"{{"path":"init.lua","content":{entry}}}],"#,
            r#""views":[{{"id":"cards","title":"Cards"}},{{"id":"table","title":"Table"}}]}}"#,
        ),
        id = quoted(PLUGIN_ID),
        manifest = quoted(&package.manifest),
        entry = quoted(&package.entry),
    )
}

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

fn send(driver: &mut HeadlessDriver, message: PanelMessage) {
    driver.send(Msg::Frame(FrameMessage::Assistant(message)));
}

fn connect(driver: &mut HeadlessDriver) {
    send(driver, PanelMessage::Toggle);
    send(driver, PanelMessage::Connect);
    send(driver, PanelMessage::SetupChooseProvider(Provider::OpenAi));
    send(
        driver,
        PanelMessage::SetupSecretInput("sk-plugin-secret".to_owned()),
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

/// The newest Success_Card.
fn success_card(driver: &HeadlessDriver) -> Option<SuccessCard> {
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
            TimelineItem::Success(card) => Some(card.clone()),
            _ => None,
        })
}

/// The plugin ids the running Plugin_Runtime knows.
fn plugin_ids(driver: &HeadlessDriver) -> Vec<String> {
    driver
        .state()
        .plugin
        .as_ref()
        .map(|plugin| {
            plugin
                .plugins()
                .into_iter()
                .map(|info| info.id.as_str().to_owned())
                .collect()
        })
        .unwrap_or_default()
}

/// The addresses the runtime offers for the open folder, with their scores.
fn offered(driver: &HeadlessDriver) -> Vec<(String, f64)> {
    driver
        .state()
        .offered
        .iter()
        .map(|offered| (offered.address.as_str().to_owned(), offered.score))
        .collect()
}

/// Whether the switcher marks the view with `address` as the active one.
fn switched_to(driver: &HeadlessDriver, address: &str) -> bool {
    driver
        .state()
        .frame
        .pane
        .views
        .iter()
        .any(|row| row.id.as_str() == address && row.active)
}

fn idle(state: &morph::state::AppState) -> bool {
    !state.frame.assistant.chat.running && state.assistant.turn.is_none()
}

#[test]
fn an_approved_package_is_written_loaded_and_offered_without_a_restart() {
    let package = package();
    let mut driver = HeadlessDriver::temp_dir().expect("a driver over a real directory");
    driver.use_assistant_provider(Arc::new(FakeModel::new(
        vec![
            FakeScriptItem::ToolCall {
                tool: "propose_plugin".to_owned(),
                arguments: arguments(&package),
                label: Some("Writing the plugin".to_owned()),
                capability: Capability::WritePlugin,
            },
            FakeScriptItem::Text("Installed.".to_owned()),
            FakeScriptItem::Finish,
        ],
        discovery(),
    )));
    driver.use_memory_key_store();
    driver.boot();

    // A real folder to look at. It lives inside the temporary Config_Directory,
    // so the driver's `TempDir` keeps it alive.
    let work = driver.config_root().join("work");
    std::fs::create_dir_all(&work).expect("the work folder");
    std::fs::write(work.join("a.txt"), b"a").expect("a file");
    let scope =
        VfsPath::new(ProviderId::new(morph::engine::PROVIDER_ID), &work).expect("an absolute path");
    open_path(&mut driver, &scope);
    connect(&mut driver);

    // Nothing knows this plugin yet: the runtime started over an empty plugin
    // root, and the install folder is absent, so every write that creates the
    // package is a `CreateNew` write.
    let target = driver.state().config_dir.user_plugins.join(PLUGIN_ID);
    assert!(
        target.starts_with(driver.config_root()),
        "the install target is inside the temporary User_Plugin_Directory: {}",
        target.display()
    );
    assert!(
        !target.exists(),
        "the install folder starts absent: {}",
        target.display()
    );
    assert_eq!(driver.state().plugin_phase, PluginPhase::Ready);
    assert!(
        !plugin_ids(&driver).iter().any(|id| id == PLUGIN_ID),
        "the plugin is not loaded before the install: {:?}",
        plugin_ids(&driver)
    );
    assert!(
        offered(&driver).is_empty(),
        "no view is offered for this folder yet: {:?}",
        offered(&driver)
    );

    // One Plugin-mode Turn proposes the package.
    send(&mut driver, PanelMessage::ModeChanged(Mode::Plugin));
    assert_eq!(driver.state().frame.assistant.chat.mode(), Mode::Plugin);
    send(
        &mut driver,
        PanelMessage::ComposerChanged("Show my receipts as cards".to_owned()),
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

    let card = open_card(&driver).expect("the install card");
    assert_eq!(card.title, format!("Install plugin {PLUGIN_ID}"));
    assert!(
        card.rows
            .iter()
            .any(|row| row.description.starts_with("plugin.toml (")),
        "the card lists the manifest: {:?}",
        card.rows
            .iter()
            .map(|row| row.description.as_str())
            .collect::<Vec<_>>()
    );
    assert!(
        card.rows
            .iter()
            .any(|row| row.description.starts_with("init.lua (")),
        "the card lists the entry"
    );
    assert!(
        card.rows.iter().any(|row| row.description == "View: Cards")
            && card.rows.iter().any(|row| row.description == "View: Table"),
        "the card lists the declared views"
    );

    // Approving it writes the package and loads it.
    send(
        &mut driver,
        PanelMessage::CardDecision {
            id: card.id,
            decision: ApprovalDecision::Approve,
        },
    );
    // The offered list arrives with the `Scored` answer the new plugin sends to
    // the open Location_Session, one step after the load itself.
    driver.wait_until(|state| {
        state
            .offered
            .iter()
            .any(|offered| offered.address.as_str() == CARDS_ADDRESS)
    });
    driver.wait_until(idle);

    // The package is in the temporary User_Plugin_Directory, exactly as the
    // test wrote it.
    assert!(target.is_dir(), "the install folder was created");
    assert_eq!(
        std::fs::read_to_string(target.join("plugin.toml")).expect("the manifest on disk"),
        package.manifest
    );
    assert_eq!(
        std::fs::read_to_string(target.join("init.lua")).expect("the entry on disk"),
        package.entry
    );

    // The running runtime loaded the plugin; it was not restarted to do it.
    assert_eq!(
        driver.state().plugin_phase,
        PluginPhase::Ready,
        "the Plugin_Runtime kept running"
    );
    assert!(
        plugin_ids(&driver).iter().any(|id| id == PLUGIN_ID),
        "the runtime knows the plugin: {:?}",
        plugin_ids(&driver)
    );

    // Both views are offered for the folder without a restart, and the runtime
    // makes the higher score active.
    let offered = offered(&driver);
    assert!(
        offered
            .iter()
            .any(|(address, score)| address == CARDS_ADDRESS && *score == 20.0),
        "the cards view is offered: {offered:?}"
    );
    assert!(
        offered
            .iter()
            .any(|(address, score)| address == TABLE_ADDRESS && *score == 80.0),
        "the table view is offered: {offered:?}"
    );
    assert_eq!(
        driver
            .state()
            .active_view
            .as_ref()
            .map(|view| view.as_str()),
        Some(TABLE_ADDRESS),
        "the highest score is active before the card's button is pressed"
    );

    // The success card names the plugin and offers one button per view.
    let success = success_card(&driver).expect("the install success card");
    assert_eq!(success.title, format!("Plugin {PLUGIN_ID} installed"));
    let switch = success
        .actions
        .iter()
        .find(|action| action.kind == SuccessActionKind::SwitchView(CARDS_ADDRESS.to_owned()))
        .unwrap_or_else(|| {
            panic!(
                "the card offers a button for the cards view: {:?}",
                success.actions
            )
        });
    assert_eq!(switch.label, "Switch to Cards");

    // `Switch to this view` makes it the active one, through the same change of
    // view the switcher performs.
    send(
        &mut driver,
        PanelMessage::SuccessActionPressed(switch.kind.clone()),
    );
    driver.wait_until(|state| {
        state
            .active_view
            .as_ref()
            .is_some_and(|view| view.as_str() == CARDS_ADDRESS)
    });
    assert!(
        switched_to(&driver, CARDS_ADDRESS),
        "the switcher marks the plugin's view active: {:?}",
        driver.state().frame.pane.views
    );
    assert!(!switched_to(&driver, TABLE_ADDRESS));
}
