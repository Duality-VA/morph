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
pub mod date;
pub mod plan;
pub mod plugin;
pub mod read;

/// The order a listing or search returns its entries in.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum SortBy {
    /// Alphabetical by name, case-insensitive.
    #[default]
    Name,
    /// By size in bytes. Folders have no size and sort as zero.
    Size,
    /// By last modification time. Entries without one sort as oldest.
    Modified,
}

/// How `summarize` splits its totals into groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GroupBy {
    /// By file extension, lower-cased; files without one are `(none)`.
    Extension,
    /// By entry kind: file, folder or link.
    Kind,
    /// By the immediate child of the searched folder the entry sits under.
    Child,
}

/// Arguments for `list_folder`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListFolderArgs {
    /// A relative or absolute folder; the Turn scope when omitted.
    #[serde(default)]
    pub path: Option<String>,
    /// The order of the entries; by name when omitted.
    #[serde(default)]
    pub sort: Option<SortBy>,
    /// Reverse the order, for example largest first with `sort: size`.
    #[serde(default)]
    pub descending: bool,
    /// How many entries to skip, to read the next page.
    #[serde(default)]
    pub offset: usize,
    /// How many entries to return; 200 when omitted, at most 1,000.
    #[serde(default)]
    pub limit: Option<usize>,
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
    /// The byte to start at; 0 when omitted. Use it to read past the first 64 KiB.
    #[serde(default)]
    pub offset: Option<u64>,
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
    /// Matches the entry name, ignoring case: a plain word is a substring match, and `*` or
    /// `?` turn it into a pattern for the whole name, such as `IMG_*.jpg`.
    #[serde(default)]
    pub name: Option<String>,
    /// A file extension without the dot, such as `png`; case-insensitive.
    #[serde(default)]
    pub extension: Option<String>,
    /// The smallest size in bytes.
    #[serde(default)]
    pub min_size: Option<u64>,
    /// The largest size in bytes.
    #[serde(default)]
    pub max_size: Option<u64>,
    /// Only entries modified at or after this UTC time: `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`.
    #[serde(default)]
    pub modified_after: Option<String>,
    /// Only entries modified before this UTC time, in the same format.
    #[serde(default)]
    pub modified_before: Option<String>,
    /// The entry kind to return.
    #[serde(default = "FindKind::any")]
    pub kind: FindKind,
    /// How many levels below the folder to search; 8 when omitted, at most 8.
    #[serde(default)]
    pub max_depth: Option<u8>,
    /// The order of the results; by path when omitted.
    #[serde(default)]
    pub sort: Option<SortBy>,
    /// Reverse the order, for example largest first with `sort: size`.
    #[serde(default)]
    pub descending: bool,
    /// How many results to return; 100 when omitted, at most 500.
    #[serde(default)]
    pub limit: Option<usize>,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
}

/// Arguments for `summarize`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SummarizeArgs {
    /// The folder to total up; the Turn scope when omitted.
    #[serde(default)]
    pub path: Option<String>,
    /// Matches the entry name, ignoring case: a plain word is a substring match, and `*` or
    /// `?` turn it into a pattern for the whole name, such as `IMG_*.jpg`.
    #[serde(default)]
    pub name: Option<String>,
    /// A file extension without the dot, such as `png`; case-insensitive.
    #[serde(default)]
    pub extension: Option<String>,
    /// The smallest size in bytes.
    #[serde(default)]
    pub min_size: Option<u64>,
    /// The largest size in bytes.
    #[serde(default)]
    pub max_size: Option<u64>,
    /// Only entries modified at or after this UTC time: `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`.
    #[serde(default)]
    pub modified_after: Option<String>,
    /// Only entries modified before this UTC time, in the same format.
    #[serde(default)]
    pub modified_before: Option<String>,
    /// The entry kind to count; files and folders and links when omitted.
    #[serde(default = "FindKind::any")]
    pub kind: FindKind,
    /// How many levels below the folder to count; 32 when omitted, at most 32.
    #[serde(default)]
    pub max_depth: Option<u8>,
    /// Split the totals into groups, largest first.
    #[serde(default)]
    pub group_by: Option<GroupBy>,
    /// How many groups to show; 15 when omitted, at most 50.
    #[serde(default)]
    pub top: Option<usize>,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
}

impl FindKind {
    fn any() -> Self {
        Self::Any
    }
}

/// Arguments for `disk_space`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiskSpaceArgs {
    /// Any path on the volume to measure; the Turn scope when omitted.
    #[serde(default)]
    pub path: Option<String>,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
}

