//! Budget tests: loops, memory, and the idle check.

mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use engine_core::{DirectoryPage, Entry, EntryId, EntryKind};
use engine_fs_local::testing::FakePlatform;
use plugin_host::{
    BudgetKind, LoadStatus, LocationEvent, Phase, PluginId, Reply, Response, Responses, Runtime,
    RuntimeConfig, RuntimeError, SessionId, TestValue,
};
use support::Harness;

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn config(root: &str) -> RuntimeConfig {
    RuntimeConfig {
        plugin_roots: vec![fixture(root)],
        ..RuntimeConfig::default()
    }
}

fn id(runtime: &Runtime, plugin: &str) -> plugin_host::PluginId {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == plugin)
        .expect("known plugin")
        .id
}

fn recv_for(
    responses: &mut Responses,
    stash: &mut Vec<Response>,
    plugin: &str,
    seq: u64,
) -> Response {
    if let Some(index) = stash
        .iter()
        .position(|response| response.plugin.as_str() == plugin && response.seq.get() == seq)
    {
        return stash.remove(index);
    }
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        while let Ok(response) = responses.try_recv() {
            if response.plugin.as_str() == plugin && response.seq.get() == seq {
                return response;
            }
            stash.push(response);
        }
        assert!(
            std::time::Instant::now() < deadline,
            "no response for {plugin} seq {seq}"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn loops_and_memory_bombs_fail_with_a_budget_error() {
    let (mut runtime, mut responses) = Runtime::start(config("budget"));
    let mut stash = Vec::new();

    for plugin in ["infinite-loop", "pcall-loop"] {
        let response = recv_for(&mut responses, &mut stash, plugin, 1);
        assert!(
            matches!(
                response.result,
                Err(RuntimeError::Budget {
                    phase: Phase::Load,
                    kind: BudgetKind::Instructions | BudgetKind::WallClock,
                    ..
                })
            ),
            "{plugin}: {:?}",
            response.result
        );
        let status = runtime
            .plugins()
            .into_iter()
            .find(|info| info.id.as_str() == plugin)
            .expect("plugin")
            .status;
        assert!(
            matches!(status, LoadStatus::Failed { .. }),
            "{plugin}: {status:?}"
        );
    }

    let response = recv_for(&mut responses, &mut stash, "memory-bomb", 1);
    assert!(
        matches!(
            response.result,
            Err(RuntimeError::Budget {
                phase: Phase::Load,
                kind: BudgetKind::Memory,
                ..
            })
        ),
        "memory-bomb: {:?}",
        response.result
    );

    let response = recv_for(&mut responses, &mut stash, "fake-memory", 1);
    assert!(
        matches!(response.result, Err(RuntimeError::Load { .. })),
        "a plugin's own memory message must stay a Load error: {:?}",
        response.result
    );

    let valid = id(&runtime, "valid");
    let status = runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "valid")
        .expect("valid")
        .status;
    assert_eq!(status, LoadStatus::Loaded);

    let seq = runtime.reload(&valid).expect("reload valid");
    let response = recv_for(&mut responses, &mut stash, "valid", seq.get());
    assert!(matches!(response.result, Ok(Reply::Reloaded)));
}

#[test]
fn an_idle_worker_consumes_no_budget() {
    let (mut runtime, mut responses) = Runtime::start(config("budget"));
    let mut stash = Vec::new();
    let valid = id(&runtime, "valid");

    let first = runtime.reload(&valid).expect("first reload");
    let response = recv_for(&mut responses, &mut stash, "valid", first.get());
    assert!(matches!(response.result, Ok(Reply::Reloaded)));

    std::thread::sleep(std::time::Duration::from_millis(350));

    let second = runtime.reload(&valid).expect("second reload");
    let response = recv_for(&mut responses, &mut stash, "valid", second.get());
    assert!(matches!(response.result, Ok(Reply::Reloaded)));
}

fn budget_fs_fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/budget-fs")
}

fn fake_platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("root")
        .file("root/a.txt", b"hello")
        .build()
}

fn entry(path: engine_core::VfsPath, name: &str) -> Entry {
    Entry {
        id: EntryId::new(name),
        path,
        display_name: name.to_owned(),
        kind: EntryKind::File,
        size: Some(5),
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    }
}

