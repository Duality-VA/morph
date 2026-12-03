//! One typed argument struct per Plugin-mode project Tool.
//!
//! Every struct denies unknown fields, so a model cannot add a key the Tool
//! does not understand. The bounded collections and numbers are validated
//! newtypes that refuse at decode time, which keeps the Shell free of a second
//! check for the same limit.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::paths::{PluginIdArg, PluginPath};

/// The longest `label` a Project_Event reads; a longer label is ignored, not
/// refused, so a verbose model never loses an edit to it.
pub const MAX_LABEL_CHARS: usize = 60;

/// The most edits one `patch_plugin_file` call may carry.
pub const MAX_EDITS: usize = 16;

/// The default `sample_data` entry count.
pub const DEFAULT_SAMPLE: u8 = 5;
/// The most entries `sample_data` returns.
pub const MAX_SAMPLE: u8 = 20;

/// The most entries one `test_scraper` call may name.
pub const MAX_TEST_ENTRIES: usize = 10;

/// The Starter a new plugin begins from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StarterArg {
    /// A `ui.table` with name, size, kind and modified.
    Table,
    /// A `ui.tree` with the same columns.
    Tree,
    /// A `ui.grid` titled by name.
    Grid,
    /// A `ui.cards` with name, size and modified.
    Cards,
    /// A `ui.column` with one `ui.text`.
    Blank,
    /// The Projects_Example: branch, commit, last commit and dirty state.
    Projects,
}

impl StarterArg {
    /// The starter's directory name.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Table => "table",
            Self::Tree => "tree",
            Self::Grid => "grid",
            Self::Cards => "cards",
            Self::Blank => "blank",
            Self::Projects => "projects",
        }
    }
}

/// One exact text replacement.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct EditArg {
    /// The exact text to find; it must occur once in the file.
    pub search: String,
    /// The text to put in its place.
    pub replace: String,
}

/// Between one and [`MAX_EDITS`] edits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "Vec<EditArg>", into = "Vec<EditArg>")]
pub struct Edits(Vec<EditArg>);

impl Edits {
    /// The edits in order.
    pub fn as_slice(&self) -> &[EditArg] {
        &self.0
    }
}

impl TryFrom<Vec<EditArg>> for Edits {
    type Error = String;

    fn try_from(value: Vec<EditArg>) -> Result<Self, Self::Error> {
        if (1..=MAX_EDITS).contains(&value.len()) {
            Ok(Self(value))
        } else {
            Err(format!("edits must be between 1 and {MAX_EDITS}"))
        }
    }
}

impl From<Edits> for Vec<EditArg> {
    fn from(value: Edits) -> Self {
        value.0
    }
}

/// `sample_data`'s entry count: 1 to 20, 5 by default.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "u8", into = "u8")]
pub struct SampleCount(u8);

impl SampleCount {
    /// The count.
    pub fn get(self) -> u8 {
        self.0
    }
}

impl Default for SampleCount {
    fn default() -> Self {
        Self(DEFAULT_SAMPLE)
    }
}

impl TryFrom<u8> for SampleCount {
    type Error = String;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        if (1..=MAX_SAMPLE).contains(&value) {
            Ok(Self(value))
        } else {
            Err(format!("n must be between 1 and {MAX_SAMPLE}, got {value}"))
        }
    }
}

impl From<SampleCount> for u8 {
    fn from(value: SampleCount) -> Self {
        value.0
    }
}

/// Between one and [`MAX_TEST_ENTRIES`] paths for `test_scraper`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct ScrapePaths(Vec<String>);

impl ScrapePaths {
    /// The paths in order.
    pub fn as_slice(&self) -> &[String] {
        &self.0
    }
}

impl TryFrom<Vec<String>> for ScrapePaths {
    type Error = String;

    fn try_from(value: Vec<String>) -> Result<Self, Self::Error> {
        if (1..=MAX_TEST_ENTRIES).contains(&value.len()) {
            Ok(Self(value))
        } else {
            Err(format!(
                "paths must name between 1 and {MAX_TEST_ENTRIES} entries"
            ))
        }
    }
}

impl From<ScrapePaths> for Vec<String> {
    fn from(value: ScrapePaths) -> Self {
        value.0
    }
}

/// The keys `set_manifest` may change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetManifestArgs {
    /// The new display name.
    pub name: Option<String>,
    /// The new version.
    pub version: Option<String>,
    /// The new description.
    pub description: Option<String>,
    /// The Permissions the plugin declares, replacing the current list.
    pub permissions: Option<Vec<String>>,
}

