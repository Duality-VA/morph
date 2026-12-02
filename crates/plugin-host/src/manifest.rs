//! Plugin manifests: parsing, validation, and serialisation.
//!
//! Why this file exists: no plugin code runs until its id, API version and entry file are proved safe and well formed.
//!
//! A manifest is the `plugin.toml` at the root of a plugin directory. The rules
//! are `plugin.md` §5.2 plus the pending additions A-1 to A-4 and A-20 listed in
//! `.kiro/specs/plugin-runtime/requirements.md`. Unknown keys warn instead of
//! failing, so older hosts keep loading newer manifests.

use std::path::{Component, Path, PathBuf};

use crate::error::RuntimeError;

/// The plugin API major version this host accepts (`plugin.md` §16).
pub const API_MAJOR: &str = "1";

/// The longest accepted plugin id, in bytes (`plugin.md` §5.2).
const MAX_ID_LEN: usize = 64;

/// The six fields a manifest may define (`plugin.md` §5.2).
const KNOWN_FIELDS: [&str; 7] = [
    "id",
    "name",
    "version",
    "api_version",
    "entry",
    "description",
    "permissions",
];

/// A validated plugin id: 1–64 characters of `[a-z0-9-]`.
///
/// There is no public constructor. A `PluginId` comes from a parsed manifest, so
/// holding one is proof that the id rules held.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PluginId(String);

impl PluginId {
    /// The id as a string slice.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Wraps an already-validated id. Crate-private so the invariant cannot be
    /// bypassed from outside.
    pub(crate) fn from_validated(value: String) -> Self {
        Self(value)
    }

    /// Parses an id, applying the same rules as a manifest.
    pub fn parse(value: &str) -> Option<Self> {
        validate_id(value).ok().map(|()| Self(value.to_owned()))
    }
}

impl std::fmt::Display for PluginId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// A validated plugin manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    id: PluginId,
    name: String,
    version: String,
    api_version: String,
    entry: String,
    description: Option<String>,
    permissions: std::collections::BTreeSet<crate::permissions::Permission>,
}

impl Manifest {
    /// The plugin id, which equals its directory name.
    pub fn id(&self) -> &PluginId {
        &self.id
    }

    /// The human-readable plugin name.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The plugin's own version, as written (SemVer 2.0.0).
    pub fn version(&self) -> &str {
        &self.version
    }

    /// The API major version the plugin declares.
    pub fn api_version(&self) -> &str {
        &self.api_version
    }

    /// The entry script as written in the manifest (`/`-separated, relative).
    pub fn entry(&self) -> &str {
        &self.entry
    }

    /// The entry script as a native path relative to the plugin directory.
    pub fn entry_path(&self) -> PathBuf {
        entry_path_from(&self.entry)
    }

    /// The optional description.
    pub fn description(&self) -> Option<&str> {
        self.description.as_deref()
    }

    /// The Permissions the manifest declares, sorted.
    pub fn permissions(&self) -> &std::collections::BTreeSet<crate::permissions::Permission> {
        &self.permissions
    }
}

/// A manifest plus one warning per unknown key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedManifest {
    /// The validated manifest.
    pub manifest: Manifest,
    /// One warning per key outside the six defined fields, sorted by key.
    pub warnings: Vec<UnknownKey>,
}

/// An unrecognised key in a manifest. It is a warning, never a failure.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownKey {
    /// The key as written.
    pub key: String,
    /// The full warning text a diagnostic shows.
    pub message: String,
}

