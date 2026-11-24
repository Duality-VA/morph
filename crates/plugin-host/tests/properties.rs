//! Property tests for the manifest boundary.

use std::path::Path;

use plugin_host::{RuntimeError, parse_manifest, serialize_manifest};
use proptest::prelude::*;

fn id_strategy() -> impl Strategy<Value = String> {
    "[a-z0-9-]{1,64}"
}

fn semver_strategy() -> impl Strategy<Value = String> {
    (0_u32..20, 0_u32..20, 0_u32..20)
        .prop_map(|(major, minor, patch)| format!("{major}.{minor}.{patch}"))
}

fn entry_strategy() -> impl Strategy<Value = String> {
    proptest::collection::vec("[a-z0-9]{1,8}", 1..4)
        .prop_map(|segments| format!("{}.lua", segments.join("/")))
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 100, ..ProptestConfig::default() })]

    // Feature: plugin-runtime, Property 1: Manifest round trip
    #[test]
    fn manifest_round_trips(
        id in id_strategy(),
        name in ".{1,40}",
        version in semver_strategy(),
        entry in entry_strategy(),
        description in proptest::option::of(".{0,60}"),
    ) {
        let mut text = format!(
            "id = {}\nname = {}\nversion = {}\napi_version = \"1\"\nentry = {}\n",
            toml::Value::String(id),
            toml::Value::String(name),
            toml::Value::String(version),
            toml::Value::String(entry),
        );
        if let Some(description) = &description {
            text.push_str(&format!(
                "description = {}\n",
                toml::Value::String(description.clone())
            ));
        }

        let parsed = parse_manifest(Path::new("plugin.toml"), &text)
            .expect("generated manifest must parse");
        let serialised = serialize_manifest(&parsed.manifest);
        let reparsed = parse_manifest(Path::new("plugin.toml"), &serialised)
            .expect("serialised manifest must parse");

        prop_assert_eq!(reparsed.manifest, parsed.manifest);
        prop_assert!(reparsed.warnings.is_empty());
        prop_assert_eq!(
            serialised.contains("description"),
            description.is_some()
        );
    }

    // Feature: plugin-runtime, Property 2: Parser totality
    #[test]
    fn arbitrary_text_never_panics(text in any::<String>()) {
        let result = parse_manifest(Path::new("plugin.toml"), &text);
        prop_assert!(
            result.is_ok()
                || matches!(result.as_ref(), Err(RuntimeError::Manifest { .. })),
            "unexpected result: {result:?}"
        );
    }
}