/// The Permission names this build knows (Requirement 47.13).
pub const KNOWN_PERMISSIONS: [&str; 1] = ["hidden_entries"];

/// The wire shape of [`SetManifestArgs`], which never has `id`, `api_version`
/// or `entry`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct SetManifestWire {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    version: Option<String>,
    #[serde(default)]
    description: Option<String>,
    #[serde(default)]
    permissions: Option<Vec<String>>,
}

impl TryFrom<SetManifestWire> for SetManifestArgs {
    type Error = String;

    fn try_from(value: SetManifestWire) -> Result<Self, Self::Error> {
        if value.name.is_none()
            && value.version.is_none()
            && value.description.is_none()
            && value.permissions.is_none()
        {
            return Err(
                "set_manifest needs at least one of name, version, description or permissions"
                    .to_owned(),
            );
        }
        if let Some(permissions) = &value.permissions {
            for permission in permissions {
                if !KNOWN_PERMISSIONS.contains(&permission.as_str()) {
                    return Err(format!(
                        "unknown permission {permission:?}; known permissions are {}",
                        KNOWN_PERMISSIONS.join(", ")
                    ));
                }
            }
        }
        Ok(Self {
            name: value.name,
            version: value.version,
            description: value.description,
            permissions: value.permissions,
        })
    }
}

impl From<SetManifestArgs> for SetManifestWire {
    fn from(value: SetManifestArgs) -> Self {
        Self {
            name: value.name,
            version: value.version,
            description: value.description,
            permissions: value.permissions,
        }
    }
}

impl JsonSchema for SetManifestArgs {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        <SetManifestWire as JsonSchema>::schema_name()
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        <SetManifestWire as JsonSchema>::json_schema(generator)
    }
}

impl Serialize for SetManifestArgs {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        SetManifestWire::from(self.clone()).serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for SetManifestArgs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = SetManifestWire::deserialize(deserializer)?;
        Self::try_from(wire).map_err(serde::de::Error::custom)
    }
}

/// The label to show for an edit, or no label when it is too long.
pub fn clip_label(label: Option<&str>) -> Option<&str> {
    label.filter(|text| text.chars().count() <= MAX_LABEL_CHARS)
}

/// Arguments for `list_plugins`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListPluginsArgs {}

/// Arguments for `create_plugin`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreatePluginArgs {
    /// The new plugin's id.
    pub id: PluginIdArg,
    /// The plugin's display name.
    pub name: String,
    /// The package to begin from.
    pub starter: StarterArg,
}

/// Arguments for `open_plugin`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct OpenPluginArgs {
    /// The plugin to open.
    pub id: PluginIdArg,
}

/// Arguments for `fork_plugin`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ForkPluginArgs {
    /// The plugin to copy.
    pub source: PluginIdArg,
    /// The new plugin's id.
    pub new_id: PluginIdArg,
}

/// Arguments for `list_plugin_files`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ListPluginFilesArgs {}

/// Arguments for `read_plugin_file`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ReadPluginFileArgs {
    /// The Draft file to read.
    pub path: PluginPath,
    /// The first line, 1-based; the start when omitted.
    #[serde(default)]
    pub start_line: Option<u32>,
    /// The last line, 1-based and inclusive; 200 lines from the start when omitted.
    #[serde(default)]
    pub end_line: Option<u32>,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
}

/// Arguments for `write_plugin_file`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WritePluginFileArgs {
    /// The Draft file to write.
    pub path: PluginPath,
    /// The file's exact text.
    pub content: String,
    /// A model label for the Project_Event.
    #[serde(default)]
    pub label: Option<String>,
}

/// Arguments for `patch_plugin_file`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PatchPluginFileArgs {
    /// The Draft file to patch.
    pub path: PluginPath,
    /// One to sixteen replacements, applied in order.
    pub edits: Edits,
    /// A model label for the Project_Event.
    #[serde(default)]
    pub label: Option<String>,
}

/// Arguments for `delete_plugin_file`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeletePluginFileArgs {
    /// The Draft file to remove.
    pub path: PluginPath,
    /// A model label for the Project_Event.
    #[serde(default)]
    pub label: Option<String>,
}

/// Arguments for `rename_plugin_file`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RenamePluginFileArgs {
    /// The Draft file to rename.
    pub from: PluginPath,
    /// The new path; it must be free.
    pub to: PluginPath,
    /// A model label for the Project_Event.
    #[serde(default)]
    pub label: Option<String>,
}

/// Arguments for `get_diagnostics`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GetDiagnosticsArgs {}

/// Arguments for `validate_plugin`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ValidatePluginArgs {}

