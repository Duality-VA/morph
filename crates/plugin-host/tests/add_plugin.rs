//! Tests for adding one plugin to a running runtime (`plugin.md` §13).
//!
//! These cover Requirement 26: preparation, the duplicate matrix, the
//! nonblocking add, the `PluginAdded` event, location rescoring, replacement
//! after failure, reload, budgets, the sandbox, bounded shutdown and restart
//! discovery.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind, ProviderId, VfsPath};
use plugin_host::{
    LoadStatus, LocationEvent, PluginId, PreparedPlugin, Reply, Request, Response, Responses,
    Runtime, RuntimeConfig, RuntimeError,
};

fn add_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/add")
}

fn fixture(name: &str) -> PathBuf {
    add_fixtures().join(name)
}

fn start_root() -> PathBuf {
    add_fixtures().join("start")
}

fn start() -> (Runtime, Responses) {
    Runtime::start(RuntimeConfig {
        plugin_roots: vec![start_root()],
        ..RuntimeConfig::default()
    })
}

fn copy_plugin(source: &Path, destination: &Path, name: &str) -> PathBuf {
    let target = destination.join(name);
    std::fs::create_dir_all(&target).expect("create plugin directory");
    for file in ["plugin.toml", "init.lua"] {
        std::fs::copy(source.join(file), target.join(file)).expect("copy fixture file");
    }
    target
}

fn prepare(dir: &Path) -> PreparedPlugin {
    plugin_host::prepare_plugin(dir).expect("prepared plugin")
}

fn prepared_id(dir: &Path) -> PluginId {
    prepare(dir).manifest.id().clone()
}

fn status(runtime: &Runtime, plugin: &str) -> LoadStatus {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .unwrap_or_else(|| panic!("{plugin} is not known"))
        .status
}

fn views(runtime: &Runtime, plugin: &str) -> Vec<String> {
    runtime
        .views()
        .into_iter()
        .filter(|view| view.address.plugin().as_str() == plugin)
        .map(|view| view.address.as_str().to_owned())
        .collect()
}

