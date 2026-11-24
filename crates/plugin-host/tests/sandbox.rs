//! Sandbox and host API tests.

use std::path::{Path, PathBuf};

use plugin_host::{Phase, Runtime, RuntimeConfig, Severity};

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

#[test]
fn the_sandbox_exposes_only_the_documented_libraries() {
    let (runtime, _responses) = Runtime::start(config("sandbox"));
    let probe = id(&runtime, "sandbox-probe");
    let diagnostics = runtime.diagnostics(&probe).expect("diagnostics");
    let messages: Vec<&str> = diagnostics
        .iter()
        .map(|diagnostic| diagnostic.message.as_str())
        .collect();

    for expected in [
        "io=nil",
        "os=nil",
        "debug=nil",
        "coroutine=nil",
        "dofile=nil",
        "loadfile=nil",
        "load=nil",
        "collectgarbage=nil",
        "rawset=nil",
        "rawget=nil",
        "warn=nil",
        "package=nil",
        "string_dump=nil",
        "string=table table=table math=table utf8=table",
    ] {
        assert!(
            messages.contains(&expected),
            "missing {expected:?} in {messages:?}"
        );
    }

    let host = messages
        .iter()
        .find(|message| message.starts_with("host=table"))
        .expect("host line");
    assert!(host.contains("v=1"), "{host}");
    assert!(
        host.contains(&format!("platform={}", std::env::consts::OS)),
        "{host}"
    );

    let printed = diagnostics
        .iter()
        .find(|diagnostic| diagnostic.message.starts_with("printed"))
        .expect("print diagnostic");
    assert_eq!(printed.message, "printed\t42\ttrue");
    assert_eq!(printed.severity, Severity::Info);
    assert_eq!(printed.phase, Some(Phase::Load));
}

#[test]
fn host_and_log_misuse_raises_catchable_errors() {
    let (runtime, _responses) = Runtime::start(config("sandbox"));
    let plugin = id(&runtime, "host-errors");
    let messages: Vec<String> = runtime
        .diagnostics(&plugin)
        .expect("diagnostics")
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect();

    for expected in [
        "host.nope is not defined",
        "host.x cannot be assigned",
        "log.nope is not defined",
    ] {
        assert!(
            messages.iter().any(|message| message.contains(expected)),
            "missing {expected:?} in {messages:?}"
        );
    }
}
