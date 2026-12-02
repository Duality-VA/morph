//! Phase-table tests for `ui.*`, `action.*` and `fmt.*` (Requirement 4.8, R26.9).

use std::path::{Path, PathBuf};

use plugin_host::{Phase, PluginId, Responses, Runtime, RuntimeConfig, TestValue};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/phase")
}

fn start() -> (Runtime, Responses, PluginId) {
    let (runtime, responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture()],
        test_hooks: true,
        ..RuntimeConfig::default()
    });
    let plugin = runtime.plugins()[0].id.clone();
    (runtime, responses, plugin)
}

fn field<'a>(value: &'a TestValue, name: &str) -> Option<&'a TestValue> {
    let TestValue::Table(pairs) = value else {
        return None;
    };
    pairs.iter().find_map(|(key, value)| match key {
        TestValue::String(key) if key == name.as_bytes() => Some(value),
        _ => None,
    })
}

fn text(value: Option<&TestValue>) -> Option<String> {
    match value {
        Some(TestValue::String(bytes)) => Some(String::from_utf8_lossy(bytes).into_owned()),
        _ => None,
    }
}

fn probe_fn(runtime: &Runtime, plugin: &PluginId, phase: Phase, function: &str) -> TestValue {
    let args: Vec<TestValue> = match function {
        "fmt_size" => vec![TestValue::Integer(10)],
        "fmt_date" => vec![TestValue::Integer(0)],
        "fmt_relative" => vec![TestValue::Integer(0), TestValue::Integer(1)],
        "fmt_count" => vec![TestValue::Integer(2), TestValue::String(b"file".to_vec())],
        _ => Vec::new(),
    };
    runtime
        .test_call_with(plugin, phase, function, &args)
        .unwrap_or_else(|error| panic!("{function} in {phase}: {error}"))
}

fn assert_not_available(value: &TestValue, function: &str, phase: Phase) {
    assert_eq!(
        text(field(value, "first_type")).as_deref(),
        Some("nil"),
        "{function} {phase}: {value:?}"
    );
    assert_eq!(
        text(field(value, "code")).as_deref(),
        Some("NotAvailable"),
        "{function} {phase}"
    );
    let message = text(field(value, "message")).expect("message");
    assert!(message.contains(function), "{message}");
    assert!(message.contains(&phase.to_string()), "{message}");
}

const PHASES: [Phase; 7] = [
    Phase::Load,
    Phase::Matches,
    Phase::Init,
    Phase::Render,
    Phase::Update,
    Phase::ScrapeWants,
    Phase::ScrapeRun,
];

#[test]
fn ui_and_action_return_a_value_only_in_render() {
    let (runtime, _responses, plugin) = start();
    for phase in PHASES {
        for function in ["ui_button", "ui_divider", "action_open", "action_select"] {
            let value = probe_fn(&runtime, &plugin, phase, function);
            if phase == Phase::Render {
                assert_eq!(
                    field(&value, "is_table"),
                    Some(&TestValue::Bool(true)),
                    "{function} in {phase}: {value:?}"
                );
            } else {
                let name = function.replace('_', ".");
                assert_not_available(&value, &name, phase);
            }
        }
    }
}

#[test]
fn arguments_are_checked_only_in_render() {
    let (runtime, _responses, plugin) = start();
    for phase in PHASES {
        let value = probe_fn(&runtime, &plugin, phase, "ui_wrong");
        if phase == Phase::Render {
            let raised = text(field(&value, "raised")).unwrap_or_default();
            assert!(raised.contains("ui.button"), "{raised}");
        } else {
            assert_not_available(&value, "ui.button", phase);
        }
    }
}

#[test]
fn fmt_returns_a_value_in_every_phase_except_load() {
    let (runtime, _responses, plugin) = start();
    for phase in PHASES {
        for function in ["fmt_size", "fmt_date", "fmt_relative", "fmt_count"] {
            let value = probe_fn(&runtime, &plugin, phase, function);
            if phase == Phase::Load {
                let name = function.replace('_', ".");
                assert_not_available(&value, &name, phase);
            } else {
                assert_eq!(
                    text(field(&value, "first_type")).as_deref(),
                    Some("string"),
                    "{function} in {phase}: {value:?}"
                );
            }
        }
    }
}

#[test]
fn a_removed_or_unknown_ui_name_raises() {
    let (runtime, _responses, plugin) = start();
    let value = probe_fn(&runtime, &plugin, Phase::Render, "ui_unknown");
    let raised = text(field(&value, "raised")).unwrap_or_default();
    assert!(raised.contains("ui.waveform"), "{raised}");
}