/// Arguments for `search_text`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SearchTextArgs {
    /// The text to look for. A literal string, not a pattern.
    pub query: String,
    /// A folder to search below, or one file; the Turn scope when omitted.
    #[serde(default)]
    pub path: Option<String>,
    /// Match the case exactly; off by default.
    #[serde(default)]
    pub case_sensitive: bool,
    /// Only search files with this extension, without the dot.
    #[serde(default)]
    pub extension: Option<String>,
    /// Only search files whose name matches, ignoring case: a plain word is a substring,
    /// and `*` or `?` make a pattern for the whole name.
    #[serde(default)]
    pub name: Option<String>,
    /// Only search files modified at or after this UTC time: `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`.
    #[serde(default)]
    pub modified_after: Option<String>,
    /// Only search files modified before this UTC time, in the same format.
    #[serde(default)]
    pub modified_before: Option<String>,
    /// How many levels below the folder to search; 8 when omitted, at most 8.
    #[serde(default)]
    pub max_depth: Option<u8>,
    /// How many matching lines to return; 50 when omitted, at most 200.
    #[serde(default)]
    pub limit: Option<usize>,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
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
            "List one folder's entries with kind, size and modified time, one page at a time. \
             Sort by name, size or modified and use offset to read further pages. \
             The first line gives the folder's total entry count.",
            Capability::ReadListing,
        ),
        spec::<StatArgs>(
            "stat",
            "Return everything known about one entry: kind, size, modified, created and \
             accessed times, read-only and hidden flags, and a link's target.",
            Capability::ReadListing,
        ),
        spec::<ReadFileArgs>(
            "read_file",
            "Read at most 64 KiB of one file, starting at offset. Binary files report their size.",
            Capability::ReadContents,
        ),
        spec::<FindArgs>(
            "find",
            "Search below one folder by name, extension, size, kind or modified time. Returns \
             matches with their size and modified time. It does not follow links.",
            Capability::ReadListing,
        ),
        spec::<DiskSpaceArgs>(
            "disk_space",
            "Return the total and free space of the volume that holds a path.",
            Capability::ReadListing,
        ),
        spec::<SearchTextArgs>(
            "search_text",
            "Search the text inside files for a string, below a folder or in one file. Returns \
             matching lines as path:line: text. Filter the files by name, extension or modified \
             time. Skips binary files. To search by file name, use find.",
            Capability::ReadContents,
        ),
        spec::<SummarizeArgs>(
            "summarize",
            "Count and total the entries below one folder without listing them: how many \
             files, folders and links, and their total bytes. Takes the same filters as find, \
             and can group the totals by extension, kind or immediate child folder. Use it for \
             folder sizes and counts.",
            Capability::ReadListing,
        ),
    ];
    match mode {
        Mode::Assist => tools.push(spec::<ProposePlanArgs>(
            "propose_plan",
            "Propose one ordered Plan of file changes for the user to approve: create a \
             folder, create a new text file (never replacing one), rename, move, copy, or \
             move to the Trash, or restore something from the Trash. A move is cut and paste, a copy is copy and paste, and a restore is how a Trash is undone. Nothing runs until \
             the user approves, and nothing is deleted permanently.",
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
    fn tool_specs_wire_the_typed_schemas_and_capabilities() {
        let assist = tool_specs(Mode::Assist);
        for (name, capability, schema) in [
            (
                "list_folder",
                Capability::ReadListing,
                canonical_schema::<ListFolderArgs>(),
            ),
            (
                "stat",
                Capability::ReadListing,
                canonical_schema::<StatArgs>(),
            ),
            (
                "read_file",
                Capability::ReadContents,
                canonical_schema::<ReadFileArgs>(),
            ),
            (
                "find",
                Capability::ReadListing,
                canonical_schema::<FindArgs>(),
            ),
            (
                "disk_space",
                Capability::ReadListing,
                canonical_schema::<DiskSpaceArgs>(),
            ),
            (
                "search_text",
                Capability::ReadContents,
                canonical_schema::<SearchTextArgs>(),
            ),
            (
                "summarize",
                Capability::ReadListing,
                canonical_schema::<SummarizeArgs>(),
            ),
            (
                "propose_plan",
                Capability::ModifyFiles,
                canonical_schema::<ProposePlanArgs>(),
            ),
        ] {
            let spec = assist
                .iter()
                .find(|spec| spec.name == name)
                .expect("tool spec");
            assert_eq!(spec.capability, capability, "{name} capability");
            assert_eq!(spec.schema, schema, "{name} schema");
        }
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