/// Receives responses until one matches, stashing the rest.
fn recv_for(
    responses: &mut Responses,
    stash: &mut Vec<Response>,
    predicate: impl Fn(&Response) -> bool,
) -> Response {
    if let Some(index) = stash.iter().position(&predicate) {
        return stash.remove(index);
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        while let Ok(response) = responses.try_recv() {
            if predicate(&response) {
                return response;
            }
            stash.push(response);
        }
        assert!(Instant::now() < deadline, "no matching response arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn recv_seq(
    responses: &mut Responses,
    stash: &mut Vec<Response>,
    plugin: &PluginId,
    seq: u64,
) -> Response {
    recv_for(responses, stash, |response| {
        response.plugin == *plugin && response.seq.get() == seq
    })
}

/// Feeds the addition's load response to `observe` and returns its event.
fn added_event(
    runtime: &mut Runtime,
    response: &Response,
    plugin: &PluginId,
) -> (
    Result<Vec<plugin_host::ViewInfo>, RuntimeError>,
    Vec<plugin_host::Diagnostic>,
) {
    for event in runtime.observe(response) {
        if let LocationEvent::PluginAdded {
            plugin: added,
            result,
            diagnostics,
        } = event
            && added == *plugin
        {
            return (result, diagnostics);
        }
    }
    panic!("the addition's load response did not produce a PluginAdded event");
}

fn base() -> PathBuf {
    std::env::temp_dir().join("morph-add-plugin-tests")
}

fn location() -> VfsPath {
    VfsPath::new(ProviderId::new("test"), base()).expect("absolute fixture path")
}

fn page() -> DirectoryPage {
    DirectoryPage {
        path: location(),
        entries: vec![Entry {
            id: EntryId::new("a.md"),
            path: VfsPath::new(ProviderId::new("test"), base().join("a.md")).expect("absolute"),
            display_name: "a.md".to_owned(),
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
    }
}

#[test]
fn a_stopped_runtime_id_is_refused() {
    let (mut runtime, mut responses) = start();
    let scored = prepared_id(&fixture("scored"));
    let seq = runtime
        .add_plugin(prepare(&fixture("scored")))
        .expect("add");
    let response = recv_seq(&mut responses, &mut Vec::new(), &scored, seq.get());
    assert!(matches!(&response.result, Ok(Reply::Loaded)));
    let _ = added_event(&mut runtime, &response, &scored);

    let shutdown = runtime.send(&scored, Request::Shutdown).expect("shutdown");
    let response = recv_seq(&mut responses, &mut Vec::new(), &scored, shutdown.get());
    assert!(
        matches!(response.result, Ok(Reply::Stopped)),
        "{:?}",
        response.result
    );
    assert_eq!(status(&runtime, "scored"), LoadStatus::Stopped);

    let error = runtime
        .add_plugin(prepare(&fixture("scored")))
        .expect_err("a stopped plugin is not replaceable");
    assert!(matches!(error, RuntimeError::Protocol { .. }));
}

#[test]
fn a_successful_add_reports_manifest_warnings_through_the_event() {
    let (mut runtime, mut responses) = start();
    let dir =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/discovery/primary/unknown-key");
    let plugin = prepared_id(&dir);
    let seq = runtime.add_plugin(prepare(&dir)).expect("add");
    let response = recv_seq(&mut responses, &mut Vec::new(), &plugin, seq.get());
    assert!(
        matches!(&response.result, Ok(Reply::Loaded)),
        "{:?}",
        response.result
    );
    let (result, diagnostics) = added_event(&mut runtime, &response, &plugin);
    assert_eq!(
        result
            .expect("the warned plugin loads")
            .iter()
            .map(|view| view.address.as_str().to_owned())
            .collect::<Vec<_>>(),
        ["unknown-key.default"]
    );
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("unknown manifest key")),
        "{diagnostics:?}"
    );
}

#[test]
fn prepare_plugin_validates_one_directory() {
    let prepared = plugin_host::prepare_plugin(&fixture("scored")).expect("scored is valid");
    assert_eq!(prepared.manifest.id().as_str(), "scored");
    assert_eq!(prepared.dir, fixture("scored"));
    assert!(prepared.warnings.is_empty());

    let warned = plugin_host::prepare_plugin(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/discovery/primary/unknown-key"),
    )
    .expect("unknown-key is valid");
    assert_eq!(warned.warnings.len(), 1);
    assert_eq!(warned.warnings[0].key, "category");

    let temp = tempfile::tempdir().expect("temp dir");
    let bad = copy_plugin(&fixture("scored"), temp.path(), "bad");
    std::fs::write(bad.join("plugin.toml"), "id = [not toml\n").expect("break the manifest");
    let diagnostics = plugin_host::prepare_plugin(&bad).expect_err("invalid TOML is rejected");
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("invalid TOML")),
        "{diagnostics:?}"
    );

    let wrong = copy_plugin(&fixture("scored"), temp.path(), "wrong-name");
    let diagnostics = plugin_host::prepare_plugin(&wrong).expect_err("the id must match the dir");
    assert!(
        diagnostics.iter().any(|diagnostic| diagnostic
            .message
            .contains("does not match its directory name")),
        "{diagnostics:?}"
    );

    let missing = copy_plugin(&fixture("scored"), temp.path(), "scored-missing");
    std::fs::remove_file(missing.join("init.lua")).expect("remove the entry");
    let diagnostics = plugin_host::prepare_plugin(&missing).expect_err("the entry must exist");
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("init.lua")),
        "{diagnostics:?}"
    );
}

