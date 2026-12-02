//! The `hash` and `zlib` Lua bindings through the Plugin_Host.

use std::io::Write;
use std::path::Path;

use plugin_host::{Phase, PluginId, Runtime, RuntimeConfig, TestValue};

fn start(scale: Option<u32>) -> Runtime {
    let config = RuntimeConfig {
        plugin_roots: vec![
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/fs")
                .to_path_buf(),
        ],
        #[cfg(feature = "test-hooks")]
        test_wall_clock_scale: scale,
        ..RuntimeConfig::default()
    };
    Runtime::start(config).0
}

fn plugin(runtime: &Runtime) -> PluginId {
    runtime
        .plugins()
        .into_iter()
        .find(|info| info.id.as_str() == "fs-probe")
        .expect("fs-probe")
        .id
}

fn string_arg(text: &str) -> TestValue {
    TestValue::String(text.as_bytes().to_vec())
}

fn call(runtime: &Runtime, phase: Phase, function: &str, args: &[TestValue]) -> TestValue {
    runtime
        .test_call_with(&plugin(runtime), phase, function, args)
        .expect("test call")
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

fn text(value: &TestValue) -> String {
    match value {
        TestValue::String(bytes) => String::from_utf8_lossy(bytes).into_owned(),
        other => panic!("not a string: {other:?}"),
    }
}

fn code(value: &TestValue) -> Option<String> {
    field(value, "code").map(text)
}

fn array(value: &TestValue) -> Vec<TestValue> {
    let TestValue::Table(pairs) = value else {
        panic!("not a table: {value:?}");
    };
    let mut items: Vec<(i64, TestValue)> = pairs
        .iter()
        .map(|(key, value)| {
            let TestValue::Integer(index) = key else {
                panic!("not an array");
            };
            (*index, value.clone())
        })
        .collect();
    items.sort_by_key(|(index, _)| *index);
    items.into_iter().map(|(_, value)| value).collect()
}

fn zlib_stream(data: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
    encoder.write_all(data).expect("write");
    encoder.finish().expect("finish")
}

#[test]
fn the_hash_functions_return_hex_and_are_unavailable_during_load() {
    let runtime = start(None);
    let value = call(&runtime, Phase::Render, "hash_sha1", &[string_arg("abc")]);
    assert_eq!(
        text(field(&value, "value").expect("hex")),
        "a9993e364706816aba3e25717850c26c9cd0d89d"
    );
    let value = call(&runtime, Phase::Load, "hash_sha256", &[string_arg("abc")]);
    assert_eq!(code(&value).as_deref(), Some("NotAvailable"));
    let value = call(&runtime, Phase::Render, "hash_md5", &[string_arg("abc")]);
    assert_eq!(
        text(field(&value, "value").expect("hex")),
        "900150983cd24fb0d6963f7d28e17f72"
    );
}

#[test]
fn a_non_string_argument_raises() {
    let runtime = start(None);
    let error = runtime.test_call_with(
        &plugin(&runtime),
        Phase::Render,
        "hash_sha1",
        &[TestValue::Integer(1)],
    );
    assert!(error.is_err());
}

#[test]
fn four_mib_plus_one_is_too_large() {
    let runtime = start(Some(100));
    let values = call(
        &runtime,
        Phase::Update,
        "hash_many",
        &[
            TestValue::Integer(1),
            TestValue::Integer(4 * 1024 * 1024 + 1),
        ],
    );
    let values = array(&values);
    assert_eq!(values, vec![string_arg("TooLarge")]);
}

#[test]
fn five_four_mib_calls_hit_the_sixteen_mib_total_then_reset() {
    let runtime = start(Some(100));
    let values = call(
        &runtime,
        Phase::Update,
        "hash_many",
        &[TestValue::Integer(5), TestValue::Integer(4 * 1024 * 1024)],
    );
    let values = array(&values);
    assert_eq!(values.len(), 5);
    for value in &values[..4] {
        assert_eq!(value, &TestValue::Integer(64));
    }
    assert_eq!(values[4], string_arg("TooLarge"));

    let value = call(&runtime, Phase::Update, "hash_sha1", &[string_arg("abc")]);
    assert!(
        field(&value, "value").is_some(),
        "the total resets per call"
    );
}

#[test]
fn a_scrape_run_that_hashes_past_its_budget_is_stopped() {
    let runtime = start(None);
    let error = runtime.test_call_with(&plugin(&runtime), Phase::ScrapeRun, "hash_slow", &[]);
    assert!(error.is_err(), "the scrape budget should stop the loop");
}

#[test]
fn the_git_blob_id_matches_the_rust_oracle() {
    let runtime = start(None);
    let content = "hello\n";
    let value = call(&runtime, Phase::Render, "git_blob", &[string_arg(content)]);
    let expected = plugin_host::digest_hex(
        plugin_host::HashAlgorithm::Sha1,
        format!("blob {}\0{content}", content.len()).as_bytes(),
    );
    assert_eq!(text(field(&value, "value").expect("hex")), expected);
}

#[test]
fn zlib_inflate_returns_the_bytes_and_the_used_input() {
    let runtime = start(None);
    let data = b"compressed text inside a plugin";
    let stream = zlib_stream(data);
    let mut padded = stream.clone();
    padded.extend_from_slice(b"after the stream");
    let value = call(
        &runtime,
        Phase::Render,
        "zlib_inflate",
        &[TestValue::String(padded.clone())],
    );
    assert_eq!(
        text(field(&value, "out").expect("out")).as_bytes(),
        data.as_slice()
    );
    assert_eq!(
        field(&value, "used"),
        Some(&TestValue::Integer(stream.len() as i64))
    );
}

#[test]
fn zlib_options_are_checked() {
    let runtime = start(None);
    let stream = zlib_stream(b"data");
    for options in [
        TestValue::Table(vec![(string_arg("max_out"), TestValue::Integer(0))]),
        TestValue::Table(vec![(string_arg("max_ratio"), TestValue::Integer(0))]),
        TestValue::Table(vec![(string_arg("other"), TestValue::Integer(1))]),
    ] {
        let error = runtime.test_call_with(
            &plugin(&runtime),
            Phase::Render,
            "zlib_inflate",
            &[TestValue::String(stream.clone()), options],
        );
        assert!(error.is_err());
    }
}

#[test]
fn zlib_is_unavailable_during_load() {
    let runtime = start(None);
    let stream = zlib_stream(b"data");
    let value = call(
        &runtime,
        Phase::Load,
        "zlib_inflate",
        &[TestValue::String(stream.clone())],
    );
    assert_eq!(code(&value).as_deref(), Some("NotAvailable"));
}
