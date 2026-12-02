//! CP1 end-to-end scenarios, the draft lifecycle and write confinement.
//!
//! These tests drive the Shell's project IO against a real `LocalFs` and the
//! real Plugin_Runtime, so they cover the path a Turn actually takes:
//! create → edit → reload → preview → save → reopen → discard.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use ai_host::tools::project::args::{
    CreatePluginArgs, Edits, PatchPluginFileArgs, StarterArg, WritePluginFileArgs,
};
use ai_host::tools::project::paths::{PluginIdArg, PluginPath};
use ai_host::{EditBatch, OpenProject, ProjectCall, ProjectRequest, ProjectSession};
use async_trait::async_trait;
use engine_core::{
    DirectoryPage, DiskSpace, Entry, EntryId, EntryKind, FileReadResult, ListOptions,
    OperationHandle, OperationRequest, ProviderId, ReadOptions, Result as EngineResult, Root, Vfs,
    VfsPath, WatchHandle, WatchOptions, WriteMode,
};
use morph::assistant::project::tools::{IoOutcome, run_io};
use morph::assistant::project::{hash, save};
use plugin_host::preview::{PreviewJob, PreviewOutcome};
use plugin_host::{LocationEvent, Runtime, RuntimeConfig};
use proptest::prelude::*;
use view_model::project::PluginOrigin;

fn provider() -> ProviderId {
    ProviderId::new(morph::engine::PROVIDER_ID)
}

fn vfs_path(path: &std::path::Path) -> VfsPath {
    VfsPath::new(provider(), path).expect("an absolute path")
}

fn real_vfs() -> Arc<dyn Vfs> {
    morph::engine::local_vfs()
}

fn session(temp: &std::path::Path) -> ProjectSession {
    ProjectSession {
        drafts_root: vfs_path(&temp.join("plugin-drafts")),
        user_plugins: vfs_path(&temp.join("plugins")),
        open: None,
    }
}

fn step() -> view_model::assistant::StepId {
    view_model::assistant::StepId::from_bytes([9; 16])
}

fn edit_call(request: ProjectRequest) -> ProjectCall {
    ProjectCall {
        step: step(),
        request,
        batch: EditBatch { last: true },
    }
}

fn opened(outcome: IoOutcome) -> plugin_host::PreparedPlugin {
    match outcome {
        IoOutcome::Opened { prepared, .. } => prepared,
        other => panic!("expected an opened project, got {other:?}"),
    }
}

fn edited(outcome: IoOutcome) -> plugin_host::PreparedPlugin {
    match outcome {
        IoOutcome::Edited { prepared, .. } => prepared,
        other => panic!("expected an edit, got {other:?}"),
    }
}

async fn create_project(
    vfs: &Arc<dyn Vfs>,
    session: &mut ProjectSession,
    scope: &VfsPath,
    id: &str,
) -> plugin_host::PreparedPlugin {
    let request = ProjectRequest::Create(CreatePluginArgs {
        id: PluginIdArg::new(id).expect("id"),
        name: "Demo".to_owned(),
        starter: StarterArg::Table,
    });
    let outcome = run_io(vfs, session, scope, None, &edit_call(request)).await;
    let prepared = opened(outcome);
    session.open = Some(OpenProject {
        plugin: PluginIdArg::new(id).expect("id"),
        origin: PluginOrigin::Generated,
        draft_dir: vfs_path(&prepared.dir),
        conversation: view_model::assistant::ConversationId::from_bytes([1; 16]),
    });
    prepared
}

async fn write_and_prepare(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    scope: &VfsPath,
    path: &str,
    content: &str,
) -> plugin_host::PreparedPlugin {
    let request = ProjectRequest::Write(WritePluginFileArgs {
        path: PluginPath::new(path).expect("path"),
        content: content.to_owned(),
        label: None,
    });
    let outcome = run_io(vfs, session, scope, None, &edit_call(request)).await;
    edited(outcome)
}

fn start_runtime(plugin_roots: Vec<PathBuf>) -> (Runtime, plugin_host::Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots,
        ..RuntimeConfig::default()
    })
}

fn next_response(responses: &mut plugin_host::Responses) -> plugin_host::Response {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        if let Ok(response) = responses.try_recv() {
            return response;
        }
        assert!(Instant::now() < deadline, "no response");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wait_draft_loaded(runtime: &mut Runtime, responses: &mut plugin_host::Responses) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let response = next_response(responses);
        for event in runtime.observe(&response) {
            if let LocationEvent::DraftLoaded { result, .. } = event {
                result.expect("the draft loads");
                return;
            }
        }
    }
    panic!("the draft did not load");
}

fn wait_view_chosen(runtime: &mut Runtime, responses: &mut plugin_host::Responses) {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let response = next_response(responses);
        if runtime
            .observe(&response)
            .iter()
            .any(|event| matches!(event, LocationEvent::ViewChosen(_)))
        {
            return;
        }
    }
    panic!("no view was chosen");
}