#[test]
fn add_plugin_returns_while_a_gated_load_is_blocked() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = copy_plugin(&fixture("scored"), temp.path(), "scored");
    let prepared = prepare(&dir);
    let duplicate = prepared.clone();
    let scored = prepared.manifest.id().clone();
    let entry = dir.join("init.lua");

    let (mut runtime, mut responses) = start();
    plugin_host::bounded_read_hooks::hang_on(&entry, Duration::from_millis(800));

    let started = Instant::now();
    let seq = runtime.add_plugin(prepared).expect("add the plugin");
    let elapsed = started.elapsed();

    assert!(
        elapsed < Duration::from_millis(400),
        "add_plugin waited for the load: {elapsed:?}"
    );
    let error = runtime
        .add_plugin(duplicate)
        .expect_err("a loading plugin is not replaceable");
    assert!(matches!(error, RuntimeError::Protocol { .. }));
    while let Ok(response) = responses.try_recv() {
        assert_ne!(
            response.plugin, scored,
            "the load answered before add_plugin returned"
        );
    }
    assert_eq!(
        status(&runtime, "scored"),
        LoadStatus::Loading,
        "the plugin is registered and loading"
    );

    let response = recv_seq(&mut responses, &mut Vec::new(), &scored, seq.get());
    plugin_host::bounded_read_hooks::reset();
    assert!(
        matches!(&response.result, Ok(Reply::Loaded)),
        "{:?}",
        response.result
    );
    let added: Vec<String> = runtime
        .observe(&response)
        .into_iter()
        .filter_map(|event| match event {
            LocationEvent::PluginAdded { result, .. } => Some(
                result
                    .expect("the load succeeded")
                    .into_iter()
                    .map(|view| view.address.as_str().to_owned())
                    .collect::<Vec<String>>(),
            ),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(added, ["scored.grid"]);
}

#[test]
fn a_duplicate_startup_id_is_refused() {
    let (mut runtime, _responses) = start();
    let prepared = prepare(&fixture("start/startup"));
    let error = runtime
        .add_plugin(prepared)
        .expect_err("startup ids are not replaceable");
    assert!(matches!(error, RuntimeError::Protocol { .. }));
    assert_eq!(status(&runtime, "startup"), LoadStatus::Loaded);
    assert_eq!(views(&runtime, "startup"), ["startup.list"]);
}

#[test]
fn a_loaded_runtime_id_is_refused() {
    let (mut runtime, mut responses) = start();
    let scored = prepared_id(&fixture("scored"));
    let seq = runtime
        .add_plugin(prepare(&fixture("scored")))
        .expect("add");
    let response = recv_seq(&mut responses, &mut Vec::new(), &scored, seq.get());
    assert!(matches!(&response.result, Ok(Reply::Loaded)));
    let (result, _) = added_event(&mut runtime, &response, &scored);
    assert!(result.is_ok());

    let error = runtime
        .add_plugin(prepare(&fixture("scored")))
        .expect_err("a loaded plugin is not replaceable");
    assert!(matches!(error, RuntimeError::Protocol { .. }));
    assert_eq!(status(&runtime, "scored"), LoadStatus::Loaded);
}

#[test]
fn a_failed_runtime_plugin_is_replaced_with_a_changed_manifest() {
    let (mut runtime, mut responses) = start();
    let broken = prepared_id(&fixture("broken"));

    let seq = runtime
        .add_plugin(prepare(&fixture("broken")))
        .expect("add the broken plugin");
    let response = recv_seq(&mut responses, &mut Vec::new(), &broken, seq.get());
    assert!(matches!(&response.result, Err(RuntimeError::Load { .. })));
    let (result, diagnostics) = added_event(&mut runtime, &response, &broken);
    assert!(result.is_err());
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("broken at load")),
        "{diagnostics:?}"
    );
    assert!(matches!(
        status(&runtime, "broken"),
        LoadStatus::Failed { .. }
    ));

    let temp = tempfile::tempdir().expect("temp dir");
    let repaired = copy_plugin(&fixture("scored"), temp.path(), "broken");
    std::fs::write(
        repaired.join("plugin.toml"),
        "id = \"broken\"\nname = \"Repaired\"\nversion = \"0.2.0\"\napi_version = \"1\"\nentry = \"init.lua\"\n",
    )
    .expect("rewrite the manifest");

    let seq = runtime
        .add_plugin(prepare(&repaired))
        .expect("replace the failed plugin");
    let response = recv_seq(&mut responses, &mut Vec::new(), &broken, seq.get());
    assert!(
        matches!(&response.result, Ok(Reply::Loaded)),
        "{:?}",
        response.result
    );
    let (result, _) = added_event(&mut runtime, &response, &broken);
    assert_eq!(
        result
            .expect("the replacement loads")
            .into_iter()
            .map(|view| view.address.as_str().to_owned())
            .collect::<Vec<_>>(),
        ["broken.grid"]
    );

    let info = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id == broken)
        .expect("replacement metadata");
    assert_eq!(info.manifest.name(), "Repaired");
    assert_eq!(info.manifest.version(), "0.2.0");
    assert_eq!(info.dir, repaired);
    assert_eq!(status(&runtime, "broken"), LoadStatus::Loaded);
    assert_eq!(views(&runtime, "broken"), ["broken.grid"]);
}

