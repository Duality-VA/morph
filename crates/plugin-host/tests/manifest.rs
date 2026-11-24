//! Manifest tests through the crate's public API.
//!
//! The unit tests in `src/manifest.rs` cover the validators directly; these
//! cases pin the observable behaviour required by MOR-19: rejection messages,
//! warning-only unknown keys, TOML positions, and serialisation.

use std::path::{Path, PathBuf};

use plugin_host::{ParsedManifest, RuntimeError, parse_manifest, serialize_manifest};

const VALID: &str = "\
id = \"notes\"
name = \"Notes\"
version = \"0.1.0\"
api_version = \"1\"
entry = \"init.lua\"
";

fn parse(text: &str) -> Result<ParsedManifest, RuntimeError> {
    parse_manifest(Path::new("plugins/notes/plugin.toml"), text)
}

fn reason(result: Result<ParsedManifest, RuntimeError>) -> String {
    result.expect_err("expected a manifest error").to_string()
}

#[test]
fn valid_manifest_is_accepted() {
    let parsed = parse(VALID).expect("valid manifest");
    assert_eq!(parsed.manifest.id().as_str(), "notes");
    assert_eq!(parsed.manifest.entry_path(), PathBuf::from("init.lua"));
    assert!(parsed.warnings.is_empty());
}

#[test]
fn invalid_toml_reports_line_and_column_without_the_source_line() {
    // The marker lives only in the offending source line. A reason built from
    // toml's Display output would echo the whole line; ours must not (N16).
    let text = "id = \"notes\"\nversion = \"0.1.0-MARKER\n";
    let message = reason(parse(text));
    assert!(message.contains("invalid TOML"), "{message}");
    assert!(message.contains("line 2"), "{message}");
    assert!(message.contains("column"), "{message}");
    assert!(!message.contains("MARKER"), "{message}");
}

#[test]
fn every_missing_required_field_names_itself() {
    for field in ["id", "name", "version", "api_version", "entry"] {
        let text: String = VALID
            .lines()
            .filter(|line| !line.starts_with(&format!("{field} =")))
            .map(|line| format!("{line}\n"))
            .collect();
        let message = reason(parse(&text));
        assert!(
            message.contains(&format!("`{field}`")),
            "missing {field}: {message}"
        );
    }
}

#[test]
fn a_non_string_field_names_itself() {
    let message = reason(parse(&VALID.replace("version = \"0.1.0\"", "version = 1")));
    assert!(message.contains("`version`"), "{message}");
    assert!(message.contains("string"), "{message}");
}

#[test]
fn a_bad_id_character_is_rejected() {
    let message = reason(parse(&VALID.replace("id = \"notes\"", "id = \"Notes\"")));
    assert!(message.contains("`id`"), "{message}");
    assert!(message.contains("Notes"), "{message}");
}

#[test]
fn an_id_longer_than_64_characters_is_rejected() {
    let long = "a".repeat(65);
    let message = reason(parse(
        &VALID.replace("id = \"notes\"", &format!("id = \"{long}\"")),
    ));
    assert!(message.contains("64"), "{message}");
}

#[test]
fn an_empty_name_is_rejected() {
    let message = reason(parse(&VALID.replace("name = \"Notes\"", "name = \"\"")));
    assert!(message.contains("`name`"), "{message}");
}

#[test]
fn a_non_semver_version_is_rejected() {
    for bad in ["1.0", "1", "01.0.0", "1.0.0-rc..1"] {
        let text = VALID.replace("version = \"0.1.0\"", &format!("version = \"{bad}\""));
        let message = reason(parse(&text));
        assert!(message.contains("`version`"), "{bad}: {message}");
    }
}

#[test]
fn a_malformed_api_version_is_rejected() {
    for bad in ["01", "1.0", ""] {
        let text = VALID.replace("api_version = \"1\"", &format!("api_version = \"{bad}\""));
        let message = reason(parse(&text));
        assert!(message.contains("`api_version`"), "{bad}: {message}");
    }
}

#[test]
fn a_wrong_api_major_names_both_versions() {
    let message = reason(parse(
        &VALID.replace("api_version = \"1\"", "api_version = \"2\""),
    ));
    assert!(message.contains("\"2\""), "{message}");
    assert!(message.contains("\"1\""), "{message}");
}

#[test]
fn an_escaping_entry_is_rejected() {
    for bad in ["../x", "/x", "a\\b", "C:x", "a//b", "./a"] {
        let text = VALID.replace("entry = \"init.lua\"", &format!("entry = '{bad}'"));
        let message = reason(parse(&text));
        assert!(message.contains("`entry`"), "{bad}: {message}");
    }
}

#[test]
fn an_unknown_key_is_one_warning_and_still_loads() {
    let text = format!("{VALID}build = {{ target = \"x\" }}\n");
    let parsed = parse(&text).expect("unknown keys only warn");
    assert_eq!(parsed.warnings.len(), 1);
    assert_eq!(parsed.warnings[0].key, "build");
    assert_eq!(parsed.manifest.id().as_str(), "notes");
}

#[test]
fn serialising_omits_an_absent_description() {
    let parsed = parse(VALID).expect("valid");
    let text = serialize_manifest(&parsed.manifest);
    assert!(!text.contains("description"));
    let reparsed = parse(&text).expect("serialised manifest parses");
    assert_eq!(reparsed.manifest, parsed.manifest);
    assert!(reparsed.warnings.is_empty());
}

#[test]
fn serialising_round_trips_awkward_text() {
    // Quotes, backslashes, and non-ASCII exercise the TOML escaping on both
    // sides of the round trip.
    let text = format!("{VALID}description = \"quotes \\\" backslash \\\\ and café — notes\"\n");
    let parsed = parse(&text).expect("valid");
    let serialised = serialize_manifest(&parsed.manifest);
    let reparsed = parse(&serialised).expect("serialised manifest parses");

    assert_eq!(reparsed.manifest, parsed.manifest);
    assert!(reparsed.warnings.is_empty());
    assert_eq!(
        reparsed.manifest.description(),
        Some("quotes \" backslash \\ and café — notes")
    );
}

#[test]
fn serialising_keeps_a_present_description() {
    let text = format!("{VALID}description = \"Notes as cards\"\n");
    let parsed = parse(&text).expect("valid");
    let serialised = serialize_manifest(&parsed.manifest);
    assert!(serialised.contains("description = \"Notes as cards\""));
}