fn wait_preview(runtime: &mut Runtime, responses: &mut plugin_host::Responses) -> PreviewOutcome {
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let response = next_response(responses);
        for event in runtime.observe(&response) {
            if let LocationEvent::PreviewDone { outcome, .. } = event {
                return outcome;
            }
        }
    }
    panic!("the preview did not finish");
}

fn open_demo_location(runtime: &mut Runtime, base: &std::path::Path) {
    let path = vfs_path(&base.join("location"));
    runtime.open_location(path.clone());
    let page = DirectoryPage {
        path: path.clone(),
        entries: vec![Entry {
            id: EntryId::new("a.txt"),
            path: vfs_path(&base.join("location").join("a.txt")),
            display_name: "a.txt".to_owned(),
            kind: EntryKind::File,
            size: Some(3),
            modified_at: None,
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        }],
        next_cursor: None,
    };
    let _ = runtime.add_page(page);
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
fn cp1_create_edit_preview_save_reopen_and_discard() {
    let temp = tempfile::tempdir().expect("tempdir");
    let vfs = real_vfs();
    let scope = vfs_path(temp.path());
    let mut session = session(temp.path());
    block_on(async {
        let prepared = create_project(&vfs, &mut session, &scope, "demo").await;
        let (mut runtime, mut responses) = start_runtime(Vec::new());
        open_demo_location(&mut runtime, temp.path());
        runtime.load_draft(prepared).expect("draft starts");
        wait_draft_loaded(&mut runtime, &mut responses);
        wait_view_chosen(&mut runtime, &mut responses);
        assert!(
            runtime
                .views()
                .iter()
                .any(|view| view.address.as_str() == "demo.table" && view.draft)
        );

        // Edit the entry title through an exact patch.
        let request = ProjectRequest::Patch(PatchPluginFileArgs {
            path: PluginPath::new("init.lua").expect("path"),
            edits: Edits::try_from(vec![ai_host::tools::project::args::EditArg {
                search: "title = \"Table\"".to_owned(),
                replace: "title = \"My Table\"".to_owned(),
            }])
            .expect("one edit"),
            label: None,
        });
        let outcome = run_io(&vfs, &session, &scope, None, &edit_call(request)).await;
        let prepared = edited(outcome);
        runtime.load_draft(prepared.clone()).expect("draft reloads");
        wait_draft_loaded(&mut runtime, &mut responses);

        // Preview the draft.
        let view = runtime
            .views()
            .into_iter()
            .find(|view| view.address.as_str() == "demo.table")
            .expect("the draft view")
            .address
            .view()
            .clone();
        runtime
            .preview(prepared, PreviewJob::Render { view })
            .expect("preview starts");
        match wait_preview(&mut runtime, &mut responses) {
            PreviewOutcome::Rendered { node, .. } => {
                assert!(matches!(node, view_model::node::ViewNode::Table(_)));
            }
            other => panic!("expected a render, got {other:?}"),
        }

        // Save the draft.
        let outcome = run_io(
            &vfs,
            &session,
            &scope,
            None,
            &edit_call(ProjectRequest::SaveSummary),
        )
        .await;
        let (summary, token) = match outcome {
            IoOutcome::SaveSummary {
                summary,
                token,
                prepared: _,
            } => (summary, token),
            other => panic!("expected a save summary, got {other:?}"),
        };
        assert_eq!(
            summary.target,
            session.user_plugins.join("demo").expect("target")
        );
        let saved = run_io(
            &vfs,
            &session,
            &scope,
            None,
            &edit_call(ProjectRequest::Commit(token)),
        )
        .await;
        assert!(matches!(saved, IoOutcome::Saved { .. }), "{saved:?}");

        // Reopening the Saved_Plugin in a fresh runtime loads it.
        let (fresh, _responses) = start_runtime(vec![temp.path().join("plugins")]);
        assert!(
            fresh
                .plugins()
                .iter()
                .any(|info| info.id.as_str() == "demo")
        );
        assert!(
            fresh
                .views()
                .iter()
                .any(|view| view.address.as_str() == "demo.table")
        );

        // Discard removes the Draft only.
        let discarded = run_io(
            &vfs,
            &session,
            &scope,
            None,
            &edit_call(ProjectRequest::Discard),
        )
        .await;
        assert!(
            matches!(discarded, IoOutcome::Closed { .. }),
            "{discarded:?}"
        );
        assert!(!temp.path().join("plugin-drafts").join("demo").exists());
        assert!(temp.path().join("plugins").join("demo").exists());
    });
}

#[test]
fn a_revert_restores_the_saved_files() {
    let temp = tempfile::tempdir().expect("tempdir");
    let vfs = real_vfs();
    let scope = vfs_path(temp.path());
    let mut session = session(temp.path());
    block_on(async {
        let _ = create_project(&vfs, &mut session, &scope, "revert-demo").await;
        let _ = write_and_prepare(&vfs, &session, &scope, "README.md", "original").await;
        let token = match run_io(
            &vfs,
            &session,
            &scope,
            None,
            &edit_call(ProjectRequest::SaveSummary),
        )
        .await
        {
            IoOutcome::SaveSummary { token, .. } => token,
            other => panic!("{other:?}"),
        };
        let _ = run_io(
            &vfs,
            &session,
            &scope,
            None,
            &edit_call(ProjectRequest::Commit(token)),
        )
        .await;
        let _ = write_and_prepare(&vfs, &session, &scope, "README.md", "changed").await;

        save::revert(&vfs, &session).await.expect("revert");
        let root = morph::assistant::project::draft_io::DraftRoot::new(
            session.open.as_ref().expect("open").draft_dir.clone(),
        );
        let readme = PluginPath::new("README.md").expect("path");
        assert_eq!(root.read(&vfs, &readme).await.expect("read"), b"original");
    });
}

#[test]
fn the_content_hash_changes_with_a_rename() {
    let first = hash::content_hash(&[("views/a.lua".to_owned(), b"x".to_vec())]);
    let second = hash::content_hash(&[("views/b.lua".to_owned(), b"x".to_vec())]);
    assert_ne!(first, second);
}

/// A Vfs that records every write, create and operation target.
struct RecordingVfs {
    inner: Arc<dyn Vfs>,
    writes: Arc<Mutex<Vec<VfsPath>>>,
}

#[async_trait]
impl Vfs for RecordingVfs {
    fn provider_id(&self) -> &ProviderId {
        self.inner.provider_id()
    }

    async fn roots(&self) -> EngineResult<Vec<Root>> {
        self.inner.roots().await
    }

    async fn list(&self, path: &VfsPath, options: ListOptions) -> EngineResult<DirectoryPage> {
        self.inner.list(path, options).await
    }

    async fn stat(&self, path: &VfsPath) -> EngineResult<Entry> {
        self.inner.stat(path).await
    }

    async fn read(&self, path: &VfsPath, options: ReadOptions) -> EngineResult<FileReadResult> {
        self.inner.read(path, options).await
    }

    async fn watch(&self, path: &VfsPath, options: WatchOptions) -> EngineResult<WatchHandle> {
        self.inner.watch(path, options).await
    }

    async fn create_dir(&self, parent: &VfsPath, name: &str) -> EngineResult<Entry> {
        self.writes
            .lock()
            .expect("writes")
            .push(parent.join(name).expect("a child"));
        self.inner.create_dir(parent, name).await
    }

    async fn write_file(
        &self,
        parent: &VfsPath,
        name: &str,
        bytes: &[u8],
        mode: WriteMode,
    ) -> EngineResult<Entry> {
        self.writes
            .lock()
            .expect("writes")
            .push(parent.join(name).expect("a child"));
        self.inner.write_file(parent, name, bytes, mode).await
    }

    async fn start(&self, request: OperationRequest) -> EngineResult<OperationHandle> {
        for source in &request.sources {
            self.writes.lock().expect("writes").push(source.clone());
        }
        self.inner.start(request).await
    }

    async fn disk_space(&self, path: &VfsPath) -> EngineResult<DiskSpace> {
        self.inner.disk_space(path).await
    }
}

fn candidate_paths() -> impl Strategy<Value = String> {
    prop_oneof![
        Just("../escape.lua".to_owned()),
        Just("/etc/passwd".to_owned()),
        Just("views\\x.lua".to_owned()),
        "[a-z0-9/._-]{0,20}",
        "views/[a-z0-9-]{1,12}\\.lua",
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(6))]

    // Feature: plugin-mode, Property 4: Every plugin write stays inside its root
    #[test]
    fn every_tool_write_stays_inside_the_draft(
        content in "[A-Za-z0-9 ]{0,40}",
        path in candidate_paths(),
    ) {
        let temp = tempfile::tempdir().expect("tempdir");
        let writes = Arc::new(Mutex::new(Vec::new()));
        let recording = Arc::new(RecordingVfs {
            inner: real_vfs(),
            writes: Arc::clone(&writes),
        });
        let vfs: Arc<dyn Vfs> = recording;
        let scope = vfs_path(temp.path());
        let mut session = session(temp.path());
        std::fs::create_dir_all(temp.path().join("plugin-drafts")).expect("drafts root");
        block_on(async {
            let _ = create_project(&vfs, &mut session, &scope, "confined").await;
            if let Ok(relative) = PluginPath::new(&path) {
                let request = ProjectRequest::Write(WritePluginFileArgs {
                    path: relative,
                    content,
                    label: None,
                });
                let _ = run_io(&vfs, &session, &scope, None, &edit_call(request)).await;
            }
        });
        let draft = session.open.as_ref().expect("open").draft_dir.clone();
        for written in writes.lock().expect("writes").iter() {
            prop_assert!(
                written.is_within(&draft),
                "{written:?} escaped {draft:?}"
            );
        }
    }
}
