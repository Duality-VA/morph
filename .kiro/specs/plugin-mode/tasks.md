# Implementation Plan: Plugin mode

## Overview

This plan implements `.kiro/specs/plugin-mode/design.md` (Jira MOR-27, Plugin-mode part) in Rust, in the checkpoint order of the design's "Checkpoint map". Each top-level task is one feature group. Each group ends with a checkpoint at which the Quality_Gates pass, the README claims only what works, and the spec can be paused. A later group is never needed for an earlier group to build or pass its tests.

| Group | Features | Checkpoint | What works when you stop here |
|---|---|---|---|
| 1 | F1 (Req 1–12) plus the F8/F9 slices for F1 | CP1 | In the Plugin-mode chat the model creates, opens or forks a plugin, reads and patches single files, and gets an Edit_Report with Structured_Diagnostics and a Preview_Summary after each edit. Later Turns edit the same Draft. `save_plugin` asks once and installs or replaces the plugin without a restart. Item counts for folders work through a scraper that pages `fs.list` |
| 2 | F2 (Req 13–19) | CP2 | Plugin_Landing with origin badges and Starter_Prompts, project header with `Draft` / `Saved` / `Unsaved changes` and Save, Revert, Close, Project_Events with diffs, the live draft in the view area, reopening a project continues its conversation |
| 3 | F3 (Req 20–27) | CP3 | Column formats, Cell_Rules, Computed_Columns, `sort` and `group_by` on any field, `visible`, `child_count` and `folders = "count"`, `fs.count`, `ui.cards` (icon in the image slot), Summary_Strip, Layout_Props. The default explorer and notes goldens are unchanged |
| 4 | F4 (Req 28–31, 45–46) | CP4 | `doc.read` and `doc.parse_date`; spreadsheet, csv, text, JSON, image metadata, docx, PDF and archive Readers, bounded and panic-safe; `peek_file` uses them; `hash.sha1`, `hash.sha256`, `hash.md5`, `zlib.inflate` and `zlib.inflate_raw` in every phase but Load; the bills demo runs |
| 5 | F5 + F6 (Req 32–36, 47–48) | CP5 | Folder scrapers with `fs.find`, `file` fields, thumbnails through the bounded Thumbnail_Cache in grids, cards and `ui.image`; the games poster wall; the `hidden_entries` Permission with the draft and Save cards, the Grant_Store, and `Grant` / `Revoke` on the landing; the `projects` Starter showing Branch, Commit, Last commit and Dirty for the materialised `projects/` fixture (its `Open in editor` column is plain text until CP6) |
| 6 | F7 (Req 37, 49–50) | CP6 | `action.open_uri` with the allowlist, the tooltip, the confirmation dialog and the refusal notification; `action.open_with` with the `editor` Role, the Role_Resolver (`open_with.editor`, then `$VISUAL` / `$EDITOR` for GUI editors on Linux, then PATH), the one-argument launch without a shell, the Row_Button_Column, its tooltip naming the resolved application and its confirmation dialog; `Open in editor` in the projects view |
| 7 | Rest of F8 + F9 (Req 38–44) | CP7 | Fixture folders complete, Prompt_Checklist (16 prompts) and Demo_Script (13 steps, with the projects segment) documents, README for judges, every documentation write-back including permissions, `hash`, `zlib`, `open_with` and the Row_Button_Column, architecture checks: the submission |

### How to run the two tracks

Every task title carries its track: `[Backend]` or `[UI]`.

- **Backend** covers `engine-core`, `engine-fs-local`, `plugin-host` (runtime, readers, convert, Lua APIs), `ai-host` (tools, gate, instructions), `view-model` DTOs and pure functions, the `app` Shell (state, commands, bridge, IO), fixtures, docs, and property, unit and e2e tests of non-UI logic. In `view-host`, the Backend track also owns the non-widget data code that the Shell calls or that produces display data without Iced widgets: `template/preview.rs`, `template/kind.rs` value and cell resolution, `template/rules.rs`, `template/group_by.rs`, `template/summary.rs::compute`, `display::build`, `sort.rs`, `store.rs`, and new `RenderCtx` / `TemplateConfig` fields. The Edit_Report needs this code before any UI exists.
- **UI** covers `view-host` widgets and drawing (`frame/assistant/*` screens, timeline rows, cards, the summary strip, cell tones and badges, layout-prop mapping, image slots, tooltips, dialogs, the view switcher), the Panel reducers and `PanelMessage` / `PanelEffect` variants, the Iced wiring in `app` that maps Panel messages to the Backend entry points, and UI tests.
- **Order per group:** a Backend agent runs every `[Backend]` task of the group first. The handoff point is the last Backend task of the group: from there the build is green and every DTO and entry point a UI task names in its "Consumes" line exists. A UI agent then runs the `[UI]` tasks of the group. The checkpoint runs after both.
- **Green build without the UI.** When a Backend task adds an enum variant that `view-host` matches exhaustively (`TimelineItem::Project`, `ViewNode::Cards`, `ViewNode::Image`, `TemplateKind::Cards`, `HostAction::OpenWith`, `ColumnSpec.button`), the same task adds the smallest arm that compiles: a plain text line, or the existing grid drawing for cards, marked `// UI: task <n>` with the UI task that replaces it. No Backend task references a widget, message or screen that a UI task has not written yet.
- **All tasks are required.** No task or sub-task is optional, property tests included. Each property test runs at least 100 cases (256 for Properties 4 and 21) and carries the tag comment `// Feature: plugin-mode, Property <n>: <title>` on the line above it.

### Quality gates

Run at every checkpoint, and report the observed result (Requirement 43.7):

```text
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
make test
node tests/windows/windows-test.mjs test
node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings
```

`make test` runs nextest and then `cargo test --doc --workspace` (AGENTS.md). The Windows run tests the pushed `HEAD`, so commit and push first; if the `windows` machine is unreachable, use `./tests/vm/windows/vm.sh test`. `--trash` is not needed unless a task changes the Windows trash files listed in AGENTS.md. Use `make test ARGS="-p <crate>"` as the fast loop inside a task.

## Tasks

