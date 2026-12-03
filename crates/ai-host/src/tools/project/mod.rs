//! The Plugin-mode project Tool set.
//!
//! This module owns the typed arguments, the validated plugin id and path and
//! the pure pieces the Shell and the Agent_Loop share. It never performs IO:
//! the Shell runs every effect, and `ai-host` only decides what is allowed and
//! renders what came back.

pub mod args;
pub mod patch;
pub mod paths;
pub mod report;

use view_model::assistant::Capability;

use crate::provider::ToolSpec;
use crate::tools::{canonical_schema, spec};

/// Whether `name` is one of the Tools that change a Draft file.
pub fn is_edit_tool(name: &str) -> bool {
    matches!(
        name,
        "write_plugin_file"
            | "patch_plugin_file"
            | "delete_plugin_file"
            | "rename_plugin_file"
            | "set_manifest"
    )
}

/// The 22 project Tools Plugin mode offers, in Requirement 1.1's order.
pub fn specs() -> Vec<ToolSpec> {
    vec![
        spec::<args::ListPluginsArgs>(
            "list_plugins",
            "List every plugin with its id, name, origin, load status, views and whether a draft \
             exists. Use it before opening or forking one.",
            Capability::EditDraft,
        ),
        spec::<args::CreatePluginArgs>(
            "create_plugin",
            "Create a plugin from a starter (table, tree, grid, cards or blank), open it as a \
             project and load its draft. The id must be new and match [a-z0-9-].",
            Capability::EditDraft,
        ),
        spec::<args::OpenPluginArgs>(
            "open_plugin",
            "Open an existing Yours or Generated plugin as a project. Its saved files become the \
             draft when no draft exists. Bundled plugins are read-only; fork them.",
            Capability::EditDraft,
        ),
        spec::<args::ForkPluginArgs>(
            "fork_plugin",
            "Copy any plugin, including a bundled one, into a new project with a new id, and open \
             it. Use it to change a Bundled plugin.",
            Capability::EditDraft,
        ),
        spec::<args::ListPluginFilesArgs>(
            "list_plugin_files",
            "List the open draft's files with their sizes in bytes and line counts, sorted by path.",
            Capability::EditDraft,
        ),
        spec::<args::ReadPluginFileArgs>(
            "read_plugin_file",
            "Read lines of one draft file with 1-based line numbers, at most 200 lines per call. \
             Read the relevant part before you patch it.",
            Capability::EditDraft,
        ),
        spec::<args::WritePluginFileArgs>(
            "write_plugin_file",
            "Write one draft file. Prefer patch_plugin_file for an existing file; use this to add \
             a new view or `assets/<name>.svg`, or replace a whole small file. views/ and assets/ \
             are created when needed.",
            Capability::EditDraft,
        ),
        spec::<args::PatchPluginFileArgs>(
            "patch_plugin_file",
            "Replace exact text in one draft file: 1 to 16 {search, replace} edits applied in \
             order. Each search must occur exactly once; a failed edit changes nothing.",
            Capability::EditDraft,
        ),
        spec::<args::DeletePluginFileArgs>(
            "delete_plugin_file",
            "Delete one draft file. plugin.toml and the manifest's entry file cannot be deleted.",
            Capability::EditDraft,
        ),
        spec::<args::RenamePluginFileArgs>(
            "rename_plugin_file",
            "Rename one draft file to a free allowed path, such as views/a.lua to views/b.lua.",
            Capability::EditDraft,
        ),
        spec::<args::SetManifestArgs>(
            "set_manifest",
            "Change the draft manifest's name, version or description, keeping every other key \
             and the comments. Give at least one; id, api_version and entry cannot change here.",
            Capability::EditDraft,
        ),
        spec::<args::GetDiagnosticsArgs>(
            "get_diagnostics",
            "Return the newest load and render diagnostics of the open draft, up to 20, newest \
             first, with severity, file, line, phase and message.",
            Capability::EditDraft,
        ),
        spec::<args::ValidatePluginArgs>(
            "validate_plugin",
            "Check the draft without running it on the visible view: manifest rules, Lua syntax, \
             require names and the view contract. Lists every problem, or ends with ok.",
            Capability::EditDraft,
        ),
        spec::<args::PreviewRenderArgs>(
            "preview_render",
            "Render one view of the draft against the current folder in a throwaway worker and \
             return the matches score, template, columns, groups and first rows.",
            Capability::ReadContents,
        ),
        spec::<args::SampleDataArgs>(
            "sample_data",
            "Show the first n (1 to 20) visible entries of the current folder with their size, \
             kind, dates, item count and the draft's scraped fields. Use it before a scraper.",
            Capability::ReadContents,
        ),
        spec::<args::PeekFileArgs>(
            "peek_file",
            "Read the content of one file the way a scraper would, returned as bounds-limited \
             text or metadata. Use it before writing a scraper for that kind of file.",
            Capability::ReadContents,
        ),
        spec::<args::PeekFolderArgs>(
            "peek_folder",
            "Count one folder's entries by kind and extension, show the first names and the first \
             example of each extension.",
            Capability::ReadListing,
        ),
        spec::<args::TestScraperArgs>(
            "test_scraper",
            "Run the draft's wants and run on up to 10 named entries. Reports each entry's wants \
             answer, validated and dropped fields, diagnostics and run time.",
            Capability::ReadContents,
        ),
        spec::<args::ApiReferenceArgs>(
            "api_reference",
            "Return an API reference topic in about 4 KiB pages. Topics: package, manifest, view, \
             diagnostics, ctx-data, templates, primitives, actions, fs, doc, git, scrape, fmt, \
             budgets, examples. Follow a page's offset note for more; no section syntax.",
            Capability::EditDraft,
        ),
        spec::<args::SavePluginArgs>(
            "save_plugin",
            "Ask the user to save the open draft over the installed plugin. The card lists the \
             target folder and each added, changed and removed file.",
            Capability::WritePlugin,
        ),
        spec::<args::DiscardDraftArgs>(
            "discard_draft",
            "Ask the user to throw away the open draft and close the project. The conversation \
             stays in History.",
            Capability::EditDraft,
        ),
        spec::<args::DeletePluginArgs>(
            "delete_plugin",
            "Ask the user to move a Yours or Generated plugin to the Trash and remove it from \
             Morph. Bundled plugins cannot be deleted.",
            Capability::WritePlugin,
        ),
    ]
}