/// Starts the runtime, opens the fake root and waits for the fixture view.
fn start_budget_fs(harness: &Harness) -> (Runtime, Responses, PluginId, SessionId) {
    let (mut runtime, mut responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![budget_fs_fixture()],
        fs: Some(harness.access.clone()),
        ..RuntimeConfig::default()
    });
    let location = harness.path("root");
    runtime.open_location(location.clone());
    runtime
        .add_page(DirectoryPage {
            path: location.clone(),
            entries: vec![entry(harness.path("root/a.txt"), "a.txt")],
            next_cursor: None,
        })
        .expect("page");

    let deadline = Instant::now() + Duration::from_secs(20);
    let plugin = 'wait: loop {
        if let Ok(response) = responses.try_recv() {
            for event in runtime.observe(&response) {
                if let LocationEvent::ViewChosen(_) = event {
                    break 'wait id(&runtime, "budget-fs");
                }
            }
        }
        assert!(Instant::now() < deadline, "no view choice");
        std::thread::sleep(Duration::from_millis(2));
    };

    let data = runtime.test_data(&plugin).expect("data");
    let TestValue::Table(pairs) = data else {
        panic!("data is not a table");
    };
    let entries = pairs
        .iter()
        .find_map(|(key, value)| match key {
            TestValue::String(key) if key == b"entries" => Some(value),
            _ => None,
        })
        .expect("entries");
    let TestValue::Table(entries) = entries else {
        panic!("entries is not a table");
    };
    let (_, first) = entries.first().expect("one entry");
    let TestValue::Table(fields) = first else {
        panic!("entry is not a table");
    };
    let id = fields
        .iter()
        .find_map(|(key, value)| match (key, value) {
            (TestValue::String(key), TestValue::String(value)) if key == b"id" => {
                Some(SessionId::new(String::from_utf8_lossy(value).into_owned()))
            }
            _ => None,
        })
        .expect("entry id");
    (runtime, responses, plugin, id)
}

#[test]
fn blocked_fs_time_does_not_count_against_the_update_budget() {
    let harness = Harness::delaying(fake_platform(), Duration::from_millis(100));
    let (runtime, _responses, plugin, entry) = start_budget_fs(&harness);

    let result = runtime
        .test_call_with(
            &plugin,
            Phase::Update,
            "three_stats",
            &[TestValue::String(entry.as_str().as_bytes().to_vec())],
        )
        .expect("update call");
    assert_eq!(
        result,
        TestValue::Table(vec![
            (TestValue::Integer(1), TestValue::String(b"ok".to_vec())),
            (TestValue::Integer(2), TestValue::String(b"ok".to_vec())),
            (TestValue::Integer(3), TestValue::String(b"ok".to_vec())),
        ])
    );
}

#[test]
fn a_call_that_exhausts_two_seconds_of_fs_gets_timeout_and_no_more_vfs_calls() {
    let harness = Harness::delaying(fake_platform(), Duration::from_millis(100));
    let (runtime, _responses, plugin, entry) = start_budget_fs(&harness);
    let before = harness.calls();

    let result = runtime
        .test_call_with(
            &plugin,
            Phase::Update,
            "stats",
            &[
                TestValue::String(entry.as_str().as_bytes().to_vec()),
                TestValue::Integer(21),
            ],
        )
        .expect("update call");
    let TestValue::Table(pairs) = result else {
        panic!("not a table");
    };
    let codes: Vec<String> = pairs
        .iter()
        .map(|(_, value)| match value {
            TestValue::String(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            other => panic!("not a string: {other:?}"),
        })
        .collect();
    assert_eq!(codes.len(), 21);
    let ok = codes.iter().filter(|code| code.as_str() == "ok").count();
    // Windows schedules the 100 ms sleeps with some overshoot, so fewer calls
    // fit into the 2 s total there; the contract is the Timeout and no more Vfs
    // calls, not an exact count.
    assert!(ok >= 10, "{codes:?}");
    assert_eq!(codes[20], "Timeout");
    let started = harness.calls() - before;
    assert!(started >= ok, "each ok started a Vfs call");
    assert!(
        started <= 20,
        "at most the 2 s allowance started calls: {started}"
    );
}
