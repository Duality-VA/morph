//! Property 6: `fmt.*` agrees with `view_model::format` (R26.14).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use plugin_host::{Phase, PluginId, Responses, Runtime, RuntimeConfig, TestValue};
use proptest::prelude::*;
use view_model::format::{self, FixedOffset, ZoneOffsets};

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/phase")
}

fn start(zone: Option<Arc<dyn ZoneOffsets + Send + Sync>>) -> (Runtime, Responses, PluginId) {
    let (runtime, responses) = Runtime::start(RuntimeConfig {
        plugin_roots: vec![fixture()],
        zone,
        test_hooks: true,
        ..RuntimeConfig::default()
    });
    let plugin = runtime.plugins()[0].id.clone();
    (runtime, responses, plugin)
}

fn value(runtime: &Runtime, plugin: &PluginId, function: &str, args: &[TestValue]) -> String {
    let result = runtime
        .test_call_with(plugin, Phase::Render, function, args)
        .expect("call");
    let TestValue::Table(pairs) = result else {
        panic!("not a table");
    };
    for (key, value) in &pairs {
        if matches!(key, TestValue::String(key) if key == b"value")
            && let TestValue::String(bytes) = value
        {
            return String::from_utf8_lossy(bytes).into_owned();
        }
    }
    panic!("no value in {pairs:?}");
}

// Feature: plugin-render-actions-scrapers, Property 6: `fmt.*` agrees with `view_model::format`
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn size_and_count_agree(bytes in 0_u64..(i64::MAX as u64), n in 0_u64..1_000_000) {
        let (runtime, _responses, plugin) = start(None);
        prop_assert_eq!(
            value(&runtime, &plugin, "fmt_size", &[TestValue::Integer(bytes as i64)]),
            format::size(bytes)
        );
        prop_assert_eq!(
            value(
                &runtime,
                &plugin,
                "fmt_count",
                &[TestValue::Integer(n as i64), TestValue::String(b"file".to_vec())]
            ),
            format::count(n, "file")
        );
    }

    #[test]
    fn date_and_relative_agree(ms in i64::MIN / 2..i64::MAX / 2, now in i64::MIN / 2..i64::MAX / 2) {
        let (runtime, _responses, plugin) = start(None);
        prop_assert_eq!(
            value(&runtime, &plugin, "fmt_date", &[TestValue::Integer(ms)]),
            format::date(ms, &FixedOffset::UTC)
        );
        prop_assert_eq!(
            value(
                &runtime,
                &plugin,
                "fmt_relative",
                &[TestValue::Integer(ms), TestValue::Integer(now)]
            ),
            format::relative(ms, now)
        );
    }

    #[test]
    fn a_fixed_offset_is_used_for_dates(ms in 0_i64..4_000_000_000_000) {
        let offset = FixedOffset::new(60);
        let (runtime, _responses, plugin) = start(Some(Arc::new(offset)));
        prop_assert_eq!(
            value(&runtime, &plugin, "fmt_date", &[TestValue::Integer(ms)]),
            format::date(ms, &offset)
        );
    }
}

#[test]
fn number_money_and_percent_agree() {
    let (runtime, _responses, plugin) = start(None);
    for (number, decimals) in [(1234.5, 1), (-0.0, 2), (0.0, 0), (1.0e9, 6)] {
        assert_eq!(
            value_of(
                &runtime,
                &plugin,
                "fmt_number",
                &[
                    TestValue::Number(number),
                    TestValue::Integer(i64::from(decimals))
                ]
            ),
            format::number(number, decimals)
        );
    }
    for (number, currency) in [(1234.5, None), (-1234.5, Some("EUR")), (0.0, None)] {
        let code = match currency {
            Some(code) => TestValue::String(code.as_bytes().to_vec()),
            None => TestValue::Nil,
        };
        assert_eq!(
            value_of(
                &runtime,
                &plugin,
                "fmt_money",
                &[TestValue::Number(number), code]
            ),
            format::money(
                number,
                currency.and_then(view_model::template::Currency::new)
            )
        );
    }
    for number in [0.125, -0.5, 1.0, 12.345] {
        assert_eq!(
            value_of(
                &runtime,
                &plugin,
                "fmt_percent",
                &[TestValue::Number(number)]
            ),
            format::percent(number)
        );
    }
}