#[test]
fn a_stale_generation_cannot_overwrite_the_replacement() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = copy_plugin(&fixture("broken"), temp.path(), "broken");
    let (mut runtime, mut responses) = start();
    let broken = prepared_id(&fixture("broken"));

    let seq = runtime
        .add_plugin(prepare(&dir))
        .expect("add the broken plugin");
    let response = recv_seq(&mut responses, &mut Vec::new(), &broken, seq.get());
    let (result, _) = added_event(&mut runtime, &response, &broken);
    assert!(result.is_err());
    assert!(matches!(&response.result, Err(RuntimeError::Load { .. })));

    std::fs::write(
        dir.join("init.lua"),
        r#"return {
    views = {
        {
            id = "repaired",
            title = "Repaired",
            matches = function(ctx) return 5 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
}
"#,
    )
    .expect("repair the entry");

    let seq = runtime.add_plugin(prepare(&dir)).expect("replace");
    let response = recv_seq(&mut responses, &mut Vec::new(), &broken, seq.get());
    let stale_seq = response.seq;
    assert!(
        matches!(&response.result, Ok(Reply::Loaded)),
        "{:?}",
        response.result
    );
    let (result, _) = added_event(&mut runtime, &response, &broken);
    assert!(result.is_ok());

    // The retired worker's Shutdown reply and exit guard must not touch the
    // replacement's status or views.
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(status(&runtime, "broken"), LoadStatus::Loaded);
    assert_eq!(views(&runtime, "broken"), ["broken.repaired"]);

    // A late response from the retired generation is ignored entirely.
    let stale = Response {
        plugin: broken.clone(),
        slot: plugin_host::protocol::Slot::Saved,
        seq: stale_seq,
        result: Err(RuntimeError::Load {
            plugin: broken.clone(),
            message: "late old-generation failure".to_owned(),
        }),
    };
    assert!(runtime.observe(&stale).is_empty());
    assert_eq!(status(&runtime, "broken"), LoadStatus::Loaded);
    assert_eq!(views(&runtime, "broken"), ["broken.repaired"]);
}

#[test]
fn an_added_plugin_reloads_and_records_diagnostics() {
    let (mut runtime, mut responses) = start();
    let counter = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/reload/counter");
    let seq = runtime
        .add_plugin(prepare(&counter))
        .expect("add the counter");
    let id = prepared_id(&counter);
    let response = recv_seq(&mut responses, &mut Vec::new(), &id, seq.get());
    assert!(matches!(&response.result, Ok(Reply::Loaded)));
    let _ = added_event(&mut runtime, &response, &id);

    let before = runtime.diagnostics(&id).expect("diagnostics");
    assert_eq!(
        before
            .iter()
            .filter(|diagnostic| diagnostic.message == "1")
            .count(),
        1,
        "{before:?}"
    );

    let reload = runtime.reload(&id).expect("reload the added plugin");
    let response = recv_seq(&mut responses, &mut Vec::new(), &id, reload.get());
    assert!(
        matches!(response.result, Ok(Reply::Reloaded)),
        "{:?}",
        response.result
    );
    let after = runtime.diagnostics(&id).expect("diagnostics");
    assert_eq!(
        after
            .iter()
            .filter(|diagnostic| diagnostic.message == "1")
            .count(),
        2,
        "{after:?}"
    );
}

