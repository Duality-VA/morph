//! Typed tool arguments, canonical schemas and the mode tool sets.
//!
//! Every tool has its own argument struct with `deny_unknown_fields`, so a
//! model cannot smuggle an extra field past policy. The JSON schema is built by
//! `schemars` over these structs and canonicalised by sorting object keys, so
//! equal specs always have byte-equal schemas. Rig converts the schema to its
//! own dynamic tool only inside the private adapter.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use view_model::assistant::{Capability, Mode};

use crate::provider::ToolSpec;

pub mod access;
pub mod plan;
pub mod plugin;
pub mod read;

/// Arguments for `list_folder`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListFolderArgs {
    /// A relative or absolute folder; the Turn scope when omitted.
    #[serde(default)]
    pub path: Option<String>,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
}

/// Arguments for `stat`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct StatArgs {
    /// The entry to inspect.
    pub path: String,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
}

/// Arguments for `read_file`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadFileArgs {
    /// The file to read.
    pub path: String,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
}

/// The kind filter for `find`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FindKind {
    /// Files only.
    File,
    /// Folders only.
    Folder,
    /// Both.
    Any,
}

/// Arguments for `find`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct FindArgs {
    /// The folder to search; the Turn scope when omitted.
    #[serde(default)]
    pub path: Option<String>,
    /// A case-insensitive substring of the entry name.
    #[serde(default)]
    pub name: Option<String>,
    /// The smallest size in bytes.
    #[serde(default)]
    pub min_size: Option<u64>,
    /// The largest size in bytes.
    #[serde(default)]
    pub max_size: Option<u64>,
    /// The entry kind to return.
    #[serde(default = "FindKind::any")]
    pub kind: FindKind,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
}

impl FindKind {
    fn any() -> Self {
        Self::Any
    }
}

/// Arguments for `propose_plan`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposePlanArgs {
    /// One operation per change, in execution order.
    pub operations: Vec<plan::PlanOperationArgs>,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
}

/// The canonical JSON bytes of `T`'s schema.
pub fn canonical_schema<T: schemars::JsonSchema>() -> Vec<u8> {
    let schema = serde_json::to_value(schemars::schema_for!(T)).unwrap_or(serde_json::Value::Null);
    let canonical = canonicalize(schema);
    serde_json::to_vec(&canonical).unwrap_or_default()
}

/// Sorts object keys recursively so equal schemas serialize equally.
fn canonicalize(value: Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(String, Value)> = map.into_iter().collect();
            entries.sort_by(|left, right| left.0.cmp(&right.0));
            Value::Object(
                entries
                    .into_iter()
                    .map(|(key, value)| (key, canonicalize(value)))
                    .collect(),
            )
        }
        Value::Array(values) => Value::Array(values.into_iter().map(canonicalize).collect()),
        other => other,
    }
}

/// The tools a mode offers.
pub fn tool_specs(mode: Mode) -> Vec<ToolSpec> {
    let mut tools = vec![
        spec::<ListFolderArgs>(
            "list_folder",
            "List the entries of a folder, at most 2,000, sorted by name.",
            Capability::ReadListing,
        ),
        spec::<StatArgs>(
            "stat",
            "Return the kind, size and timestamps of one entry.",
            Capability::ReadListing,
        ),
        spec::<ReadFileArgs>(
            "read_file",
            "Read at most 64 KiB of one file. Binary files report their size.",
            Capability::ReadContents,
        ),
        spec::<FindArgs>(
            "find",
            "Search below one folder. It does not follow links and returns at most 2,000 entries.",
            Capability::ReadListing,
        ),
    ];
    match mode {
        Mode::Assist => tools.push(spec::<ProposePlanArgs>(
            "propose_plan",
            "Propose one ordered Plan of file changes for the user to approve.",
            Capability::ModifyFiles,
        )),
        Mode::Plugin => tools.push(spec::<plugin::ProposePluginArgs>(
            "propose_plugin",
            "Propose one bounded Lua plugin package for the user to approve.",
            Capability::WritePlugin,
        )),
    }
    tools
}

fn spec<T: schemars::JsonSchema>(
    name: &str,
    description: &str,
    capability: Capability,
) -> ToolSpec {
    ToolSpec {
        name: name.to_owned(),
        description: description.to_owned(),
        schema: canonical_schema::<T>(),
        capability,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemas_canonicalize_and_deny_unknown_fields() {
        let first = canonical_schema::<FindArgs>();
        let second = canonical_schema::<FindArgs>();
        assert_eq!(first, second);

        let parsed: Value = serde_json::from_slice(&first).expect("schema JSON");
        let object = parsed.as_object().expect("the schema root is an object");
        let mut keys: Vec<&String> = object.keys().collect();
        let sorted = keys.clone();
        keys.sort();
        assert_eq!(keys, sorted);

        let error = serde_json::from_str::<FindArgs>("{\"unknown\": 1}");
        assert!(error.is_err());
    }

    #[test]
    fn assist_offers_a_plan_and_plugin_mode_does_not() {
        let assist: Vec<String> = tool_specs(Mode::Assist)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        let plugin: Vec<String> = tool_specs(Mode::Plugin)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        assert!(assist.contains(&"propose_plan".to_owned()));
        assert!(!plugin.contains(&"propose_plan".to_owned()));
        assert!(plugin.contains(&"read_file".to_owned()));
    }
}