fn value_of(
    runtime: &Runtime,
    plugin: &PluginId,
    function: &str,
    args: &[TestValue],
) -> Option<String> {
    let result = runtime
        .test_call_with(plugin, Phase::Render, function, args)
        .expect("call");
    let TestValue::Table(pairs) = result else {
        panic!("not a table");
    };
    for (key, value) in &pairs {
        if matches!(key, TestValue::String(key) if key == b"value")
            && let TestValue::String(bytes) = value
        {
            return Some(String::from_utf8_lossy(bytes).into_owned());
        }
    }
    None
}

#[test]
fn fmt_bad_arguments_raise_with_the_parameter_name() {
    let (runtime, _responses, plugin) = start(None);
    for (function, args, name) in [
        ("fmt_size", vec![TestValue::Integer(-1)], "bytes"),
        (
            "fmt_count",
            vec![TestValue::Integer(-1), TestValue::String(b"x".to_vec())],
            "n",
        ),
        ("fmt_relative", vec![TestValue::Integer(0)], "now"),
    ] {
        let result = runtime
            .test_call_with(&plugin, Phase::Render, function, &args)
            .expect("call");
        let TestValue::Table(pairs) = result else {
            panic!("not a table");
        };
        let raised = pairs.iter().find_map(|(key, value)| match (key, value) {
            (TestValue::String(key), TestValue::String(value)) if key == b"raised" => {
                Some(String::from_utf8_lossy(value).into_owned())
            }
            _ => None,
        });
        let raised = raised.unwrap_or_default();
        assert!(raised.contains(name), "{function}: {raised}");
    }
}

/// R17.5: a float whose integral value is exactly 2^63 lies outside the Lua
/// integer range −2^63 ..= 2^63−1, so it counts as non-integral and raises.
/// `i64::MAX as f64` rounds up to 2^63, which used to let it through.
#[test]
fn a_float_at_two_to_the_sixty_third_is_rejected() {
    let (runtime, _responses, plugin) = start(None);
    let two_63 = 9_223_372_036_854_775_808.0_f64;
    for (function, args) in [
        ("fmt_size", vec![TestValue::Number(two_63)]),
        ("fmt_date", vec![TestValue::Number(two_63)]),
        (
            "fmt_relative",
            vec![TestValue::Number(two_63), TestValue::Integer(0)],
        ),
        (
            "fmt_relative",
            vec![TestValue::Integer(0), TestValue::Number(two_63)],
        ),
        (
            "fmt_count",
            vec![TestValue::Number(two_63), TestValue::String(b"x".to_vec())],
        ),
    ] {
        let result = runtime
            .test_call_with(&plugin, Phase::Render, function, &args)
            .expect("call");
        let TestValue::Table(pairs) = result else {
            panic!("not a table");
        };
        let raised = pairs
            .iter()
            .find(|(key, _)| matches!(key, TestValue::String(key) if key == b"raised"))
            .is_some();
        assert!(raised, "{function} accepted 2^63");
    }

    // The largest integral f64 below 2^63 is still accepted.
    let below = two_63 - 1_024.0;
    let result = runtime
        .test_call_with(
            &plugin,
            Phase::Render,
            "fmt_date",
            &[TestValue::Number(below)],
        )
        .expect("call");
    let TestValue::Table(pairs) = result else {
        panic!("not a table");
    };
    assert!(
        !pairs
            .iter()
            .any(|(key, _)| matches!(key, TestValue::String(key) if key == b"raised")),
        "the largest valid float was rejected: {pairs:?}"
    );
}
