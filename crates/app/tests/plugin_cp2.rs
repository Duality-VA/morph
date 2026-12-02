//! CP2 data-level scenarios: the Project_Store, conversations and closing.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ai_host::ChatStore;
use engine_core::{DirectoryPage, ProviderId, VfsPath};
use morph::assistant::project::store::{
    ProjectRecord, ProjectStore, STORE_VERSION, conversation_text,
};
use plugin_host::{LocationEvent, Runtime, RuntimeConfig};
use view_model::assistant::{
    Conversation, ConversationId, Message, MessageRole, MessageStatus, Mode, TimelineItem,
};
use view_model::project::{PluginOrigin, ProjectEvent, ProjectEventKind};

fn provider() -> ProviderId {
    ProviderId::new(morph::engine::PROVIDER_ID)
}

fn vfs_path(path: &Path) -> VfsPath {
    VfsPath::new(provider(), path).expect("absolute")
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../plugin-host/tests/fixtures/add")
}

fn copy_plugin(source: &Path, destination: &Path) {
    std::fs::create_dir_all(destination).expect("create plugin directory");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), destination.join(file)).expect("copy fixture file");
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("runtime")
        .block_on(future)
}

#[test]
fn a_bad_version_is_skipped_and_its_draft_stays() {
    let temp = tempfile::tempdir().expect("tempdir");
    let projects = temp.path().join("plugin-projects");
    std::fs::create_dir_all(&projects).expect("projects");
    let good = ProjectRecord {
        version: STORE_VERSION,
        plugin: "good".to_owned(),
        name: "Good".to_owned(),
        origin: "generated".to_owned(),
        forked_from: None,
        conversation: "00".repeat(16),
        saved_hash: None,
        starter: "table".to_owned(),
    };
    std::fs::write(
        projects.join("good.json"),
        serde_json::to_vec(&good).expect("json"),
    )
    .expect("write good");
    let mut bad = good.clone();
    bad.plugin = "bad".to_owned();
    bad.version = 99;
    std::fs::write(
        projects.join("bad.json"),
        serde_json::to_vec(&bad).expect("json"),
    )
    .expect("write bad");
    std::fs::create_dir_all(temp.path().join("plugin-drafts/bad")).expect("draft");
    std::fs::write(temp.path().join("plugin-drafts/bad/init.lua"), "return {}")
        .expect("draft file");

    let vfs = morph::engine::local_vfs();
    let store = ProjectStore::new(vfs_path(&projects));
    let loaded = block_on(store.read_all(&vfs));
    assert_eq!(loaded.records.len(), 1);
    assert_eq!(loaded.records[0].plugin, "good");
    assert_eq!(loaded.warnings.len(), 1);
    assert!(temp.path().join("plugin-drafts/bad/init.lua").exists());
}

#[test]
fn a_project_conversation_round_trips_and_carries_its_plugin() {
    let temp = tempfile::tempdir().expect("tempdir");
    let store = ChatStore::new(temp.path(), ai_host::Redactor::new(Vec::new()));
    let id = ConversationId::from_bytes([7; 16]);
    let conversation = Conversation {
        id,
        title: "Bills".to_owned(),
        mode: Mode::Plugin,
        messages: vec![Message {
            role: MessageRole::User,
            status: MessageStatus::Complete,
            text: "make a bills view".to_owned(),
            created_at_ms: 1,
        }],
        timeline: vec![TimelineItem::Project(ProjectEvent {
            kind: ProjectEventKind::Saved,
            text: "Saved".to_owned(),
            diff: None,
            at_ms: 2,
        })],
        project: Some("bills-view".to_owned()),
        created_at_ms: 1,
        changed_at_ms: 2,
    };
    store.save(&conversation).expect("save");
    let loaded = store.load(&id).expect("load");
    assert_eq!(loaded.project.as_deref(), Some("bills-view"));
    assert!(matches!(
        loaded.timeline.first(),
        Some(TimelineItem::Project(event)) if event.text == "Saved"
    ));
    let summary = store
        .list()
        .expect("list")
        .into_iter()
        .find_map(|entry| match entry {
            ai_host::ChatEntry::Saved(summary) => Some(summary),
            _ => None,
        })
        .expect("a saved summary");
    assert_eq!(summary.project.as_deref(), Some("bills-view"));
    assert_eq!(conversation_text(loaded.id), conversation_text(id));
}

#[test]
fn closing_a_project_unloads_the_draft_and_restores_the_saved_view() {
    let temp = tempfile::tempdir().expect("tempdir");
    let saved_root = temp.path().join("plugins");
    copy_plugin(&fixtures().join("scored"), &saved_root.join("scored"));
    let draft_dir = temp.path().join("draft").join("scored");
    copy_plugin(&fixtures().join("scored"), &draft_dir);
    std::fs::write(
        draft_dir.join("init.lua"),
        r#"
return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.column { children = { ui.text { text = "draft" } } }
            end,
        },
    },
}
"#,
    )
    .expect("draft entry");

    let config = morph::config::ConfigDir {
        root: temp.path().join("config"),
        data_dir: temp.path().join("data"),
        settings_file: temp.path().join("config/settings.toml"),
        user_plugins: temp.path().join("plugins"),
    };
    let mut state = morph::state::AppState::new(vec![saved_root.clone()], config);
    let scope = vfs_path(&temp.path().join("location"));
    state.location = Some(scope.clone());
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![saved_root],
        ..RuntimeConfig::default()
    });
    runtime.open_location(scope.clone());
    let _ = runtime.add_page(DirectoryPage {
        path: scope,
        entries: Vec::new(),
        next_cursor: None,
    });
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut saved_address = None;
    while Instant::now() < deadline && saved_address.is_none() {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(choice) = event {
                    saved_address = choice.active;
                }
            }
        } else {
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    let saved_address = saved_address.expect("the saved view is active");
    let prepared = plugin_host::prepare_plugin(&draft_dir).expect("prepared draft");
    runtime.load_draft(prepared).expect("draft loads");
    let plugin = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "scored")
        .expect("the plugin")
        .id;
    let _ = plugin;
    state.plugin = Some(runtime);
    state.assistant.project.session.open = Some(ai_host::OpenProject {
        plugin: ai_host::tools::project::paths::PluginIdArg::new("scored").expect("id"),
        origin: PluginOrigin::Generated,
        draft_dir: vfs_path(&draft_dir),
        conversation: ConversationId::from_bytes([1; 16]),
    });
    state.assistant.project.previous_view = Some(saved_address.clone());
    let commands = morph::assistant::project::close_project(&mut state);
    let _ = commands;
    assert!(state.assistant.project.session.open.is_none());
    assert!(
        state
            .plugin
            .as_ref()
            .expect("runtime")
            .views()
            .iter()
            .all(|view| !view.draft),
        "the saved views are back"
    );
}