#[test]
fn an_added_plugin_runs_under_the_load_budget() {
    let (mut runtime, mut responses) = start();
    let slow = prepared_id(&fixture("slow"));
    let seq = runtime.add_plugin(prepare(&fixture("slow"))).expect("add");
    let response = recv_seq(&mut responses, &mut Vec::new(), &slow, seq.get());
    assert!(
        matches!(
            &response.result,
            Err(RuntimeError::Budget {
                phase: plugin_host::Phase::Load,
                ..
            })
        ),
        "{:?}",
        response.result
    );
    let (result, diagnostics) = added_event(&mut runtime, &response, &slow);
    assert!(result.is_err());
    assert!(
        diagnostics
            .iter()
            .any(|diagnostic| diagnostic.message.contains("budget")),
        "{diagnostics:?}"
    );
    assert!(matches!(
        status(&runtime, "slow"),
        LoadStatus::Failed { .. }
    ));
}

#[test]
fn an_added_plugin_runs_inside_the_sandbox() {
    let (mut runtime, mut responses) = start();
    let sandboxed = prepared_id(&fixture("sandboxed"));
    let seq = runtime
        .add_plugin(prepare(&fixture("sandboxed")))
        .expect("add");
    let response = recv_seq(&mut responses, &mut Vec::new(), &sandboxed, seq.get());
    assert!(
        matches!(&response.result, Ok(Reply::Loaded)),
        "{:?}",
        response.result
    );
    let (result, _) = added_event(&mut runtime, &response, &sandboxed);
    assert_eq!(
        result
            .expect("the sandboxed plugin loads")
            .into_iter()
            .map(|view| view.address.as_str().to_owned())
            .collect::<Vec<_>>(),
        ["sandboxed.probe"]
    );
}

#[test]
fn adding_with_an_open_location_rescores_without_changing_the_active_view() {
    let (mut runtime, mut responses) = start();
    let mut stash = Vec::new();

    runtime.open_location(location());
    let _ = runtime.add_page(page()).expect("page");
    let choice = next_choice(&mut runtime, &mut responses, &mut stash);
    let active = choice.active.clone().expect("startup.list is active");
    assert_eq!(active.as_str(), "startup.list");

    let scored = prepared_id(&fixture("scored"));
    let seq = runtime
        .add_plugin(prepare(&fixture("scored")))
        .expect("add");
    let response = recv_seq(&mut responses, &mut stash, &scored, seq.get());
    assert!(matches!(&response.result, Ok(Reply::Loaded)));
    let (added, _) = added_event(&mut runtime, &response, &scored);
    assert!(added.is_ok(), "the added plugin loads");

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut chosen = None;
    while chosen.is_none() {
        let response = match responses.try_recv() {
            Ok(response) => response,
            Err(_) => {
                assert!(Instant::now() < deadline, "no ViewChosen after the add");
                std::thread::sleep(Duration::from_millis(5));
                continue;
            }
        };
        for event in runtime.observe(&response) {
            if let LocationEvent::ViewChosen(choice) = event
                && choice
                    .offered
                    .iter()
                    .any(|view| view.address.as_str() == "scored.grid")
            {
                chosen = Some(choice);
            }
        }
    }
    let chosen = chosen.expect("the rescored choice");

    let offered: Vec<&str> = chosen
        .offered
        .iter()
        .map(|view| view.address.as_str())
        .collect();
    assert_eq!(offered, ["scored.grid", "startup.list"]);
    assert_eq!(
        chosen.active.as_ref(),
        Some(&active),
        "the active view is unchanged"
    );
    let offered = runtime.offered_views().expect("offered");
    assert!(
        offered
            .iter()
            .any(|view| view.address.as_str() == "scored.grid"),
        "{offered:?}"
    );
}