/// Parses and validates manifest text.
///
/// `path` is used only to name the file in errors. This function never panics
/// for any input string.
///
/// # Errors
///
/// Returns [`RuntimeError::Manifest`] when the text is not valid TOML, a required
/// field is missing or has the wrong type, or a field breaks its rule.
pub fn parse_manifest(path: &Path, text: &str) -> Result<ParsedManifest, RuntimeError> {
    let table: toml::Table = text.parse().map_err(|error: toml::de::Error| {
        RuntimeError::manifest(path, toml_reason(text, &error))
    })?;

    let id_value =
        string_field(&table, "id").map_err(|reason| RuntimeError::manifest(path, reason))?;
    validate_id(&id_value).map_err(|reason| RuntimeError::manifest(path, reason))?;

    let name =
        string_field(&table, "name").map_err(|reason| RuntimeError::manifest(path, reason))?;
    if name.is_empty() {
        return Err(RuntimeError::manifest(path, "`name` must not be empty"));
    }

    let version =
        string_field(&table, "version").map_err(|reason| RuntimeError::manifest(path, reason))?;
    validate_version(&version).map_err(|reason| RuntimeError::manifest(path, reason))?;

    let api_version = string_field(&table, "api_version")
        .map_err(|reason| RuntimeError::manifest(path, reason))?;
    validate_api_version(&api_version).map_err(|reason| RuntimeError::manifest(path, reason))?;

    let entry =
        string_field(&table, "entry").map_err(|reason| RuntimeError::manifest(path, reason))?;
    validate_entry(&entry).map_err(|reason| RuntimeError::manifest(path, reason))?;

    let description = match table.get("description") {
        None => None,
        Some(toml::Value::String(value)) => Some(value.clone()),
        Some(_) => {
            return Err(RuntimeError::manifest(
                path,
                "`description` must be a string",
            ));
        }
    };

    let (permissions, mut permission_warnings) = permissions_field(&table);
    let mut warnings = unknown_keys(&table);
    warnings.append(&mut permission_warnings);

    Ok(ParsedManifest {
        manifest: Manifest {
            id: PluginId::from_validated(id_value),
            name,
            version,
            api_version,
            entry,
            description,
            permissions,
        },
        warnings,
    })
}

/// Reads the optional `permissions` list.
fn permissions_field(
    table: &toml::Table,
) -> (
    std::collections::BTreeSet<crate::permissions::Permission>,
    Vec<UnknownKey>,
) {
    use crate::permissions::Permission;

    let mut permissions = std::collections::BTreeSet::new();
    let mut warnings = Vec::new();
    let Some(value) = table.get("permissions") else {
        return (permissions, warnings);
    };
    let Some(items) = value.as_array() else {
        warnings.push(UnknownKey {
            key: "permissions".to_owned(),
            message: "`permissions` must be a list of strings; it was ignored".to_owned(),
        });
        return (permissions, warnings);
    };
    for item in items {
        let Some(name) = item.as_str() else {
            warnings.push(UnknownKey {
                key: "permissions".to_owned(),
                message: "`permissions` must be a list of strings; it was ignored".to_owned(),
            });
            return (permissions, warnings);
        };
        match Permission::parse(name) {
            Some(permission) => {
                permissions.insert(permission);
            }
            None => warnings.push(UnknownKey {
                key: "permissions".to_owned(),
                message: format!("unknown permission {name:?} ignored"),
            }),
        }
    }
    (permissions, warnings)
}

/// Formats a manifest as TOML with the six defined fields.
///
/// Fields are written in a fixed order; `description` is omitted when absent.
/// The function is infallible, and parsing its output yields an equal manifest
/// with no warnings.
pub fn serialize_manifest(manifest: &Manifest) -> String {
    let mut out = String::new();
    push_field(&mut out, "id", manifest.id.as_str());
    push_field(&mut out, "name", &manifest.name);
    push_field(&mut out, "version", &manifest.version);
    push_field(&mut out, "api_version", &manifest.api_version);
    push_field(&mut out, "entry", &manifest.entry);
    if !manifest.permissions.is_empty() {
        out.push_str("permissions = [");
        for (index, permission) in manifest.permissions.iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            out.push_str(&toml::Value::String(permission.name().to_owned()).to_string());
        }
        out.push_str("]\n");
    }
    if let Some(description) = &manifest.description {
        push_field(&mut out, "description", description);
    }
    out
}

fn push_field(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(" = ");
    out.push_str(&toml::Value::String(value.to_owned()).to_string());
    out.push('\n');
}