/// Arguments for `preview_render`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreviewRenderArgs {
    /// The view to render; the view on screen or the first view when omitted.
    #[serde(default)]
    pub view_id: Option<String>,
}

/// Arguments for `sample_data`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SampleDataArgs {
    /// How many entries to show, 1 to 20; 5 when omitted.
    #[serde(default)]
    pub n: SampleCount,
}

/// Arguments for `peek_file`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PeekFileArgs {
    /// The file to read, resolved like `read_file`.
    pub path: String,
}

/// Arguments for `peek_folder`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PeekFolderArgs {
    /// The folder to inspect.
    pub path: String,
}

/// Arguments for `test_scraper`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TestScraperArgs {
    /// One to ten entries of the current Location.
    pub paths: ScrapePaths,
}

/// Arguments for `api_reference`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApiReferenceArgs {
    /// The topic to return; an unknown topic returns the topic list.
    pub topic: String,
    /// The byte offset of the page to return; 0 when omitted.
    #[serde(default)]
    pub offset: Option<u32>,
}

/// Arguments for `save_plugin`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SavePluginArgs {}

/// Arguments for `discard_draft`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DiscardDraftArgs {}

/// Arguments for `delete_plugin`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DeletePluginArgs {
    /// The plugin to delete; `Yours` or `Generated` only.
    pub id: PluginIdArg,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_valid_object_decodes_for_every_tool() {
        for (tool, json) in [
            ("list_plugins", "{}"),
            (
                "create_plugin",
                r#"{"id":"bills-view","name":"Bills","starter":"table"}"#,
            ),
            ("open_plugin", r#"{"id":"bills-view"}"#),
            (
                "fork_plugin",
                r#"{"source":"default-explorer","new_id":"my-explorer"}"#,
            ),
            ("list_plugin_files", "{}"),
            (
                "read_plugin_file",
                r#"{"path":"views/table.lua","start_line":1,"end_line":120}"#,
            ),
            (
                "write_plugin_file",
                r#"{"path":"views/cards.lua","content":"return {}\n","label":"add cards"}"#,
            ),
            (
                "patch_plugin_file",
                r#"{"path":"init.lua","edits":[{"search":"a","replace":"b"}]}"#,
            ),
            ("delete_plugin_file", r#"{"path":"views/old.lua"}"#),
            (
                "rename_plugin_file",
                r#"{"from":"views/a.lua","to":"views/b.lua"}"#,
            ),
            ("set_manifest", r#"{"name":"Bills"}"#),
            ("get_diagnostics", "{}"),
            ("validate_plugin", "{}"),
            ("preview_render", r#"{"view_id":"table"}"#),
            ("sample_data", r#"{"n":5}"#),
            ("peek_file", r#"{"path":"bills/a.xlsx"}"#),
            ("peek_folder", r#"{"path":"games"}"#),
            ("test_scraper", r#"{"paths":["a.xlsx","b.xlsx"]}"#),
            ("api_reference", r#"{"topic":"templates"}"#),
            ("save_plugin", "{}"),
            ("discard_draft", "{}"),
            ("delete_plugin", r#"{"id":"old-view"}"#),
        ] {
            assert!(
                decodes(tool, json),
                "{tool} refused its valid object {json}"
            );
        }
    }

    #[test]
    fn one_extra_key_fails_to_decode_for_every_tool() {
        for (tool, json) in [
            ("list_plugins", r#"{"extra":1}"#),
            (
                "create_plugin",
                r#"{"id":"a","name":"A","starter":"table","extra":1}"#,
            ),
            ("open_plugin", r#"{"id":"a","extra":1}"#),
            ("fork_plugin", r#"{"source":"a","new_id":"b","extra":1}"#),
            ("list_plugin_files", r#"{"extra":1}"#),
            ("read_plugin_file", r#"{"path":"init.lua","extra":1}"#),
            (
                "write_plugin_file",
                r#"{"path":"init.lua","content":"x","extra":1}"#,
            ),
            (
                "patch_plugin_file",
                r#"{"path":"init.lua","edits":[],"extra":1}"#,
            ),
            ("delete_plugin_file", r#"{"path":"init.lua","extra":1}"#),
            (
                "rename_plugin_file",
                r#"{"from":"init.lua","to":"README.md","extra":1}"#,
            ),
            ("set_manifest", r#"{"name":"A","extra":1}"#),
            ("get_diagnostics", r#"{"extra":1}"#),
            ("validate_plugin", r#"{"extra":1}"#),
            ("preview_render", r#"{"extra":1}"#),
            ("sample_data", r#"{"extra":1}"#),
            ("peek_file", r#"{"path":"a","extra":1}"#),
            ("peek_folder", r#"{"path":"a","extra":1}"#),
            ("test_scraper", r#"{"paths":["a"],"extra":1}"#),
            ("api_reference", r#"{"topic":"x","extra":1}"#),
            ("save_plugin", r#"{"extra":1}"#),
            ("discard_draft", r#"{"extra":1}"#),
            ("delete_plugin", r#"{"id":"a","extra":1}"#),
        ] {
            assert!(
                !decodes(tool, json),
                "{tool} accepted an unknown field: {json}"
            );
        }
    }

    #[test]
    fn set_manifest_never_decodes_the_identity_keys() {
        for key in ["id", "api_version", "entry"] {
            assert!(
                !decodes("set_manifest", &format!(r#"{{"{key}":"x"}}"#)),
                "set_manifest accepted {key}"
            );
        }
        assert!(!decodes("set_manifest", "{}"), "an empty manifest edit");
    }

    #[test]
    fn the_bounded_arguments_refuse_out_of_range_values() {
        assert!(!decodes(
            "patch_plugin_file",
            r#"{"path":"init.lua","edits":[]}"#
        ));
        let many: Vec<&str> = (0..17).map(|_| r#"{"search":"a","replace":"b"}"#).collect();
        assert!(!decodes(
            "patch_plugin_file",
            &format!(r#"{{"path":"init.lua","edits":[{}]}}"#, many.join(","))
        ));
        assert!(!decodes("sample_data", r#"{"n":0}"#));
        assert!(!decodes("sample_data", r#"{"n":21}"#));
        assert!(decodes("sample_data", "{}"));
        assert!(!decodes("test_scraper", r#"{"paths":[]}"#));
    }

    #[test]
    fn a_long_label_is_ignored_not_refused() {
        let text = "x".repeat(MAX_LABEL_CHARS + 1);
        assert!(
            decodes(
                "write_plugin_file",
                &format!(r#"{{"path":"init.lua","content":"x","label":"{text}"}}"#)
            ),
            "a long label must not refuse the edit"
        );
        assert_eq!(clip_label(Some(&text)), None);
        assert_eq!(clip_label(Some("ok")), Some("ok"));
    }

    /// Decodes one Tool's arguments through its own struct.
    fn decodes(tool: &str, json: &str) -> bool {
        match tool {
            "list_plugins" => serde_json::from_str::<ListPluginsArgs>(json).is_ok(),
            "create_plugin" => serde_json::from_str::<CreatePluginArgs>(json).is_ok(),
            "open_plugin" => serde_json::from_str::<OpenPluginArgs>(json).is_ok(),
            "fork_plugin" => serde_json::from_str::<ForkPluginArgs>(json).is_ok(),
            "list_plugin_files" => serde_json::from_str::<ListPluginFilesArgs>(json).is_ok(),
            "read_plugin_file" => serde_json::from_str::<ReadPluginFileArgs>(json).is_ok(),
            "write_plugin_file" => serde_json::from_str::<WritePluginFileArgs>(json).is_ok(),
            "patch_plugin_file" => serde_json::from_str::<PatchPluginFileArgs>(json).is_ok(),
            "delete_plugin_file" => serde_json::from_str::<DeletePluginFileArgs>(json).is_ok(),
            "rename_plugin_file" => serde_json::from_str::<RenamePluginFileArgs>(json).is_ok(),
            "set_manifest" => serde_json::from_str::<SetManifestArgs>(json).is_ok(),
            "get_diagnostics" => serde_json::from_str::<GetDiagnosticsArgs>(json).is_ok(),
            "validate_plugin" => serde_json::from_str::<ValidatePluginArgs>(json).is_ok(),
            "preview_render" => serde_json::from_str::<PreviewRenderArgs>(json).is_ok(),
            "sample_data" => serde_json::from_str::<SampleDataArgs>(json).is_ok(),
            "peek_file" => serde_json::from_str::<PeekFileArgs>(json).is_ok(),
            "peek_folder" => serde_json::from_str::<PeekFolderArgs>(json).is_ok(),
            "test_scraper" => serde_json::from_str::<TestScraperArgs>(json).is_ok(),
            "api_reference" => serde_json::from_str::<ApiReferenceArgs>(json).is_ok(),
            "save_plugin" => serde_json::from_str::<SavePluginArgs>(json).is_ok(),
            "discard_draft" => serde_json::from_str::<DiscardDraftArgs>(json).is_ok(),
            "delete_plugin" => serde_json::from_str::<DeletePluginArgs>(json).is_ok(),
            other => panic!("unknown tool {other}"),
        }
    }
}