- [ ] 1. F1: Model tooling for plugin projects (CP1)

  - [x] 1.1 [Backend] Add the validated `PluginIdArg` and `PluginPath` types in `ai-host`
    - New `crates/ai-host/src/tools/project/paths.rs` and `tools/project/mod.rs` (module skeleton only).
    - `pub struct PluginIdArg(String)` with `#[serde(try_from = "String", into = "String")]`: `[a-z0-9-]`, 1–64 characters, no leading or trailing `-` (plugin.md §5.2).
    - `pub struct PluginPath(String)`: `plugin.toml`, `init.lua`, `README.md` or `views/<name>.lua` with `<name>` in `[a-z0-9-]{1,64}`; any other form, an absolute path, `..` or `\` fails with `Path not allowed in a plugin: <path>`. Move the logic of the private `allowed_path` in `tools/plugin.rs` here; `tools/plugin.rs` calls the new type until task 1.15 removes it.
    - Unit tests for each refusal text.
    - _Requirements: 3.1, 3.2, 2.3_

  - [x] 1.2 [Backend] Add one argument struct per project Tool
    - New `crates/ai-host/src/tools/project/args.rs`: the 22 argument structs of the design's "Argument types and shapes" table, each `Deserialize, Serialize, JsonSchema` with `#[serde(deny_unknown_fields)]`.
    - `create_plugin { id: PluginIdArg, name: String, starter: StarterArg }` with `StarterArg` one of `table`, `tree`, `grid`, `cards`, `blank`; `fork_plugin { source, new_id }`; `read_plugin_file { path, start_line: Option<u32>, end_line: Option<u32> }`; `patch_plugin_file { path, edits: Vec<EditArg> (1..=16), label: Option<String> }`; `set_manifest { name, version, description }` (all optional, at least one present, no `id`, `api_version` or `entry` field); `sample_data { n: Option<u8> }` (1–20, default 5); `test_scraper { paths: Vec<String> }` (1–10); `api_reference { topic: String }`; `delete_plugin { id }`; `{}` for the rest.
    - Every edit Tool takes `label: Option<String>`; a label longer than 60 characters is ignored, not refused.
    - _Requirements: 1.3, 3.11, 6.6, 7.4, 16.2_

  - [x] 1.3 [Backend] Write the property test for ids, paths and argument decoding
    - **Property 5: Plugin ids, plugin paths and Tool arguments decode only when valid** (the `PluginIdArg`, `PluginPath` and argument half; task 2.2 adds `derive_id` and `fork_id`).
    - In `paths.rs` and `args.rs`. The path oracle is an independent regular expression. For every Tool, a valid argument object plus one extra key fails to decode; `set_manifest` never decodes `id`, `api_version` or `entry`.
    - **Validates: Requirements 1.3, 2.3, 3.1, 3.2, 3.11**

  - [x] 1.4 [Backend] Implement the pure patch function and the line diff
    - New `crates/ai-host/src/tools/project/patch.rs`: `pub struct Edit { search, replace }`, `pub enum PatchError { EmptySearch { edit }, NoMatch { edit, near: Vec<(usize, String)> }, Ambiguous { edit, lines: Vec<usize> }, TooManyEdits }`, `pub struct Patched { text, added, removed }`, `pub fn apply(original: &str, edits: &[Edit]) -> Result<Patched, PatchError>`.
    - Follow the 7 steps of the design's "Patch algorithm": LF view with `lf_to_orig`, overlapping occurrence count, longest-common-substring suggestions (minimum score 4, at most 3, ties by lower line), at most 10 line numbers in `Ambiguous`, bytes outside the match copied from the original, inserted text uses the line end of the match's line, all-or-nothing over the edits.
    - `pub fn line_diff(before: &str, after: &str) -> LineDiff` giving `+a −r` counts and a unified diff with 2 lines of context, used by `Patched` and by Project_Events.
    - Error texts: `search must not be empty`, `No match for search in <path>` with `  <line>│ <text>` lines or `no similar line`, `search matches <n> times in <path> (lines <a>, <b>, …); include more context`.
    - _Requirements: 4.1, 4.2, 4.3, 4.4, 4.5, 4.6, 16.3_

  - [x] 1.5 [Backend] Write the property test for successful patches
    - **Property 1: A successful patch replaces exactly the unique match**
    - In `patch.rs`. The generator plants `search` in `t` and also generates texts with a shifted overlapping copy (`aa` in `aaa`); multi-edit lists must equal folding single edits.
    - **Validates: Requirements 4.1, 4.4, 4.6, 4.7**

  - [x] 1.6 [Backend] Write the property test for failed patches
    - **Property 2: A failed patch changes nothing**
    - In `patch.rs`: the error is the first failing edit with its 1-based index, the input is unchanged, `NoMatch` carries at most 3 suggestions in score order, more than 16 edits fails with `TooManyEdits`.
    - **Validates: Requirements 4.2, 4.3, 4.4, 4.6, 4.8**

  - [x] 1.7 [Backend] Write the property test for line-end preservation
    - **Property 3: Patching preserves the bytes outside the match, including line ends**
    - In `patch.rs`, with texts mixing `\n`, `\r\n` and lone `\r`.
    - **Validates: Requirements 4.5**

  - [x] 1.8 [Backend] Add the F1 `view-model` DTOs
    - `crates/view-model/src/assistant.rs`: `Capability::EditDraft`, spelt `edit_draft` in `Capability::id`, never matched by a Grant. `ApprovalCard::options` offers only `Approve` and `Deny` for titles starting with `Save plugin`, `Delete plugin` or `Discard draft` (replacing the `Install plugin` prefix check).
    - New `crates/view-model/src/preview.rs`: `PreviewData { template, score, columns: Vec<PreviewColumn { label, field, format }>, shown, groups: Vec<(String, usize)>, rows: Vec<Vec<String>> (≤ 5), empty_columns: Vec<String>, cut_note: Option<String>, scraped_note: Option<String> }`.
    - New `crates/view-model/src/project.rs` (F1 part): `PluginOrigin { Bundled, Yours, Generated }`, `ProjectStatus { Draft, Saved, UnsavedChanges }` with labels `Draft`, `Saved`, `Unsaved changes`, `PluginLoad`, `Starter { Table, Tree, Grid, Cards, Blank }`, `ProjectEventKind` (13 kinds of Requirement 16.1), `ProjectEvent { kind, text, diff: Option<String>, at_ms }`.
    - Plain data only; `view-model` keeps `thiserror` and `toml` as its only dependencies.
    - _Requirements: 1.6, 2.9, 6.2, 10.1, 16.1, 44.4_

  - [x] 1.9 [Backend] Store Project_Events in the Conversation and the Chat_File
    - `view_model::assistant::TimelineItem` gains `Project(ProjectEvent)`; `Conversation` gains `project: Option<String>`.
    - `crates/ai-host/src/chat_store.rs`: `ChatFileV1` gains the project id and the Project_Event timeline kind, both `#[serde(default)]`; `CHAT_FILE_VERSION` stays 1; events pass through the Redactor before writing. Add a test that a Chat_File written before this change still loads.
    - `crates/view-host/src/frame/assistant/ui.rs`: add the minimal `TimelineItem::Project(event)` arm that draws `event.text` as a plain muted line, marked `// UI: task 1.47`. Fix any other exhaustive match the variant breaks the same way.
    - _Requirements: 16.1, 16.4, 18.1_

  - [x] 1.10 [Backend] Render Edit_Reports, Preview_Summaries and diagnostics as text
    - `crates/ai-host/src/project.rs` (new): `DiagnosticDto { severity, file: Option<String>, line: Option<u32>, phase, message }`, the DTO the Shell fills from `plugin_host::Diagnostic`, so `ai-host` gains no `plugin-host` dependency.
    - New `crates/ai-host/src/tools/project/report.rs`: `pub fn cap_result(text: &str) -> String` (4 KiB at a UTF-8 boundary, ending `… <n> more bytes; ask for a narrower range`); `EditReport { change, outcome, diagnostics, preview: Option<PreviewData>, scraper_note, repeat_note }` with `render(limit)` that keeps the change line and reload outcome, at most 10 diagnostics, and cuts the preview first; Preview_Summary text from `PreviewData` (5 rows, cells cut at 80 characters, `column "<label>" is empty for all <n> shown entries`, the 5,000-entry cut note, `fields: <k> of <n> shown entries scraped so far`); diagnostics as `<severity> <file>:<line> <phase>: <message>`; the `list_plugins` line format; the `test_scraper` text with the note `the scraper returned no fields for <n> of <n> tested entries`.
    - _Requirements: 1.5, 2.1, 5.2, 6.2, 6.3, 6.4, 6.8, 9.2, 31.3_

  - [x] 1.11 [Backend] Write the property test for result size caps
    - **Property 6: Tool results respect their size caps**
    - In `report.rs`, with multi-byte characters at the 4 KiB boundary; covers `cap_result`, `EditReport::render` and the 4 KiB diff cut.
    - **Validates: Requirements 1.5, 9.2, 16.3**

  - [x] 1.12 [Backend] Add the project policy types and the `ToolEnvironment::project` method
    - `crates/ai-host/src/project.rs`: `OpenProject { plugin: PluginIdArg, origin: PluginOriginDto, draft_dir: VfsPath, conversation: ConversationId }`, `ProjectSession { drafts_root, user_plugins, open: Option<OpenProject> }`, `ProjectCall { step, request: ProjectRequest, batch: EditBatch { last: bool } }`, `ProjectRequest` (one variant per Tool with its typed args, plus `SaveSummary`, `DeleteSummary`, `Commit(WriteToken)`, `Discard`), `ProjectOutcome { Result, Opened { result, project }, Closed { result }, NeedsApproval { summary: WriteSummary, token: WriteToken } }`, `WriteSummary` (target folder and added / changed / removed files with sizes, or the folder to Trash), `WriteToken { plugin, draft_hash }`.
    - `crates/ai-host/src/provider.rs`: `ToolEnvironment` gains `async fn project(&self, call: ProjectCall) -> ProjectOutcome` with a default body that returns `No plugin project is open. Call create_plugin, open_plugin or fork_plugin first.`, so the Shell keeps compiling until task 1.36 implements it.
    - _Requirements: 9.4, 10.1, 2.9, 44.2, 44.3_

  - [x] 1.13 [Backend] Add the `EditDraft` gate rules and refuse unknown Tools
    - `crates/ai-host/src/tools/access.rs`: `capability_of` returns `Option<Capability>` and maps the project Tools as in the design's "Capabilities and gate rules" table; the `_ => WritePlugin` fallback is removed.
    - `crates/ai-host/src/permission.rs`: `PermissionGate::decide` refuses `EditDraft` and `WritePlugin` in Assist (`Plugin tools are not available in Assist mode`), returns the Requirement 1.9 text when a project Tool needs an open project and none is open, refuses any target not `is_within(&open.draft_dir)` with `Path not allowed in a plugin: <path>`, allows the rest without a card, and always asks for `WritePlugin`. A name outside the Mode's registry is refused with `Unknown tool <name>`.
    - Targets are built by joining the Draft_Directory with a validated `PluginPath`.
    - _Requirements: 1.6, 1.7, 1.8, 1.9, 11.1, 19.1_

  - [x] 1.14 [Backend] Write the property test for the gate
    - **Property 8: The gate never approves Draft edits outside the Draft, and always asks for Save and delete**
    - In `permission.rs`; targets are generated as joined and raw paths, including `plugin-drafts/x/../y`.
    - **Validates: Requirements 1.6, 1.7, 1.8, 19.1**

  - [x] 1.15 [Backend] Switch Plugin mode from `propose_plugin` to the project Tool registry
    - `crates/ai-host/src/tools/project/mod.rs`: `pub fn specs() -> Vec<ToolSpec>` with the 22 Tools in the order of Requirement 1.1, built with `spec::<T>(name, description, capability)`; tests that each description is ≤ 300 characters, that all Plugin-mode canonical schemas together are ≤ 16 KiB, that `tool_specs(Mode::Plugin)` names neither `propose_plugin` nor `propose_plan`, and that `tool_specs(Mode::Assist)` names no project Tool.
    - `crates/ai-host/src/tools/mod.rs`: `tool_specs(mode)` extends the read Tools with `project::specs()` in Plugin mode.
    - `crates/ai-host/src/gate.rs`: `GatedEnvironment::new` takes `ProjectSession` instead of building `installs` and `last_load`, keeps it in a `Mutex<ProjectSession>`, updates it on `Opened` / `Closed`, sends allowed project calls to `ToolEnvironment::project`, applies `cap_result` to every project result, builds the `Save plugin <id>` and `Delete plugin <id>` Approval_Cards from `NeedsApproval` and sends `Commit(token)` after Approve. The gate counts consecutive failed Edit_Reports with the same first diagnostic and appends the DD-4 sentence on the third; on budget exhaustion it adds up to 5 newest diagnostics to the error card.
    - `api_reference` is answered inside `ai-host` (task 1.17 fills the content); `list_plugins` and the rest go to the Shell.
    - `crates/ai-host/src/agent.rs`: step labels for the new Tools; `EditBatch.last = true` only on the last Edit_Tool call of each model response.
    - Remove `crates/ai-host/src/tools/plugin.rs`, `PluginInstallPermit`, `PluginContext` and `ToolEnvironment::install_plugin`. In `app`, remove `crates/app/src/assistant/plugins.rs`, `write_install` in `assistant/tools.rs`, `AssistantState::pending_install` and `installs`, and the `propose_plugin` e2e tests (`crates/app/tests/e2e/assistant_repair.rs`), which task 1.45 replaces. `AssistantStartTurn` passes `ProjectSession { open: None, .. }` until task 1.35 stores a real one.
    - The workspace builds and `make test` passes after this task.
    - _Requirements: 1.1, 1.2, 1.3, 1.4, 1.5, 2.9, 9.3, 9.4, 9.5, 10.1, 19.1_

  - [x] 1.16 [Backend] Write the property test for step, Turn and repair bounds
    - **Property 7: Step, Turn and repair bounds hold**
    - New `crates/ai-host/tests/plugin_turns.rs` with the Fake_Model and a fake `ToolEnvironment` that counts `last = true` calls as reloads and returns scripted Edit_Report outcomes.
    - **Validates: Requirements 9.3, 9.5**

  - [x] 1.17 [Backend] Replace the Plugin-mode instructions with the workflow, the summary and the API_Reference
    - New `crates/ai-host/instructions/plugin-workflow.md` (Requirement 9.6, 31.1, 31.2, 14.4 wording, the topic list) and `instructions/plugin-summary.md` (one line per Lua function with its phases, the field types, and the limits of Requirement 8.4, each written as `<!-- limit: <key> -->value`).
    - New `crates/ai-host/src/reference/mod.rs` and `instructions/reference/<topic>.md` for the 13 topics of PD-10, compiled with `include_str!`; `pub fn topic(name: &str) -> Option<&'static str>`, `pub fn topics() -> &'static [&'static str]`, `pub fn functions() -> BTreeSet<String>` (from the backtick-quoted `ns.name(` headings), `pub fn limits() -> BTreeMap<String, String>` (from the markers). Topics describe only what CP1 has; the `doc` topic says it arrives later. The `examples` topic holds the CP1 folder item-count scraper (folder-accepting `wants`, `run` paging `fs.list` with the cursor, a `fields.items` column), tagged `example: folder-item-count`.
    - `crates/ai-host/src/instructions.rs`: Plugin mode sends the workflow and the summary instead of `plugin-api.md` and `plugin-sandbox.md`, which are deleted; a test asserts the two texts together are ≤ 8 KiB; the existing tool-name test covers the project Tools.
    - _Requirements: 8.1, 8.2, 8.3, 8.4, 9.6, 31.1, 31.2_

  - [x] 1.18 [Backend] Collect every enforced limit in `plugin_host::limits`
    - New `crates/plugin-host/src/limits.rs` with public constants for each limit the API_Reference states: `fs.list` default 500 and maximum 1,000, `fs.read` 1 MiB, the `fs.*` call time 2 s, the scrape read budget 4 MiB, the plugin.md §9.1 field limits, the Definition budget (5,000 nodes, depth 32, 4 KiB text).
    - `fs_api.rs`, `budget.rs` and the converter read the constants instead of local literals; behaviour is unchanged.
    - _Requirements: 8.4, 8.6_

  - [x] 1.19 [Backend] Record each plugin's `PluginSource`
    - `crates/plugin-host/src/runtime.rs`: `RuntimeConfig` gains `user_root: Option<PathBuf>`; `pub enum PluginSource { Bundled, User, Runtime }` derived at registration from the plugin directory's parent and `user_root`, without a filesystem call; `PluginInfo` gains `source`.
    - `crates/app/src/config.rs` passes the User_Plugin_Directory as `user_root`.
    - Test `plugin_source_is_derived_from_user_root` in `crates/plugin-host/tests/`.
    - _Requirements: 12.8_

  - [x] 1.20 [Backend] Add `replace_plugin`, `remove_plugin` and per-slot worker generations
    - `crates/plugin-host/src/protocol.rs`: every `Response` gains `slot: Slot` with `enum Slot { Saved, Draft }`; sequence and generation counters are keyed by `(PluginId, Slot)`.
    - `crates/plugin-host/src/runtime.rs`: `pub fn replace_plugin(&mut self, plugin: PreparedPlugin) -> Result<Seq, RuntimeError>` (any status, refuses `Bundled` and unknown ids, result through `LocationEvent::PluginAdded`) and `pub fn remove_plugin(&mut self, plugin: &PluginId) -> Result<Vec<LocationEvent>, RuntimeError>` (stops the worker, drops view instances, rescoring with the plugin.md §8 step 3 fallback, refuses `Bundled`). Both use `retire` and `bump_generation`; `add_plugin` and `duplicate_decision` keep their contract.
    - _Requirements: 12.4, 12.5, 12.6_

  - [x] 1.21 [Backend] Add the draft slot to the Plugin_Runtime
    - New `crates/plugin-host/src/draft.rs`: `DraftSlot { meta, worker, status }`; `pub fn load_draft(&mut self, plugin: PreparedPlugin) -> Result<Seq, RuntimeError>` (replaces an earlier draft of the id, no filesystem call, result as `LocationEvent::DraftLoaded`) and `pub fn unload_draft(&mut self, plugin: &PluginId) -> Result<Vec<LocationEvent>, RuntimeError>`.
    - `location.rs` and `view.rs`: while a draft of `p` is loaded, `views()` and `offered_views()` return its views in place of the saved ones, `p.<view>` addresses resolve to the current slot, `ViewInfo` gains `draft: bool`, and draft views are offered with a score of 0 too (PD-12). A draft needs no saved plugin. The draft worker uses the same sandbox, budgets and read-only API, and `live_workers()` and `shutdown_with_deadline` include it.
    - _Requirements: 11.5, 12.1, 12.2, 12.3, 44.9_

  - [x] 1.22 [Backend] Add the Preview_Worker
    - New `crates/plugin-host/src/preview.rs`: `PreviewTicket`, `PreviewJob { Validate { files }, Render { view }, Scrape { entries } }`, `PreviewOutcome { Validated, Rendered { score, node, shown, cut_at, diagnostics }, Scraped { entries: Vec<ScrapeProbe>, diagnostics }, Failed { phase, diagnostics } }`, `pub fn preview(&mut self, plugin: PreparedPlugin, job: PreviewJob) -> Result<PreviewTicket, RuntimeError>`, outcome as `LocationEvent::PreviewDone { ticket, outcome }`.
    - Lifecycle of the design: workers in `previews`, never offered; one at a time with a queue; 10 s wall deadline ending in `Failed` with a `Timeout` diagnostic; join handles moved to `retired`; no write API.
    - `Validate` compiles each file with `set_name("@<path>")` without running it, checks literal `require` names against the Draft's modules, then Loads and checks the plugin.md §6 view contract. `Render` uses the first 5,000 visible entries and cached scraped fields only. `Scrape` runs `wants` and `run` and reports per entry the `wants` result, validated fields, dropped fields with their reason, diagnostics and milliseconds.
    - _Requirements: 5.1, 6.1, 6.4, 6.5, 6.8, 7.4, 12.7_

  - [x] 1.23 [Backend] Add file, line and phase to diagnostics and strip host details
    - `crates/plugin-host/src/diagnostics.rs`: `Diagnostic` gains `file: Option<String>` and `line: Option<u32>`; `pub fn locate(message: &str) -> (Option<String>, Option<u32>, String)` parses a leading `<path>:<line>: ` when `<path>` has the package shape.
    - Tracebacks keep only plugin-chunk frames (no `[C]`, `[string "…"]` or host frames). The runtime replaces the plugin directory prefix with the empty string for saved, draft and preview workers and every other absolute path (Linux or Windows form) with `<path>`.
    - _Requirements: 5.3, 5.4, 5.5_

  - [x] 1.24 [Backend] Write the property test for structured diagnostics
    - **Property 11: Structured diagnostics locate plugin errors and never leak native paths**
    - In `crates/plugin-host/src/diagnostics.rs`.
    - **Validates: Requirements 5.4, 5.5**

  - [x] 1.25 [Backend] Write the runtime capability tests of Requirement 12.9
    - In `crates/plugin-host/tests/`, with the in-memory Vfs and temporary plugin directories, sorting before asserting: `replace_loaded_user_plugin_offers_new_view_without_restart`, `replace_refuses_bundled_plugin`, `remove_plugin_falls_back_when_active_view_disappears`, `draft_shadows_saved_views_and_unload_restores_them`, `draft_views_are_offered_with_zero_score`, `preview_worker_is_joined_by_shutdown_with_deadline`, `preview_render_reports_rendered_node_and_cut_at_5000`, `diagnostic_locates_file_and_line_from_chunk_name`.
    - `scraper_wants_receives_folder_entries` in `crates/plugin-host/tests/scrape.rs`: a scraper whose `wants` accepts folders receives folder entries in `run`.
    - _Requirements: 12.1, 12.2, 12.3, 12.4, 12.5, 12.7, 12.9, 32.1_

  - [x] 1.26 [Backend] Write the property test for late worker responses
    - **Property 29: Late responses from old workers change nothing**
    - New `crates/plugin-host/tests/generations.rs`, injecting stale `Response`s with chosen `(slot, generation)` through the runtime's test hooks across `add_plugin`, `replace_plugin`, `remove_plugin`, `load_draft` and `unload_draft`.
    - **Validates: Requirements 12.6**

  - [x] 1.27 [Backend] Build `PreviewData` from a rendered `ViewNode` in `view-host`
    - New `crates/view-host/src/template/preview.rs` (non-widget code): `pub fn summarize(node: &ViewNode, rows: &[StoreEntry], now_ms: i64) -> PreviewData`, using `display::build` and the current `cell_text` so cells read as the template draws them; columns or tile fields in display order, shown count, group counts, the first 5 rows, empty-column notes.
    - _Requirements: 6.2, 6.3_

  - [x] 1.28 [Backend] Write the property test for the Preview_Summary
    - **Property 10: The Preview_Summary matches the rendered ViewNode** (table, tree and grid now; task 3.20 extends it to cards).
    - In `preview.rs`; the oracle is `display::build` plus the cell function.
    - **Validates: Requirements 6.2, 6.3**

  - [x] 1.29 [Backend] Add the content hash and the manifest editor in the Shell
    - New `crates/app/src/assistant/project/hash.rs`: 64-bit FNV-1a over the files sorted by path, each contributing path, NUL, length and bytes, printed as `fnv1a64:<hex>`.
    - New `crates/app/src/assistant/project/manifest.rs`: `set_manifest(text, name, version, description) -> Result<String, String>` and `rewrite_identity(text, id, name)` with `toml_edit` (direct dependency of `morph`, version checked on crates.io on the day), keeping other keys and comments; the result is validated with `plugin_host` manifest rules and an invalid result is never returned as text to write.
    - _Requirements: 3.9, 3.10, 15.3_

  - [x] 1.30 [Backend] Write the property test for `set_manifest`
    - **Property 31: `set_manifest` keeps everything it does not change**
    - In `manifest.rs`, with arbitrary extra keys and comments.
    - **Validates: Requirements 3.9, 3.10**

  - [x] 1.31 [Backend] Implement the Project_Store
    - New `crates/app/src/assistant/project/store.rs`: `ProjectRecord { version: 1, plugin, origin, forked_from, conversation, saved_hash: Option<String>, starter }` as JSON; read all `plugin-projects/*.json` and write one record with `Vfs::write_file` (`Replace` or `CreateNew`) on the Async_Runtime; a record with another `version` or a parse error is skipped with a warning and its Draft_Directory left on disk.
    - `crates/app/src/config.rs`: `plugin-drafts/` and `plugin-projects/` under the Data_Directory, never passed to `plugin_directories`.
    - _Requirements: 18.1, 18.5, 18.6_

  - [x] 1.32 [Backend] Write the property test for project records
    - **Property 28: Project records round-trip**
    - In `store.rs`.
    - **Validates: Requirements 18.6, 18.7**

  - [x] 1.33 [Backend] Implement confined Draft file IO
    - New `crates/app/src/assistant/project/draft_io.rs`: `DraftRoot { dir }` with `path(&PluginPath) -> Result<VfsPath, ConfinementError>` (join, then `is_within` on normalised components); `ProjectIo` commands `CreateDraft`, `OpenDraft`, `Read`, `Edit` and `Prepare`, all on the Async_Runtime. `Edit` holds a per-project `tokio::sync::Mutex` across read, `patch::apply` and write; writes use `Vfs::write_file` with `Replace` or `CreateNew` and create `views/` when needed; the Draft stays within 32 files and 256 KiB, and a refusal names the limit. `Prepare` runs `prepare_plugin` in `spawn_blocking` and replies `Reply::DraftPrepared { revision, result }`.
    - Delete refuses `plugin.toml` and the entry file with `<path> is required`; rename refuses an existing target with `<to> already exists`.
    - _Requirements: 3.2, 3.5, 3.6, 3.7, 3.8, 11.1, 12.1_

  - [x] 1.34 [Backend] Add the `table`, `tree`, `grid` and `blank` Starters
    - New `crates/app/starters/{table,tree,grid,blank}/` (`plugin.toml`, `init.lua`, `views/<name>.lua`) embedded with `include_str!`; each `matches` returns 50; `table` and `tree` show name, size, kind and modified; `grid` is titled by name; `blank` is a `ui.column` with one `ui.text`. `create_plugin` sets `id` and `name` through `manifest::rewrite_identity`.
    - Test in `crates/app/tests/` that loads each Starter in a Plugin_Host against an in-memory folder: no diagnostic and one offered view.
    - _Requirements: 2.4, 2.5_

  - [x] 1.35 [Backend] Add `ProjectState` and Project_Events to the Shell
    - New `crates/app/src/assistant/project/mod.rs`: `ProjectState { session: ProjectSession, records, status: Option<ProjectStatus>, revision, waiting: Vec<WaitingReport>, previous_view }`, stored as `AppState::assistant.project`; `AssistantStartTurn` passes `project.session.clone()` to `GatedEnvironment::new`; status recomputed from the Draft hash and `saved_hash`.
    - New `crates/app/src/assistant/project/events.rs`: one constructor per kind of Requirement 16.1, the edit text from `label` (≤ 60 characters) or `+a −r lines`, the diff from `patch::line_diff` cut to 4 KiB; events pushed as `TimelineItem::Project` into the open Conversation in order.
    - _Requirements: 3.12, 9.4, 15.3, 16.1, 16.2, 16.3_

  - [x] 1.36 [Backend] Implement the bridge and the inventory and project Tools
    - `crates/app/src/assistant/bridge.rs`: `ShellEnvironment::project` sends `Msg::AssistantProjectCall { turn, call, reply }` and awaits the oneshot, answering `the window closed` or `the Turn ended` on a dropped channel.
    - New `crates/app/src/assistant/project/tools.rs`: `pub fn handle(state: &mut AppState, turn: Option<TurnId>, call: ProjectCall, reply: Reply) -> Vec<Command>` with no IO on the UI_Thread. `ListPlugins` from `Runtime::plugins()`, `views()`, `PluginSource` and the records (`Bundled`, `Generated` when a record exists, else `Yours`). `Create` and `Fork` check the id against the runtime, the records, existing Draft_Directories and `<User_Plugin_Directory>/<id>` and return the reason without changes; `Fork` copies the source package, sets `id` and `<source name> (copy)`, records `forked_from`. `Open` refuses `Bundled` with `<id> is bundled and read-only. Use fork_plugin to edit a copy.`, copies the Saved_Plugin into a Draft only when none exists, and returns `Opened` with the file list and newest diagnostics. Every open path starts a Draft_Reload.
    - `handle` is also callable without a Turn (`turn = None`), so the Panel actions of group 2 can reuse it.
    - _Requirements: 1.9, 2.1, 2.2, 2.3, 2.6, 2.7, 2.8, 44.3_

  - [x] 1.37 [Backend] Implement the Draft file and inspection Tools
    - `project/tools.rs`: `ListFiles` (sorted by path, bytes and lines), `ReadFile` (numbered lines `   1│ …`, at most 200 per call, header `<path> lines a–b of n`), `Write`, `Patch`, `Delete`, `Rename`, `SetManifest` (bump `revision`, queue a `WaitingReport` when `batch.last`, answer `applied; see the report of the last edit` otherwise, record the Project_Event), `Diagnostics` (draft slot, at most 20, newest first, converted to `DiagnosticDto`).
    - `SampleData` from `LocationState` (1–20 entries, name, kind, ext, size, modified, items where known, the Draft_Plugin's scraped fields, values cut at 80 characters); `PeekFolder` with the read-tool lister of `read_tools.rs` (counts by kind and extension, first 20 names, first name per extension); `PeekFile` fallback: kind `text` with the first 2 KiB for UTF-8 without NUL, else `unknown` with the size.
    - Scope, hidden and link rules of ai-panel Requirement 16 apply; content counts against the Turn's content budget; the Privacy_Log records `peek_file`, `test_scraper`, and `preview_render` / `sample_data` results that carry scraped fields.
    - _Requirements: 3.3, 3.4, 3.5, 3.7, 3.8, 3.9, 3.12, 5.3, 6.6, 6.7, 7.1, 7.2, 7.3, 7.5_

  - [x] 1.38 [Backend] Implement the Draft_Reload debounce and the Edit_Report assembly
    - New `crates/app/src/assistant/project/reload.rs` with an injected clock: at most one reload start per 250 ms; requests in the window fold into one timer; the reload prepares the Draft as it is on disk. `DraftPrepared` leads to `Runtime::load_draft`; a `prepare_plugin` error is a failed reload. `DraftLoaded` completes every `WaitingReport` up to its revision, starts `PreviewJob::Render` of the draft view on screen or the first view, and on `PreviewDone` builds `PreviewData` with `view_host::template::preview::summarize` and replies with the rendered `EditReport`. Each report adds the `Reloaded: <n> errors` event and recomputes the status.
    - `Validate`, `Preview` and `Scrape` requests prepare the Draft and run the matching `PreviewJob`; the `Scrape` reply uses the 31.3 note.
    - When a Turn ends for any reason the Draft and the Draft_Plugin stay as they are.
    - _Requirements: 5.1, 5.2, 6.1, 7.4, 9.1, 9.2, 9.3, 9.7, 17.5, 31.3_

  - [x] 1.39 [Backend] Write the property test for the reload debounce
    - **Property 30: The reload debounce serves the newest Draft at most once per window**
    - In `reload.rs`, with the fake clock.
    - **Validates: Requirements 17.5**

  - [x] 1.40 [Backend] Implement Save with one approval
    - New `crates/app/src/assistant/project/save.rs`: `SaveSummary` reads and hashes the Draft and the Saved_Plugin, runs `PreviewJob::Validate`, returns the errors without a card when there are any, else `NeedsApproval { summary, token }`. `SaveTarget::approved(user_plugins, token)` refuses a target inside a Bundled_Directory or the Repository's `plugins/`; `path(&PluginPath)` checks `is_within`.
    - `Commit(token)` refuses a changed hash with `The draft changed after the card was shown; save again`, creates `<id>/` and `views/` with `Vfs::create_dir`, moves removed files to the Trash first (stopping with `This location has no Trash` on `Unsupported`), writes views and modules, then `plugin.toml` and the entry file last, prepares the plugin, calls `replace_plugin` (or `add_plugin` on the first Save), and calls `unload_draft` only after a successful `PluginAdded`. On success: `saved_hash`, status `Saved`, event `Saved`, result `Saved <id> to <folder>: … Loaded: views …`. A failed write stops with `Could not save <file>: <reason>` and leaves the Draft, the runtime and the status unchanged; a load failure does not record `saved_hash`.
    - `save_from_button(state)` builds the same summary and card outside a Turn, for task 2.5.
    - _Requirements: 10.1, 10.2, 10.3, 10.4, 10.5, 10.6, 11.2, 11.3_

  - [x] 1.41 [Backend] Implement Revert, discard and `delete_plugin`
    - `save.rs`: Revert copies the Saved_Plugin over the Draft, removes Draft-only files inside the Draft_Directory, runs a Draft_Reload and adds `Reverted to the saved version`; refused when `saved_hash` is `None`.
    - Discard (model `discard_draft` or Panel): asks through the existing approval card dock with the title `Discard draft <id>` (`Approve` / `Deny`), then `unload_draft`, removes the Draft_Directory with `OperationKind::DeletePermanently` through `Vfs::start`, keeps the record without its draft and the Conversation, and returns `Closed`. Not offered for a project that was saved once (DD-5).
    - `DeleteSummary` / `Commit` for `delete_plugin`: refuses `Bundled` with `Bundled plugins cannot be deleted`; after Approve, starts `OperationKind::Trash` on `<User_Plugin_Directory>/<id>/`, maps `Unsupported` to `This location has no Trash` with nothing changed, and only then calls `remove_plugin`; the Draft and Conversation stay.
    - _Requirements: 2.9, 2.10, 2.11, 2.12, 10.7, 10.8, 10.9_

  - [x] 1.42 [Backend] Write the property test for the draft lifecycle
    - **Property 12: The draft lifecycle takes only the designed transitions**
    - Add the pure `view_model::project::Controls::of(status, ever_saved, turn_running) -> Controls { save, revert, close, discard }` that the header of task 2.11 uses.
    - In `crates/app/src/assistant/project/mod.rs`: a proptest state-machine test over lifecycle event sequences against a transition-table reference; also checks that the FNV-1a hash changes when any path or byte changes.
    - **Validates: Requirements 10.5, 10.6, 10.7, 10.8, 15.3, 15.4, 15.6**

  - [x] 1.43 [Backend] Write the property test for write confinement
    - **Property 4: Draft and Save writes stay confined**
    - New `crates/app/tests/e2e/prop_project_confinement.rs`: Recording_Vfs over the in-memory Vfs, Fake_Model-driven sequences of 1 to 40 project calls with `..`, absolute paths, backslashes, Unicode look-alikes, other and Bundled ids, interleaved approved and denied cards; 256 cases.
    - **Validates: Requirements 3.2, 3.6, 10.9, 11.1, 11.2, 11.3, 11.4**

  - [x] 1.44 [Backend] Write the API_Reference sync tests
    - **Property 9: The API_Reference matches the host (exhaustive)**
    - New `crates/app/tests/e2e/api_reference_sync.rs`: enumerate the Lua tables `fs`, `ui`, `action`, `fmt`, `log`, `doc` (absent until group 4) and `host` at run time and compare both ways with `ai_host::reference::functions()`; compare every limit marker with `plugin_host::limits`; load and render every tagged `examples` block against an in-memory listing and fail on any diagnostic.
    - **Validates: Requirements 8.4, 8.5, 8.6, 8.7, 43.6**

  - [x] 1.45 [Backend] Write the CP1 end-to-end scenarios
    - `crates/app/tests/e2e/`: `plugin_project_add_column_count_save` in its CP1 form (design "The Fake_Model E2E scenario per checkpoint"): Turn 1 `create_plugin` (`table`) and a patch adding `Kind`; Turn 2 in a new Message writes the folder-counting scraper and patches an `Items` column on `fields.items`, no `Duplicate` error, item counts for the folders of `tests/fixtures/demo/mixed/`; Turn 3 `save_plugin` approved, `items-view.table` in `Runtime::offered_views`, status `Saved`, no Vfs call on the Update_Function's thread.
    - The repair test: a patch introduces `')' expected near 'end'`, the next scripted patch uses the diagnostic's file and line, the report says `reloaded: 0 errors`.
    - A denied Save writes nothing; `delete_plugin` without a Trash leaves the plugin loaded; a fork of `default-explorer` leaves `plugins/` untouched; `open_plugin` of a Bundled id is refused.
    - _Requirements: 2.7, 2.11, 9.1, 9.4, 10.3, 10.4, 11.3, 43.2, 43.3_

  - [x] 1.46 [Backend] Write the CP1 documentation
    - `docs/specs/plugin.md` §6, §8, §13: the Draft_Plugin and its slot, shadowing and the offer-whatever-the-score rule, `replace_plugin`, `remove_plugin`, the Preview_Worker and its 10 s deadline, `PluginSource`; §9.1: `wants` receives folder entries; §19: Properties 11 and 29.
    - `docs/specs/integration.md` §15: the Plugin_Project flow, the Draft_Directory, the Project_Store and its record, the ToolEnvironment bridge.
    - `README.md` assistant section (separate from "Project status"): only the CP1 claims of the design's "README at CP1" row, the Linux and Windows locations of drafts, records and saved plugins.
    - _Requirements: 41.1, 41.4, 42.2, 42.4_

  - [x] 1.47 [UI] Draw Project_Event rows with their diff in the Chat timeline
    - Consumes: `view_model::project::ProjectEvent` and `TimelineItem::Project` (1.8, 1.9), events pushed by the Shell (1.35).
    - New `crates/view-host/src/frame/assistant/project.rs` (event row part): one short line per event outside the Step_Summary; pressing a file-edit row expands its diff as a read-only monospace block. Replace the placeholder arm of task 1.9 in `ui.rs`.
    - `crates/view-host/src/frame/assistant/message.rs`: `PanelMessage::Project(ProjectMessage)` with `ProjectMessage::EventPressed(usize)` (group 2 adds the other variants); `reduce.rs` toggles the expanded row.
    - Message-driven test in `crates/view-host/tests/`: an edit event expands and collapses; events stay visible while the Step_Summary is collapsed.
    - _Requirements: 16.1, 16.3, 16.5_

  - [x] 1.48 [UI] Update the Plugin-mode Chat copy and the project cards
    - Consumes: the `Save plugin`, `Delete plugin` and `Discard draft` Approval_Cards built by the gate and the Shell (1.15, 1.40, 1.41), `ApprovalCard::options` (1.8), the budget error card body with diagnostics (1.15).
    - `crates/view-host/src/frame/assistant/ui.rs`: the Plugin-mode empty-state text says the assistant edits a draft and asks before saving; remove the install-only repair control that no longer has a source (`repair_offer`).
    - `crates/view-host/src/frame/assistant/cards.rs`: Save cards list the target folder and each added, changed and removed file with its size through `plan_row`; Delete cards name the folder; both offer only `Approve` and `Deny`. Replace the `an_install_offers_two_answers…` test with Save and Delete cases.
    - _Requirements: 2.9, 9.5, 10.1_

  - [x] 1.49 Checkpoint CP1: model tooling for plugin projects
    - Exit test (design, CP1): the CP1 form of `plugin_project_add_column_count_save`, the repair test of 43.3, Properties 1–12 and 28–31 as written in this group, the `plugin-host` replace test of 12.9, and the API_Reference sync tests for the CP1 namespaces.
    - Run the quality gates: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `make test`, then `node tests/windows/windows-test.mjs test` and `node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings` after pushing. Report the observed results.
    - Check that the README claims only what works at CP1.
    - This is a valid place to pause the spec. Ensure all tests pass, ask the user if questions arise.

- [ ] 2. F2: Plugin mode as a project workspace (CP2)

  - [x] 2.1 [Backend] Add the landing and header DTOs and the id helpers to `view-model`
    - `crates/view-model/src/project.rs`: `PluginRow { id, name, origin, load, view_titles, has_draft }`, `ProjectHeader { id, name, status, errors, ever_saved }`, `pub const STARTER_PROMPTS: [&str; 6]` in the order of Requirement 14.1, `pub fn derive_id(name: &str, taken: &BTreeSet<String>) -> String` (lowercase, runs outside `[a-z0-9]` become one `-`, trimmed, cut to 64, `-<n>` with the smallest free n ≥ 2 within 64 characters, `plugin` for an empty base), `pub fn fork_id(source: &str, taken: &BTreeSet<String>) -> String` (`<source>-copy` or the first free `<source>-copy-<n>`).
    - Unit tests for the exact Requirement 13.5 and 13.6 examples.
    - _Requirements: 13.3, 13.5, 13.6, 14.1, 14.3, 15.2_

  - [x] 2.2 [Backend] Extend the id property test to the derived ids
    - **Property 5: Plugin ids, plugin paths and Tool arguments decode only when valid** (the `derive_id` / `fork_id` half).
    - In `crates/view-model/src/project.rs`: both functions always return an id that passes the `PluginIdArg` grammar (checked with an independent regular expression) and is not in `taken`.
    - **Validates: Requirements 13.5, 13.6**

  - [x] 2.3 [Backend] Give each Turn the open project's context
    - `crates/ai-host/src/agent.rs`: `TurnContext` gains `project: Option<ProjectContext { plugin, origin, status, files: Vec<(String, u64)>, diagnostics: Vec<DiagnosticDto> (≤ 5) }>`.
    - `crates/ai-host/src/instructions.rs`: `context_section` renders it as a short `Open plugin project` block; test the block text.
    - `instructions/plugin-workflow.md`: check that the Requirement 14.4 rule (say what was found, build the view anyway, invent no fields) is present and stays within the 8 KiB test.
    - _Requirements: 14.4, 18.3_

  - [x] 2.4 [Backend] Build the landing rows and the project header in the Shell
    - `crates/app/src/assistant/project/mod.rs`: `pub fn landing_rows(state: &AppState) -> Vec<PluginRow>` from `Runtime::plugins()`, `views()`, `PluginSource`, the records and the Draft_Directories found at start, sorted by name then id, `Failed` plugins included; `pub fn project_header(state: &AppState) -> Option<ProjectHeader>` with the status and the draft slot's error count.
    - `AppState` keeps both in a `ProjectView { rows, header, revision }` rebuilt on every `PluginAdded`, `DraftLoaded`, Save, Revert, Discard and delete; unit tests for origin badges and sorting.
    - _Requirements: 13.3, 13.7, 15.2, 15.3, 15.7_

  - [x] 2.5 [Backend] Add the Shell entry points for Panel project actions and the live draft rules
    - `project/mod.rs`: `open_from_panel(id)`, `fork_from_panel(source, new_id)`, `create_from_panel(name, starter)` (id from `derive_id`), `save_from_button` (task 1.40), `revert_from_panel`, `discard_from_panel`, `close_project`, each going through `project::tools::handle` with `turn = None` and returning `Vec<Command>` plus a `ProjectUiOutcome { Opened(ProjectHeader), Closed, Refused(String) }` for the Panel.
    - Live draft: on the first `DraftLoaded` of a project save the active view in `previous_view` and `choose_view` the draft's first view; after later reloads keep the address when the draft still has that view id, else choose its first view; the address text never changes, so host-held template state survives.
    - `close_project` unloads the draft slot, keeps the Draft on disk, restores `previous_view` when still offered (else the plugin.md §8 fallback). Switching the Mode from Plugin to Assist calls `close_project`; an Assist Turn always gets `ProjectSession { open: None, .. }`.
    - _Requirements: 13.4, 13.5, 13.6, 15.5, 17.1, 17.2, 17.6, 17.7, 19.1, 19.2_

  - [x] 2.6 [Backend] Keep one conversation per project and reopen it
    - `project/mod.rs` and `store.rs`: when a Plugin-mode Conversation's first `create_plugin` (or `fork_plugin`) succeeds, record that Conversation as the Project_Conversation and set `Conversation::project`; opening a project loads its Conversation through the existing History open path and continues it; the Shell refreshes `ProjectContext` before every Turn.
    - At start, read the Project_Store on the Async_Runtime; a record whose Draft_Directory and Saved_Plugin are both missing is listed in History only; History rows carry the plugin id, and opening one opens its project (`history_open_project(conversation)`).
    - _Requirements: 14.2, 18.1, 18.2, 18.3, 18.4, 18.5, 18.6_

  - [x] 2.7 [Backend] Write the CP2 end-to-end scenarios
    - `crates/app/tests/e2e/`: close and reopen a project in a new session and continue its Conversation with its saved Messages, Steps and Project_Events; the draft becomes the active view on open, keeps the same view address across a Draft_Reload, stays offered after navigating to another folder, and a failing reload keeps the project open with the diagnostics; switching to Assist closes the project and restores the previous view; a record with a bad version is skipped and its Draft_Directory kept.
    - _Requirements: 15.5, 17.1, 17.2, 17.4, 17.6, 18.2, 18.6, 19.2_

  - [x] 2.8 [Backend] Write the CP2 documentation
    - `docs/specs/view.md` §4.8: the Plugin_Landing and the Project_Screen; `docs/specs/plugin.md` §19: Property 12 and the Property 5 extension.
    - `README.md` assistant section: add the landing screen, the project header, the live draft and reopening, and the Starter_Prompts.
    - _Requirements: 41.3, 42.2, 42.3_

  - [x] 2.9 [UI] Add the landing and project Panel screens, messages and reducers
    - Consumes: `PluginRow`, `ProjectHeader`, `Starter`, `STARTER_PROMPTS`, `derive_id`, `fork_id`, `Controls::of` (1.42, 2.1).
    - `crates/view-host/src/frame/assistant/state.rs`: `PanelScreen::PluginLanding` and `PanelScreen::Project`; `PanelState` gains `landing: LandingState { rows, dialog: Option<LandingDialog> }` with `LandingDialog::{NewPlugin { name, starter }, Fork { source, new_id }}` and `project: Option<ProjectHeader>`.
    - `message.rs`: `ProjectMessage` gains `NewPlugin, NewNameEdited, StarterChosen, ConfirmNew, StarterPrompt(usize), Open, Fork, ForkIdEdited, ConfirmFork, CancelDialog, Save, Revert, ConfirmRevert, Close, Discard, ConfirmDiscard, ShowDiagnostics`; Shell-to-Panel messages `PluginRowsChanged(Vec<PluginRow>)`, `ProjectChanged(Option<ProjectHeader>)`, `ProjectOpened(ProjectHeader)`, `ProjectRefused(String)`; matching `PanelEffect` variants.
    - `reduce.rs` and `screens.rs`: the transitions of the design's Panel state diagram; Save, Revert, Close project and the Mode switch disabled while a Turn runs; the fork dialog prefilled with `fork_id`.
    - Message-driven tests without a window in `crates/view-host/tests/` for every landing and project transition.
    - _Requirements: 13.1, 13.4, 13.5, 13.6, 14.2, 15.1, 15.4, 15.6, 19.2, 19.3, 43.5_

  - [x] 2.10 [UI] Draw the Plugin_Landing
    - Consumes: the state and messages of 2.9, `PluginRow` (2.1).
    - New `crates/view-host/src/frame/assistant/landing.rs`: from top to bottom the `New plugin` button, the six Starter_Prompts as buttons, and the plugin list; each row shows name, id (muted), origin badge, view titles, a `Draft` mark, `Failed` when the load failed, and `Open` (`Yours`, `Generated`, also when `Failed`) or `Fork to edit` (`Bundled`); the New and Fork dialogs.
    - A Starter_Prompt without an Active_Connection shows the ai-panel Empty_State.
    - _Requirements: 13.2, 13.3, 13.7, 13.8, 14.1_

  - [x] 2.11 [UI] Draw the project header and its controls
    - Consumes: `ProjectHeader`, `Controls::of` (1.42, 2.1), the diagnostics of the draft slot, the screen state of 2.9.
    - `crates/view-host/src/frame/assistant/project.rs` (header part): `<name> · <status>` above the Chat timeline and composer, `Save`, `Revert`, `Close project`, and `<n> errors` that lists the Structured_Diagnostics when pressed; enablement from `Controls::of`; Revert and Discard confirmed through the existing confirm card of `screens.rs`.
    - _Requirements: 10.7, 15.1, 15.2, 15.4, 15.6, 15.7_

  - [x] 2.12 [UI] Show the draft mark and the draft failure state in the view area
    - Consumes: `ViewInfo::draft` (1.21) and the Structured_Diagnostics of a failed Draft_Reload (1.38).
    - `crates/view-host/src/view_area/`: the view-switcher item DTO gains `draft: bool` and shows `Draft` after the title; a failed draft reload shows the view.md §5.2 failure state with the diagnostics. The `app` mapping from `ViewInfo` fills the flag.
    - _Requirements: 17.3, 17.4_

  - [x] 2.13 [UI] Wire the Panel project messages to the Shell
    - Consumes: the entry points of 2.4, 2.5 and 2.6, the messages and effects of 2.9.
    - `crates/app/src/assistant/update.rs`: map each project `PanelEffect` to `open_from_panel`, `fork_from_panel`, `create_from_panel`, `save_from_button`, `revert_from_panel`, `discard_from_panel` or `close_project`; send `PluginRowsChanged` and `ProjectChanged` when `ProjectView.revision` changes; a Starter_Prompt starts a new Plugin-mode Conversation with the prompt as its first Message; History rows with a project open the Project_Screen; Mode switch to Plugin shows the landing.
    - E2E test through the Update_Function: New plugin, Open, Fork to edit, Save button with an approved card, Revert, Close project, and a Starter_Prompt that becomes a project when the scripted model calls `create_plugin`.
    - _Requirements: 13.4, 13.5, 13.6, 14.2, 15.5, 18.4, 19.2_

  - [x] 2.14 Checkpoint CP2: Plugin mode as a project workspace
    - Exit test (design, CP2): the `view-host` message-driven tests of 43.5 for the landing and project transitions, the project record round-trip property (Property 28, task 1.32), and the close-and-reopen E2E scenario of task 2.7.
    - Run the quality gates: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `make test`, then `node tests/windows/windows-test.mjs test` and `node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings` after pushing. Report the observed results.
    - Check that the README claims only what works at CP2.
    - This is a valid place to pause the spec. Ensure all tests pass, ask the user if questions arise.

- [ ] 3. F3: View API upgrades (CP3)

  - [x] 3.1 [Backend] Add `CellValue`, `ChildCount` and the new field references
    - `crates/view-model/src/value.rs`: `pub enum CellValue<'a> { Text, Number, Bool, Time, List, Bytes, Count(ChildCount) }` with `as_number()`; `pub struct ChildCount { n: u32, cut: bool }`.
    - `crates/view-model/src/field.rs`: `FieldRef::ChildCount` (`child_count`) and `FieldRef::Computed(FieldName)` (`computed.<key>`) in `FromStr` and `Display`; extend the existing round-trip property in `field.rs` with both variants. A scraped `fields.child_count` keeps its meaning.
    - _Requirements: 22.1, 23.1_

  - [x] 3.2 [Backend] Implement the column formats
    - `crates/view-model/src/template.rs`: `pub enum ColumnFormat { Text, Size, Count, Date, Relative, Number { decimals: u8 }, Money { currency: Option<Currency> }, Percent }` and `pub struct Currency([u8; 3])` with `new` and `as_str`.
    - `crates/view-model/src/format.rs`: `number(value, decimals) -> Option<String>`, `money(value, currency) -> Option<String>`, `percent(value) -> Option<String>` (round half away from zero through `u128`, never `-0`, `None` at |x| ≥ 1e15), `parse_grouped(text) -> Option<f64>`, `apply(format, value, at: FormatTime) -> Formatted { Text, Misfit }` with the accept table of the design, `FormatTime { zone, now_ms }`.
    - _Requirements: 20.1, 20.3, 20.4, 20.5_

  - [x] 3.3 [Backend] Write the property test for numeric formats
    - **Property 13: Numeric formats round-trip through `parse_grouped`**
    - In `crates/view-model/src/format.rs`.
    - **Validates: Requirements 20.3, 20.4, 20.7**

  - [x] 3.4 [Backend] Implement Cell_Rules and the first-match evaluator
    - New `crates/view-model/src/rules.rs`: `CellRule { test, effect }`, `RuleTest { field: Option<FieldRef>, condition }`, `Condition { Equals, OneOf, Lt, Lte, Gt, Gte, BeforeNow, AfterNow, Empty, Contains }`, `Literal`, `Num` (finite, `-0.0` stored as `0.0`, compared by bits), `RuleEffect { tone, badge, text }`, `pub fn holds(condition, value: Option<&CellValue>, now_ms) -> bool` with the semantics table of the design (a type misfit never matches; missing matches only `empty = true`), `pub fn first_match(rules, value_of, now_ms) -> Option<usize>`.
    - _Requirements: 21.1, 21.2, 21.3_

  - [x] 3.5 [Backend] Add the F3 spec types and keep every existing Definition unchanged
    - `crates/view-model/src/template.rs`: `ColumnSpec` gains `format`, `rules`, `visible`, `folders: FolderCell { Default, Count }`, `computed: Option<ComputedSpec { from, default }>`, plus `ColumnSpec::of(field, width, align)`; `CardsSpec`, `CardField`, `CardBadge`, `CardImage { Entry, Field }`; `SummaryItem`, `Aggregate`, `SummaryValue`; `GroupBy { field, bucket: Option<Bucket> }`, `Bucket { Month, Year, FirstLetter }`. `TableSpec` and `GridSpec` gain `group_by` and `summary`.
    - New `crates/view-model/src/layout.rs`: `Length { Fill, Shrink, Portion(NonZeroU8) }`, `MaxWidth { Sm, Md, Lg, Xl }` with `px()`, `CornerRadius { None, Sm, Md }`, `Sizing { width, height }`. `crates/view-model/src/node.rs`: `ViewNode::Cards(CardsSpec)`; `Layout` and `Container` gain `size`, `align_x`, `align_y`, `max_width` (`Container` also `radius`); `Scrollable`, `Text` and `Button` gain `size`.
    - Switch the struct literals in tests and `TableSpec::default_columns` to `ColumnSpec::of` and defaulted constructors.
    - `view-host`: add `TemplateKind::Cards` and map `ViewNode::Cards` in `template/mod.rs`; every widget-side match draws cards with the existing grid tile, marked `// UI: task 3.27`. The shipped goldens still compare byte-equal.
    - _Requirements: 21.4, 22.2, 22.4, 23.5, 24.1, 25.1, 26.1, 26.2, 26.3, 26.4, 27.1_

  - [x] 3.6 [Backend] Implement host-built grouping
    - `crates/view-model/src/group.rs`: `GroupKey { Text, Number, Bool, Time }`, `pub fn bucket(displayed, key_of, title_of) -> (Vec<ResolvedGroup>, bool)` with ascending key order (text by `natural::cmp`), members in Display_Order, a trailing `Other` group, and `MAX_GROUPS = 200` with later keys joining `Other`.
    - _Requirements: 22.2_

  - [x] 3.7 [Backend] Write the property test for grouping
    - **Property 16: Grouping places every entry in exactly one group, within the cap**
    - In `crates/view-model/src/group.rs`.
    - **Validates: Requirements 22.2**

  - [x] 3.8 [Backend] Convert column formats, rules, computed columns, `visible` and `folders`
    - New `crates/plugin-host/src/convert/template_props.rs`: `format`, `rules`, `rule_test`, `computed`, `check_computed_refs` with the signatures of the design's "Signatures: converter and renderers"; they return `Err(Rejection)` only for a Lua read error or a budget breach.
    - `convert/elements.rs` `columns` reads `format`, `decimals`, `currency`, `rules`, `visible`, `folders`, `from`, `key`, `default`; `WarningReason` gains `InvalidToken`, `RuleDropped`, `TooMany`, `GroupsWin`, `UnknownComputed`, `Ignored`; every fault of the design's validation table warns and keeps the rest of the Definition; a `sort.by` of an unknown `computed.<key>` warns and leaves the sort unset; old properties keep their rejection.
    - `ElementType::properties` lists the new keys so unknown and misspelt keys still warn.
    - _Requirements: 20.1, 20.5, 21.1, 21.2, 21.4, 21.7, 22.1, 22.4, 23.5, 26.5, 27.1_

  - [x] 3.9 [Backend] Convert `group_by`, `summary` and `ui.cards`
    - `template_props.rs`: `group_by` and `summary`. `elements.rs`: `cards_spec` for `ui.cards { title, subtitle, fields (≤ 6), image, badge, tile, sort, group_by, groups, summary, folders_first }`; `badge` as a string or `{ field, rules }`; computed references in card fields dropped with `UnknownComputed`; `groups` plus `group_by` keeps `groups` with `GroupsWin`; `group_by` on `ui.tree` warns as unknown; more than 6 summary items warn with `TooMany`.
    - `ui_api.rs`: `ELEMENT_TYPES` gains `cards`; `ElementType::is_template` includes it.
    - Each rule, literal list, card field, summary item and `group_by` counts as one node, and each rule text, label and literal against the 4 KiB string limit. `print.rs` `canonical_json` prints each new field only when it differs from its default.
    - _Requirements: 22.2, 22.3, 24.1, 24.2, 24.3, 24.4, 25.1, 25.2, 27.2, 27.3_

  - [x] 3.10 [Backend] Convert the Layout_Props
    - `template_props.rs`: `sizing`, `align_axis`, `max_width`, `radius`; `elements.rs` reads them on `column`, `row`, `container`, `scrollable`, `text` and `button`. `align_x` on a column or `align_y` on a row wins over `align` on that axis, and `align` warns with `Ignored`. Every value outside its token set warns with `InvalidToken` and is ignored; no new key takes a colour, pixel count or font.
    - _Requirements: 26.1, 26.2, 26.3, 26.4, 26.5_

  - [x] 3.11 [Backend] Extend the converter totality property and keep the goldens
    - **Property 20: The converter is total and old Definitions convert unchanged**
    - In `crates/plugin-host/src/convert/tests.rs`: extend the existing totality property with generators for `cards`, `format`, `rules`, `from`, `group_by`, `summary`, `visible`, `folders` and every layout prop (well-formed, malformed and wrong-typed), asserting no panic, warn-and-drop for new properties, and node counting. The golden half is the existing shipped goldens run without `MORPH_UPDATE_GOLDEN`.
    - **Validates: Requirements 21.7, 26.5, 27.2, 27.3, 27.4**

  - [x] 3.12 [Backend] Add `fmt.number`, `fmt.money`, `fmt.percent` and `fs.count`
    - `crates/plugin-host/src/fmt_api.rs`: the three functions over `view_model::format`, `nil` where the formatter returns `None`, Lua argument errors like `fmt.size`.
    - `crates/plugin-host/src/fs_api.rs`: `fs.count(dir_id, { max })` returning `{ count, cut }` in `update` and `scrape.run` only, the `fs.list` id checks (`OutOfScope` for a link, `NotDirectory` for a file), `max` 1–10,000 with `limits::FS_COUNT_MAX` as default, paging with the session's hidden rule, no Session_Ids issued, `Timeout` with no partial count when the `fs` budget ends.
    - _Requirements: 23.6_

  - [x] 3.13 [Backend] Resolve values and cells in the `view-host` template data code
    - `crates/view-host/src/template/mod.rs`: `RenderCtx` and `TemplateConfig` gain `now_ms` and `scraping`. `template/store.rs`: `StoreEntry` gains `child_count: Option<ChildCount>`.
    - `template/kind.rs`: `pub fn value_of(entry, field) -> Option<CellValue>` and `pub fn cell(entry, column, at) -> Cell { content, tone, badge, misfit }` with the default-format table (no format reproduces today's `cell_text`; `folders = "count"` shows `1 item` / `<n> items` / `10,000+ items` for folders). Keep the old `cell_text` as a test-only oracle.
    - `template/sort.rs`: `has_value` and `value_cmp` arms for `ChildCount` and `Computed`; the `folders = "count"` size column sorts by `(kind partition, value)`. `state.rs` `keep` resets the user's sort when its field no longer resolves. `TemplateSpec::reads_child_count()` and `TemplateState::visible_entry_ids()`.
    - _Requirements: 20.2, 20.6, 22.1, 23.1, 23.5, 23.7_

  - [x] 3.14 [Backend] Write the property test for default formats
    - **Property 14: Default formats reproduce today's cell text**
    - In `crates/view-host/src/template/kind.rs`, against the test-only `cell_text` oracle.
    - **Validates: Requirements 20.2, 20.6, 27.2**

  - [x] 3.15 [Backend] Evaluate rules, computed columns and `group_by` in `display::build`
    - New `crates/view-host/src/template/rules.rs`: `apply(rules, entry, own, now_ms) -> Option<&RuleEffect>` and `computed_key(spec, rules, entry, now_ms) -> (usize, Option<CellValue>)`.
    - New `template/group_by.rs`: `groups(store, sorted, by, columns, at) -> (Vec<ResolvedGroup>, Vec<RenderNote>)` with the key and title table of the design; a bucket that does not fit the type puts every entry in `Other` with one `Substitution` note.
    - `template/display.rs`: hidden columns leave `DisplayOrder::columns`; computed sort keys are computed once before sorting; `DisplayOrder` gains `computed: HashMap<SessionId, Vec<usize>>`; host groups feed `Row::Group`; a changed `group_by` or new store revision rebuilds without a listing or a `render`.
    - _Requirements: 21.3, 21.4, 21.5, 21.6, 22.2, 22.4, 22.5, 22.6_

  - [x] 3.16 [Backend] Write the property test for cell rules
    - **Property 15: The first matching cell rule wins**
    - In `crates/view-model/src/rules.rs` for `first_match` against a reference that evaluates every rule and takes the minimum index, and in `crates/view-host/src/template/rules.rs` for computed cells and their `(rule index, from value)` sort.
    - **Validates: Requirements 21.3, 21.4, 21.5, 21.8**

  - [x] 3.17 [Backend] Compute the summary items
    - New `crates/view-host/src/template/summary.rs`: `compute(items, entries, at, scraping) -> Vec<SummaryValue>` over `DisplayOrder::entry_ids` (after the hidden and name filters), `count` / `sum` / `min` / `max` / `avg` as the design states, `–` when no entry contributes, `pending` while scraping for items that read a scraped field; stored in `DisplayOrder::summary` by `display::build`.
    - _Requirements: 25.2, 25.3, 25.4, 25.5_

  - [x] 3.18 [Backend] Write the property test for summary aggregates
    - **Property 17: Summary aggregates equal a reference computation**
    - In `summary.rs`, with a reference written as a plain loop.
    - **Validates: Requirements 25.3, 25.5, 25.6**

  - [x] 3.19 [Backend] Show formats, rules, groups and cards in the Preview_Summary
    - `crates/view-host/src/template/preview.rs`: cells through `kind::cell` and rule effects (the rule text, and the tone name in brackets), host groups with counts, and for `ui.cards` the title, subtitle and card fields as tile fields.
    - `crates/ai-host/src/tools/project/report.rs`: print column formats and tones.
    - _Requirements: 6.2_

  - [x] 3.20 [Backend] Extend the Preview_Summary property to cards and groups
    - **Property 10: The Preview_Summary matches the rendered ViewNode** (now including cards, `group_by`, formats and rules).
    - In `preview.rs`.
    - **Validates: Requirements 6.2, 6.3**

  - [x] 3.21 [Backend] Count folder entries in the Shell
    - New `crates/app/src/child_count.rs`: `ChildCounts` with `demand`, `finished`, `invalidate`, `reset`, `get`; `CONCURRENT = 4`, `COUNT_MAX` from `plugin_host::limits`, `QUEUE_DEBOUNCE = 100 ms`; `Command::CountChildren { generation, id, path }` paging `Vfs::list` with the Location's hidden rule up to 10,000 with `cut = true`.
    - Active only when `reads_child_count()` holds; visible rows first after a debounced viewport report, then the rest; cache keyed by Session_Id and modified time; `folder::watch_event` invalidates on Modified, Renamed, Removed and every entry on RescanRequired; `leave_location` resets; a failed listing leaves the cell empty and files no diagnostic.
    - `crates/app/src/visible.rs` `store_entry` fills `child_count`; the Shell sets `now_ms` from `data.now` of the producing render and `scraping` from the scrape progress. `sample_data` reports known counts.
    - _Requirements: 6.6, 23.2, 23.3, 23.4, 23.7_

  - [x] 3.22 [Backend] Write the property test for Child_Counts
    - **Property 18: Child_Counts are capped and shown consistently**
    - New `crates/plugin-host/tests/fs_count.rs` with the in-memory Vfs for `fs.count`, and `crates/app/src/child_count.rs` for the counter (at most 4 in flight, visible first, stale generations dropped, `+` exactly when cut, `1 item` / `<n> items`).
    - **Validates: Requirements 23.2, 23.3, 23.5, 23.6**

  - [x] 3.23 [Backend] Add the `cards` Starter and the CP3 API_Reference topics
    - New `crates/app/starters/cards/` (`ui.cards` with name, size and modified, `matches` 50); the Starter test of task 1.34 covers it; `create_plugin` accepts `cards`.
    - `crates/ai-host/instructions/reference/`: `templates`, `primitives` and `fmt` topics for every F3 key and token, with limit markers for 8 rules, 16 `one_of` values, 6 card fields, 6 summary items, 200 groups and `fs.count` 10,000; `fs` gains `fs.count`; `examples` gains a computed status column with a danger tone and a cards view, and the item-count example becomes `{ field = "size", folders = "count" }` plus a `child_count` column. Update `plugin-summary.md` within 8 KiB.
    - New goldens for the Starters and for each example, one per template kind.
    - _Requirements: 2.4, 8.4, 8.7, 20.1, 23.6, 24.1_

  - [x] 3.24 [Backend] Move the end-to-end scenario to its exact form
    - `plugin_project_add_column_count_save`: Turn 2 becomes one patch that sets `{ field = "size", folders = "count" }` and adds an `Items` column on `child_count`; Turns 1 and 3 and the assertions stay.
    - Confirm the shipped goldens (`default-explorer-details`, `-icons`, `-tree`, `notes-cards-by-tag`, `notes-cards-no-grouping`) and `tests/golden/view.json` pass without `MORPH_UPDATE_GOLDEN`, and that the default explorer starts no Child_Count.
    - _Requirements: 23.2, 27.2, 43.2_

  - [x] 3.25 [Backend] Write the CP3 documentation
    - `docs/specs/plugin.md` §10.1 (`ui.cards`, the column, rule, `group_by`, summary and layout keys, warn-and-drop for new properties), §11 (`fs.count`, `fmt.number`, `fmt.money`, `fmt.percent`), §19 (Properties 10, 13–20).
    - `docs/specs/view.md` §3.1 (`max_width` tokens, `none` radius), §6.1 and §6.4 (formats, Cell_Rules, Computed_Columns, `group_by` with the 200-group cap, `visible`, `child_count`, `folders = "count"`, the cards size table, the Summary_Strip), §7 (layout substitution rows).
    - `.kiro/steering/plugin-boundary.md`: `fs.count` and its phases. `docs/specs/integration.md` §15: the Child_Count queue and its runtime. `README.md`: the CP3 view features, and that item counts refresh when a folder's own modified time changes.
    - _Requirements: 42.2, 42.3, 42.4, 42.5_

  - [x] 3.26 [UI] Draw cell tones, badges, rule text and hidden columns
    - Consumes: `kind::cell` and `Cell` (3.13), `DisplayOrder::columns` and `computed` (3.15), `ColumnSpec` (3.5).
    - `crates/view-host/src/template/widget.rs` `cell` calls `kind::cell`: `tone` sets the text colour, `badge` draws the text in a `Badge` of that tone, rule `text` replaces the text (not on `name`); a misfit files one `Substitution` Render_Note per column and Definition through `emitted_notes`. The header shows only visible columns; a click on a computed header sorts by `FieldRef::Computed(key)`.
    - Tests in `crates/view-host/tests/templates.rs`: an Overdue rule turns a cell red, a hidden column has no header, a misfit note appears once.
    - _Requirements: 20.5, 21.3, 21.4, 22.4_

  - [x] 3.27 [UI] Draw the cards template with grid parity
    - Consumes: `CardsSpec` and `TemplateKind::Cards` (3.5), `kind::cell` and rule effects (3.13, 3.15).
    - New `crates/view-host/src/template/cards.rs`: `card(entry, spec, ctx, selected, focused)` drawing the image slot (entry icon until group 5) with the badge top right, the title (display name when missing), the subtitle, and one `<label>  <value>` line per card field with empty lines kept.
    - `template/band.rs`: `card_px(size, density, CardLines) -> (u32, u32)` with the design's size table; `TemplateMetrics::tile_px` uses it for cards. Every `TemplateKind::Grid` branch for layout and input (`update`, `geometry::move_target`, `band::hit`, type-ahead, `host.open`, group headers) also takes `Cards`. Replace the `// UI: task 3.27` placeholders.
    - Run the existing grid selection and keyboard tests in `crates/view-host/tests/templates.rs` a second time with a cards spec.
    - _Requirements: 24.2, 24.3, 24.4, 24.5, 24.6, 24.7_

  - [x] 3.28 [UI] Draw the Summary_Strip
    - Consumes: `DisplayOrder::summary` and `SummaryValue` (3.17).
    - `widget.rs`: `summary_strip(values, ctx)` as one `row_height` row above the entries and the table header, outside the scrollable body, `<label> <value>` items with muted labels and `md` gaps, `…` after pending values, ellipsis on overflow; no strip and no height when `summary` is empty. Test: the strip appears above the header and recomputes when the store changes.
    - _Requirements: 25.3, 25.4, 25.5_

  - [x] 3.29 [UI] Map the Layout_Props to Iced
    - Consumes: `Sizing`, `Length`, `MaxWidth`, `CornerRadius` and the node fields (3.5, 3.10).
    - `crates/view-host/src/view_area/render.rs`: `apply_sizing(element, sizing, align, max_width)` with the design's mapping table (main-axis wrappers in a `Container`); `theme::container_tone` gains the radius (`none` 0, `sm` 4, `md` 6). `analysis.rs` `Substitution` gains the six rows of the design's substitution table, filed once per Definition, reusing `matches_scroll_axis`. Add a test hook that exposes the produced lengths.
    - _Requirements: 26.1, 26.2, 26.3, 26.4, 26.6_

  - [x] 3.30 [UI] Write the property test for layout props
    - **Property 19: Layout props never panic and map within bounds**
    - The converter half in `crates/plugin-host/src/convert/tests.rs` (exactly the token values accepted, the rest warned and ignored) and the mapping half in `crates/view-host/src/view_area/render.rs` through the test hook (portions only `FillPortion(1..=12)`, `max_width` only 320, 480, 640 or 960, a substitution note exactly for the table's combinations).
    - **Validates: Requirements 26.1, 26.2, 26.3, 26.4, 26.5, 26.6**

  - [x] 3.31 Checkpoint CP3: view API upgrades
    - Exit test (design, CP3): `plugin_project_add_column_count_save` in its exact form with `folders = "count"`; Properties 13, 15 and 17 (21.8, 20.7, 25.6); the extended converter property (Property 20); the unchanged shipped goldens; the API_Reference `examples` test for the item-count, computed-status and cards examples.
    - Run the quality gates: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `make test`, then `node tests/windows/windows-test.mjs test` and `node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings` after pushing. Report the observed results.
    - Check that the README claims only what works at CP3.
    - This is a valid place to pause the spec. Ensure all tests pass, ask the user if questions arise.

- [ ] 4. F4: Readers and byte building blocks (CP4)

  F4 has no UI part: Readers, `doc.*`, `hash.*`, `zlib.*` and `peek_file` have no widget, screen or message. Every task in this group is `[Backend]`; the group needs no UI agent.

  - [x] 4.1 [Backend] Add the Reader types, bounds and dependencies
    - Re-check each version on crates.io and RustSec/OSV on the day, then add to `crates/plugin-host/Cargo.toml` with the features of the design's dependency table: `calamine` 0.39.0 (no features), `csv` 1.4.0, `imagesize` 0.15.0 (six formats), `kamadak-exif` 0.6.2, `zip` 9.9.0 (`deflate` only), `quick-xml` 0.42.0, `lopdf` 0.47.0 (`default-features = false`), `tar` 0.4.46 (`default-features = false`), `flate2` 1.1.11. Confirm that the chosen `calamine` is free of RUSTSEC-2026-0317 and RUSTSEC-2026-0436.
    - New `crates/plugin-host/src/reader/mod.rs`: `ReaderResult { kind, meta, text, tables, truncated }`, `ReaderKind` (8 kinds), `ReaderTable { name, columns, rows, header, records }`, cell enum `{ Text, Integer, Number, Bool, Empty }`, `ReadOpts { sheets, max_rows, max_text, pages }`, `ReaderError { TooLarge, Timeout, Unsupported { what }, Corrupt { what }, Internal { kind } }` (`thiserror`), `pub fn read_bytes(bytes: &[u8], ext: &str, opts: &ReadOpts, bounds: &mut Bounds) -> Result<ReaderResult, ReaderError>` dispatching by kind.
    - New `reader/bounds.rs`: `Deadline`, `OutputBudget` (256 KiB), `InflateBudget` (64 MiB), the nesting pre-scans; limits in `limits.rs`.
    - _Requirements: 30.1, 30.2, 30.3, 30.4, 30.8, 44.1, 44.8_

  - [x] 4.2 [Backend] Detect the kind by content signature first
    - New `reader/sniff.rs` with the 7-step order of the design's "Kind detection" table: ZIP members (xlsx, xlsb, docx, ods, plain zip), CFB (xls or `unknown`, `EncryptedPackage` as `Unsupported`), `%PDF-` within 1,024 bytes, the image signatures with the BMP DIB check, gzip / 7z / tar, then UTF-8 JSON / csv-tsv / text, else `unknown`.
    - The ZIP central directory check before any member opens: at most 10,000 members, declared total ≤ 64 MiB, ratio ≤ 100 : 1 for members above 1 MiB.
    - _Requirements: 28.6, 30.4_

  - [x] 4.3 [Backend] Write the property test for zip limits
    - **Property 22: Zip limits hold whatever the archive declares**
    - In `crates/plugin-host/src/reader/bounds.rs`, with containers built in memory by `zip`'s writer; the lying-size cases use stored members with a rewritten central directory.
    - **Validates: Requirements 30.4**

  - [x] 4.4 [Backend] Run Readers on the dedicated reader pool
    - New `reader/pool.rs`: `ReaderPool::start()` with `READER_THREADS = 2` named `morph-reader-<n>` and `READER_STACK_BYTES = 16 MiB`, `submit(job, reply)` with `READER_QUEUE = 16` and `MAX_ABANDONED = 4` (a full queue or no threads answers `Timeout`), `shutdown(deadline)`. Each job runs in `catch_unwind`, a panic becomes `Internal { kind }`, the thread survives. An abandoned job's thread is replaced.
    - `runtime.rs`: `Runtime::start` owns the pool, `pub fn reader_pool(&self) -> ReaderPool` returns a cloneable handle, `shutdown_with_deadline` stops it. Unit test asserting `cfg!(panic = "unwind")`.
    - _Requirements: 30.2, 30.5, 30.6, 44.9_

  - [x] 4.5 [Backend] Implement the text, JSON and delimited Readers
    - New `reader/text.rs`: UTF-8 (BOM skipped), `text` up to `max_text` on a character boundary, `meta.lines`, `meta.title` from the first ATX heading, YAML front matter `title`, or the first non-empty line.
    - New `reader/json.rs`: pretty-printed `text`, `meta.top_keys` (≤ 32), `meta.title` from `title` or `name`, `meta.fields` for an object root (DD-15); a parse failure reads as `text` with `meta.parse_error`.
    - New `reader/delimited.rs`: delimiter among `,`, `;`, tab, `|` chosen from the first 8 KiB and 20 lines, `flexible(true)`, plain decimals as numbers, one table named after the stem, `meta.delimiter`, the `header` rule; an unreadable csv is `text`.
    - _Requirements: 29.3, 29.4, 29.5_

  - [x] 4.6 [Backend] Implement the date conversions
    - New `reader/date.rs`: `parse_date(text) -> Option<i64>` for `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM[:SS]` with optional `Z`, `DD.MM.YYYY` and `MM/DD/YYYY` as UTC, rejecting impossible dates and other zones; the Excel serial conversion for the 1900 system (from 1899-12-30, the leap-year shift for serials 1–59) and the 1904 system (+1,462 days); PDF date strings. Unit tests for known serials including 60.
    - _Requirements: 28.5, 29.2_

  - [x] 4.7 [Backend] Write the property test for `parse_date`
    - **Property 23: `parse_date` reads exactly the four forms**
    - In `crates/plugin-host/src/reader/date.rs`, for years 1 to 9999.
    - **Validates: Requirements 28.5**

  - [x] 4.8 [Backend] Implement the spreadsheet Reader
    - New `reader/spreadsheet.rs`: xlsx, xlsb, xls and ods through `calamine::open_workbook_from_rs` over a `Cursor`; for zip formats, first inflate every member calamine will open through the `InflateBudget`; `meta.sheets` (≤ 64, name, rows, columns, name only past the deadline with `truncated`); `tables` for the requested sheets (≤ 8, default the first; unknown names skipped) cut at `max_rows`, 256 cells per row and 1,024 bytes per text cell; the cell mapping of the design (dates through `date.rs` as `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS`, errors as empty and counted in `meta.cell_errors`, formula cells as cached values); `header` when the first row is all non-empty text.
    - _Requirements: 29.1, 29.2, 30.3, 30.4_

  - [x] 4.9 [Backend] Implement the image, docx, PDF and archive Readers
    - New `reader/image.rs`: `meta.width`, `height`, `format` through `imagesize`; EXIF `taken`, `camera`, `orientation` through `kamadak-exif`, no pixel decoding.
    - New `reader/docx.rs`: `word/document.xml` paragraphs up to `max_text` and `docProps/core.xml` title, author, created, modified, with `quick-xml` (nesting ≤ 256) and the `InflateBudget`.
    - New `reader/pdf.rs`: `lopdf` with the 64-level object pre-scan; `meta.pages`, `title`, `author`, `created`; text of the first `pages` pages up to `max_text` where extractable; an unboundable stream filter is `Unsupported`.
    - New `reader/archive.rs`: zip central directory, tar headers, gzip header and the 7z signature (`meta.index = false`, DD-14); `meta.entries` and the first 50 names, no member content.
    - Unknown files return kind `unknown` with `meta.size` and `meta.ext`. No Reader names a domain word.
    - _Requirements: 29.6, 29.7, 29.8, 29.9, 29.10, 30.9_

  - [x] 4.10 [Backend] Print the bounded Reader text form
    - New `reader/print.rs`: `pub fn text_form(result: &Result<ReaderResult, ReaderError>) -> String` with the kind, the meta values, the first 5 rows of each table with the header, the first 1 KiB of text, `truncated: yes|no`, and plain error lines such as `error: Corrupt (the spreadsheet does not parse)`; at most 4 KiB.
    - _Requirements: 29.11, 31.1_

  - [x] 4.11 [Backend] Add the `doc` Lua namespace
    - New `crates/plugin-host/src/api_args.rs` with the argument helpers moved from `fs_api.rs`. New `crates/plugin-host/src/doc_api.rs`: `doc.read(id, opts)` in `update` and `scrape.run` only (`NotAvailable` elsewhere); issued ids only, links `OutOfScope`, folders and the Location `IsDirectory`; option ranges as Lua argument errors; `Vfs::stat` then a read of at most 20 MiB + 1 bytes; one deadline of `min(2 s, fs remaining)` with the Lua deadline paused and the time charged through `CallMeter::add_fs`; the result's Lua-visible bytes charged to the 4 MiB scrape budget; `CallMeter::doc_reads` allows 2 per `scrape.run` entry and answers `TooLarge` for the third; a result after the session ended is `OutOfScope`; `records` built when `header` is set; `Internal` records one diagnostic without the panic message.
    - `doc.parse_date(text)` in every phase that allows `fmt`. Error code `Corrupt` added to the code list. `sandbox.rs` installs `doc`; `lib.rs` lists the namespace.
    - _Requirements: 28.1, 28.2, 28.3, 28.4, 28.5, 28.7, 28.8, 30.6_

  - [x] 4.12 [Backend] Write the property test for Reader totality
    - **Property 21: Readers are total, bounded and deterministic**
    - New `crates/plugin-host/tests/reader_props.rs`, 256 cases: random bytes up to 1 MiB, valid signatures followed by random bytes, truncated and bit-flipped fixture files, every recognised extension plus random ones; no panic, within the deadline plus 100 ms, output under 256 KiB, `text` and rows within the options, `text_form` ≤ 4 KiB, stable kind detection.
    - `.config/nextest.toml`: the `readers` test group (`binary(reader_props) or binary(readers)`, `max-threads = 2`); `docs/references/testing.md` explains it.
    - **Validates: Requirements 28.6, 29.11, 30.3, 30.7**

  - [x] 4.13 [Backend] Generate the bills and office Fixture_Folders
    - New example `crates/app/examples/demo_fixtures.rs` (`cargo run -p morph --example demo_fixtures`), deterministic with fixed seeds and timestamps; `rust_xlsxwriter` 0.105.0, `lopdf`, `zip` and `image` as `[dev-dependencies]` of `morph`, each re-checked on crates.io.
    - `tests/fixtures/demo/bills/`: 8 xlsx bills of invented data (vendor, invoice number, amount, currency, issue date, due date, paid flag), at least 2 unpaid and due before 2026-12-04, at least 2 with a different layout. `tests/fixtures/demo/office/`: a 3-page PDF with title and author, a docx with core properties, two JPEGs with EXIF (one rotated), a `;` csv, a `.xyz` of random bytes, a `.zip` with two text files.
    - Commit the generated files; `tests/fixtures/demo/README.md` says all data is invented. `mixed/` and `notes/` stay unchanged.
    - _Requirements: 38.1, 38.3, 38.4, 38.5, 38.6_

  - [x] 4.14 [Backend] Write the Reader fixture and `doc.read` contract tests
    - New `crates/plugin-host/tests/readers.rs`: one test per Reader_Kind against `bills/` and `office/`, entries sorted by name before every assertion; an xlsx renamed `.xls` and JSON in a `.txt` read by content; a zip bomb, a zip with 10,001 members, a lying declared size, a 70-level nested PDF and a 20 MiB + 1 file each return their code.
    - New `crates/plugin-host/tests/doc_api.rs`: phases, ids, folder refusal, option ranges, the third-call `TooLarge`, the session-ended `OutOfScope`, a test-hook panic that returns `Internal` with one diagnostic and a working next call, and a 300 ms Reader inside a `scrape.run` that still meets the 20 ms Lua budget.
    - _Requirements: 28.1, 28.2, 28.3, 28.4, 28.6, 28.7, 28.8, 29.1, 29.2, 29.3, 29.4, 29.5, 29.6, 29.7, 29.8, 29.9, 29.10, 30.1, 30.2, 30.4, 30.6, 43.4_

  - [x] 4.15 [Backend] Switch `peek_file` to the Readers and test the bills scraper
    - `crates/app/src/assistant/project/tools.rs`: `PeekFile` runs stat, read and `read_bytes` through `Runtime::reader_pool()` with default options and the Scope rules, waits on a `tokio::sync::oneshot`, and returns `text_form` cut to 4 KiB.
    - E2E in `crates/app/tests/e2e/`: the Fake_Model calls `peek_file` on a bill and `test_scraper` on `bills/` with the bills scraper of the design, and the report shows vendor, amount and due date; a `.xyz` file reports `kind: unknown`.
    - _Requirements: 7.1, 7.4, 31.1, 31.3_

  - [x] 4.16 [Backend] Add the `doc` topic and the spreadsheet example to the API_Reference
    - `crates/ai-host/instructions/reference/doc.md`: `doc.read` options, result shape (`truncated`, `columns`, `records`, JSON `meta.fields`), error codes including `Corrupt`, and `doc.parse_date`, with limit markers for 20 MiB, 2 calls per entry, `max_rows`, `max_text` and `pages`; `examples` gains the scraped spreadsheet column (the bills scraper) tagged for the example test; `plugin-workflow.md` gains the 31.1 and 31.2 wording for `doc.read`; `plugin-summary.md` lists `doc.*` within 8 KiB. The sync tests of task 1.44 now cover `doc`.
    - _Requirements: 8.4, 8.5, 8.6, 8.7, 31.1, 31.2_

  - [x] 4.17 [Backend] Write the CP4 documentation
    - `docs/specs/plugin.md` §11 (the `doc` namespace, result shape, `Corrupt`) and §14 (`doc.read` budgets), §19 (Properties 21–23), with the checked crate versions and the advisory check date.
    - `docs/specs/integration.md` §15: the reader pool threads. `.kiro/steering/plugin-boundary.md`: `doc` and its phases. `README.md`: the file types the Readers understand at CP4 and the bills folder.
    - _Requirements: 30.8, 41.3, 42.2, 42.4, 42.5_

  - [x] 4.18 [Backend] Add the hash dependencies and the pure digest function
    - Re-check each version on crates.io and RustSec on the day (44.8, DD-24), then add to `crates/plugin-host/Cargo.toml` only: `sha1` 0.11.0, `sha2` 0.11.3 and `md-5` 0.11.0. Requiring `sha2` 0.11.3 moves `Cargo.lock` off the yanked 0.11.2 for `rig-core` and `secret-service` too; confirm with `cargo tree -i sha2` that 0.11.3 is the only 0.11 copy and record it in the commit. `sha1` 0.11.0 sits beside the 0.10.7 that `tungstenite` locks; that second copy is expected.
    - `flate2` is not added again: task 4.1 already added 1.1.11, the version `png` and `usvg` lock. Confirm with `cargo tree -i flate2` that one copy with the default `rust_backend` (`miniz_oxide`) is in the tree.
    - Dev-dependencies of `plugin-host` only, as the independent oracles of DD-40, each re-checked on crates.io: `sha1_smol` 1.0.1, `hmac-sha256` 1.1.15, `md5` 0.8.1 and `zopfli` 0.8.4.
    - New `crates/plugin-host/src/hash_api.rs`: `HashAlgorithm { Sha1, Sha256, Md5 }` and `pub fn digest_hex(algorithm, bytes: &[u8]) -> String` (lowercase hex, 40, 64 or 32 characters). `limits.rs`: `HASH_MAX_INPUT` (4 MiB) and `HASH_CALL_TOTAL` (16 MiB) (PD-24). Unit tests with the FIPS 180-4 and RFC 1321 vectors: `""`, `"abc"`, the 448-bit and 896-bit messages and one million `a`.
    - _Requirements: 45.1, 45.7, 44.8_

  - [x] 4.19 [Backend] Write the property test for hash digests
    - **Property 32: Hash digests match the standards, deterministically and within bounds**
    - In `crates/plugin-host/src/hash_api.rs`: `digest_hex` against `sha1_smol`, `hmac-sha256` and `md5` on inputs up to 4 MiB, with lengths skewed toward 0, 55, 56, 63, 64, 65 and the 4 MiB bound; the same input always gives the same output. The bound half (inputs over 4 MiB, and sequences of calls against the 16 MiB per-call total that resets per phase call) needs the Lua binding, so task 4.22 adds it to `crates/plugin-host/tests/byte_blocks.rs` under the same Property 32 tag.
    - **Validates: Requirements 45.1, 45.3, 45.4, 45.7**

  - [x] 4.20 [Backend] Implement the bounded inflate function
    - New `crates/plugin-host/src/zlib_api.rs`: `InflateFormat { Zlib, Raw }`, `InflateOpts { max_out, max_ratio }`, `Inflated { bytes, consumed }`, `InflateError { TooLarge { limit: InflateLimit }, Corrupt { detail } }` (`thiserror`), `InflateLimit { Input, Output, Ratio }`, and `pub fn inflate(format, input, opts) -> Result<Inflated, InflateError>`, which never panics.
    - The loop of the design: `flate2::Decompress::new(format == Zlib)`, `decompress_vec` with `FlushDecompress::None` into a buffer that grows by at most 64 KiB per step and never past `max_out + 1`; the five ordered outcomes (StreamEnd, `DecompressError` as `Corrupt`, no progress with all input consumed as `Corrupt`, `total_out > max_out` as `TooLarge { Output }`, the ratio check after `ZLIB_RATIO_GRACE` as `TooLarge { Ratio }`); input over `ZLIB_MAX_INPUT` is `TooLarge { Input }` before any work.
    - `limits.rs`: `ZLIB_MAX_INPUT` and `ZLIB_MAX_OUT` (16 MiB), `ZLIB_DEFAULT_OUT` (1 MiB), `ZLIB_MAX_RATIO` (1,032), `ZLIB_DEFAULT_RATIO` (200), `ZLIB_RATIO_GRACE` (64 KiB) (PD-25).
    - Unit tests: a bad zlib header, a flipped Adler-32 byte and a truncated stream return `Corrupt`; 16 MiB + 1 input returns `TooLarge`. If `miniz_oxide` does not reject the flipped Adler-32, compute the checksum over the output in `zlib_api.rs` and compare it with the trailer, as the design says.
    - _Requirements: 46.1, 46.2, 46.4, 46.5, 46.6_

  - [x] 4.21 [Backend] Write the property tests for inflate
    - **Property 33: Inflate is total and respects its caps**
    - **Property 34: Inflate round-trips an independent encoder**
    - Both in `crates/plugin-host/src/zlib_api.rs`, each its own `proptest` with its own tag comment. Property 33: random bytes, valid zlib and raw streams, truncated and byte-flipped streams up to 1 MiB, long runs of one byte so the ratio and output caps are reached, options at their bounds. Property 34: `zopfli` (one iteration) as the encoder for inputs up to 64 KiB and hand-built stored-block streams above, followed by random trailing bytes; `max_out ≥ #d`, `max_ratio = 1032`; the result is `d` with `consumed = #stream`.
    - **Validates: Requirements 46.1, 46.2, 46.3, 46.4, 46.5, 46.6, 46.8, 46.9**

  - [x] 4.22 [Backend] Add the `hash` and `zlib` Lua namespaces
    - `hash_api.rs` and `zlib_api.rs` gain their Lua bindings: `hash.sha1`, `hash.sha256`, `hash.md5` return the hex text or `nil, { code = "TooLarge", message = "hash.sha1: TooLarge (<n> bytes; limit 4194304)" }`; `zlib.inflate` and `zlib.inflate_raw` return `out, used` or `nil, { code, message }` with `TooLarge` or `Corrupt`. Messages never contain input bytes. A non-string `bytes`, an `opts` that is not a table or `nil`, `max_out` outside 1 to 16 MiB, `max_ratio` outside 1 to 1,032, and unknown option keys (DD-26) raise Lua argument errors.
    - Phases: `matches`, `init`, `render`, `update`, `scrape.wants` and `scrape.run`; during Load each call returns `nil, { code = "NotAvailable" }`, as `fmt` does. The work runs on the Plugin_Worker's own thread with the Lua deadline running (DD-25). `budget.rs`: `CallMeter::hashed_bytes`, reset when a phase call starts; the call that would pass 16 MiB returns `TooLarge` and hashes nothing. `zlib` output becomes a Lua string through `lua.create_string`, so it counts against the 64 MiB Lua memory limit.
    - `sandbox.rs` installs both tables; `lib.rs` lists the namespaces.
    - New `crates/plugin-host/tests/byte_blocks.rs`: the bound half of Property 32 (tag comment as in task 4.19: random input lengths around 4 MiB and random call sequences against the 16 MiB total); 4 MiB + 1 returns `TooLarge`; a fifth 4 MiB call in one `scrape.run` returns `TooLarge` and the total resets for the next entry; Load returns `NotAvailable`; `render` and `matches` allow the calls; a non-string argument raises; a `scrape.run` that hashes past 20 ms of wall time breaks its budget.
    - _Requirements: 45.2, 45.3, 45.4, 45.5, 45.6, 46.3, 46.6, 46.7_

  - [x] 4.23 [Backend] Add the `hash` and `zlib` topics to the API_Reference and measure hashing time
    - `crates/ai-host/instructions/reference/hash.md` and `zlib.md` (PD-10): non-git uses first (duplicate files by content, checking a `SHA256SUMS` or `.md5` file, change detection; gzip members, zlib streams inside binary formats, compressed PNG text chunks), then the git uses: the blob id `hash.sha1("blob " .. #content .. "\0" .. content)` and loose objects as zlib streams, which make ahead and behind counts possible (46.10, 48.9). Limit markers for 4 MiB, 16 MiB, `max_out`, `max_ratio` and the 64 KiB grace, so the sync test of Requirement 8.6 covers them. `plugin-summary.md` lists `hash.*` and `zlib.*` within 8 KiB.
    - Extend the sync test of task 1.44 (`crates/app/tests/e2e/api_reference_sync.rs`) to enumerate the `hash` and `zlib` tables.
    - Measure the time of one 4 MiB `hash.sha1` and `hash.sha256` call on the Linux machine and on the Windows_Machine (`node tests/windows/windows-test.mjs run -- …`), and state the measured figures in the `budgets` topic. Report the observed numbers; do not estimate them.
    - _Requirements: 8.1, 8.4, 8.6, 45.5, 45.8, 46.10_

  - [x] 4.24 [Backend] Test the `hash` and `zlib` blocks through the Plugin_Host
    - `crates/plugin-host/tests/byte_blocks.rs`: a test plugin whose `scrape.run` computes a git blob id with `hash.sha1` and reads a zlib stream followed by trailing bytes with `zlib.inflate`, using `used` to find the rest; the results equal values computed in Rust with the oracle crates of task 4.18.
    - Confirm that no source file of `hash_api.rs` or `zlib_api.rs` names a format that uses it (no `git`, `png`, `gzip` identifiers), in the domain-word check style of task 7.7.
    - _Requirements: 45.1, 46.2, 30.9_

  - [x] 4.25 Checkpoint CP4: Readers and byte building blocks
    - Exit test (design, CP4): the Reader totality and bounds property (Property 21), the Reader fixture tests for every Reader_Kind (43.4), the `hash` vector and cross-implementation property (Property 32), the `zlib` totality and round-trip properties (Properties 33 and 34), the API_Reference sync tests for `doc`, `hash` and `zlib`, and the `test_scraper` run against `bills/` through the Fake_Model. The bills steps of the Demo_Script are a manual run by the user against a real model, recorded in the Prompt_Checklist.
    - Run the quality gates: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `make test`, then `node tests/windows/windows-test.mjs test` and `node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings` after pushing. Report the observed results.
    - Check that the README claims only what works at CP4.
    - This is a valid place to pause the spec. Ensure all tests pass, ask the user if questions arise.

- [ ] 5. F5 + F6: Folder scrapers, hidden entries, the Projects_Example and images (CP5)

  - [x] 5.1 [Backend] Add `fs.find`
    - `crates/plugin-host/src/fs_api.rs`: `fs.find(dir_id, pattern, { max_depth, limit })` returning `{ entries, partial }` in `update` and `scrape.run` only; `dir_id` a folder or the Location (`OutOfScope` for unknown or links, `NotDirectory` for files); `pattern` 1–128 bytes; `max_depth` 1–3 (default 1); `limit` 1–200 (default 50); breadth-first through `Vfs::list` pages of 1,000, at most 2,000 folders, no link descent, the session's hidden rule; results sorted by path with `natural` order; Session_Ids issued only for matches through `IdTable::entry_id`; `partial = true` on limit or budget end instead of an error.
    - `pub fn name_matches(pattern, name) -> bool` (case-insensitive, `*` and `?` match the whole name, a plain word matches anywhere, `[`, `{`, `\` literal) with unit tests.
    - _Requirements: 32.2, 32.3, 32.4_

  - [x] 5.2 [Backend] Write the property test for `fs.find`
    - **Property 24: `fs.find` stays inside its folder and its bounds**
    - New `crates/plugin-host/tests/fs_find.rs` with in-memory trees of folders, files, links and hidden entries, against a reference glob and substring matcher.
    - **Validates: Requirements 32.2, 32.3**

  - [x] 5.3 [Backend] Resolve and forget Session_Ids without filesystem calls
    - `crates/plugin-host/src/session.rs`: `IdRecord` gains `bytes`, `modified` and `name` from the engine `Entry`; `IdTable::forget_below(&VfsPath)` removes an id and every id issued below its path.
    - `runtime.rs`: `pub fn resolve_id(&self, id: &SessionId) -> Option<ResolvedId { path, entry, kind, bytes, modified, name }>`. `location.rs` `apply_event` calls `forget_below` for each id that dies with a Removed or Renamed event.
    - _Requirements: 33.4, 35.3_

  - [x] 5.4 [Backend] Add the `file` field type
    - `crates/view-model/src/value.rs`: `FieldType::File` and `FieldValue::File(SessionId)`.
    - `crates/plugin-host/src/scrape/fields.rs`: `validate` takes the scraped entry's record and an `IdTable` read guard; a `file` value is kept only when it is a current Session_Id that names the scraped entry or an entry below it, else dropped with `DropReason::NotInScrapedEntry` and the drop diagnostic.
    - `scrape/cache.rs`: stores a `file` value as `EntryId` and `VfsPath` and re-issues a current Session_Id on a hit after checking the path is still below the scraped entry; an id that no longer resolves is missing.
    - `view-host` `kind::value_of` and `kind::cell`: a `file` column shows the referenced entry's display name, from the Entry_Store or a Shell-built name map from `resolve_id`.
    - _Requirements: 33.1, 33.2, 33.3, 33.4_

  - [x] 5.5 [Backend] Write the property test for `file` field scoping
    - **Property 25: `file` field values are always scoped**
    - In `crates/plugin-host/src/scrape/fields.rs` and `crates/plugin-host/tests/scrape.rs`.
    - **Validates: Requirements 33.2, 33.4**

  - [x] 5.6 [Backend] Write the folder scraper tests
    - `crates/plugin-host/tests/scrape.rs`: `folder_rescrapes_when_its_modified_time_changes`; a cached `file` value is re-issued as a current id after a new Location_Session; a removed poster makes the field missing; a sibling folder's id, the Location's id, an ended session's id and a non-id string are dropped.
    - `crates/plugin-host/tests/fs_api.rs`: ids returned by `fs.find` are accepted by `fs.read` and `doc.read`.
    - _Requirements: 32.4, 32.5, 33.2, 33.4_

  - [x] 5.7 [Backend] Enable the Iced image widget and the six image decoders
    - Workspace `Cargo.toml`: `iced` features `["tokio", "svg", "image-without-codecs"]`; `image` 0.25.10 (re-checked on crates.io) with `default-features = false` and `png`, `jpeg`, `gif`, `webp`, `bmp`, `tiff`; `crates/app/Cargo.toml` gains `image.workspace = true` as a normal dependency (replacing the dev-dependency of task 4.13).
    - Run `cargo tree -e features -i image` and record in the commit that exactly the six decoders are enabled.
    - `.kiro/steering/tech.md` UI row: "Features: default plus `tokio`, `svg` and `image-without-codecs`. MOR-27 pulls the image widget forward from V-019; decoding happens in `app` with `image` 0.25.10, six formats."
    - _Requirements: 34.1, 34.2, 42.5, 44.8_

  - [x] 5.8 [Backend] Add the `ui.image` primitive and the thumbnail lookup contract
    - `crates/view-model/src/node.rs`: `ViewNode::Image(ImageNode { entry: Option<SessionId>, size: ImageSize { Sm, Md, Lg }, sizing: Sizing })`. `template.rs`: `ThumbBucket { Px64, Px128, Px256 }`.
    - `crates/plugin-host/src/ui_api.rs` and `convert/elements.rs`: `ui.image { entry, size, width, height }` in `render` only, one node, `ELEMENT_TYPES` with 19 constructors; a non-string `entry` warns with `InvalidToken` and becomes `None`; path, URL or byte keys warn as unknown. `ui.cards` `image` accepts a `fields.<name>` reference.
    - `crates/view-host/src/template/mod.rs` (non-widget): `pub trait ThumbLookup { fn get(&self, id, bucket) -> Option<&iced::widget::image::Handle>; fn known(&self, id) -> bool; }` and `RenderCtx.thumbs: &dyn ThumbLookup` with an empty implementation for tests. Add the minimal `ViewNode::Image` arm that draws an empty box of the requested size, marked `// UI: task 5.25`.
    - _Requirements: 36.1, 36.2, 36.4, 24.4, 33.3_

  - [x] 5.9 [Backend] Implement the thumbnail pipeline in the Shell
    - New `crates/app/src/thumbs.rs`: `Thumbnails` with `demand`, `finished`, `forget`, `reset`; `ThumbKey { entry, bucket, bytes, modified }`; `DECODE_CONCURRENT = 2`, `MAX_INPUT_BYTES = 20 MiB`, `MAX_PIXELS = 40,000,000`, `CACHE_BYTES = 64 MiB`; least-recently-demanded eviction; `Failed` kept and not retried.
    - `Command::DecodeThumb { generation, key, path }`: `Vfs::stat`, `Vfs::read` ≤ 20 MiB, then on `spawn_blocking` `ImageReader::with_guessed_format()` with `Limits` (16,384 px, 192 MiB), the 40-megapixel header check before decoding, EXIF orientation, `thumbnail(bucket)`, `to_rgba8()`; the Update_Function builds `Handle::from_rgba`. Check the `image` 0.25.10 method names against its documentation.
    - The wanted list comes from the active spec (grid image entries by extension, cards `image = "entry"` or a `file` field, `ui.image` entries through `resolve_id`), visible first after a 100 ms debounced viewport report; `leave_location` resets; Removed and Renamed watch events call `forget`. `AppState` implements `ThumbLookup` for `RenderCtx`. No decode on the UI_Thread and no plugin diagnostic for a broken image.
    - _Requirements: 34.3, 35.1, 35.2, 35.3, 35.4, 35.6, 35.7_

  - [x] 5.10 [Backend] Write the property test for thumbnail limits
    - **Property 26: Thumbnail limits and cache keys hold**
    - In `crates/app/src/thumbs.rs` with in-memory images; plus unit tests for a 20 MiB + 1 file, a 50-megapixel header, the ≤ 256 px result and EXIF orientation 6.
    - `.config/nextest.toml`: the `thumbnails` group (`package(morph) and test(/thumbs::/)`, `max-threads = 2`); `docs/references/testing.md` explains it.
    - **Validates: Requirements 35.1, 35.2, 35.3, 35.4**

  - [x] 5.11 [Backend] Record the unknown-entry diagnostic for `ui.image`
    - `crates/app/src/update/mod.rs`: `record_runtime_diagnostic` takes the plugin id; while building the wanted list, an `ImageNode.entry` that `resolve_id` does not know records `ui.image: entry <id> is not an entry of this folder` once per view instance and render id.
    - _Requirements: 36.3_

  - [x] 5.12 [Backend] Generate the games Fixture_Folder
    - `crates/app/examples/demo_fixtures.rs`: at least 6 folders with invented slugs, each with a geometric `poster.png` drawn by the generator, `info.json` `{ title, creator, year, uri = "https://example.org/games/<slug>" }`, and a `README.md` in some; no third-party trademark or artwork. Commit the generated files.
    - _Requirements: 38.2, 38.4, 38.5_

  - [x] 5.13 [Backend] Document the Folder_Scraper pattern in the API_Reference and test it end to end
    - `crates/ai-host/instructions/reference/`: `fs` gains `fs.find`; `scrape` states that `wants` receives folders, the `file` field type, the one-level cache-key rule, and the Folder_Scraper pattern; `examples` gains the games folder scraper with a cards view using `image = "fields.poster"`; `plugin-workflow.md` gains the 32.6 pattern within 8 KiB.
    - `crates/app/tests/e2e/`: the games scraper fills `poster` file fields on `games/`; no Vfs call on the Update_Function's thread while a grid of images scrolls (Recording_Vfs).
    - _Requirements: 8.7, 32.1, 32.6, 35.1_

  - [x] 5.14 [Backend] Write the CP5 documentation
    - `docs/specs/plugin.md` §9.1, §9.2, §10.1, §11, §19: `fs.find`, the `file` field type, the folder cache-key rule and its one-level limit, `ui.image`, Properties 24–26. `docs/specs/view.md` §6.4: the thumbnail pipeline, buckets and bounds, grid thumbnails, `ui.image`. `docs/specs/integration.md` §15: the thumbnail queue and its threads. `.kiro/steering/plugin-boundary.md`: `fs.find`. `README.md`: the games folder and images.
    - _Requirements: 42.2, 42.3, 42.4, 42.5_

  - [x] 5.15 [Backend] Add the Permission model and the manifest `permissions` key
    - New `crates/plugin-host/src/permissions.rs`: `Permission { HiddenEntries }` with `name`, `parse` and `description` (`Read hidden files and folders, such as .git, inside the folders you open`); `GrantSet`, `Grant { source, granted_at_ms }`, `GrantSource { User, Bundled }`, `PermissionSet`; `pub fn effective(declared, grants, plugin) -> BTreeSet<Permission>`; the pure Grant_Store codec `decode_grants(json) -> Result<GrantSet, GrantFileError>` and `encode_grants(&GrantSet) -> String` for `{ "version": 1, "grants": [...] }`, entries sorted by plugin id and Permission name. Nothing in this file names `.git` except the description text.
    - `manifest.rs`: parse `permissions` into `BTreeSet<Permission>`; an unknown name warns `unknown permission "<name>" ignored` and is dropped; a value that is not a list of strings warns and counts as empty.
    - `set_manifest` accepts `permissions` (DD-28, Requirement 3.9 as amended): the argument struct of task 1.2 gains `permissions: Option<Vec<String>>` and keeps `deny_unknown_fields`; the Tool refuses an unknown Permission name with the list of known names; `crates/app/src/assistant/project/manifest.rs` rewrites the key with `toml_edit`, keeping every other key and comment. Extend Property 31 (task 1.30) and Property 5 (task 1.3) with the new key; `id`, `api_version` and `entry` stay excluded (3.11).
    - Unit tests: the codec round trip, an unknown `version` and malformed JSON as `GrantFileError`, `effective` as declared ∩ granted for the plugin id.
    - _Requirements: 3.9, 3.11, 47.1, 47.2, 47.13_

  - [x] 5.16 [Backend] Enforce the Hidden_Entries_Permission in `plugin-host`
    - `runtime.rs`: `Runtime::set_grants(GrantSet)`; every load and every `set_grants` computes `effective(...)` for each worker, including the draft slot and Preview_Workers, and sends `WorkerRequest::SetPermissions(PermissionSet)` with the worker's generation. `worker.rs` stores it in `SandboxContext::permissions: Cell<PermissionSet>`, which no Lua function reads or writes (DD-27). The draft and the Saved_Plugin of one id share its grants; a fork starts without.
    - `fs_api.rs`: the `include_hidden` option of `fs.list`, `fs.find` and `fs.stat` through `hidden_option` before any Vfs call; a non-boolean value is an argument error; with the Permission in effect `ListOptions.include_hidden = true` and each entry table carries `hidden`; without it, `nil, { code = "NotGranted", message = 'hidden entries need the "hidden_entries" permission, which is not granted' }` and no entries. `NotGranted` joins the error code list.
    - `session.rs`: `IdRecord.hidden`; a hidden record is usable by `fs.stat`, `fs.read`, `fs.list`, `fs.find` and `doc.read` only while the Permission is in effect or the show-hidden toggle is on, else `NotGranted` (DD-30); `IdTable::forget_hidden()`. `Runtime::discard_scrape_cache(plugin)`. `resolve_id` answers `None` for a hidden record while the toggle is off, so `ui.image` draws the empty box.
    - `include_hidden` listings only issue ids in the worker's `IdTable`; they never insert into the session model, the Entry_Store or the expanded children, so `data.entries`, `data.children` and `ctx.sample` keep the Location's hidden rule (47.10).
    - `scrape/fields.rs`: a `file` value naming a hidden record while the toggle is off is dropped with `DropReason::HiddenEntry`; a value kept while the toggle was on is missing once it turns off. `delivery.rs`: a `host.open` or `host.select` naming a hidden record while the toggle is off is dropped with `<action> names a hidden entry; it was not delivered` (task 6.7 adds `host.open_with` to the same check).
    - Structured_Diagnostics whose message carries `NotGranted` get `permission: Some(Permission::HiddenEntries)` and a text that names the Permission.
    - Tests in `crates/plugin-host/tests/fs_api.rs` and `scrape.rs`: each refusal, the `hidden` flag, the toggle cases and the revoke path.
    - _Requirements: 32.3, 47.2, 47.8, 47.9, 47.10, 47.11, 47.12, 47.13_

  - [x] 5.17 [Backend] Write the property test for hidden entries
    - **Property 35: Hidden entries need an effective grant and never reach what the view draws**
    - New `crates/plugin-host/tests/prop_hidden_entries.rs`: a Plugin_Host over the in-memory Vfs with a test plugin whose `update` and `scrape.run` call `fs.list`, `fs.find` and `fs.stat`; generated declared sets, grant states, toggle states and trees with hidden and visible entries, with revocation in the generated event sequence so an id issued before a revoke is checked too; the oracle filters the generated tree directly.
    - **Validates: Requirements 32.3, 47.2, 47.8, 47.9, 47.10, 47.11, 47.12, 47.14**

  - [x] 5.18 [Backend] Add the Grant_Store and the landing Permission rows in the Shell
    - New `crates/app/src/grants.rs`: read `<Data_Directory>/plugin-grants.json` on the Async_Runtime at startup with `decode_grants`; an unreadable file or unknown `version` is logged, kept as `plugin-grants.json.bad`, and read as no grants (DD-31); write through a temporary file and a rename after every change; hand the set to `Runtime::set_grants`. No filesystem call on the UI_Thread.
    - On discovery, a plugin in the Bundled_Directory that declares a Permission without a grant gets a `Bundled` grant and the store is written (47.5, PD-28); the `effective` check applies unchanged.
    - `crates/view-model/src/project.rs`: `PluginRow.permissions: Vec<PermissionRow { permission, description, state: Granted | Pending | Denied }>`; task 2.4's row builder fills it.
    - Shell entry points for the landing: `grant_from_panel(state, plugin, permission)` records a `User` grant; `revoke_from_panel(state, plugin, permission)` removes it, writes the store, calls `set_grants`, then `discard_scrape_cache(plugin)` and `forget_hidden()`, and rescrapes the Location (47.7).
    - Tests: `grants.rs` unit tests for the `.bad` path and the atomic write; E2E tests through the Update_Function for the bundled auto-grant, a grant and a revoke that rescrapes.
    - _Requirements: 47.2, 47.5, 47.6, 47.7_

  - [x] 5.19 [Backend] Ask for Permissions on the draft and on Save, and teach the model
    - `crates/app/src/assistant/project/reload.rs`: after a Draft_Reload, compare the declared set with the grants; for each pending Permission push a draft permission Approval_Card `Allow draft <id> to <description>` with `Approve` and `Deny`, which does not block the Turn (DD-29); the Edit_Report adds `permission hidden_entries: waiting for the user's approval`. Entry points `approve_draft_permission` (records a `User` grant, `set_grants`) and `deny_draft_permission` (stores the declared list in `ProjectState::denied_permissions`; no card again until the list changes).
    - `assistant/project/save.rs`: the Save card data gains `PermissionLine { permission, description, granted }` for every declared Permission; approving the Save records a grant for each pending line (47.3). Until task 5.26 the view-host card shows these lines through the existing plain-text card body, marked `// UI: task 5.26`.
    - Instruction_Set: the `NotGranted` rule of the design ("declare the named permission with `set_manifest { permissions = [...] }`, tell the user that Morph will ask them to allow it, and wait"). API_Reference: a `permissions` topic (PD-10) and `include_hidden` in `fs`, with the sync test of task 1.44 covering it. `test_scraper` and the model's own read Tools keep the visible-entries rule (7.5).
    - E2E tests with the Fake_Model: a draft that declares `hidden_entries` gets one card, approve then scrape lists `.git`; deny keeps `NotGranted` and no second card; a Save card lists the pending Permission and its approval records the grant; a `NotGranted` Edit_Report names the Permission.
    - _Requirements: 6.7, 47.3, 47.4, 47.13_

  - [x] 5.20 [Backend] Generate the `projects-src` Fixture_Folder and the copy step
    - `crates/app/examples/demo_fixtures.rs`: generate `tests/fixtures/demo/projects-src/` with the 9 repositories of PD-31 (`clean-notes`, `dirty-size`, `dirty-content`, `detached-tool`, `packed-only`, `index-v4`, `gitfile-inside`, `gitfile-outside`, `plain-folder`) by running real git plumbing inside the generator only (38.8): author `Morph Fixture <fixture@example.invalid>`, fixed `GIT_AUTHOR_DATE` and `GIT_COMMITTER_DATE`, `-c init.defaultBranch=main`; working-tree times through `File::set_modified`, `git update-index --refresh`, then the index's ctime, dev, ino, uid and gid zeroed and its trailing SHA-1 rewritten so the committed index is byte-equal across runs. Each git directory and git file is stored as `dot-git`; `mtimes.json` records every working-tree file's and index's modified time; `expected.json` beside each repository holds Branch, Commit, Last commit and Dirty.
    - New `tests/fixtures/demo/materialise.mjs` (Node, portable as tech.md requires) and a `make demo-fixtures` target: copy `projects-src/` to `tests/fixtures/demo/projects/`, rename each `dot-git` back to `.git`, restore the recorded modified times, and on Windows run `attrib +h` on each git directory. No git runs in this step (38.4 as amended).
    - `.gitattributes`: add `tests/fixtures/demo/projects-src/** binary` after the existing text rule, because a line-ending conversion would corrupt the index and the objects. The Repository's ignore rules gain `tests/fixtures/demo/projects/`.
    - A test-support function for the Rust tests (in `crates/app/tests/support/`) that performs the same copy into a temporary folder, so `make test` needs neither Node nor git. `tests/fixtures/demo/README.md` lists `projects-src/`, the copy step, and says all data is invented.
    - Commit the generated files. Check with `git check-attr -a` that the committed index files are binary.
    - _Requirements: 38.4, 38.5, 38.7, 38.8_

  - [x] 5.21 [Backend] Add the `projects` Starter with the Projects_Example
    - New package `crates/app/starters/projects/` (`plugin.toml` with `permissions = ["hidden_entries"]`, `init.lua`, `views/projects.lua`, `README.md`), pure Lua over `fs.list`, `fs.read`, `hash.sha1` / `hash.sha256` and `string.unpack`, following the design's scraper rules: `HEAD` (branch or `detached <first 7>`, `\r\n` tolerated); `refs/heads/<name>` then `packed-refs`, `—` for no commit; the last line of the final 4 KiB of `logs/HEAD` as `last_time` and `last_message`; `gitdir:` files walked only when relative, without `..` and without a drive or root prefix, else `?` everywhere.
    - The dirty check: the index's trailing checksum (an all-zero trailer accepted, as `index.skipHash` writes; confirm this against the git documentation of the day), `DIRC` and versions 2, 3 and 4 (PD-30) with the v4 prefix compression, `link` and `sdir` as `?`; per entry the merge stage, skip-worktree, intent-to-add, link and gitlink rules; the size compare modulo 2^32 and the stat compare in milliseconds against the index's own modified time; the blob confirmation with `hash.sha1` (or `hash.sha256` from `extensions.objectformat`) with `?` under content filters (`core.autocrlf`, a tracked `.gitattributes`); the caps of 64 confirmations and 3 MiB per project; the Dirty_Cap of 2,000 (PD-23) giving `?`; `no` only when every entry matched. `parse_index` runs under `pcall`.
    - Render: the table of the design with Name, Branch, Commit, Last commit, Message (`visible = false`) and Dirty with its rules, folders first, empty git cells for other entries (48.2 as amended). Until task 6.14 the `Open in editor` column is a plain-text computed column that loads without diagnostics. `matches` returns 50 when `ctx.sample` holds a folder.
    - `StarterArg` (task 1.2) and the Starter loader (task 1.34) gain `projects`; `STARTER_PROMPTS` (task 2.1) gains `Show my projects with branch, last commit and dirty state` as the seventh prompt (OD-7, Requirements 2.4 and 14.1 as amended). The API_Reference `examples` topic describes the Folder_Scraper pattern the example uses.
    - Tests: the Starter loads without diagnostics and offers one view; its score is 50 for a folder with subfolders and it is not offered for a folder without one; a smoke test that no Rust file under `crates/*/src/` names `packed-refs`, `logs/HEAD` or `DIRC`, so the package under `crates/app/starters/projects/` holds the only git-specific product code; the fixture generator and the tests build or read test data only and are outside the check (48.11 as amended).
    - _Requirements: 2.4, 14.1, 48.1, 48.2, 48.3, 48.4, 48.5, 48.6, 48.7, 48.8, 48.11, 48.12_

  - [x] 5.22 [Backend] Test the Projects_Example on the fixture and measure its budget
    - New `crates/app/tests/projects_example.rs`: load the Starter into a Plugin_Host with the `hidden_entries` grant over the copy of task 5.20; one test per repository asserting Branch, Commit, Last commit and Dirty against `expected.json` (clean-notes, dirty-size, dirty-content, detached-tool, packed-only, index-v4, gitfile-inside); `?` everywhere for `gitfile-outside`; empty cells for `plain-folder`; Dirty `?` for a variant with 2,001 tracked entries built in a temporary folder; without the grant, `list_names` gets `NotGranted` and the row shows `?`. Sort entries by name before asserting.
    - OD-8 measurement step (48.13): an `#[ignore]` test `projects_scrape_budget` that measures the Lua time per `scrape.run` entry on `projects/` and on a generated repository of 2,000 tracked files over 100 folders, 20 runs each, and prints the median and the worst. Run it on the Linux machine and on the Windows_Machine (`node tests/windows/windows-test.mjs run -- cargo test -p morph --test projects_example -- --ignored projects_scrape_budget`). Decision rule (OD-8): a worst run ≤ 15 ms keeps option A and the Dirty_Cap of 2,000; otherwise lower `DIRTY_CAP` to the largest multiple of 250 whose worst run is ≤ 15 ms, not below 500, and update the Starter, the README and the `examples` text. Report the observed figures to the user so the design's PD-23 row can record them; this task does not edit `design.md`.
    - _Requirements: 43.9, 48.3, 48.4, 48.5, 48.7, 48.8, 48.13_

  - [x] 5.23 [Backend] Write the property test for the projects scraper
    - **Property 38: The projects scraper never reports clean when it is unsure**
    - In `crates/app/tests/projects_example.rs`: a `proptest` over truncation points inside the entry section of each fixture index and single-byte flips in its header, in which `parse_index` returns without a Lua error and Dirty is never `no`. Beside it, the remaining variants the property names, built in temporary folders from the fixture: a symbolic link entry, a merge stage, a tracked `.gitattributes` and lowered confirmation caps, each giving `yes` only where a difference exists and `?` otherwise.
    - **Validates: Requirements 48.3, 48.4, 48.5, 48.6, 48.7, 48.8, 48.13**

  - [x] 5.24 [UI] Draw image slots in grids and cards
    - Consumes: `ThumbLookup` and `RenderCtx.thumbs` (5.8), `ThumbBucket` (5.8), the Shell's handles (5.9), `CardImage` (3.5).
    - New `crates/view-host/src/template/thumbs.rs`: `image_slot(id, icon, px, ctx)` draws the handle centred in a `px` square with `ContentFit::Contain`, and the entry icon while not ready or failed, at the same size.
    - `template/widget.rs` `grid_tile` uses it for image entries; `template/cards.rs` fills the image slot (64, 96 or 128 px) from `"entry"` or a `file` field, with the badge kept on top.
    - Tests in `crates/view-host/tests/templates.rs`: the icon is drawn until a handle exists, then the image, at the same size.
    - _Requirements: 24.4, 35.5, 35.7_

  - [x] 5.25 [UI] Render the `ui.image` primitive
    - Consumes: `ImageNode` (5.8), `image_slot` (5.24), `apply_sizing` (3.29).
    - `crates/view-host/src/view_area/render.rs`: `ViewNode::Image` through `image_slot` and `apply_sizing` at 64, 128 or 256 logical px; an entry that `ThumbLookup::known` rejects draws an empty box of that size with a muted border. Replace the `// UI: task 5.25` placeholder. Test in `crates/view-host/tests/templates.rs`.
    - _Requirements: 36.1, 36.2, 36.3_

  - [x] 5.26 [UI] Show the Permission sections on the draft card and the Save card
    - Consumes: the draft permission Approval_Card and its `Approve` / `Deny` options, the Save card's `PermissionLine { permission, description, granted }` list and the Shell entry points `approve_draft_permission` / `deny_draft_permission` (5.19), `Permission::description` (5.15).
    - `crates/view-host/src/frame/assistant/cards.rs`: the draft permission card titled `Allow draft <id> to <description>` with `Approve` and `Deny`, drawn in the timeline without blocking the Turn. The Save card (task 1.48) gains a `This plugin asks to:` section with one line per pending Permission and its description, and `Allowed: <description>` lines for Permissions already granted; a Save without declared Permissions shows no section.
    - `message.rs` / `reduce.rs`: the `PanelMessage` and `PanelEffect` variants for the two answers; `crates/app/src/assistant/update.rs` maps them to the 5.19 entry points.
    - Message-driven tests in `crates/view-host/tests/`: both cards draw their texts; `Approve` and `Deny` emit their effects; an E2E test through the Update_Function in which approving the draft card lets the next scrape list `.git` and denying it keeps `NotGranted`.
    - _Requirements: 47.3, 47.4_

  - [x] 5.27 [UI] Add `Grant` and `Revoke` to the Plugin_Landing rows
    - Consumes: `PluginRow.permissions: Vec<PermissionRow { permission, description, state }>` (5.18), the Shell entry points `grant_from_panel` and `revoke_from_panel` (5.18), the landing of task 2.10.
    - `crates/view-host/src/frame/assistant/landing.rs`: a row with a `Pending` Permission shows `Asks to: <description>` and a `Grant` control, which opens a confirmation dialog in `frame/dialog.rs` naming the plugin and the description, with `Grant` and `Cancel`; a row with `Granted` Permissions lists each with `Revoke`. The design and Requirements 47.6 and 47.7 place both controls on the Plugin_Landing rows; there is no separate Panel Settings screen for them.
    - `message.rs` / `reduce.rs` / `crates/app/src/assistant/update.rs`: the grant, confirm and revoke messages mapped to the 5.18 entry points; `PluginRowsChanged` refreshes the rows after a change.
    - Message-driven tests: `Grant` asks before granting and `Cancel` grants nothing; `Revoke` removes the line; an E2E test in which a revoke drops the plugin's scrape cache and the rescrape shows `?` in the projects view.
    - _Requirements: 47.6, 47.7_

  - [x] 5.28 Checkpoint CP5: folder scrapers, hidden entries, the Projects_Example and images
    - Exit test (design, CP5): the `plugin-host` tests that a folder-accepting `wants` receives folder entries and that `fs.find` results are usable by `doc.read`; the File_Field validation tests and Property 25; the Thumbnail_Cache bound and eviction tests and Property 26; the Hidden_Entries_Permission property (Property 35); the Projects_Example fixture tests (43.9) and Property 38; the OD-8 measurement recorded by task 5.22. The games and projects steps of the Demo_Script are a manual run by the user, after `make demo-fixtures`.
    - Confirm with the user that the wording amendments for Requirements 38.4, 48.11, 48.2, 2.4, 14.1 and 3.9 (design, "Requirement wording amendments") are accepted before CP5 is declared reached.
    - Run the quality gates: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `make test`, then `node tests/windows/windows-test.mjs test` and `node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings` after pushing. Report the observed results.
    - Check that the README claims only what works at CP5.
    - This is a valid place to pause the spec. Ensure all tests pass, ask the user if questions arise.

- [ ] 6. F7: URI and application integrations (CP6)

  - [x] 6.1 [Backend] Add `action.open_uri` with the same-render identity rule
    - `crates/plugin-host/src/ui_api.rs`: `ActionFunction::OpenUri`, available in `render` only, taking a string of 1–2,048 bytes (else a Lua argument error), building `{ type = "host.open_uri", uri = ... }` and inserting its `Table::to_pointer` address into `SandboxContext::issued_uri_actions`, which the worker clears before each `render`.
    - `convert/source.rs`: `Source::identity() -> Option<usize>` (`OwnedSource` answers from a test-assigned id). `convert/action.rs`: a `host.open_uri` action is kept only when its identity is in the current render's set; any other is dropped from its widget with `host.open_uri must come from action.open_uri in the same render`.
    - `crates/view-model/src/action.rs`: `HostAction::OpenUri { uri }`; `Action::route` accepts `open_uri` with a string `uri`. Any widget-side match the variant breaks gets a minimal arm.
    - _Requirements: 37.1, 37.2_

  - [x] 6.2 [Backend] Deliver Uri_Actions only from a user press
    - `crates/plugin-host/src/delivery.rs`: `decide` maps `ActionRoute::Host(HostAction::OpenUri { .. })` to `Decision::HostOpenUri`; `deliver_action` emits `LocationEvent::OpenUriRequested { session, instance, plugin, uri }` and never calls `update`. Extend the existing delivery property with the new route.
    - New `crates/plugin-host/tests/actions.rs`: a `host.open_uri` table built by hand, kept from an earlier render, or put in state by `update` is dropped with the diagnostic; one from `action.open_uri` in the same render is kept.
    - _Requirements: 37.1, 37.2_

  - [x] 6.3 [Backend] Check URIs against the allowlist in the Shell
    - New `crates/app/src/uri.rs`: `URI_ALLOWLIST: [Scheme; 3]`, `MAX_URI_BYTES = 2_048`, `Scheme { Steam, Http, Https }`, `CheckedUri` (private fields, `as_str`, `scheme`), `UriRefusal` (`thiserror`, the six messages of the design), `pub fn check(uri: &str) -> Result<CheckedUri, UriRefusal>` with the four ordered checks; `url` added with `url.workspace = true`. Unit tests for 2,048 and 2,049 bytes, `HTTPS:`, `https://` without a host, `\u{0085}` and a trailing newline.
    - _Requirements: 37.3, 37.6_

  - [x] 6.4 [Backend] Write the property test for URI checks and delivery
    - **Property 27: Only allowlisted, well-formed URIs from a user press are opened**
    - In `crates/app/src/uri.rs` against an independent reference predicate; the identity and routing half in `crates/plugin-host/tests/actions.rs` and the delivery property in `delivery.rs`.
    - **Validates: Requirements 37.2, 37.3, 37.6**

  - [x] 6.5 [Backend] Open allowed URIs through the Opener
    - `crates/app/src/opener_impl.rs`: `Opener::open_uri(&self, uri: &CheckedUri)` (`opener::open_browser` for http and https, `opener::open` for steam); `command.rs`: `Command::OpenUri { uri }` on the blocking pool and `Reply::UriOpened { result }`.
    - `crates/app/src/update/opener.rs`: `uri_requested(state, plugin, uri) -> UriDecision { Refused, Confirm { plugin_name, uri }, Open(Vec<Command>) }`: a refusal records `action.open_uri: <refusal>` (URI cut to 256 bytes) in the plugin's buffer and raises the warning notification `This view tried to open a link Morph does not allow`, with no dialog; an allowed URI opens directly when `(plugin, scheme)` is in `AppState::confirmed_uris`, else asks for confirmation. `confirm_uri(state, plugin, uri, open: bool)` records the pair and opens on `true`.
    - E2E in `crates/app/tests/e2e/` with the recording Opener: a refused URI opens nothing and notifies; a confirmed URI opens once; the second press of the same plugin and scheme opens without asking.
    - _Requirements: 37.3, 37.5, 37.6_

  - [x] 6.6 [Backend] Document `action.open_uri`
    - `crates/ai-host/instructions/reference/actions.md`: `action.open_uri`, the same-render rule, the user-press rule and the allowlist; `examples` gains the games view with a `Launch` button of the design; the example test covers it.
    - `docs/specs/plugin.md` §10.1 and §10.2, §19 (Property 27); `docs/specs/view.md` §5 (tooltip and confirmation dialog); `.kiro/steering/plugin-boundary.md`: `action.open_uri` in `render`; `README.md`: Launch buttons with confirmation.
    - _Requirements: 8.7, 42.2, 42.3, 42.5_

  - [x] 6.7 [Backend] Add `action.open_with` and deliver it only from a user press
    - `crates/view-model/src/action.rs`: `HostAction::OpenWith { id: SessionId, role: Role }` and `Role { Editor }`; `Action::route` accepts `open_with` with a string `id` and a known `role`. The action carries no program, command or path (49.8). Any widget-side match the variant breaks gets a minimal arm marked `// UI: task 6.19`.
    - `crates/plugin-host/src/ui_api.rs`: `action.open_with(id, role)` in `render` only; a non-string `id` or a `role` other than `editor` raises a Lua argument error, `terminal` included (PD-26). `SandboxContext::issued_uri_actions` becomes `issued_host_actions`, shared with `action.open_uri`. `convert/action.rs`: a `host.open_with` table not issued in the current render is dropped with `host.open_with must come from action.open_with in the same render`.
    - `delivery.rs`: `ActionRoute::Host(HostAction::OpenWith { .. }) => Decision::HostOpenWith`, which emits `LocationEvent::OpenWithRequested { session, instance, plugin, id, role }` and never calls `update`. Before emitting, drop with a diagnostic an id that is not of the current Location_Session, the Location itself, an id naming something other than a file or folder, and a hidden record while the show-hidden toggle is off (47.12, the check of task 5.16). Extend the existing delivery property with the new route.
    - `crates/plugin-host/tests/actions.rs`: phases, argument errors, `terminal` refused; hand-built, stale and `update`-returned `host.open_with` tables dropped; the delivery refusals above.
    - _Requirements: 47.12, 49.1, 49.2, 49.3, 49.8_

  - [x] 6.8 [Backend] Add the Row_Button_Column to the view model and the converter
    - `crates/view-model/src/template.rs`: `ColumnSpec.button: Option<RowButton { label: String, action: RowAction }>` with `RowAction::{ OpenWith(Role), OpenUri(FieldRef), Open }`.
    - `crates/plugin-host/src/convert/elements.rs` (table and tree columns): `{ label, button = { label, open_with = "<role>" | open_uri = "<field ref>" | open = true } }` instead of a `field`; no action key, more than one, an unknown key or an unknown Role drops the column and records a diagnostic (49.12). Extend the converter totality property (Property 20, task 3.11) with generated button columns.
    - `crates/plugin-host/src/runtime.rs`: `pub fn row_button_action(&self, instance, render_id, column: usize, entry: &SessionId) -> Option<HostAction>` builds the action from the column spec of that instance's current Definition and the pressed row's entry id only, never from message data: `OpenWith { id: entry, role }`, `OpenUri { uri: <the entry's field value> }` or `Open { id: entry }`; a stale `render_id` or a column that is not a button returns `None`. The result goes through the same delivery checks as any pressed action (49.11).
    - `crates/view-host` (non-widget): a button column's cell draws an empty cell marked `// UI: task 6.17`, so the build stays green.
    - Tests in `crates/plugin-host/tests/actions.rs` and `convert` unit tests: valid and invalid column shapes, the builder for each action kind, a stale render id.
    - _Requirements: 48.10, 49.10, 49.11, 49.12_

  - [x] 6.9 [Backend] Implement the Role_Resolver and the `open_with.editor` setting
    - New `crates/app/src/open_with.rs`: `ResolvedApp { display, program, source }`, `Resolution { Setting, Visual, Editor, Path }`, `trait RoleEnv { setting, var, platform, find_on_path, is_file }`, `KNOWN_GUI_EDITORS` (the 13 names of the design) and `pub fn resolve(role, env: &dyn RoleEnv) -> Option<ResolvedApp>` in the fixed order: the setting (absolute path when `is_file`; a bare name on PATH, on Windows as given, then `.exe`, then `.cmd`; a setting that resolves to nothing is skipped with a log warning, DD-37); on Linux only `$VISUAL` then `$EDITOR` when the first word, split on ASCII whitespace, has a stem in `KNOWN_GUI_EDITORS` (a value starting with a quote is skipped); the PATH probe (Linux `code`, `zed`, `subl`; Windows `code`, then `zed`, each `.exe` then `.cmd`, and a `bin\code.cmd` whose parent folder holds `Code.exe` maps to that `.exe`, DD-36); else none. `display` is the program's file stem, never a product name (DD-35).
    - The real `RoleEnv` caches `find_on_path` per name for the app session; `resolve` itself runs on every press and whenever the Settings_File is loaded or changed (50.5).
    - `crates/app/src/settings.rs`: `[open_with] editor` as `open_with: OpenWithSettings { editor: Option<String> }` with `#[serde(default)]`, unset by default; `Settings::sanitised` keeps a trimmed value of 1 to 1,024 bytes without NUL, newline or other control characters, else `None` with a warning. The Settings screen field belongs to the settings story; record that dependency in the module doc comment (50.3).
    - Unit tests in `open_with.rs` for the cases of 50.7 (setting present; absent with `VISUAL=zed --wait`; `VISUAL=vim` skipped and `EDITOR=gedit` used; PATH with `zed` and `subl` picks `zed`; nothing found; `code.cmd` beside `..\Code.exe` maps to the `.exe`), a changed setting taking effect on the next press, and one PATH probe per name per session; settings round trip and sanitising tests in `settings.rs`.
    - _Requirements: 50.1, 50.2, 50.3, 50.4, 50.5, 50.6, 50.7_

  - [x] 6.10 [Backend] Write the property test for Role resolution
    - **Property 37: Role resolution follows the fixed order**
    - In `crates/app/src/open_with.rs`: generated fake environments (platform, the setting absent, a bare name or an absolute path, `VISUAL` and `EDITOR` absent or naming GUI editors, terminal editors, names with arguments or quotes, PATH holding any subset of `code`, `zed`, `subl` as `.exe`, `.cmd` or plain files) against a reference written as a plain list of the steps of 50.1; at most one result, and the same environment always gives the same result.
    - **Validates: Requirements 50.1, 50.2, 50.4**

  - [x] 6.11 [Backend] Launch the resolved application with one argument and no shell
    - `crates/app/src/open_with.rs`: `pub trait Launcher: Send + Sync { fn start(&self, program: &Path, argument: &OsStr) -> Result<(), LaunchError>; }` and `LaunchError { Unsafe, Io { kind } }`. The real launcher uses `tokio::process::Command::new(program).arg(argument)` with null stdin, stdout and stderr, no environment changes, and a detached task that awaits the child; on Windows `CREATE_NO_WINDOW`; an `InvalidInput` from the standard library's `.cmd` escaping becomes `LaunchError::Unsafe`. Nothing builds a command string or a `cmd /c` line. Enable tokio's `process` feature for `app` if it is not on (re-check the version in `Cargo.toml`).
    - `command.rs`: `Command::OpenWith { program, argument }` on the Async_Runtime and `Reply::OpenedWith { result }`. `crates/app/src/update/opener.rs`: `open_with_requested(state, plugin, id, role) -> OpenWithDecision { NoApp, Confirm { plugin_name, entry_name, display, program }, Open(Vec<Command>) }`: recheck the session, `Runtime::resolve_id` to a `VfsPath`, the Opener's native-path conversion with the `\\?\` prefix removed for drive paths, `resolve`, and `AppState::confirmed_roles: HashSet<(PluginId, Role)>` (process lifetime, never saved, PD-29); `confirm_open_with(state, plugin, id, role, open: bool)` records the pair and launches on `true`.
    - `RenderCtx.roles: &dyn RoleLookup` with `fn label(&self, role) -> Option<&str>`, filled from the last resolution, and an empty implementation for tests (non-widget code in `view-host/src/template/mod.rs`).
    - E2E tests in `crates/app/tests/e2e/` with the recording `Launcher` and a fake `RoleEnv`: no application starts nothing and returns `NoApp`; the first press returns `Confirm`, a cancelled confirmation starts nothing, a confirmed one starts once with the entry's native path as the only argument; a second press of the same pair starts directly.
    - _Requirements: 49.4, 49.5, 49.6, 49.7, 49.9_

  - [x] 6.12 [Backend] Write the property test for the process start
    - **Property 36: open_with starts at most the resolved application, with exactly one argument and no shell**
    - New `crates/app/tests/e2e/prop_open_with.rs` with the Shell harness (no Fake_Model), the recording `Launcher` and a fake `RoleEnv`: generated sequences of deliveries and dialog answers, including ids of ended sessions, unknown and Location ids, hidden ids with the toggle off, crafted `host.open_with` tables with unknown Roles or extra keys, and entry paths containing spaces, quotes, `;`, `&`, `|`, `$`, `%`, `^` and newlines; at most one start per delivery, each the Resolved_Application after a confirmation for that plugin and Role, with one argument equal to the entry's native path.
    - **Validates: Requirements 49.2, 49.3, 49.5, 49.6, 49.8, 49.9**

  - [x] 6.13 [Backend] Check the Windows launch path on the Windows_Machine
    - New `crates/app/tests/windows_launch.rs`, `#[cfg(windows)]`: a test `.cmd` that writes its first argument to a file, launched through the real `Launcher` with paths containing spaces, `&`, `^` and `%`; each launch either delivers the exact path or returns `LaunchError::Unsafe`, and no other command runs. Run it with `node tests/windows/windows-test.mjs test -p morph` after pushing (no `--trash`: no trash code changes).
    - Verify the `Code.exe` assumption of DD-36 on the Windows_Machine with `node tests/windows/windows-test.mjs run -- …` inside `D:\Projects`: where `code.cmd` is on PATH, confirm that `<install>\bin\code.cmd` has `<install>\Code.exe` beside the `bin` folder, and that `Code.exe <path>` opens the path. Record the observed result in the commit message and report it. If the layout differs, remove the mapping from `resolve` so the `.cmd` path with the standard library's escaping is used, and update the unit test of task 6.9.
    - _Requirements: 49.6_

  - [x] 6.14 [Backend] Give the Projects_Example its button column and document `action.open_with`
    - `crates/app/starters/projects/views/projects.lua`: replace the plain-text placeholder of task 5.21 with `{ label = "", button = { label = "Open in editor", open_with = "editor" } }`. `crates/app/tests/projects_example.rs`: the Starter loads without diagnostics and `row_button_action` for a project row builds `OpenWith { id: <that folder>, role: Editor }`.
    - `crates/ai-host/instructions/reference/actions.md`: `action.open_with(id, role)` with the Role `editor`, the same-render and user-press rules, the confirmation per plugin and Role, and the one-argument launch; `templates` gains the Row_Button_Column with `open_with`, `open_uri` and `open`; the `examples` topic gains a table with a button column, covered by the example test of task 1.44. `plugin-summary.md` stays within 8 KiB.
    - _Requirements: 8.4, 8.7, 48.2, 48.10, 49.1, 49.10_

  - [ ] 6.15 [UI] Show the URI as a tooltip
    - Consumes: `HostAction::OpenUri` (6.1).
    - `crates/view-host/src/view_area/render.rs`: wrap every button whose `on_press` is a `host.open_uri` action in `iced::widget::tooltip` with the full URI in a wrapping `sm` text below the button. Test in `crates/view-host/tests/render.rs`.
    - _Requirements: 37.4_

  - [ ] 6.16 [UI] Add the confirmation dialog and the status note
    - Consumes: `UriDecision`, `uri_requested` and `confirm_uri` (6.5), `LocationEvent::OpenUriRequested` (6.2).
    - `crates/view-host/src/frame/dialog.rs`: `DialogRequest::OpenUri { plugin, uri }` titled `Open link?` with `<plugin name> wants to open:`, the full URI in selectable wrapping text, `Open` and `Cancel`; Escape cancels. `frame/status.rs`: `uri_text(uri)` (`Opening <uri>`, 120 characters with an ellipsis) shown for 5 seconds. `crates/app/src/update/` maps `OpenUriRequested` to `uri_requested`, `Confirm` to the dialog, the dialog answer to `confirm_uri`, and `Reply::UriOpened` errors to a warning notification.
    - A `view-host` dialog test, and an E2E test: the first press shows the dialog, `Cancel` opens nothing, `Open` opens once.
    - _Requirements: 37.5_

  - [ ] 6.17 [UI] Render the Row_Button_Column in tables and trees
    - Consumes: `ColumnSpec.button`, `RowButton` and `RowAction` (6.8), `Runtime::row_button_action` (6.8), the `// UI: task 6.17` placeholder cell (6.8).
    - `crates/view-host/src/template/kind.rs` and the table and tree drawing: a column with a `button` draws one `sm` button per row with the column's label; a press emits `ViewAreaMessage::RowButton { instance, render_id, column, entry }` and carries no action data. Replace the placeholder cell of task 6.8.
    - `crates/app/src/update/`: map `ViewAreaMessage::RowButton` to `Runtime::row_button_action`, then route the built action like any pressed action (to `uri_requested` for `OpenUri`, to the open path for `Open`, to `open_with_requested` of task 6.11 for `OpenWith`).
    - Tests in `crates/view-host/tests/templates.rs`: one button per row, the message names the pressed row's entry; an E2E test in which pressing the button of the second row of the projects view delivers an Open_With_Action for that row's folder only.
    - _Requirements: 48.10, 49.10, 49.11_

  - [ ] 6.18 [UI] Add the Open_With confirmation dialog and the no-application notification
    - Consumes: `OpenWithDecision`, `open_with_requested`, `confirm_open_with` and `LaunchError` (6.11), `LocationEvent::OpenWithRequested` (6.7), `ResolvedApp` (6.9).
    - `crates/view-host/src/frame/dialog.rs`: `DialogRequest::OpenWith { plugin, entry_name, display, program }` titled `Open in <display>?` with `<plugin name> wants to open <entry name> with <display> (<program path>)`, `Open` and `Cancel`; Escape cancels. One dialog per plugin and Role per app process (PD-29).
    - The notification `No application is configured for editor` with a `Settings` control (the Settings screen, or the Settings_File's folder through the Opener while no `open_with` field exists), and the warning `Could not open <entry name> with <display>: the path cannot be passed safely to a .cmd launcher` for `LaunchError::Unsafe`.
    - `crates/app/src/update/`: `OpenWithRequested` to `open_with_requested`, `Confirm` to the dialog, the answer to `confirm_open_with`, `NoApp` to the notification.
    - A `view-host` dialog test; E2E tests with the recording `Launcher`: the first press shows the dialog, `Cancel` starts nothing, `Open` starts once, the second press of the same plugin and Role starts without asking, no application shows the notification and starts nothing.
    - _Requirements: 49.5, 49.7_

  - [ ] 6.19 [UI] Show the resolved application in tooltips and the status bar
    - Consumes: `RenderCtx.roles: &dyn RoleLookup` (6.11), `HostAction::OpenWith` (6.7), the row buttons of 6.17, `frame/status.rs` of 6.16.
    - `crates/view-host/src/view_area/render.rs` and the row-button drawing: a widget or row button whose action is an Open_With_Action gets the tooltip `Open in <display>`, or `No editor configured` when the Role has no Resolved_Application. `frame/status.rs`: `Opening <entry name> in <display>` for 5 seconds after a launch. Replace the `// UI: task 6.19` arm of task 6.7.
    - Tests in `crates/view-host/tests/render.rs` and `templates.rs` with a fake `RoleLookup`: both tooltip texts, and the status text after a recorded launch.
    - _Requirements: 49.4_

  - [ ] 6.20 Checkpoint CP6: URI and application integrations
    - Exit test (design, CP6): the Uri_Allowlist and validation tests (scheme, length, control characters) with Property 27; the test that a `host.open_uri` or `host.open_with` table returned from `update` is dropped; the Open_With_Action process-start property (Property 36); the Role_Resolver order tests and Property 37 (50.7); the `.cmd` launch check on the Windows_Machine and the recorded `Code.exe` result of task 6.13; the Frame tests for both confirmation dialogs.
    - Run the quality gates: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `make test`, then `node tests/windows/windows-test.mjs test` and `node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings` after pushing. Report the observed results.
    - Check that the README claims only what works at CP6.
    - This is a valid place to pause the spec. Ensure all tests pass, ask the user if questions arise.

- [ ] 7. F8 + F9: Demo, judge readiness, documentation and constraints (CP7)

  The rest of F8 and F9 has no UI part: it is fixtures, documents and architecture checks. Every task in this group is `[Backend]`; the group needs no UI agent.

  - [ ] 7.1 [Backend] Complete the Fixture_Folders and test the generator
    - Check that `bills/`, `games/`, `office/` and `projects-src/` meet Requirements 38.1 to 38.3 and 38.7, and that `tests/fixtures/demo/README.md` says all data is invented, lists the four folders, and explains that `projects/` is materialised by `make demo-fixtures` (or `node tests/fixtures/demo/materialise.mjs`) because git cannot store repositories inside a repository.
    - Add a test in `crates/app/tests/` that runs the `demo_fixtures` generator into a temporary directory and compares the result byte for byte with the committed files (the `projects-src/` part only where git is installed on the test machine; the test says so when it skips), and a test that `mixed/` and `notes/` are unchanged against their goldens.
    - Check that `.gitattributes` holds `tests/fixtures/demo/projects-src/** binary` and that `git ls-files --eol tests/fixtures/demo/projects-src` shows no text conversion.
    - _Requirements: 38.1, 38.2, 38.3, 38.4, 38.5, 38.6, 38.7, 38.8_

  - [ ] 7.2 [Backend] Write the Prompt_Checklist document
    - New `docs/references/plugin-mode-checklist.md`: the 16 prompts of the design's "Prompt_Checklist" table with folder, prompt, expected outcome and pass criterion, including prompt 15 (`Show my projects with branch, last commit, dirty and an Open in editor button` on `projects/`, checked against `expected.json`) and prompt 16 (the follow-up after the user presses Deny on the permission card: `Why is everything a question mark?`). State that prompt 15 is the "projects view with branch and dirty state" and prompts 15 and 16 together the "view that reads hidden entries after granting the permission" of Requirement 39.1. A run section template per checkpoint (date, at least two models of different Providers with one reachable by a free key, model ids, pass / fail / `n/a` per prompt as observed). Leave the run results empty: the user records them by hand.
    - _Requirements: 39.1, 39.2, 39.3_

  - [ ] 7.3 [Backend] Write the Demo_Script document
    - New `docs/references/demo-script.md`: the 13 steps of the design's "Demo_Script" table with the exact prompts, the checkpoint from which each step works, and target times that add up to 2 min 53 s, including the projects segment (steps 10 to 13: open the materialised `projects/`, the projects prompt with its permission card, approving it, and `Open in editor` with `Cancel` in its dialog). The captioned jump-cut rule for model waits (DD-39). The time-budget fallback of Requirement 40.3 as amended: when steps 1 to 9 reach 3 minutes, or take more than 2 min 10 s of screen time in a rehearsal take, the projects segment is marked `README only` and the bills and games segments are never cut.
    - `Launch`, `Open in editor` and invented names only, no third-party logo or music; the presenter's wrapper script named `editor` set as `open_with.editor` so no editor brand shows (DD-35); `make demo-fixtures` before recording; the note to check the key's free-tier limits (7 to 9 model requests per take).
    - _Requirements: 40.1, 40.2, 40.3, 40.4_

  - [ ] 7.4 [Backend] Complete the README for judges
    - `README.md` assistant section (separate from "Project status"): what Plugin mode does, limited to the prompts that passed in the recorded checklist run; connecting an OpenAI-compatible key and a Google Gemini key with where to get a free Gemini key, keys kept in the OS keychain, the rate-limit note; "try it in two minutes" from a clean checkout (`make run`); the Fixture_Folders, the seven Starter_Prompts and the Reader file types; where drafts, records, saved plugins and `plugin-grants.json` live on Linux and Windows; the known limits of the design.
    - The items 7 to 9 of the design's "README for judges": the projects view (`make demo-fixtures` once; what Dirty `yes`, `no` and `?` mean; untracked files, staged-only changes and ahead or behind counts not shown, and that ahead and behind are possible with `zlib.inflate`); the `hidden_entries` permission a judge is asked to grant, why, that it applies to that plugin only, that views still never draw hidden entries, and `Revoke` on the landing; `Open in editor` with the `[open_with] editor` key of `settings.toml`, the `$VISUAL` / `$EDITOR` and PATH order, no Settings screen field yet, and the confirmation on the first press. If task 5.22 lowered the Dirty_Cap, state the measured value.
    - _Requirements: 39.4, 41.1, 41.2, 41.3, 41.4, 48.9, 50.3_

  - [ ] 7.5 [Backend] Write back the permissions, byte building blocks, `open_with` and Row_Button_Column documentation
    - `docs/specs/plugin.md`: §11 the `hash` namespace (lowercase hex results, every phase but Load, the 4 MiB input bound, the 16 MiB per-call total, the wall-budget rule without a paused deadline) and the `zlib` namespace (`bytes, used`, `max_out` and `max_ratio` with ranges and defaults, the 64 KiB grace, the 16 MiB input bound, `Corrupt` and `TooLarge`, memory accounting); §14 the `hash` and `zlib` bounds in the budget table, with the hashing time measured by task 4.23; §5.2 and a new §12.1 "Permissions": the manifest key `permissions`, the Permission model per plugin id, the Grant_Store and its file, the draft card, Save card, bundled auto-grant, landing `Grant` and `Revoke`, `include_hidden` on `fs.list`, `fs.find` and `fs.stat` in `update` and `scrape.run`, the error code `NotGranted`, and the guarantee that hidden entries never reach `data.entries`, `data.children`, `ctx.sample`, File_Fields or host actions while the toggle is off; §10.1 and §10.2 `action.open_with(id, role)` with the Role `editor`, the same-render and user-press rules, the confirmation per plugin and Role, the one-argument launch, and the Row_Button_Column with `open_with`, `open_uri` and `open`; a new "Worked examples" section after §19 with the Projects_Example and what it does not compute; §19 Properties 32–38.
    - `docs/specs/view.md`: §4.8 the landing Permission rows with `Grant` and `Revoke` and the draft permission card; §5 the Open_With_Action tooltip and confirmation dialog; §6.2 the Row_Button_Column. Requirement 42.3 does not list the Row_Button_Column among the view.md items; the design's write-back table does (§5, §6.2, CP6), so write it and tell the user that 42.3 may need the item added.
    - `docs/specs/integration.md` §15: the Grant_Store, the Role_Resolver, the launch path, and which runtime runs each. `.kiro/steering/plugin-boundary.md`: `hash`, `zlib`, `action.open_with` and their phases, the Permission model and `include_hidden`, `NotGranted` in the error code list.
    - _Requirements: 42.2, 42.3, 42.4, 42.5_

  - [ ] 7.6 [Backend] Audit the documentation write-backs
    - Walk every row of the design's "Documentation Write-back (F9)" table and fix any section that is missing or behind the code: `docs/specs/plugin.md` (including §19 with every property number of this spec, 1 to 38), `docs/specs/view.md`, `docs/specs/integration.md`, `.kiro/steering/tech.md`, `.kiro/steering/plugin-boundary.md`, `.gitattributes`, `.config/nextest.toml`, `docs/references/testing.md`. `docs/specs/engine.md` stays unchanged. Add any defect a property of this spec caught that unit tests missed to `docs/references/property-test-evidence.md` with the shrunk input and the fixing commit.
    - Check that `design.md` records the final value of every Proposed_Default (its "Proposed defaults, final values" table does, with PD-23 subject to the OD-8 figures of task 5.22); `design.md` itself is not edited.
    - _Requirements: 42.1, 42.2, 42.3, 42.4, 42.5, 42.6, 42.7_

  - [ ] 7.7 [Backend] Add the architecture checks
    - A test in `crates/plugin-host/tests/` that fails when a source file under `src/reader/`, `doc_api.rs`, `hash_api.rs` or `zlib_api.rs` contains a domain word such as `amount`, `vendor`, `invoice` or `game`, extended with git-specific names matched as whole words (`git`, `HEAD`, `packed-refs`, `DIRC`, `refs/heads`) over the product sources `crates/*/src/`; the one allowed hit is the user-facing description of `Permission::HiddenEntries` in `permissions.rs`, which names `.git` as an example; the Lua package `crates/app/starters/projects/`, the fixture generator and the tests are outside the check (48.11 as amended).
    - Confirm `crates/view-model/tests/dependency_direction.rs` passes with no new workspace edge (no `ai-host` → `plugin-host`, no `view-host` → `ai-host` or `plugin-host`, `view-model` only on `thiserror` and `toml`, `engine-core` without reader, draft, project, permission or role types), and extend it if a task added a crate dependency.
    - Search the new modules for `unwrap()` and `expect()` on file contents, plugin values, Tool arguments, Grant_Store contents, settings values or user input and replace them with typed errors.
    - Confirm that the property tests Requirement 43.1 lists exist with their tag comments: patch semantics (Properties 1–3), Draft confinement (4), Cell_Rule selection (15), number format round trips (13), summary aggregates (17), Reader totality (21) and the project record round trip (28); and that Properties 32 to 38 exist with theirs.
    - _Requirements: 30.9, 43.1, 43.8, 44.1, 44.2, 44.3, 44.4, 44.5, 44.6, 44.7, 48.11_

  - [ ] 7.8 Checkpoint CP7: the submission
    - Exit test (design, CP7): every property and example test of this spec passes under `make test` on Linux and on the Windows_Machine or the Windows_VM; a clean-checkout build and launch on both platforms. The Prompt_Checklist run against two real models is a manual step for the user, recorded in `docs/references/plugin-mode-checklist.md`; the README and the submission text claim only the prompts that passed in that run.
    - Confirm with the user that the Requirement 40.3 wording amendment (DD-39) is accepted.
    - Run the quality gates: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, `make test`, then `node tests/windows/windows-test.mjs test` and `node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings` after pushing. Report the observed results.
    - This is the final checkpoint. Ensure all tests pass, ask the user if questions arise.
    - _Requirements: 43.7_

## Notes

- No task is optional. Property tests are required sub-tasks, each named by its design property number and placed right after the code it tests.
- Each task references the acceptance criteria it implements. The Correctness Properties of the design map to tasks as follows: 1 → 1.5, 2 → 1.6, 3 → 1.7, 4 → 1.43, 5 → 1.3 and 2.2, 6 → 1.11, 7 → 1.16, 8 → 1.14, 9 → 1.44, 10 → 1.28 and 3.20, 11 → 1.24, 12 → 1.42, 13 → 3.3, 14 → 3.14, 15 → 3.16, 16 → 3.7, 17 → 3.18, 18 → 3.22, 19 → 3.30, 20 → 3.11, 21 → 4.12, 22 → 4.3, 23 → 4.7, 24 → 5.2, 25 → 5.5, 26 → 5.10, 27 → 6.4, 28 → 1.32, 29 → 1.26, 30 → 1.39, 31 → 1.30, 32 → 4.19 (bound half in 4.22), 33 → 4.21, 34 → 4.21, 35 → 5.17, 36 → 6.12, 37 → 6.10, 38 → 5.23.
- Every new dependency is re-checked on crates.io on the day it is added (Requirement 44.8). The versions in the tasks are the ones the design checked on 2026-12-01.
- Do not modify `.kiro/specs/ai-panel/`. This spec supersedes ai-panel Requirements 24, 10.7, 18.5 and 25.7 for Plugin mode without editing that spec (D-8).
- Manual steps (the Prompt_Checklist runs and the Demo_Script recording) are the user's work at each checkpoint and are not coding tasks.

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1.1"] },
    { "id": 1, "tasks": ["1.2"] },
    { "id": 2, "tasks": ["1.3"] },
    { "id": 3, "tasks": ["1.4"] },
    { "id": 4, "tasks": ["1.5"] },
    { "id": 5, "tasks": ["1.6"] },
    { "id": 6, "tasks": ["1.7"] },
    { "id": 7, "tasks": ["1.8"] },
    { "id": 8, "tasks": ["1.9"] },
    { "id": 9, "tasks": ["1.10"] },
    { "id": 10, "tasks": ["1.11"] },
    { "id": 11, "tasks": ["1.12"] },
    { "id": 12, "tasks": ["1.13"] },
    { "id": 13, "tasks": ["1.14"] },
    { "id": 14, "tasks": ["1.15"] },
    { "id": 15, "tasks": ["1.16"] },
    { "id": 16, "tasks": ["1.17"] },
    { "id": 17, "tasks": ["1.18"] },
    { "id": 18, "tasks": ["1.19"] },
    { "id": 19, "tasks": ["1.20"] },
    { "id": 20, "tasks": ["1.21"] },
    { "id": 21, "tasks": ["1.22"] },
    { "id": 22, "tasks": ["1.23"] },
    { "id": 23, "tasks": ["1.24"] },
    { "id": 24, "tasks": ["1.25"] },
    { "id": 25, "tasks": ["1.26"] },
    { "id": 26, "tasks": ["1.27"] },
    { "id": 27, "tasks": ["1.28"] },
    { "id": 28, "tasks": ["1.29"] },
    { "id": 29, "tasks": ["1.30"] },
    { "id": 30, "tasks": ["1.31"] },
    { "id": 31, "tasks": ["1.32"] },
    { "id": 32, "tasks": ["1.33"] },
    { "id": 33, "tasks": ["1.34"] },
    { "id": 34, "tasks": ["1.35"] },
    { "id": 35, "tasks": ["1.36"] },
    { "id": 36, "tasks": ["1.37"] },
    { "id": 37, "tasks": ["1.38"] },
    { "id": 38, "tasks": ["1.39"] },
    { "id": 39, "tasks": ["1.40"] },
    { "id": 40, "tasks": ["1.41"] },
    { "id": 41, "tasks": ["1.42"] },
    { "id": 42, "tasks": ["1.43"] },
    { "id": 43, "tasks": ["1.44"] },
    { "id": 44, "tasks": ["1.45"] },
    { "id": 45, "tasks": ["1.46"] },
    { "id": 46, "tasks": ["1.47"] },
    { "id": 47, "tasks": ["1.48"] },
    { "id": 48, "tasks": ["1.49"] },
    { "id": 49, "tasks": ["2.1"] },
    { "id": 50, "tasks": ["2.2"] },
    { "id": 51, "tasks": ["2.3"] },
    { "id": 52, "tasks": ["2.4"] },
    { "id": 53, "tasks": ["2.5"] },
    { "id": 54, "tasks": ["2.6"] },
    { "id": 55, "tasks": ["2.7"] },
    { "id": 56, "tasks": ["2.8"] },
    { "id": 57, "tasks": ["2.9"] },
    { "id": 58, "tasks": ["2.10"] },
    { "id": 59, "tasks": ["2.11"] },
    { "id": 60, "tasks": ["2.12"] },
    { "id": 61, "tasks": ["2.13"] },
    { "id": 62, "tasks": ["2.14"] },
    { "id": 63, "tasks": ["3.1"] },
    { "id": 64, "tasks": ["3.2"] },
    { "id": 65, "tasks": ["3.3"] },
    { "id": 66, "tasks": ["3.4"] },
    { "id": 67, "tasks": ["3.5"] },
    { "id": 68, "tasks": ["3.6"] },
    { "id": 69, "tasks": ["3.7"] },
    { "id": 70, "tasks": ["3.8"] },
    { "id": 71, "tasks": ["3.9"] },
    { "id": 72, "tasks": ["3.10"] },
    { "id": 73, "tasks": ["3.11"] },
    { "id": 74, "tasks": ["3.12"] },
    { "id": 75, "tasks": ["3.13"] },
    { "id": 76, "tasks": ["3.14"] },
    { "id": 77, "tasks": ["3.15"] },
    { "id": 78, "tasks": ["3.16"] },
    { "id": 79, "tasks": ["3.17"] },
    { "id": 80, "tasks": ["3.18"] },
    { "id": 81, "tasks": ["3.19"] },
    { "id": 82, "tasks": ["3.20"] },
    { "id": 83, "tasks": ["3.21"] },
    { "id": 84, "tasks": ["3.22"] },
    { "id": 85, "tasks": ["3.23"] },
    { "id": 86, "tasks": ["3.24"] },
    { "id": 87, "tasks": ["3.25"] },
    { "id": 88, "tasks": ["3.26"] },
    { "id": 89, "tasks": ["3.27"] },
    { "id": 90, "tasks": ["3.28"] },
    { "id": 91, "tasks": ["3.29"] },
    { "id": 92, "tasks": ["3.30"] },
    { "id": 93, "tasks": ["3.31"] },
    { "id": 94, "tasks": ["4.1"] },
    { "id": 95, "tasks": ["4.2"] },
    { "id": 96, "tasks": ["4.3"] },
    { "id": 97, "tasks": ["4.4"] },
    { "id": 98, "tasks": ["4.5"] },
    { "id": 99, "tasks": ["4.6"] },
    { "id": 100, "tasks": ["4.7"] },
    { "id": 101, "tasks": ["4.8"] },
    { "id": 102, "tasks": ["4.9"] },
    { "id": 103, "tasks": ["4.10"] },
    { "id": 104, "tasks": ["4.11"] },
    { "id": 105, "tasks": ["4.12"] },
    { "id": 106, "tasks": ["4.13"] },
    { "id": 107, "tasks": ["4.14"] },
    { "id": 108, "tasks": ["4.15"] },
    { "id": 109, "tasks": ["4.16"] },
    { "id": 110, "tasks": ["4.17"] },
    { "id": 111, "tasks": ["4.18"] },
    { "id": 112, "tasks": ["4.19"] },
    { "id": 113, "tasks": ["4.20"] },
    { "id": 114, "tasks": ["4.21"] },
    { "id": 115, "tasks": ["4.22"] },
    { "id": 116, "tasks": ["4.23"] },
    { "id": 117, "tasks": ["4.24"] },
    { "id": 118, "tasks": ["4.25"] },
    { "id": 119, "tasks": ["5.1"] },
    { "id": 120, "tasks": ["5.2"] },
    { "id": 121, "tasks": ["5.3"] },
    { "id": 122, "tasks": ["5.4"] },
    { "id": 123, "tasks": ["5.5"] },
    { "id": 124, "tasks": ["5.6"] },
    { "id": 125, "tasks": ["5.7"] },
    { "id": 126, "tasks": ["5.8"] },
    { "id": 127, "tasks": ["5.9"] },
    { "id": 128, "tasks": ["5.10"] },
    { "id": 129, "tasks": ["5.11"] },
    { "id": 130, "tasks": ["5.12"] },
    { "id": 131, "tasks": ["5.13"] },
    { "id": 132, "tasks": ["5.14"] },
    { "id": 133, "tasks": ["5.15"] },
    { "id": 134, "tasks": ["5.16"] },
    { "id": 135, "tasks": ["5.17"] },
    { "id": 136, "tasks": ["5.18"] },
    { "id": 137, "tasks": ["5.19"] },
    { "id": 138, "tasks": ["5.20"] },
    { "id": 139, "tasks": ["5.21"] },
    { "id": 140, "tasks": ["5.22"] },
    { "id": 141, "tasks": ["5.23"] },
    { "id": 142, "tasks": ["5.24"] },
    { "id": 143, "tasks": ["5.25"] },
    { "id": 144, "tasks": ["5.26"] },
    { "id": 145, "tasks": ["5.27"] },
    { "id": 146, "tasks": ["5.28"] },
    { "id": 147, "tasks": ["6.1"] },
    { "id": 148, "tasks": ["6.2"] },
    { "id": 149, "tasks": ["6.3"] },
    { "id": 150, "tasks": ["6.4"] },
    { "id": 151, "tasks": ["6.5"] },
    { "id": 152, "tasks": ["6.6"] },
    { "id": 153, "tasks": ["6.7"] },
    { "id": 154, "tasks": ["6.8"] },
    { "id": 155, "tasks": ["6.9"] },
    { "id": 156, "tasks": ["6.10"] },
    { "id": 157, "tasks": ["6.11"] },
    { "id": 158, "tasks": ["6.12"] },
    { "id": 159, "tasks": ["6.13"] },
    { "id": 160, "tasks": ["6.14"] },
    { "id": 161, "tasks": ["6.15"] },
    { "id": 162, "tasks": ["6.16"] },
    { "id": 163, "tasks": ["6.17"] },
    { "id": 164, "tasks": ["6.18"] },
    { "id": 165, "tasks": ["6.19"] },
    { "id": 166, "tasks": ["6.20"] },
    { "id": 167, "tasks": ["7.1"] },
    { "id": 168, "tasks": ["7.2"] },
    { "id": 169, "tasks": ["7.3"] },
    { "id": 170, "tasks": ["7.4"] },
    { "id": 171, "tasks": ["7.5"] },
    { "id": 172, "tasks": ["7.6"] },
    { "id": 173, "tasks": ["7.7"] },
    { "id": 174, "tasks": ["7.8"] }
  ]
}
```