/// The canonical schema bytes of every Plugin-mode Tool together.
pub fn schema_bytes() -> usize {
    specs().iter().map(|spec| spec.schema.len()).sum()
}

/// The canonical schema bytes of one Tool, for the tests.
pub fn schema_of<T: schemars::JsonSchema>() -> usize {
    canonical_schema::<T>().len()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use regex::Regex;

    use super::paths::{PluginIdArg, PluginPath};

    /// The plugin id shape of plugin.md §5.2, written independently of the
    /// implementation so the test cannot agree with a bug by construction.
    fn id_oracle(text: &str) -> bool {
        let expression = Regex::new(r"^[a-z0-9](?:[a-z0-9-]{0,62}[a-z0-9])?$").expect("pattern");
        expression.is_match(text)
    }

    /// The package-shape oracle of Requirement 3.1.
    fn path_oracle(text: &str) -> bool {
        let expression =
            Regex::new(r"^(?:plugin\.toml|init\.lua|README\.md|views/[a-z0-9-]{1,64}\.lua)$")
                .expect("pattern");
        expression.is_match(text)
    }

    fn structured_id() -> impl Strategy<Value = String> {
        prop_oneof![
            (0..65usize).prop_map(|count| "a".repeat(count)),
            (0..65usize).prop_map(|count| format!("-{}", "b".repeat(count))),
            (0..65usize).prop_map(|count| format!("{}-", "c".repeat(count))),
            "[a-zA-Z0-9_-]{0,70}",
            "[a-z0-9-]{0,70}",
        ]
    }

    fn structured_path() -> impl Strategy<Value = String> {
        prop_oneof![
            Just("plugin.toml".to_owned()),
            Just("init.lua".to_owned()),
            Just("README.md".to_owned()),
            "[a-zA-Z0-9_./\\\\-]{0,80}",
            "[a-z0-9-]{0,64}".prop_map(|name| format!("views/{name}.lua")),
            "[a-z0-9-]{0,64}".prop_map(|name| format!("views/{name}")),
        ]
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 5: Plugin ids, plugin paths and Tool arguments decode only when valid
        #[test]
        fn plugin_ids_decode_exactly_when_the_oracle_accepts_them(text in structured_id()) {
            prop_assert_eq!(PluginIdArg::new(&text).is_ok(), id_oracle(&text), "id {:?}", text);
        }

        // Feature: plugin-mode, Property 5: Plugin ids, plugin paths and Tool arguments decode only when valid
        #[test]
        fn plugin_paths_decode_exactly_when_the_oracle_accepts_them(text in structured_path()) {
            prop_assert_eq!(PluginPath::new(&text).is_ok(), path_oracle(&text), "path {:?}", text);
        }

        // Feature: plugin-mode, Property 5: Plugin ids, plugin paths and Tool arguments decode only when valid
        #[test]
        fn no_arbitrary_string_becomes_a_plugin_id_or_path(text in any::<String>()) {
            prop_assert_eq!(PluginIdArg::new(&text).is_ok(), id_oracle(&text), "id {:?}", text);
            prop_assert_eq!(PluginPath::new(&text).is_ok(), path_oracle(&text), "path {:?}", text);
        }
    }

    #[test]
    fn every_description_is_at_most_three_hundred_characters() {
        for tool in super::specs() {
            assert!(
                tool.description.chars().count() <= 300,
                "{} has {} characters",
                tool.name,
                tool.description.chars().count()
            );
        }
    }

    #[test]
    fn the_plugin_schemas_fit_in_sixteen_kibibytes() {
        let bytes = super::schema_bytes();
        assert!(bytes <= 16 * 1024, "the schemas take {bytes} bytes");
    }

    #[test]
    fn plugin_mode_offers_the_twenty_two_project_tools_and_no_proposal() {
        let names: Vec<String> = crate::tools::tool_specs(view_model::assistant::Mode::Plugin)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        for name in [
            "list_plugins",
            "create_plugin",
            "open_plugin",
            "fork_plugin",
            "list_plugin_files",
            "read_plugin_file",
            "write_plugin_file",
            "patch_plugin_file",
            "delete_plugin_file",
            "rename_plugin_file",
            "set_manifest",
            "get_diagnostics",
            "validate_plugin",
            "preview_render",
            "sample_data",
            "peek_file",
            "peek_folder",
            "test_scraper",
            "api_reference",
            "save_plugin",
            "discard_draft",
            "delete_plugin",
        ] {
            assert!(names.iter().any(|offered| offered == name), "{name}");
        }
        assert!(!names.iter().any(|name| name == "propose_plugin"));
        assert!(!names.iter().any(|name| name == "propose_plan"));
    }

    #[test]
    fn assist_mode_offers_no_project_tool() {
        let names: Vec<String> = crate::tools::tool_specs(view_model::assistant::Mode::Assist)
            .into_iter()
            .map(|tool| tool.name)
            .collect();
        for tool in super::specs() {
            assert!(
                !names.contains(&tool.name),
                "{} leaked into Assist",
                tool.name
            );
        }
    }

    #[test]
    fn each_schema_comes_from_its_argument_type() {
        use super::args::*;
        use crate::tools::canonical_schema;
        let specs = super::specs();
        for (name, schema) in [
            ("list_plugins", canonical_schema::<ListPluginsArgs>()),
            ("create_plugin", canonical_schema::<CreatePluginArgs>()),
            ("open_plugin", canonical_schema::<OpenPluginArgs>()),
            ("fork_plugin", canonical_schema::<ForkPluginArgs>()),
            (
                "list_plugin_files",
                canonical_schema::<ListPluginFilesArgs>(),
            ),
            ("read_plugin_file", canonical_schema::<ReadPluginFileArgs>()),
            (
                "write_plugin_file",
                canonical_schema::<WritePluginFileArgs>(),
            ),
            (
                "patch_plugin_file",
                canonical_schema::<PatchPluginFileArgs>(),
            ),
            (
                "delete_plugin_file",
                canonical_schema::<DeletePluginFileArgs>(),
            ),
            (
                "rename_plugin_file",
                canonical_schema::<RenamePluginFileArgs>(),
            ),
            ("set_manifest", canonical_schema::<SetManifestArgs>()),
            ("get_diagnostics", canonical_schema::<GetDiagnosticsArgs>()),
            ("validate_plugin", canonical_schema::<ValidatePluginArgs>()),
            ("preview_render", canonical_schema::<PreviewRenderArgs>()),
            ("sample_data", canonical_schema::<SampleDataArgs>()),
            ("peek_file", canonical_schema::<PeekFileArgs>()),
            ("peek_folder", canonical_schema::<PeekFolderArgs>()),
            ("test_scraper", canonical_schema::<TestScraperArgs>()),
            ("api_reference", canonical_schema::<ApiReferenceArgs>()),
            ("save_plugin", canonical_schema::<SavePluginArgs>()),
            ("discard_draft", canonical_schema::<DiscardDraftArgs>()),
            ("delete_plugin", canonical_schema::<DeletePluginArgs>()),
        ] {
            let spec = specs
                .iter()
                .find(|spec| spec.name == name)
                .expect("the tool is offered");
            assert_eq!(spec.schema, schema, "{name}");
        }
    }
}