fn string_field(table: &toml::Table, key: &str) -> Result<String, String> {
    match table.get(key) {
        Some(toml::Value::String(value)) => Ok(value.clone()),
        Some(_) => Err(format!("`{key}` must be a string")),
        None => Err(format!("missing required field `{key}`")),
    }
}

fn unknown_keys(table: &toml::Table) -> Vec<UnknownKey> {
    let mut keys: Vec<String> = table
        .keys()
        .filter(|key| !KNOWN_FIELDS.contains(&key.as_str()))
        .cloned()
        .collect();
    keys.sort();
    keys.into_iter()
        .map(|key| UnknownKey {
            message: format!("unknown manifest key {key:?}"),
            key,
        })
        .collect()
}

fn validate_id(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err("`id` must not be empty".to_owned());
    }
    if value.len() > MAX_ID_LEN {
        return Err(format!(
            "`id` {value:?} is longer than {MAX_ID_LEN} characters"
        ));
    }
    if let Some(bad) = value
        .chars()
        .find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-'))
    {
        return Err(format!(
            "`id` {value:?} must contain only [a-z0-9-], found {bad:?}"
        ));
    }
    Ok(())
}

fn validate_version(value: &str) -> Result<(), String> {
    if is_semver(value) {
        Ok(())
    } else {
        Err(format!(
            "`version` {value:?} is not a semantic version (SemVer 2.0.0)"
        ))
    }
}

fn validate_api_version(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err("`api_version` must not be empty".to_owned());
    }
    if !value.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!(
            "`api_version` {value:?} must be ASCII digits without a decimal point"
        ));
    }
    if value.len() > 1 && value.starts_with('0') {
        return Err(format!(
            "`api_version` {value:?} must not have a leading zero"
        ));
    }
    if value != API_MAJOR {
        return Err(format!(
            "`api_version` {value:?} does not match the host major {API_MAJOR:?}"
        ));
    }
    Ok(())
}

fn validate_entry(value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err("`entry` must not be empty".to_owned());
    }
    if value.starts_with('/') {
        return Err(format!("`entry` {value:?} must be relative"));
    }
    if value.contains('\\') {
        return Err(format!("`entry` {value:?} must use '/' separators"));
    }
    if value.contains(':') {
        return Err(format!(
            "`entry` {value:?} must not have a drive or stream prefix"
        ));
    }
    for segment in value.split('/') {
        if segment.is_empty() || segment == "." || segment == ".." {
            return Err(format!(
                "`entry` {value:?} has an empty, '.' or '..' segment"
            ));
        }
    }
    let path = entry_path_from(value);
    if path.is_absolute()
        || !path
            .components()
            .all(|component| matches!(component, Component::Normal(_)))
    {
        return Err(format!(
            "`entry` {value:?} must be a relative path inside the plugin directory"
        ));
    }
    Ok(())
}

pub(crate) fn entry_path_from(value: &str) -> PathBuf {
    let mut path = PathBuf::new();
    for segment in value.split('/') {
        path.push(segment);
    }
    path
}

fn is_semver(value: &str) -> bool {
    let (core_and_pre, build) = match value.split_once('+') {
        Some((left, right)) => (left, Some(right)),
        None => (value, None),
    };
    let (core, pre) = match core_and_pre.split_once('-') {
        Some((left, right)) => (left, Some(right)),
        None => (core_and_pre, None),
    };

    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() != 3 || !parts.iter().all(|part| is_numeric_identifier(part)) {
        return false;
    }
    if let Some(pre) = pre
        && !is_dot_separated_identifiers(pre, true)
    {
        return false;
    }
    if let Some(build) = build
        && !is_dot_separated_identifiers(build, false)
    {
        return false;
    }
    true
}

fn is_numeric_identifier(value: &str) -> bool {
    !value.is_empty()
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && (value == "0" || !value.starts_with('0'))
}

fn is_dot_separated_identifiers(value: &str, numeric_without_leading_zero: bool) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    parts.iter().all(|part| {
        if part.is_empty()
            || !part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            return false;
        }
        if numeric_without_leading_zero
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && !is_numeric_identifier(part)
        {
            return false;
        }
        true
    })
}