#[test]
fn bounded_shutdown_includes_retired_workers() {
    let temp = tempfile::tempdir().expect("temp dir");
    let dir = copy_plugin(&fixture("broken"), temp.path(), "broken");
    let (mut runtime, mut responses) = start();
    let broken = prepared_id(&fixture("broken"));

    let seq = runtime.add_plugin(prepare(&dir)).expect("add");
    let response = recv_seq(&mut responses, &mut Vec::new(), &broken, seq.get());
    assert!(matches!(&response.result, Err(RuntimeError::Load { .. })));
    let _ = added_event(&mut runtime, &response, &broken);

    std::fs::write(
        dir.join("init.lua"),
        "return { views = { { id = \"fixed\", title = \"Fixed\", matches = function(ctx) return 0 end, init = function(ctx) return {} end, render = function(state, data) return nil end } } }\n",
    )
    .expect("make the replacement load");
    let seq = runtime.add_plugin(prepare(&dir)).expect("replace");
    let response = recv_seq(&mut responses, &mut Vec::new(), &broken, seq.get());
    assert!(
        matches!(&response.result, Ok(Reply::Loaded)),
        "{:?}",
        response.result
    );
    let _ = added_event(&mut runtime, &response, &broken);

    let report = runtime.shutdown_with_deadline(Duration::from_secs(5));
    assert_eq!(report.live_workers, 0, "{report:?}");
    let retired_joins = report
        .joins
        .iter()
        .filter(|join| join.plugin == broken)
        .count();
    assert_eq!(
        retired_joins, 2,
        "the retired and the replacement workers are both joined: {report:?}"
    );
}

#[test]
fn a_restart_discovers_a_runtime_added_plugin() {
    let temp = tempfile::tempdir().expect("temp dir");
    let root = temp.path().to_path_buf();
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![root.clone()],
        ..RuntimeConfig::default()
    });
    assert!(runtime.plugins().is_empty());

    let dir = copy_plugin(&fixture("scored"), &root, "scored");
    let scored = prepared_id(&fixture("scored"));
    let seq = runtime.add_plugin(prepare(&dir)).expect("add");
    let response = recv_seq(&mut responses, &mut Vec::new(), &scored, seq.get());
    assert!(matches!(&response.result, Ok(Reply::Loaded)));
    let _ = added_event(&mut runtime, &response, &scored);
    let _ = runtime.shutdown();

    let (runtime, _responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![root],
        ..RuntimeConfig::default()
    });
    let info = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id == scored)
        .expect("discovery finds the added plugin");
    assert_eq!(info.status, LoadStatus::Loaded);
    assert_eq!(views(&runtime, "scored"), ["scored.grid"]);
}

fn next_choice(
    runtime: &mut Runtime,
    responses: &mut Responses,
    stash: &mut Vec<Response>,
) -> plugin_host::ViewChoice {
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let response = match responses.try_recv() {
            Ok(response) => response,
            Err(_) => {
                assert!(
                    Instant::now() < deadline,
                    "no ViewChosen before the deadline"
                );
                std::thread::sleep(Duration::from_millis(2));
                continue;
            }
        };
        for event in runtime.observe(&response) {
            if let LocationEvent::ViewChosen(choice) = event {
                return choice;
            }
        }
        stash.push(response);
    }
}

#[test]
fn add_plugin_sends_load_and_returns_its_sequence() {
    let (mut runtime, mut responses) = start();
    let scored = prepared_id(&fixture("scored"));
    let seq = runtime
        .add_plugin(prepare(&fixture("scored")))
        .expect("add");
    assert!(seq.get() > 0);
    let response = recv_seq(&mut responses, &mut Vec::new(), &scored, seq.get());
    assert!(
        matches!(response.result, Ok(Reply::Loaded)),
        "{:?}",
        response.result
    );

    let info = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id == scored)
        .expect("the added plugin is registered");
    assert_eq!(info.manifest.id().as_str(), "scored");
    assert_eq!(info.dir, fixture("scored"));
}