fn toml_reason(text: &str, error: &toml::de::Error) -> String {
    match error.span() {
        Some(span) => {
            let (line, column) = position(text, span.start);
            format!(
                "invalid TOML at line {}, column {}: {}",
                line + 1,
                column + 1,
                error.message()
            )
        }
        None => format!("invalid TOML: {}", error.message()),
    }
}

fn position(text: &str, index: usize) -> (usize, usize) {
    let mut index = index.min(text.len());
    while index > 0 && !text.is_char_boundary(index) {
        index -= 1;
    }
    let before = &text[..index];
    let line = before.bytes().filter(|byte| *byte == b'\n').count();
    let column = before
        .rsplit('\n')
        .next()
        .map(|line| line.chars().count())
        .unwrap_or(0);
    (line, column)
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn parses_a_valid_manifest() {
        let parsed = parse(VALID).expect("valid manifest");
        assert_eq!(parsed.manifest.id().as_str(), "notes");
        assert_eq!(parsed.manifest.name(), "Notes");
        assert_eq!(parsed.manifest.version(), "0.1.0");
        assert_eq!(parsed.manifest.api_version(), "1");
        assert_eq!(parsed.manifest.entry(), "init.lua");
        assert_eq!(parsed.manifest.entry_path(), PathBuf::from("init.lua"));
        assert_eq!(parsed.manifest.description(), None);
        assert!(parsed.warnings.is_empty());
    }

    #[test]
    fn missing_required_field_names_the_field() {
        let text = VALID.replace("name = \"Notes\"\n", "");
        let error = parse(&text).expect_err("missing name");
        assert!(error.to_string().contains("`name`"), "{error}");
    }

    #[test]
    fn non_string_field_names_the_field() {
        let text = VALID.replace("version = \"0.1.0\"", "version = 1");
        let error = parse(&text).expect_err("non-string version");
        assert!(error.to_string().contains("`version`"), "{error}");
    }

    #[test]
    fn unknown_keys_warn_in_sorted_order() {
        let text = format!("{VALID}zeta = 1\nalpha = \"x\"\n");
        let parsed = parse(&text).expect("valid manifest with extras");
        let keys: Vec<&str> = parsed.warnings.iter().map(|w| w.key.as_str()).collect();
        assert_eq!(keys, ["alpha", "zeta"]);
    }

    #[test]
    fn permissions_are_parsed_into_a_sorted_set() {
        let text = format!("{VALID}permissions = [\"hidden_entries\"]\n");
        let parsed = parse(&text).expect("valid manifest with permissions");
        assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
        assert_eq!(
            parsed
                .manifest
                .permissions()
                .iter()
                .copied()
                .collect::<Vec<_>>(),
            [crate::permissions::Permission::HiddenEntries]
        );
    }

    #[test]
    fn an_unknown_permission_warns_and_is_dropped() {
        let text = format!("{VALID}permissions = [\"network\"]\n");
        let parsed = parse(&text).expect("valid manifest");
        assert!(parsed.manifest.permissions().is_empty());
        assert_eq!(parsed.warnings.len(), 1);
        assert!(parsed.warnings[0].message.contains("unknown permission"));
        assert!(parsed.warnings[0].message.contains("network"));
    }

    #[test]
    fn a_non_list_permissions_value_warns_and_is_empty() {
        let text = format!("{VALID}[permissions]\nhidden_entries = \"Ask\"\n");
        let parsed = parse(&text).expect("valid manifest");
        assert!(parsed.manifest.permissions().is_empty());
        assert_eq!(parsed.warnings.len(), 1);
        assert!(parsed.warnings[0].message.contains("list of strings"));
    }

    #[test]
    fn serialising_keeps_the_permissions_list() {
        let text = format!("{VALID}permissions = [\"hidden_entries\"]\n");
        let parsed = parse(&text).expect("valid manifest");
        let serialised = serialize_manifest(&parsed.manifest);
        assert!(serialised.contains("permissions = [\"hidden_entries\"]"));
        let reparsed = parse(&serialised).expect("round trip");
        assert_eq!(reparsed.manifest, parsed.manifest);
        assert!(reparsed.warnings.is_empty());
    }

    #[test]
    fn invalid_toml_reports_a_position() {
        let error = parse("id = \"unterminated\n").expect_err("invalid TOML");
        let message = error.to_string();
        assert!(message.contains("invalid TOML"), "{message}");
        assert!(message.contains("line "), "{message}");
        assert!(message.contains("column "), "{message}");
    }

    #[test]
    fn id_rules_are_enforced() {
        for bad in ["", "Notes", "no_tes", "a b", "toolong"] {
            let text = if bad == "toolong" {
                VALID.replace("id = \"notes\"", &format!("id = \"{}\"", "a".repeat(65)))
            } else {
                VALID.replace("id = \"notes\"", &format!("id = \"{bad}\""))
            };
            assert!(parse(&text).is_err(), "id {bad:?} should be rejected");
        }
        let long_but_ok = VALID.replace("id = \"notes\"", &format!("id = \"{}\"", "a".repeat(64)));
        assert!(parse(&long_but_ok).is_ok());
    }

    #[test]
    fn version_must_be_semver() {
        for bad in ["1.0", "1", "01.0.0", "1.0.0-", "1.0.0-alpha..1", "v1.0.0"] {
            let text = VALID.replace("version = \"0.1.0\"", &format!("version = \"{bad}\""));
            assert!(parse(&text).is_err(), "version {bad:?} should be rejected");
        }
        for good in [
            "0.0.0",
            "1.2.3",
            "1.0.0-alpha.1",
            "1.0.0+build.1",
            "1.0.0-rc.1+build.1",
        ] {
            let text = VALID.replace("version = \"0.1.0\"", &format!("version = \"{good}\""));
            assert!(parse(&text).is_ok(), "version {good:?} should be accepted");
        }
    }

    #[test]
    fn api_version_rules_are_enforced() {
        for (bad, expected) in [
            ("01", "leading zero"),
            ("1.0", "ASCII digits"),
            ("2", "does not match"),
            ("", "must not be empty"),
        ] {
            let text = VALID.replace("api_version = \"1\"", &format!("api_version = \"{bad}\""));
            let error = parse(&text).expect_err(bad);
            assert!(error.to_string().contains(expected), "{bad}: {error}");
        }
    }

    #[test]
    fn entry_must_stay_inside_the_plugin() {
        for bad in ["", "/x", "../x", "a//b", "./a", "a\\b", "C:x"] {
            let text = VALID.replace("entry = \"init.lua\"", &format!("entry = '{bad}'"));
            assert!(parse(&text).is_err(), "entry {bad:?} should be rejected");
        }
        for good in ["init.lua", "views/cards.lua", "a.b/c"] {
            let text = VALID.replace("entry = \"init.lua\"", &format!("entry = '{good}'"));
            assert!(parse(&text).is_ok(), "entry {good:?} should be accepted");
        }
    }

    #[test]
    fn serialise_round_trips_and_omits_absent_description() {
        let parsed = parse(VALID).expect("valid");
        let text = serialize_manifest(&parsed.manifest);
        assert!(!text.contains("description"));

        let reparsed = parse(&text).expect("serialised manifest parses");
        assert_eq!(reparsed.manifest, parsed.manifest);
        assert!(reparsed.warnings.is_empty());
    }

    #[test]
    fn serialise_keeps_description() {
        let text = format!("{VALID}description = \"Notes as cards\"\n");
        let parsed = parse(&text).expect("valid");
        let serialised = serialize_manifest(&parsed.manifest);
        assert!(serialised.contains("description = \"Notes as cards\""));
        assert_eq!(
            parse(&serialised).expect("reparse").manifest,
            parsed.manifest
        );
    }

    #[test]
    fn description_must_be_a_string_when_present() {
        let text = format!("{VALID}description = 1\n");
        let error = parse(&text).expect_err("non-string description");
        assert!(error.to_string().contains("`description`"), "{error}");
    }
}
