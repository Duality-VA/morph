# Requirements Document

Feature: plugin-mode, Jira MOR-27 "AI panel: right-hand side panel for the plugin-creating assistant", Plugin-mode part.

## Introduction

Morph's claim is that every view is a plugin and that the assistant can create a view and then change it. The panel and Assist mode from `.kiro/specs/ai-panel/` work. Plugin mode does not deliver the claim yet. The assistant can write one simple list plugin, but follow-up requests such as "add a new column to this list" or "for folders, the size column should show item counts" fail. This spec makes Plugin mode a full plugin workspace, widens the view API so that generated views can show real structure, and adds host-side readers so that a scraper can pull fields out of spreadsheets, documents, images and folders.

Judges bring their own folders, their own file types and their own API key (an OpenAI-compatible key or a free Gemini key). The design must therefore work in general. Nothing in the Rust code may know what a bill, a game, a note or a git repository is, and the demo fixtures may not be the only inputs that work.

### Building blocks, not domain features

The guiding principle of this spec is that the host provides a small set of general, carefully tuned building blocks and Lua plugins combine them into very different behaviour per case. The host holds no domain logic. The building blocks are: the Readers (`doc.read`), in-folder discovery (`fs.find`), the `file` field, images, the byte functions `hash.*` and `zlib.*`, declared permissions such as hidden-entry access, and the user-click actions `action.open_uri` and `action.open_with`. There is no git API and no web fetch in the host. When a new case needs something these blocks cannot express, the answer is a new general block in the public API, never a domain shortcut (`product.md`).

Two worked examples show the principle:

1. **Games folder.** One subfolder per game, each with a poster and an `info.json`. A Folder_Scraper finds the poster with `fs.find`, returns it as a `file` field, reads `info.json` with `doc.read`, and the view draws a poster wall in the Cards_Template with a `Launch` button that opens the game's `steam:` URI through `action.open_uri` (Requirements 32 to 37).
2. **Projects folder.** One subfolder per software project. The Projects_Example draws a table with Name, Branch, Commit, Last commit, Dirty and an `Open in editor` button. Every value is computed in pure Lua by a Folder_Scraper that reads git's own files: `.git/HEAD`, the refs, the last line of `.git/logs/HEAD`, and `.git/index` parsed with `string.unpack` and compared with the working tree, confirming a mismatch with `hash.sha1`. Reading `.git` needs the Hidden_Entries_Permission, and the button uses `action.open_with(id, "editor")` (Requirements 45 to 50).

### Why follow-up edits fail today

These causes were found in the code on 2026-12-01 and each is addressed by a requirement below:

1. **The install record lives for one Turn.** `GatedEnvironment::new` (`crates/ai-host/src/gate.rs`, "the policy of one Turn") creates the `installs` map that turns a second `propose_plugin` call into a Repair_Attempt. In the next Turn the map is empty, so `tools::plugin::validate` gets the installed id in `known_ids` and returns `Duplicate`. Any edit requested in a later message fails. Addressed by Requirements 9 and 12.
2. **A loaded plugin cannot be replaced.** `duplicate_decision` (`crates/plugin-host/src/runtime.rs`) replaces a runtime-added plugin only while its status is `Failed`, and never replaces a startup plugin. Rewriting the files of a plugin that loaded therefore ends with "a plugin with this id is already registered". Addressed by Requirement 12.
3. **Every edit resends the whole package.** `propose_plugin` takes the full text of every file (`ProposePluginArgs.files`, up to 256 KiB). A one-line column change costs the whole plugin in output tokens, which breaks free-tier rate limits. Addressed by Requirements 3 and 4.
4. **The model cannot see the plugin it is editing.** The read Tools are scoped to the Location (ai-panel Requirement 16). The User_Plugin_Directory lies outside the Scope, so every read of a plugin file needs an Approval_Card. Addressed by Requirement 3.
5. **The instructions are wrong and incomplete.** `crates/ai-host/instructions/plugin-api.md` gives `fs.list(id, { limit = 2000 })`, but `fs_api.rs` refuses a `limit` above 1,000. It also says binary files are refused by `fs.read`, which `fs_api.rs` does not do. It does not document scrapers, field types, `fields.<name>` column references or groups (view.md §6.1, §6.4), so the model has no documented way to show an item count for a folder: the `size` cell of a folder is empty and a template column can show only built-in or scraped fields. Addressed by Requirements 8, 23 and 32.
6. **The model never sees the result.** The model receives load diagnostics only when the load fails, and never sees what the view rendered. Addressed by Requirements 5, 6 and 9.

### Pipeline

A view is produced by three stages. A **Reader** is host code in `plugin-host` that extracts structured content from one file: sheets and cells, text, metadata. A **Scraper** is plugin Lua code that decides which fields to pull out of a file or a whole folder, using the Readers and `fs`. A **View** renders the entries and their fields with token-styled templates and primitives. Lua never receives Iced types, because Lua values cannot carry them and plugin.md §10.1 allows tokens only. This spec widens the token-based vocabulary instead.

### Relation to other specs

- This spec replaces the Plugin-mode flow of `.kiro/specs/ai-panel/requirements.md`: Requirement 24 (Plugin mode flow), the Plugin-mode tool list of Requirement 10.7, the install-card rule of Requirement 18.5, and the `Replace` rule of Requirement 25.7. That spec's files stay unchanged. Every other ai-panel requirement, including the Panel, Assist mode, the Permission_Gate rules, the Privacy_Log, the Tool_Log, redaction and the Turn_Budget, still applies to Plugin mode.
- `docs/specs/plugin.md` stays the plugin contract. Each API addition here is written back into it (Requirement 42).
- The engine already has `Vfs::write_file` with `WriteMode::CreateNew` and `WriteMode::Replace` (engine.md §5.9). This spec adds no engine capability.

### Proposed defaults

Values that the discussion did not fix are marked "(proposed default PD-n)" and collected in "Decisions" at the end. The design may change each one and must record the final value.

## Features and checkpoints

The requirements are grouped into nine features. Features F1 to F7 are built in order. F8 (demo and judge readiness) and F9 (documentation and tests) cut across all of them: each checkpoint includes the F8 and F9 work for the features it completes. Every checkpoint is a valid stopping point for the submission. At a checkpoint the Quality_Gates pass, the README states only what works at that point (hackathon claims policy), and the demo can be recorded from what is built.

| Checkpoint | Features complete | What works end to end | Demo value |
|---|---|---|---|
| CP0 (today) | ai-panel spec | The Panel, Assist mode, one-shot `propose_plugin` | A list plugin appears in the view switcher; edits fail |
| CP1 | F1, plus the F8 and F9 slices for F1 | In the Plugin-mode chat, the model creates a plugin from a starter, edits single files with patches, sees diagnostics and a preview after each edit, and fixes its own errors. Follow-up messages in later Turns edit the same plugin. "Add a column" works. "Show item counts for folders" works through a scraper that calls `fs.list` on folder entries (Requirement 32.1 confirms that `wants` sees folders). Save asks once and installs or replaces the plugin without a restart. Bundled plugins can be forked. | The core claim: the AI creates a view and then changes it, in two or more messages |
| CP2 | CP1 + F2 | Plugin mode becomes a project workspace: a landing screen with every plugin and its origin, starter prompts, a project header with Draft, Saved or Unsaved changes, Save, Revert and Close, project events in the timeline, and the draft drawn live in the real view area with a hot reload after each edit. Reopening a plugin later continues its project and conversation. | The view changes on screen while the user chats |
| CP3 | CP2 + F3 | Generated views gain formatted columns (size, count, date, money, percent), conditional cell tones such as Overdue in red, computed status columns, host-side grouping and sorting, a built-in `child_count` field, a `cards` template, a summary strip and wider layout tokens. The default explorer looks and behaves as before. | Views that look designed, not like a raw list |
| CP4 | CP3 + F4 | `doc.read` gives scrapers spreadsheets (xlsx, csv), text, Markdown, JSON, image metadata, docx and PDF metadata and text, and reports unknown types honestly. The byte building blocks `hash.sha1`, `hash.sha256`, `hash.md5` and `zlib.inflate` are available to every plugin. The scripted bills demo runs end to end: vendor, amount and due date from Excel bills, sorted by due date, Overdue in red, shown as cards, saved. | The main demo flow on real Excel files |
| CP5 | CP4 + F5 + F6 | Folder scrapers find files inside each subfolder (`fs.find`), a `file` field references an entry such as a poster, and views draw images through a bounded thumbnail cache, in `ui.image` and in the image slot of `cards`. A plugin that declares and is granted the Hidden_Entries_Permission can read hidden entries such as `.git` inside its scraper. The Projects_Example shows Name, Branch, Commit, Last commit and Dirty for the `projects/` fixture. | The games folder as a poster wall; the projects folder as a git table |
| CP6 | CP5 + F7 | A view button can open an allowlisted URI (`steam`, `http`, `https`) on a user click, with the URI shown to the user first. A view button can open an entry in the user's editor through `action.open_with(id, "editor")`, with the resolved application shown first. | "Launch" buttons in a games view; "Open in editor" buttons in a projects view |
| CP7 | CP6 + the rest of F8 and F9 | The fixture folders, the prompt checklist run against two real models, the demo script, the README for judges and every documentation write-back are complete. | The submission |

Features:

| Feature | Name | Requirements |
|---|---|---|
| F1 | Model tooling for plugin projects | 1–12 |
| F2 | Plugin mode as a project workspace | 13–19 |
| F3 | View API upgrades | 20–27 |
| F4 | Readers and byte building blocks | 28–31, 45–46 |
| F5 | Folder scrapers, in-folder discovery and hidden-entry access | 32–33, 47–48 |
| F6 | Images in views | 34–36 |
| F7 | URI and application integrations | 37, 49–50 |
| F8 | Demo and judge readiness | 38–41 |
| F9 | Documentation, tests and constraints | 42–44 |

Requirements 45 to 50 were added after the first approval. They are placed under the heading of their feature, so the requirement numbers are not in file order.

## Glossary

- **Repository**, **Shell**, **Engine**, **Frame**, **Frame_State**, **Plugin_Host**, **Assistant_Host**, **Panel**, **Panel_State**, **Panel_Screen**, **Chat**, **Connection**, **Active_Connection**, **Provider**, **Provider_Client**, **Fake_Model**, **Conversation**, **Message**, **Turn**, **Agent_Loop**, **Mode**, **Tool**, **Step**, **Step_Summary**, **Capability**, **Scope_Folder**, **Permission_Gate**, **Approval_Card**, **Privacy_Log**, **Tool_Log**, **Turn_Budget**, **Redactor**, **Chat_Store**, **Chat_File**, **Data_Directory**, **User_Plugin_Directory**, **Instruction_Set**, **Plugin_Skills**: as defined in `.kiro/specs/ai-panel/requirements.md`.
- **Update_Function**, **Async_Runtime**, **UI_Thread**, **App_State**, **Location**, **Selection**, **Opener**, **Settings_File**, **Config_Directory**, **Plugin_Runtime**, **Plugin_Directories**, **Location_API**, **Location_Session**, **Session_Id**, **Quality_Gates**, **Windows_Machine**, **Windows_VM**, **Recording_Vfs**, **E2E_Suite**, **Fake_Provider**, **Responses**: as defined in `.kiro/specs/app-shell/requirements.md`.
- **Plugin_Worker**: the OS thread that owns one plugin's Lua state (plugin.md §13).
- **Bundled_Directory**: the first Plugin_Directory, holding the plugins shipped with Morph (`plugins/` in development, next to the executable in a release; integration.md §4).
- **Plugin_Origin**: where a plugin comes from, shown as a badge: `Bundled` (found in the Bundled_Directory), `Generated` (created or forked by the assistant, as recorded by the Project_Store), or `Yours` (found in the User_Plugin_Directory and not recorded as generated).
- **Plugin_Project**: the assistant's working state for one plugin id: the Draft, the Project_Conversation, the Project_Status and the project record in the Project_Store.
- **Draft**: the editable copy of one plugin's files in the Draft_Directory.
- **Draft_Directory**: `<Data_Directory>/plugin-drafts/<id>/` (proposed default PD-1), private to Morph and outside every Plugin_Directory.
- **Draft_Plugin**: the Draft loaded into the Plugin_Runtime as a development plugin, so its views can be drawn in the view area.
- **Saved_Plugin**: the plugin at `<User_Plugin_Directory>/<id>/` that the Plugin_Runtime loads as a normal plugin.
- **Project_Status**: `Draft` (never saved), `Saved` (the Draft equals the Saved_Plugin) or `Unsaved changes` (the Draft differs from the Saved_Plugin).
- **Project_Store**: the Shell component that keeps one record per Plugin_Project at `<Data_Directory>/plugin-projects/<id>.json`: the plugin id, the Plugin_Origin, the fork source if any, the Project_Conversation id, and the content hash of the last saved files.
- **Project_Conversation**: the one Conversation that belongs to a Plugin_Project.
- **Project_Event**: a timeline item that records a change to the Plugin_Project, such as `Edited views/table.lua: added column "Items"`.
- **Plugin_Landing**: the Panel_Screen of Plugin mode that lists every plugin and starts or opens a Plugin_Project.
- **Project_Screen**: the Panel_Screen of an open Plugin_Project: the project header, the Chat timeline and the composer.
- **Starter**: a built-in plugin template that `create_plugin` copies into a new Draft: `table`, `tree`, `grid`, `cards`, `blank` or, from CP5, `projects`.
- **Starter_Prompt**: a suggested first message shown on the Plugin_Landing.
- **Edit_Tool**: one of `write_plugin_file`, `patch_plugin_file`, `delete_plugin_file`, `rename_plugin_file` and `set_manifest`.
- **Draft_Reload**: the Shell's reload of the Draft_Plugin after an Edit_Tool changes the Draft.
- **Edit_Report**: the compact result an Edit_Tool returns after the Draft_Reload: the change, the reload outcome, the structured diagnostics and the Preview_Summary.
- **Structured_Diagnostic**: one diagnostic with a severity, a plugin-relative file path, a line number when known, the phase, and a message.
- **Preview_Worker**: a Plugin_Worker started only to run `preview_render` or `test_scraper` on the Draft, and stopped afterwards.
- **Preview_Summary**: the bounded text summary of one view's render: the template kind, the columns or tile fields, the row count, the cell values of the first rows, and the diagnostics.
- **API_Reference**: the built-in plugin API documentation, split by topic, that the model reads with `api_reference(topic)`.
- **Reader**: a host function in `plugin-host` that reads one file through the Engine and returns a Reader_Result.
- **Reader_Result**: the Lua table `{ kind, meta, text, tables }` that `doc.read` returns.
- **Reader_Kind**: one of `spreadsheet`, `pdf`, `docx`, `image`, `text`, `json`, `archive` or `unknown`.
- **Folder_Scraper**: a scraper whose `wants` accepts folder entries and whose `run` reads inside the folder.
- **File_Field**: a scraped field of type `file`, whose value is a Session_Id of an entry inside the scraped folder or equal to the scraped file.
- **Child_Count**: the number of visible entries directly inside a folder, computed by the host.
- **Column_Format**: the `format` property of a column or a card field.
- **Cell_Rule**: a host-evaluated condition on a field value that sets a cell's tone, badge or text.
- **Computed_Column**: a column whose text and tone come from Cell_Rules over another field, not from a field directly.
- **Cards_Template**: the new `ui.cards` template.
- **Summary_Strip**: the totals row that a template draws above its entries from its `summary` property.
- **Layout_Props**: the token-based sizing and alignment properties of Requirement 26.
- **Thumbnail_Cache**: the bounded in-memory cache of decoded, downscaled images.
- **Uri_Action**: the reserved action `host.open_uri` that `action.open_uri(uri)` builds.
- **Uri_Allowlist**: the URI schemes a Uri_Action may open.
- **Fixture_Folders**: the sample folders of Requirement 38.
- **Prompt_Checklist**: the fixed list of judge-style prompts of Requirement 39.
- **Demo_Script**: the scripted demo flow of Requirement 40.
- **Building_Block**: a general, domain-agnostic host function, field type, primitive, permission or action that plugins combine; the host offers building blocks and no domain logic.
- **Byte_Blocks**: the pure Lua namespaces `hash` (digests of byte strings, Requirement 45) and `zlib` (bounded decompression, Requirement 46).
- **Permission**: a named capability that a plugin declares in the `permissions` list of its manifest and that has effect only while the user has granted it to that plugin.
- **Permission_Grant**: the user's recorded decision that one plugin id may use one declared Permission, kept in the Grant_Store until the user revokes it.
- **Grant_Store**: the Shell component that keeps the Permission_Grants at `<Data_Directory>/plugin-grants.json` (proposed default PD-28).
- **Hidden_Entries_Permission**: the Permission `hidden_entries`, which lets `fs.list`, `fs.find` and `fs.stat` return hidden entries inside `scrape.run` and `update` when called with `include_hidden = true` (Requirement 47).
- **Role**: a named kind of application that a plugin may ask the Shell to open an entry with, such as `editor`; a plugin names a Role and never a program, command or path.
- **Open_With_Action**: the reserved action `host.open_with` that `action.open_with(id, role)` builds.
- **Row_Button_Column**: a table or tree column that the host draws as one button per row, declared with `button = { label, <action> }` instead of a `field`, where the action is `open_with`, `open_uri` or `open` and applies to the pressed row's entry (Requirement 49.10); a general Building_Block, because rows are drawn by the host and a plugin cannot place a per-row `ui.button`.
- **Role_Resolver**: the Shell component that maps a Role to exactly one installed application by the fixed order of Requirement 50.
- **Resolved_Application**: the one application the Role_Resolver chose for a Role, with its display name and executable path, or none.
- **Projects_Example**: the worked example plugin of Requirement 48 that shows a folder of git projects as a table, computed in Lua from git's files.
- **Project_Repository**: a subfolder of the Location that contains a `.git` folder or a `.git` file, as seen by the Projects_Example. The term is used only in the example; the host has no such concept.
- **Dirty_Cap**: the largest number of tracked files for which the Projects_Example compares the git index with the working tree (proposed default PD-23).

## Requirements

### Requirement 1: [F1] Plugin-mode tool set

**User Story:** As a user in Plugin mode, I want the assistant to have project tools instead of one all-or-nothing install call, so that small changes stay small.

#### Acceptance Criteria

1. WHILE the Mode is `Plugin`, THE Agent_Loop SHALL offer the model the read Tools of ai-panel Requirement 15 (`list_folder`, `stat`, `read_file`, `find`, `summarize`, `search_text`, `disk_space`) and the Tools `list_plugins`, `create_plugin`, `open_plugin`, `fork_plugin`, `list_plugin_files`, `read_plugin_file`, `write_plugin_file`, `patch_plugin_file`, `delete_plugin_file`, `rename_plugin_file`, `set_manifest`, `get_diagnostics`, `validate_plugin`, `preview_render`, `sample_data`, `peek_file`, `peek_folder`, `test_scraper`, `api_reference`, `save_plugin`, `discard_draft` and `delete_plugin`.
2. WHILE the Mode is `Plugin`, THE Agent_Loop SHALL offer no `propose_plugin` and no `propose_plan` Tool.
3. THE Assistant_Host SHALL generate the schema of every Tool of criterion 1 from the Rust type of its arguments with `deny_unknown_fields`, canonicalised as `tools::canonical_schema` does today.
4. THE Assistant_Host SHALL keep every Tool description of criterion 1 at 300 characters or fewer, and the canonical schemas of all Plugin-mode Tools together at 16 KiB or fewer (proposed default PD-2), and a test SHALL fail when either bound is broken.
5. THE Shell SHALL cut every Plugin-mode Tool result to 4 KiB (proposed default PD-3), ending a cut result with `… <n> more bytes; ask for a narrower range`.
6. THE Assistant_Host SHALL add the Capability `EditDraft` for Tools that change only a Draft, and SHALL map `save_plugin` and `delete_plugin` to `WritePlugin`.
7. THE Permission_Gate SHALL allow an `EditDraft` request without an Approval_Card only when every target lies inside the Draft_Directory of the open Plugin_Project.
8. THE Permission_Gate SHALL refuse an `EditDraft` or `WritePlugin` request from a Turn whose Mode is `Assist`.
9. WHEN a Plugin-mode Tool needs an open Plugin_Project and none is open, THE Agent_Loop SHALL return `No plugin project is open. Call create_plugin, open_plugin or fork_plugin first.` as the Tool result.

### Requirement 2: [F1] Plugin inventory and project tools

**User Story:** As a user, I want the assistant to know which plugins exist and to start, open, fork or delete one, so that I can improve an existing view instead of always getting a new one.

#### Acceptance Criteria

1. WHEN the model calls `list_plugins`, THE Shell SHALL return one line per plugin the Plugin_Runtime knows, sorted by id, with the id, the name, the Plugin_Origin, the load status, the view ids with their titles, and whether a Draft exists for it.
2. WHEN the model calls `create_plugin(id, name, starter)`, THE Shell SHALL check the id against plugin.md §5.2, copy the chosen Starter into a new Draft_Directory with the manifest's `id` and `name` set, open the new Plugin_Project, and run a Draft_Reload.
3. IF the id of `create_plugin` or `fork_plugin` is not a valid plugin id, is known to the Plugin_Runtime, or names an existing Draft_Directory or an entry in the User_Plugin_Directory, THEN THE Shell SHALL return the reason to the model and change nothing.
4. THE Starters SHALL each produce a plugin that loads without diagnostics and offers one view: `table` (a `ui.table` with name, size, kind and modified), `tree` (a `ui.tree` with the same columns), `grid` (a `ui.grid` titled by name), `cards` (a `ui.cards` with name, size and modified), and `blank` (a `ui.column` with one `ui.text`), each for every folder; and, from CP5, `projects` (the Projects_Example of Requirement 48), for every folder that holds at least one subfolder.
5. THE Starters SHALL score 50 in `matches` for every folder that criterion 4 names for them (proposed default PD-4), so that a Saved_Plugin wins over the default explorer's score of 1 without a manual choice.
6. WHEN the model calls `open_plugin(id)` for a plugin whose Plugin_Origin is `Yours` or `Generated`, THE Shell SHALL open its Plugin_Project, creating the Draft as a copy of the Saved_Plugin's files when no Draft exists, and keeping an existing Draft otherwise.
7. IF the model calls `open_plugin(id)` for a `Bundled` plugin, THEN THE Shell SHALL return `<id> is bundled and read-only. Use fork_plugin to edit a copy.` and open nothing.
8. WHEN the model calls `fork_plugin(source, new_id)`, THE Shell SHALL copy the source plugin's package files into a new Draft_Directory named `new_id`, set the manifest `id` to `new_id` and its `name` to `<source name> (copy)`, record the fork source in the Project_Store, and open the new Plugin_Project.
9. WHEN the model calls `delete_plugin(id)` for a `Yours` or `Generated` plugin, THE Panel SHALL show an Approval_Card `Delete plugin <id>` naming the folder, with only `Approve` and `Deny`.
10. WHEN a `delete_plugin` card is approved, THE Shell SHALL remove the plugin from the Plugin_Runtime, move `<User_Plugin_Directory>/<id>/` to the Trash through `Vfs::start`, and keep the Draft and the Project_Conversation.
11. IF the Trash is not available for the User_Plugin_Directory, THEN THE Shell SHALL report `This location has no Trash` and leave the plugin in place and loaded.
12. IF `delete_plugin` names a `Bundled` plugin, THEN THE Shell SHALL refuse with `Bundled plugins cannot be deleted`.

### Requirement 3: [F1] Draft file tools

**User Story:** As a user, I want the assistant to read and change single files of the plugin it is editing, so that an edit costs a few lines and not the whole plugin.

#### Acceptance Criteria

1. THE Draft file tools SHALL accept only plugin-relative paths of the plugin package shape: `plugin.toml`, `init.lua`, `README.md` and `views/<name>.lua` with `<name>` matching `[a-z0-9-]` of 1–64 characters, as `tools::plugin::allowed_path` accepts today.
2. IF a Draft file tool receives a path outside criterion 1, including an absolute path, a `..` component or a backslash, THEN THE Shell SHALL return `Path not allowed in a plugin: <path>` and touch no file.
3. WHEN the model calls `list_plugin_files`, THE Shell SHALL return every file of the Draft sorted by path, with its size in bytes and its line count.
4. WHEN the model calls `read_plugin_file(path, start_line, end_line)`, THE Shell SHALL return the requested lines of the Draft file prefixed with their 1-based line numbers, at most 200 lines per call (proposed default PD-5), and the total line count.
5. WHEN the model calls `write_plugin_file(path, content)`, THE Shell SHALL write the content to the Draft file with `Vfs::write_file` in mode `Replace`, or `CreateNew` when the file does not exist, creating `views/` when needed.
6. THE Shell SHALL refuse a Draft write that would make the Draft larger than 32 files or 256 KiB in total (proposed default PD-6, the limits of `tools::plugin`), and SHALL return the limit that was reached.
7. WHEN the model calls `delete_plugin_file(path)`, THE Shell SHALL remove the Draft file, and IF the path is `plugin.toml` or the manifest's entry file, THEN THE Shell SHALL refuse with `<path> is required`.
8. WHEN the model calls `rename_plugin_file(from, to)`, THE Shell SHALL rename the Draft file when `to` is a free allowed path, and SHALL return `<to> already exists` otherwise.
9. WHEN the model calls `set_manifest` with any of `name`, `version`, `description` and `permissions`, THE Shell SHALL rewrite those keys of the Draft's `plugin.toml`, keep every other key and the TOML comments, and validate the result with the manifest rules of plugin.md §5.2 and, for `permissions`, Requirement 47.
10. IF `set_manifest` would produce a manifest that fails validation, THEN THE Shell SHALL leave `plugin.toml` unchanged and return the validation message.
11. THE `set_manifest` Tool SHALL accept no `id`, `api_version` or `entry` argument, so that a project's id changes only through `fork_plugin`.
12. WHEN an Edit_Tool changes the Draft, THE Shell SHALL record the change as a Project_Event and run the Draft_Reload of Requirement 9.

### Requirement 4: [F1] Patch semantics

**User Story:** As a user on a free-tier key, I want the assistant to change a plugin by exact text replacement, so that each edit is small and either applies exactly or fails clearly.

#### Acceptance Criteria

1. WHEN the model calls `patch_plugin_file(path, search, replace)` and `search` occurs exactly once in the Draft file, THE Shell SHALL replace that occurrence with `replace` and leave every other byte of the file unchanged.
2. IF `search` is empty, THEN THE Shell SHALL refuse the patch with `search must not be empty`.
3. IF `search` does not occur in the file, THEN THE Shell SHALL leave the file unchanged and return `No match for search in <path>`, followed by the line numbers and text of at most 3 lines that share the longest common substring with the first line of `search` (proposed default PD-7).
4. IF `search` occurs more than once in the file, THEN THE Shell SHALL leave the file unchanged and return `search matches <n> times in <path> (lines <a>, <b>, …); include more context`.
5. THE Shell SHALL compare `search` with the file bytes exactly, after converting CRLF line ends in both the file and `search` to LF, and SHALL write the patched file with the line ends the file had before.
6. THE `patch_plugin_file` Tool SHALL accept a list of at most 16 `{ search, replace }` edits for one file and SHALL apply them in order to the result of the previous edit, applying none when any edit fails criteria 2 to 4.
7. FOR ALL file texts and edits, a successful patch SHALL produce `prefix + replace + suffix`, where `prefix + search + suffix` is the original text and `search` occurs exactly once in it (property).
8. FOR ALL file texts and edits that fail criteria 2 to 4, the file after the call SHALL equal the file before it (property).

### Requirement 5: [F1] Validation and diagnostics

**User Story:** As a user, I want the assistant to check its own plugin before I see it, so that it fixes errors instead of handing them to me.

#### Acceptance Criteria

1. WHEN the model calls `validate_plugin`, THE Shell SHALL check, without running plugin code on the Plugin_Worker that draws the view area: the manifest rules of plugin.md §5.2, that every Lua file of the Draft compiles under Lua 5.4, that every `require` names a module of the Draft, and the view contract of plugin.md §6 after a Load in a Preview_Worker.
2. THE `validate_plugin` result SHALL list each problem as a Structured_Diagnostic and SHALL end with `ok` when there is none.
3. WHEN the model calls `get_diagnostics`, THE Shell SHALL return the newest Structured_Diagnostics of the Draft_Plugin from the Plugin_Host diagnostic buffer, at most 20, newest first, each with severity, file, line, phase and message.
4. THE Plugin_Host SHALL derive the file and line of a Structured_Diagnostic from the Lua chunk name and line of the error, which the sandbox sets to `@<plugin-relative path>` (`sandbox.rs`), and SHALL report no line when the error has none.
5. THE Structured_Diagnostics SHALL contain no native path outside the Draft_Directory and no Lua traceback line from host code, so that the model sees plugin-relative locations only.

### Requirement 6: [F1] Preview and sample data

**User Story:** As a user, I want the assistant to see what its view shows for my folder, so that it can tell whether a column is empty or wrong.

#### Acceptance Criteria

1. WHEN the model calls `preview_render(view_id)`, THE Shell SHALL start a Preview_Worker for the Draft, run `matches`, `init` and `render` for that view against the current Location's entries and scraped fields, stop the Preview_Worker, and return the Preview_Summary.
2. THE Preview_Summary SHALL state the `matches` score, the template kind, the columns with their labels, field references and formats (or the tile fields of a grid or cards), the number of entries shown, the groups with their counts, and the cell text of the first 5 entries in display order (proposed default PD-8), formatted as the host would draw it.
3. WHEN a column of the Preview_Summary is empty for every shown entry, THE Preview_Summary SHALL say `column "<label>" is empty for all <n> shown entries`.
4. IF `matches`, `init` or `render` fails or breaks a budget in the Preview_Worker, THEN THE Preview_Summary SHALL contain the Structured_Diagnostic instead of the render part.
5. THE Preview_Worker SHALL run with the sandbox, budgets and API of plugin.md §11, §12 and §14 and SHALL perform no write.
6. WHEN the model calls `sample_data(n)`, THE Shell SHALL return the first `n` visible entries of the current Location in listing order, `n` from 1 to 20 with 5 as default (proposed default PD-8), each with name, kind, ext, size, modified, Child_Count where known, and the scraped fields of the Draft_Plugin.
7. THE Permission_Gate SHALL classify `preview_render` and `sample_data` as `ReadContents` when their result contains scraped fields, and the Shell SHALL record those results in the Privacy_Log.
8. WHEN `preview_render` runs while the Location has more than 5,000 entries, THE Shell SHALL render against the first 5,000 visible entries and say so in the Preview_Summary.

### Requirement 7: [F1] Content inspection tools

**User Story:** As a user, I want the assistant to look at what my files contain the way a scraper would, so that it builds fields that exist instead of guessing.

#### Acceptance Criteria

1. WHEN the model calls `peek_file(path)`, THE Shell SHALL run the Reader for that file on the Async_Runtime and return the Reader_Result in the bounded text form of Requirement 29, cut to the limit of Requirement 1.5.
2. WHILE the Readers of F4 are not built, THE `peek_file` Tool SHALL return kind `text` with the first 2 KiB for a file that is valid UTF-8 without a NUL byte, and kind `unknown` with the size otherwise.
3. WHEN the model calls `peek_folder(path)`, THE Shell SHALL return the folder's entry counts by kind and by extension, its first 20 entry names in name order, and for each extension the first name that has it.
4. WHEN the model calls `test_scraper(paths)` with at most 10 entries of the current Location (proposed default PD-9), THE Shell SHALL run the Draft's `wants` and `run` on each in a Preview_Worker and return, per entry, the `wants` result, the validated fields, the dropped fields with the reason, any Structured_Diagnostic, and the run time in milliseconds.
5. THE `peek_file`, `peek_folder` and `test_scraper` Tools SHALL apply the Scope, hidden-file and symlink rules of ai-panel Requirement 16, SHALL count returned content against the Turn's content budget, and SHALL record each file whose content-derived data is sent in the Privacy_Log.

### Requirement 8: [F1] API reference on demand

**User Story:** As a user on a free-tier key, I want the assistant to fetch only the API documentation it needs, so that each request stays small and the documentation stays correct.

#### Acceptance Criteria

1. THE Assistant_Host SHALL compile the API_Reference into the binary as one Markdown section per topic: `package`, `manifest`, `view`, `ctx-data`, `templates`, `primitives`, `actions`, `fs`, `doc`, `scrape`, `fmt`, `budgets` and `examples` (proposed default PD-10), and, from the checkpoint that adds each namespace, `hash`, `zlib` and `permissions`, with `action.open_with` and its Roles documented in `actions`.
2. WHEN the model calls `api_reference(topic)`, THE Assistant_Host SHALL return that topic's section, and WHEN the topic is unknown, SHALL return the list of topics.
3. WHILE the Mode is `Plugin`, THE Instruction_Set SHALL contain the Plugin-mode workflow (open or create a project, inspect data, edit with patches, read the Edit_Report, preview, ask the user to save), the list of API_Reference topics, and a summary of the API of at most 8 KiB in total (proposed default PD-11), instead of the full `plugin-api.md` and `plugin-sandbox.md` texts.
4. THE API_Reference SHALL state the limits the host enforces with the values of the code, including `fs.list` `limit` 1 to 1,000 (default 500), `fs.read` at most 1 MiB per call, the scraper field types and limits of plugin.md §9.1, the budgets of plugin.md §14, and, once added, the input bounds of `hash.*` (Requirement 45.3) and the output and ratio bounds of `zlib.*` (Requirement 46.3).
5. THE Repository SHALL contain a test in `crates/app/tests/` that fails when a function registered in the Lua namespaces `fs`, `ui`, `action`, `fmt`, `log`, `doc`, `hash`, `zlib` or `host` is missing from the API_Reference, or when the API_Reference names a function the Plugin_Host does not register.
6. THE Repository SHALL contain a test that fails when a numeric limit stated in the API_Reference differs from the constant the Plugin_Host enforces, for at least the limits of criterion 4.
7. THE API_Reference `examples` topic SHALL contain, as complete working code, a folder item-count column, a scraped spreadsheet column, a computed status column with a danger tone, and a cards view; a test SHALL load each example in the Plugin_Host and fail when it produces a diagnostic.

### Requirement 9: [F1] Self-repair loop and follow-up requests

**User Story:** As a user, I want every follow-up message to edit the same plugin and the assistant to see each edit's result, so that "add a column" just works.

#### Acceptance Criteria

1. WHEN an Edit_Tool changes the Draft, THE Shell SHALL run a Draft_Reload, wait for its load result, and return an Edit_Report as the Tool result.
2. THE Edit_Report SHALL contain one line naming the change (for example `patched views/table.lua: 1 edit, +3 −0 lines`), the reload outcome (`reloaded: 0 errors` or `reload failed`), at most 10 Structured_Diagnostics, and the Preview_Summary of the view on screen or of the Draft's first view.
3. WHEN several Edit_Tools run in one model response, THE Shell SHALL run one Draft_Reload after the last of them, and SHALL attach the Edit_Report to the last Tool result and `applied; see the report of the last edit` to the others.
4. WHILE a Plugin_Project is open, THE Agent_Loop SHALL let a Turn of any later Message edit the same Draft, so that the edit permission belongs to the Plugin_Project and not to one Turn.
5. THE Agent_Loop SHALL bound the Tool calls of one Turn by the Turn_Budget of ai-panel Requirement 22 (32 Tool calls), and WHEN the budget ends while the last Edit_Report has errors, THE Panel SHALL show the error card of ai-panel Requirement 22.2 together with the newest Structured_Diagnostics.
6. THE Instruction_Set SHALL tell the model to fix every error an Edit_Report reports before it replies, to check the Preview_Summary against the user's request, and to say what it changed in one or two sentences.
7. WHEN a Turn ends, THE Shell SHALL keep the Draft and the Draft_Plugin as they are, so that a failed Turn never discards the user's earlier working version.

### Requirement 10: [F1] Save, revert and discard

**User Story:** As a user, I want one approval when I save, and the ability to throw changes away, so that my installed views change only when I say so.

#### Acceptance Criteria

1. WHEN the model calls `save_plugin` or the user presses Save in the project header, THE Panel SHALL show an Approval_Card `Save plugin <id>` listing the target folder `<User_Plugin_Directory>/<id>/` and each added, changed and removed file with its size, with only `Approve` and `Deny`.
2. IF `save_plugin` is called while `validate_plugin` reports an error, THEN THE Shell SHALL return the errors to the model and show no card.
3. WHEN a Save card is approved, THE Shell SHALL create `<User_Plugin_Directory>/<id>/` and `views/` with `Vfs::create_dir` when missing, write each added or changed file with `Vfs::write_file` in mode `Replace` (or `CreateNew` for a new file), and move each removed file to the Trash.
4. WHEN the files of an approved Save are written, THE Shell SHALL add the Saved_Plugin to the Plugin_Runtime, or replace the loaded one, with the capability of Requirement 12, so that its views appear in the view switcher without a restart.
5. WHEN a Save completes and the Saved_Plugin loads, THE Shell SHALL set the Project_Status to `Saved`, record the content hash in the Project_Store, and add the Project_Event `Saved`.
6. IF writing a file of an approved Save fails, THEN THE Shell SHALL stop, report the failed file with its short reason, keep the Draft unchanged, and leave the Project_Status `Unsaved changes`.
7. WHEN the user presses Revert and confirms, THE Shell SHALL replace the Draft with a copy of the Saved_Plugin's files and run a Draft_Reload; WHERE the project was never saved, THE Revert control SHALL be disabled.
8. WHEN the model calls `discard_draft` or the user discards a never-saved project and confirms, THE Shell SHALL remove the Draft_Directory and the Draft_Plugin and close the Plugin_Project, keeping the Project_Conversation in History.
9. THE Shell SHALL remove Draft files permanently only inside the Draft_Directory, because a Draft is Morph's own data; every removal under the User_Plugin_Directory SHALL go through the Trash.

### Requirement 11: [F1] Draft confinement

**User Story:** As a user, I want drafts to be unable to touch my files, so that edits without approval are safe.

#### Acceptance Criteria

1. THE Shell SHALL build every Draft path by joining the Draft_Directory with a path accepted by Requirement 3.1, with the Engine's path rules, and SHALL refuse any result whose normalised components do not start with the Draft_Directory's components.
2. THE Shell SHALL write under the User_Plugin_Directory only while running an approved Save or `delete_plugin` card, and only inside `<User_Plugin_Directory>/<id>/` for that card's id.
3. THE Shell SHALL never write into the Bundled_Directory or into the Repository's `plugins/` folder.
4. FOR ALL sequences of Plugin-mode Tool calls with arbitrary arguments, including paths with `..`, absolute paths, backslashes and ids of other plugins, every write the Shell performs SHALL lie inside the open project's Draft_Directory, or inside `<User_Plugin_Directory>/<id>/` during an approved card for that `<id>` (property).
5. THE Draft_Plugin SHALL run with the same sandbox, budgets and read-only API as every other plugin, so that a Draft cannot write files.

### Requirement 12: [F1] Plugin runtime capabilities for projects

**User Story:** As the Shell, I want the Plugin_Runtime to load drafts, replace saved plugins and remove plugins while running, so that projects never need a restart.

#### Acceptance Criteria

1. THE Plugin_Runtime SHALL provide a public Location_API method that loads a prepared Draft as the Draft_Plugin for a plugin id, replacing any earlier Draft_Plugin of that id, without a filesystem call on the calling thread.
2. WHILE a Draft_Plugin of a plugin id is loaded, THE Plugin_Runtime SHALL offer the Draft_Plugin's views in place of the Saved_Plugin's views of that id, mark them as drafts in `ViewInfo`, and offer each of them for the current Location whatever its `matches` score (proposed default PD-12).
3. WHEN the Draft_Plugin of a plugin id is unloaded, THE Plugin_Runtime SHALL stop its worker and offer the Saved_Plugin's views again.
4. THE Plugin_Runtime SHALL provide a public method that replaces a loaded plugin found in the User_Plugin_Directory or added at runtime with a newly prepared version of the same id, whatever its load status, and SHALL refuse it for a plugin found in the Bundled_Directory.
5. THE Plugin_Runtime SHALL provide a public method that removes a plugin found in the User_Plugin_Directory or added at runtime, stopping its worker, and SHALL report the updated offered list through `LocationEvent::ViewChosen`, falling back by plugin.md §8 step 3 when the active view disappears.
6. THE Plugin_Runtime SHALL apply worker generations (plugin.md §13) to every replacement and removal of criteria 1, 4 and 5, so that a late response from an old worker changes no status or view.
7. THE Plugin_Runtime SHALL provide a public method that runs `preview_render` or `test_scraper` in a Preview_Worker for a prepared Draft and returns the result through Responses, and SHALL include every Preview_Worker in `Runtime::shutdown_with_deadline`.
8. THE Plugin_Host SHALL record each plugin's Plugin_Directory of origin, so that the Shell can tell `Bundled` from the User_Plugin_Directory without comparing paths itself.
9. THE Plugin_Host SHALL cover criteria 1 to 8 with tests in `crates/plugin-host/tests/`, including one in which an edited Saved_Plugin that is `Loaded` is replaced and its new view appears in `Runtime::offered_views` without a restart.

### Requirement 13: [F2] Plugin landing screen

> **Amended 2026-12-02 after the first run with real prompts.** The Plugin_Landing is a project hub, like the start screen of a code editor. Criteria 1 and 2 now read as the Amendment below; criteria 3 to 8 stay, with `Fork to edit` renamed `Make my copy`. The list is grouped into `Built-in plugins` (Bundled) and then `My plugins` (Yours and Generated), each a bordered group with a count, so a row carries no origin badge or id: only the name, a one-line description (the view titles when there is none) and a `Draft` or `Failed` mark. The header and `New plugin` stay in place and the list scrolls.
>
> **Amendment.** WHEN the Mode switch is set to `Plugin` and no Plugin_Project is open, THE Panel SHALL show the Plugin_Landing: a centred column with an icon, the title `Build a view for any folder`, one sentence on what Plugin mode does, a `New plugin` button, and the plugin list of criterion 3. THE Plugin_Landing SHALL have no composer. THE Mode switch SHALL sit at the bottom centre of the Panel. A chat starts once a plugin is open or created, and the Project_Screen has the composer.

1. WHEN the Mode switch is set to `Plugin` and no Plugin_Project is open, THE Panel SHALL show the Plugin_Landing.
2. THE Plugin_Landing SHALL show, from top to bottom: a `New plugin` button, the Starter_Prompts, and the list of plugins.
3. THE plugin list SHALL show one row per plugin sorted by name, with the name, the id, the Plugin_Origin badge (`Bundled`, `Yours` or `Generated`), the view titles, a `Draft` mark when a Draft exists, and the row action `Open` for `Yours` and `Generated` plugins or `Fork to edit` for `Bundled` plugins.
4. WHEN `Open` is pressed, THE Shell SHALL open the Plugin_Project as `open_plugin` does and show the Project_Screen.
5. WHEN `Fork to edit` is pressed, THE Panel SHALL ask for the new id, prefilled with `<source-id>-copy` or the first free `<source-id>-copy-<n>`, and WHEN it is confirmed, THE Shell SHALL fork as `fork_plugin` does and show the Project_Screen.
6. WHEN `New plugin` is pressed, THE Panel SHALL ask for a name and a Starter, derive the id from the name (lowercase, runs of other characters replaced by `-`, cut to 64 characters, made unique with `-<n>`), create the project as `create_plugin` does, and show the Project_Screen.
7. THE Plugin_Landing SHALL list plugins whose load failed with their status `Failed` and keep `Open` available, so that a broken plugin can be repaired.
8. THE Plugin_Landing SHALL be fully usable without an Active_Connection, except that sending a Message shows the Empty_State of ai-panel Requirement 6.

### Requirement 14: [F2] Starter prompts

> **Amended 2026-12-02.** Starter_Prompts are no longer a list of buttons. The empty composer shows one of the Starter_Prompts (a Plugin-mode chat with no project open), or one of a set of edit examples (project open), or one of a set of Assist examples (Assist mode), as grey placeholder text. One example is chosen per conversation. Every example SHALL be a task the mode supports. Criteria 2 to 4 still apply to a prompt the user sends.

**User Story:** As a judge with my own folder, I want suggested requests, so that I can try the assistant in one click.

#### Acceptance Criteria

1. THE Plugin_Landing SHALL show these Starter_Prompts: `Group files by type`, `Show images as a grid`, `Extract data from these spreadsheets`, `Show folder item counts`, `Show documents with their titles and page counts`, `Make cards for each subfolder`, and, from CP5, `Show my projects with branch, last commit and dirty state`.
2. WHEN a Starter_Prompt is pressed, THE Panel SHALL start a new Plugin_Project conversation with that prompt as its first Message, and the model SHALL choose the Starter and the id.
3. THE Starter_Prompts SHALL depend on no fixture folder, so that each prompt produces a working view in any folder that contains matching files.
4. WHEN a Starter_Prompt's files are absent from the Location (for example no image files for `Show images as a grid`), THE Instruction_Set SHALL tell the model to say what it found and build the view anyway, without inventing fields.

### Requirement 15: [F2] Project screen

**User Story:** As a user, I want a project header with the state of my plugin and Save, Revert and Close, so that I always know whether my changes are installed.

#### Acceptance Criteria

1. WHILE a Plugin_Project is open, THE Panel SHALL show the Project_Screen: the Plugin-mode header of ai-panel Requirement 9.2, the project header, the Chat timeline and the composer.
2. THE project header SHALL show `<name> · <Project_Status>` with the Project_Status as `Draft`, `Saved` or `Unsaved changes`, and the buttons `Save`, `Revert` and `Close project`.
3. THE Shell SHALL compute the Project_Status by comparing the content hash of the Draft's files with the hash in the Project_Store after every Edit_Tool, Save and Revert.
4. WHILE the Project_Status is `Saved`, THE Panel SHALL disable `Save` and `Revert`.
5. WHEN `Close project` is pressed, THE Shell SHALL unload the Draft_Plugin, keep the Draft on disk, restore the view the Location showed before the project opened if it is still offered, and show the Plugin_Landing.
6. WHILE a Turn runs, THE Panel SHALL disable `Save`, `Revert` and `Close project`.
7. THE project header SHALL show the Draft_Plugin's load state as `0 errors` or `<n> errors`, and WHEN it is pressed, THE Panel SHALL list the Structured_Diagnostics.

### Requirement 16: [F2] Project events in the timeline

**User Story:** As a user, I want each change to my plugin shown as one short line in the chat, so that I can follow what the assistant did without reading code.

#### Acceptance Criteria

1. THE Panel SHALL show a Project_Event in the Chat timeline, in Conversation order, for each of: project created (`Plugin <id> created from the <starter> starter`), forked (`Forked <source> as <id>`), opened (`Opened <id>`), file edited (`Edited <path>: <summary>`), file added, removed or renamed, manifest changed, reload (`Reloaded: <n> errors`), preview (`Preview: <n> columns, <m> rows`), saved (`Saved`), reverted (`Reverted to the saved version`) and discarded.
2. THE Shell SHALL take the summary of a file-edit event from the Tool call's optional `label` argument when the model gives one of at most 60 characters, and otherwise from the change counts, such as `+3 −1 lines`.
3. WHEN a file-edit event is pressed, THE Panel SHALL show the changed lines of that edit as a read-only unified diff of at most 4 KiB.
4. THE Chat_Store SHALL save Project_Events with the Conversation, including the diffs, after passing them through the Redactor.
5. THE Panel SHALL collapse the Tool Steps of a Turn into the Step_Summary of ai-panel Requirement 12 and SHALL show Project_Events outside it.

### Requirement 17: [F2] Live draft in the view area

**User Story:** As a user, I want the view I am building shown in the real view area and refreshed after each edit, so that I see the change as it happens.

#### Acceptance Criteria

1. WHEN a Plugin_Project opens and the Draft_Plugin loads, THE Shell SHALL make the Draft_Plugin's first view the active view for the Location.
2. WHEN a Draft_Reload completes, THE Shell SHALL keep the active view on the Draft_Plugin's view of the same view id when it still exists, and on its first view otherwise.
3. WHILE a Draft_Plugin's view is active, THE Frame SHALL show `Draft` beside the view's title in the view switcher.
4. IF a Draft_Reload fails, THEN THE view area SHALL show the failure state of view.md §5.2 with the Structured_Diagnostics, and the Panel SHALL keep the Plugin_Project open.
5. THE Shell SHALL start a Draft_Reload at most once per 250 ms (proposed default PD-13) and SHALL run the newest Draft when several reloads were requested in that time.
6. WHEN the user navigates to another folder while a Plugin_Project is open, THE Shell SHALL keep the Draft_Plugin's views offered, so that the user can try the draft on several folders.
7. THE Shell SHALL keep host-held template state (sort, scroll, expanded folders) across a Draft_Reload, as plugin.md §13 states for Reload.

### Requirement 18: [F2] Project conversations and reopening

**User Story:** As a user, I want to come back to a plugin later and keep working on it, so that the assistant fixes what exists instead of starting again.

#### Acceptance Criteria

1. THE Shell SHALL keep one Project_Conversation per Plugin_Project and SHALL record its id in the Project_Store.
2. WHEN a Plugin_Project is opened again, THE Panel SHALL show its Project_Conversation and continue it, and THE Agent_Loop SHALL send its saved Messages, Steps and Project_Events as ai-panel Requirement 11.8 states.
3. WHEN a Plugin_Project is opened, THE Agent_Loop SHALL include in the next Turn's context the plugin id, the Plugin_Origin, the Project_Status, the Draft's file list with sizes, and the newest Structured_Diagnostics, so that the model starts from the plugin as it is.
4. THE History screen SHALL show a Project_Conversation with its plugin id, and opening it SHALL open its Plugin_Project.
5. WHEN the Shell starts, THE Project_Store SHALL read the project records on the Async_Runtime, and a record whose Draft_Directory and Saved_Plugin are both missing SHALL be listed in History only.
6. IF a project record cannot be parsed, THEN THE Shell SHALL skip it, log a warning, and keep the Draft_Directory on disk.
7. FOR ALL project records, writing then reading a record SHALL return an equal record (round-trip property).

### Requirement 19: [F2] Mode boundaries

**User Story:** As a user, I want Assist mode unchanged and the switch between modes predictable, so that the new workspace does not break what already works.

#### Acceptance Criteria

1. WHILE the Mode is `Assist`, THE Agent_Loop and the Panel SHALL behave as `.kiro/specs/ai-panel/requirements.md` specifies, with no Plugin-mode Tool offered.
2. WHEN the Mode switch changes from `Plugin` to `Assist` while a Plugin_Project is open, THE Shell SHALL close the Plugin_Project as `Close project` does, and WHEN it changes back, THE Panel SHALL show the Plugin_Landing.
3. WHILE a Turn runs, THE Panel SHALL disable the Mode switch, as ai-panel Requirement 10.5 states.

### Requirement 20: [F3] Column formats

**User Story:** As a plugin author, I want to say how a column's values are formatted, so that sizes, counts, dates and amounts read correctly.

#### Acceptance Criteria

1. THE table and tree templates SHALL accept on each column a `format` of `text`, `size`, `count`, `date`, `relative`, `number`, `money` or `percent`.
2. WHERE a column has no `format`, THE template SHALL format its values by type as view.md §6.1 states today.
3. THE formats SHALL produce: `size` as `fmt.size`; `count` as an integer with thousands separators; `date` as `fmt.date`; `relative` as `fmt.relative` against the render time; `number` with thousands separators and at most `decimals` (0 to 6, default 2) fraction digits; `money` with 2 fraction digits and, WHERE the column has a `currency` of three uppercase ASCII letters, that code after a space; `percent` as the value × 100 with at most 1 fraction digit and `%` (proposed default PD-14).
4. THE formats SHALL use `,` as thousands separator and `.` as decimal separator in every locale (proposed default PD-14), and SHALL live in `view-model::format`, the module behind `fmt` (plugin.md §11).
5. IF a value does not fit its column's format (for example text in a `money` column), THEN THE template SHALL show the value as text and record one diagnostic per column and Definition.
6. THE template SHALL sort a formatted column by the underlying value, not by the formatted text.
7. FOR ALL numbers, formatting with `number`, `money`, `count` or `percent` and parsing the result back with the separators of criterion 4 SHALL return the number rounded to the shown digits (round-trip property).

### Requirement 21: [F3] Cell rules and computed columns

**User Story:** As a plugin author, I want cells styled by their values and status columns computed from fields, so that "Overdue in red" needs no per-row Lua.

#### Acceptance Criteria

1. THE table, tree and cards templates SHALL accept on each column or card field a `rules` list of at most 8 Cell_Rules, each with one condition and at least one of `tone` (a Tone token), `badge` (bool) and `text` (at most 64 bytes).
2. THE Cell_Rule conditions SHALL be: `equals` (a string, number or bool), `one_of` (at most 16 values), `lt`, `lte`, `gt` and `gte` (a number, or a time in epoch ms), `before_now` and `after_now` (bool, for `time` fields, compared with the render time), `empty` (bool), and `contains` (a string, case-insensitive).
3. THE template SHALL evaluate a cell's Cell_Rules in order and apply the first that matches; a cell that matches none keeps the column's default look.
4. THE table and tree templates SHALL accept a Computed_Column `{ label, from = <field reference>, rules = {...}, default = { text, tone } }`, whose cell shows the `text` and `tone` of the first matching Cell_Rule over the `from` value, or the `default`.
5. THE template SHALL sort a Computed_Column by the index of the matching rule, then by the `from` value.
6. THE host SHALL evaluate Cell_Rules in `view-host` from plain `view-model` data without calling Lua, so that a 10,000-entry folder costs the plugin nothing per row (view.md D4).
7. IF a Cell_Rule is malformed, THEN THE Plugin_Host SHALL drop that rule with a diagnostic naming the column and keep the rest of the Definition.
8. FOR ALL values and rule lists, the rule the host applies SHALL be the first rule in list order whose condition holds for the value (property).

### Requirement 22: [F3] Sorting, grouping and column visibility

**User Story:** As a plugin author, I want the host to group and sort by any field and to hide columns on request, so that a view can offer "group by vendor" without building groups in Lua.

#### Acceptance Criteria

1. THE table, tree, grid and cards templates SHALL accept `sort = { by = <field reference>, dir = "asc" | "desc" }` for every field reference, including scraped fields, Child_Count and Computed_Columns, with the missing-last rule of view.md §6.1.
2. THE table, grid and cards templates SHALL accept `group_by` with a field reference, or `{ field = <field reference>, bucket = "month" | "year" | "first_letter" }` for time and text fields, from which the host builds the groups in ascending key order with the trailing `Other` group of view.md §6.4.
3. IF a Definition sets both `groups` and `group_by`, THEN THE Plugin_Host SHALL use `groups` and record a diagnostic.
4. THE table and tree templates SHALL accept `visible = false` on a column, so that a view can hide a column from its state without removing its sort or rules.
5. WHEN a view re-renders with a changed `group_by`, THE template SHALL rebuild the groups without listing the folder again.
6. THE host SHALL rebuild host-computed groups when scraped fields arrive, without calling `render`.

### Requirement 23: [F3] Folder item counts

**User Story:** As a user, I want a folder's size cell to say how many items it holds, so that a view shows something useful for folders.

#### Acceptance Criteria

1. THE templates SHALL accept the field reference `child_count`, whose value for a folder entry is its Child_Count and for any other entry is missing.
2. THE Shell SHALL compute the Child_Count of each folder entry a template shows by listing that folder through the Engine on the Async_Runtime, with the hidden rule of the Location, counting at most 10,000 entries (proposed default PD-15), and showing `10,000+` beyond.
3. THE Shell SHALL compute Child_Counts for at most 4 folders at a time, visible rows first, and SHALL cache each count by entry id and modified time until the Location_Session ends.
4. WHEN a watch event changes a folder entry, THE Shell SHALL discard that folder's cached Child_Count.
5. THE `size` column SHALL accept `folders = "count"`, which shows the Child_Count with the `count` format in a folder's cell (for example `12 items`), so that the common request "the size column should show item counts for folders" needs one property.
6. THE `size` column SHALL accept `folders = "size"`, which shows the folder's recursive size in bytes (for example `12.3 MB`), measured lazily by the Shell with visible rows first, cached by the folder's modified time, and shown as `≥ 12.3 MB` when the walk stops at its entry limit.
6. THE Lua namespace `fs` SHALL add `fs.count(dir_id, { max = n })`, available in `update` and `scrape.run`, which returns the folder's visible entry count up to `max` (at most 10,000) and whether the count was cut, with the id scope, link refusal and time budget of `fs.list`.
7. WHILE a Child_Count is not yet known, THE cell SHALL show nothing, as a missing scraped value does (view.md §6.1).

### Requirement 24: [F3] Cards template

**User Story:** As a plugin author, I want a card layout with several fields, an optional image and a badge, so that a folder of documents or games can be shown as cards.

#### Acceptance Criteria

1. THE Plugin_Host SHALL add the template `ui.cards { title, subtitle, fields, image, badge, tile, sort, group_by, groups, summary, folders_first }`, which counts as the Definition's one template (plugin.md §10.1).
2. THE `fields` property SHALL take at most 6 entries `{ field, label, format, rules }`, drawn in order as label and value lines on each card.
3. THE `badge` property SHALL take a field reference and optional `rules`, drawn as one badge in the card's top right.
4. THE `image` property SHALL take `"entry"` (the card's own entry, when it is an image) or a File_Field reference, drawn as the card's image slot through the Thumbnail_Cache; WHILE images are not built (before CP5), THE card SHALL draw the entry icon in the image slot.
5. THE card size SHALL be fixed by `tile` (`sm`, `md` or `lg`) and the density setting, with values chosen in the design, so that the Cards_Template virtualises in fixed bands as the grid does (view.md §6.1).
6. THE Cards_Template SHALL support the selection gestures, keyboard navigation, type-ahead, open and groups of the grid template (view.md §6.1, §6.4).
7. WHEN a card's field has no value yet, THE card SHALL leave that line empty, and WHEN its `title` has no value, SHALL show the entry's display name.

### Requirement 25: [F3] Summary strip

**User Story:** As a user, I want totals above a list, such as the sum of amounts and the number overdue, so that I see the answer before reading rows.

#### Acceptance Criteria

1. THE table, tree, grid and cards templates SHALL accept `summary`, a list of at most 6 items `{ label, aggregate, field, format, where }`.
2. THE `aggregate` SHALL be one of `count`, `sum`, `min`, `max` and `avg`, and `where` SHALL be an optional Cell_Rule condition that selects the counted entries.
3. THE template SHALL compute each summary item over the entries it shows, after the hidden and name filters, and SHALL draw the items in one row above the entries as `<label> <value>`.
4. WHEN scraped fields or Child_Counts arrive, THE template SHALL recompute the summary without calling `render`.
5. WHILE scraping is in progress for the view instance, THE Summary_Strip SHALL mark each item that depends on a scraped field with `…` after its value.
6. FOR ALL entry sets, the summary `count` with a `where` condition SHALL equal the number of shown entries for which the condition holds, and `sum` SHALL equal the sum of the numeric values of those entries (property).

### Requirement 26: [F3] Layout props

**User Story:** As a plugin author, I want sizing, alignment, width limits and corner radius as tokens, so that custom layouts look designed without raw pixels.

#### Acceptance Criteria

1. THE `column`, `row`, `container`, `scrollable`, `text`, `button` and `image` primitives SHALL accept `width` and `height` of `fill`, `shrink` or `{ portion = n }` with `n` from 1 to 12.
2. THE `column`, `row` and `container` primitives SHALL accept `align_x` and `align_y` of `start`, `center` or `end`.
3. THE `column`, `row` and `container` primitives SHALL accept `max_width` of `sm`, `md`, `lg` or `xl`, mapped to 320, 480, 640 and 960 logical pixels (proposed default PD-16), and the token table of view.md §3.1 SHALL list them.
4. THE `container` primitive SHALL accept `radius` of `none`, `sm` or `md` from view.md §3.1.
5. THE Plugin_Host SHALL accept no raw colour, pixel size or font value in any new property, and SHALL warn and ignore a property value outside its token set, as plugin.md §10.1 does for unknown properties.
6. THE view-host renderer SHALL map each Layout_Prop to the matching Iced length, alignment and maximum width, and SHALL record the substitution diagnostic of view.md §7 where Iced cannot honour a combination.

### Requirement 27: [F3] Compatibility of the view API

**User Story:** As a maintainer, I want the API additions to keep every existing plugin working, so that the default explorer and the notes plugin do not regress.

#### Acceptance Criteria

1. THE Plugin_Host SHALL keep `api_version` major `1` and add the properties of Requirements 20 to 26 as optional additions (plugin.md §16).
2. THE Repository SHALL keep the golden tests of the shipped views passing unchanged, so that `default-explorer` and `notes` render the same `ViewNode` trees as before.
3. THE Plugin_Host SHALL count every new node and rule against the Definition budget of plugin.md §14 (5,000 nodes, depth 32, 4 KiB per text).
4. THE property test of plugin.md §19 that arbitrary Lua values never panic the definition converter SHALL cover every new template and property.

### Requirement 28: [F4] Document reader API

**User Story:** As a plugin author, I want one call that returns a file's structured content, so that a scraper can pull fields from spreadsheets and documents without parsing bytes in Lua.

#### Acceptance Criteria

1. THE Plugin_Host SHALL add the Lua namespace `doc` with `doc.read(id, opts)`, which returns a Reader_Result `{ kind, meta, text, tables }` or `nil, err` with the error codes of plugin.md §11.
2. THE `doc.read` function SHALL be available in the `update` and `scrape.run` phases only, and SHALL return `NotAvailable` in every other phase.
3. THE `doc.read` function SHALL accept only Session_Ids the host issued, SHALL refuse links with `OutOfScope`, and SHALL refuse a folder with `IsDirectory`, as `fs.read` does.
4. THE `opts` table SHALL accept `sheets` (sheet names or 1-based indexes), `max_rows` (1 to 1,000, default 200), `max_text` (bytes, 1 to 64 KiB, default 16 KiB) and `pages` (for PDF, 1 to 20, default 3), and SHALL refuse a value outside its range with a Lua argument error.
5. THE `doc` namespace SHALL add `doc.parse_date(text)`, available in every phase that allows `fmt`, which returns epoch milliseconds for `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM[:SS]`, `DD.MM.YYYY` and `MM/DD/YYYY` and `nil` otherwise (proposed default PD-17).
6. THE `doc.read` function SHALL choose the Reader by the file's content signature first and its extension second, so that a misnamed file is read by its real format.
7. THE Plugin_Host SHALL count the time a Reader runs against the `fs.*` call budget of plugin.md §14 (2 s per call), with the Lua deadline paused as for `fs` calls (`budget.rs`), and SHALL count the Reader_Result's bytes against the 4 MiB read budget of `scrape.run`.
8. THE Plugin_Host SHALL allow at most 2 `doc.read` calls per `scrape.run` entry (proposed default PD-18) and SHALL return `TooLarge` for a third.

### Requirement 29: [F4] Reader kinds

**User Story:** As a user with mixed files, I want the common office, data and image formats read correctly, so that the assistant can build views for my real folders.

#### Acceptance Criteria

1. WHERE the file is xlsx, xls, xlsb or ods, THE Reader SHALL return kind `spreadsheet`, `meta.sheets` with each sheet's name, row count and column count, and `tables` with one entry per requested sheet: `name`, `rows` (arrays of cells, each a string, number, boolean or nil), `header` (the first row, when every cell of it is non-empty text), and `records` (one table per later row keyed by the header texts, when `header` is set).
2. THE spreadsheet Reader SHALL return date and time cells as text in the form `YYYY-MM-DD` or `YYYY-MM-DDTHH:MM:SS`, and SHALL return formula cells as their cached value.
3. WHERE the file is csv or tsv, THE Reader SHALL return kind `spreadsheet` with one table, detect the delimiter among `,`, `;`, tab and `|` from the first 8 KiB, and apply criterion 1's `header` and `records` rules.
4. WHERE the file is UTF-8 text, including Markdown, THE Reader SHALL return kind `text`, `text` up to `max_text`, `meta.lines`, and `meta.title` from the first Markdown ATX heading or YAML front matter `title`, or the first non-empty line.
5. WHERE the file is JSON, THE Reader SHALL return kind `json`, `text` with the pretty-printed JSON up to `max_text`, `meta.top_keys` (at most 32 top-level keys when the root is an object), and `meta.title` from a top-level `title` or `name` string.
6. WHERE the file is png, jpeg, gif, webp, bmp or tiff, THE Reader SHALL return kind `image` with `meta.width`, `meta.height` and `meta.format`, and, when EXIF data exists, `meta.taken` (as criterion 2's text), `meta.camera` and `meta.orientation`, without decoding pixels.
7. WHERE the file is docx, THE Reader SHALL return kind `docx` with `text` of the body paragraphs up to `max_text`, and `meta.title`, `meta.author`, `meta.created` and `meta.modified` from the core properties.
8. WHERE the file is PDF, THE Reader SHALL return kind `pdf` with `meta.pages`, `meta.title`, `meta.author`, `meta.created` from the document information, and `text` of the first `pages` pages up to `max_text` where the text layer can be extracted.
9. WHERE the file is zip, tar, gz or 7z, THE Reader SHALL return kind `archive` with `meta.entries` (the count) and the first 50 entry names in `text` where the format's index can be read, and no content of the archived files.
10. WHERE no Reader recognises the file, THE Reader SHALL return kind `unknown` with `meta.size` and `meta.ext` and no `text` or `tables`.
11. THE Reader text form used by `peek_file` SHALL print the kind, the meta values, the first 5 rows of each table with the header, and the first 1 KiB of text.

### Requirement 30: [F4] Reader bounds and safety

**User Story:** As a user opening a folder of strange files, I want the readers to stay bounded and never crash Morph, so that one corrupt file costs one empty field.

#### Acceptance Criteria

1. THE Reader SHALL refuse a file larger than 20 MiB with `TooLarge` before parsing it (proposed default PD-19).
2. THE Reader SHALL stop after 2 s of work with `Timeout` and return no partial Reader_Result.
3. THE Reader SHALL bound its output to the `max_rows`, `max_text`, `pages` and sheet options, and to 256 KiB of Lua-visible data per call (proposed default PD-19).
4. THE Reader SHALL bound decompression of zip-based formats (xlsx, docx, ods) to 64 MiB of inflated data and 10,000 archive members (proposed default PD-19), returning `TooLarge` beyond.
5. THE Plugin_Host SHALL run each Reader off the Plugin_Worker's Lua thread and off the UI_Thread, on a dedicated reader thread pool that the Plugin_Host owns, reading the bytes through the Engine.
6. THE Plugin_Host SHALL catch a panic inside a Reader at the thread boundary and return `Internal` with a diagnostic naming the kind, so that a parser bug never ends the Plugin_Worker.
7. FOR ALL byte strings up to 1 MiB, given any extension, THE Reader SHALL return a Reader_Result or a typed error without panicking, within the time bound, and with output within the bounds of criterion 3 (property).
8. THE design SHALL choose parser crates whose current crates.io versions are free of the RustSec advisories open on the day of choice, including RUSTSEC-2026-0317 and RUSTSEC-2026-0436 for `calamine`, and SHALL record the versions and the check date.
9. THE Reader SHALL contain no format- or domain-specific field names such as "amount", "vendor" or "game", so that `engine-core` and the Plugin_Host stay domain-agnostic (`product.md`).

### Requirement 31: [F4] Honest answers about unreadable files

**User Story:** As a judge with an unusual file type, I want the assistant to say when it cannot read a file, so that the view never shows invented data.

#### Acceptance Criteria

1. THE Instruction_Set SHALL tell the model that a Reader_Result of kind `unknown`, an error, or an empty `text` and `tables` means the content is not available, and that the model must say so and use only metadata fields (name, size, dates, kind, extension).
2. THE Instruction_Set SHALL tell the model to call `peek_file` on at least one file of each kind a view depends on before it writes a scraper for that kind.
3. WHEN `test_scraper` returns no fields for every tested entry, THE Edit_Report SHALL say `the scraper returned no fields for <n> of <n> tested entries`.

### Requirement 45: [F4] Hash building blocks

**User Story:** As a plugin author, I want standard digests of byte strings, so that a scraper can detect duplicate files, check a checksum file, or confirm that a file changed, without writing a hash function in Lua.

#### Acceptance Criteria

1. THE Plugin_Host SHALL add the Lua namespace `hash` with `hash.sha1(bytes)`, `hash.sha256(bytes)` and `hash.md5(bytes)` (proposed default PD-24), each returning the digest of the Lua string `bytes` as lowercase hexadecimal text: 40, 64 and 32 characters.
2. THE `hash` functions SHALL be available in the `matches`, `init`, `render`, `update`, `scrape.wants` and `scrape.run` phases, because each is a pure function of its argument with no I/O.
3. IF `bytes` is longer than 4 MiB (proposed default PD-24), THEN THE `hash` function SHALL return `nil, err` with code `TooLarge` and compute nothing.
4. THE Plugin_Host SHALL limit the bytes hashed by one plugin call of a phase to 16 MiB in total (proposed default PD-24), and SHALL return `TooLarge` for a `hash` call that would exceed that total.
5. THE Plugin_Host SHALL count the time spent inside a `hash` function against the calling phase's wall-clock budget of plugin.md §14, without pausing the Lua deadline, because hashing is CPU work of the plugin's own thread.
6. IF `bytes` is not a Lua string, THEN THE `hash` function SHALL raise a Lua argument error, as plugin.md §11 does for every call with arguments of the wrong type.
7. FOR ALL byte strings up to 4 MiB, THE `hash.sha1`, `hash.sha256` and `hash.md5` functions SHALL return the digests of FIPS 180-4 and RFC 1321, as checked against the published test vectors and against an independent implementation on random input (property).
8. THE API_Reference `hash` topic SHALL name non-git uses (duplicate detection by content, verifying a `SHA256SUMS` or `.md5` file, change detection) as well as computing a git blob id from `"blob " .. #content .. "\0" .. content`.

### Requirement 46: [F4] Inflate building block

**User Story:** As a plugin author, I want bounded decompression of deflate data, so that a scraper can read compressed formats such as git objects, gzip members inside custom containers, or PNG text chunks, without risking a decompression bomb.

#### Acceptance Criteria

1. THE Plugin_Host SHALL add the Lua namespace `zlib` with `zlib.inflate(bytes, opts)` for zlib-wrapped data (RFC 1950) and `zlib.inflate_raw(bytes, opts)` for raw deflate data (RFC 1951).
2. WHEN decompression succeeds, THE `zlib` function SHALL return the decompressed bytes and the number of input bytes consumed, so that a plugin can read a stream that is followed by other data.
3. THE `opts` table SHALL accept `max_out` (1 byte to 16 MiB, default 1 MiB) and `max_ratio` (1 to 1,032, default 200) (proposed default PD-25), and SHALL refuse a value outside its range with a Lua argument error.
4. IF the output would exceed `max_out`, or the ratio of output bytes to consumed input bytes would exceed `max_ratio` after the first 64 KiB of output, THEN THE `zlib` function SHALL stop decompressing and return `nil, err` with code `TooLarge`.
5. IF the input is not a valid stream of the requested format, including a bad header, a bad Adler-32 checksum or a truncated stream, THEN THE `zlib` function SHALL return `nil, err` with code `Corrupt`.
6. IF `bytes` is longer than 16 MiB, THEN THE `zlib` function SHALL return `nil, err` with code `TooLarge` before decompressing.
7. THE `zlib` functions SHALL be available in the same phases as `hash` (Requirement 45.2), SHALL count their time against the calling phase's wall-clock budget, and SHALL count their output against the Lua memory limit of plugin.md §14.
8. FOR ALL byte strings up to 1 MiB and all valid `opts`, THE `zlib` functions SHALL return either bytes of at most `max_out` length or a typed error, without panicking (property).
9. FOR ALL byte strings up to 1 MiB, compressing with an independent deflate implementation and then calling the matching `zlib` function with a sufficient `max_out` SHALL return the original bytes and the full input length (round trip, property).
10. THE API_Reference `zlib` topic SHALL name non-git uses (gzip members, zlib streams inside binary formats, compressed chunks of image files) and SHALL state that reading loose git objects is possible, which lets a plugin compute values such as ahead and behind counts; the Projects_Example does not require it (Requirement 48.9).

### Requirement 32: [F5] Folder scrapers and in-folder discovery

**User Story:** As a user with one folder per item (a game, a project, an album), I want a scraper that reads inside each subfolder, so that each folder becomes a card with its own title and poster.

#### Acceptance Criteria

1. THE Plugin_Host SHALL call `scrape.wants` for folder entries as well as files, and plugin.md §9 and the API_Reference SHALL state it, with a test that a scraper whose `wants` accepts folders receives folder entries in `run`.
2. THE Lua namespace `fs` SHALL add `fs.find(dir_id, pattern, { max_depth, limit })`, available in `update` and `scrape.run`, which returns the entry tables below the folder whose name matches `pattern` (case-insensitive, `*` and `?` wildcards, a plain word as substring), sorted by path.
3. THE `fs.find` function SHALL descend at most `max_depth` levels (1 to 3, default 1), return at most `limit` entries (1 to 200, default 50), follow no link, apply the hidden rule of the Location unless `include_hidden` is granted (Requirement 47), and stop with a `partial = true` result when the time budget of `fs.*` ends.
4. THE `fs.find` function SHALL issue Session_Ids for the returned entries in the same session id table as `fs.list`, so that `fs.read`, `doc.read` and a File_Field can use them.
5. THE scrape cache key of plugin.md §9.2 SHALL include, for a folder entry, the folder's modified time, so that adding a file to the folder rescrapes it when the platform updates that time.
6. THE Instruction_Set and the API_Reference SHALL describe the Folder_Scraper pattern: accept folders in `wants`, find the files in `run` with `fs.find`, read them with `doc.read`, and return fields.

### Requirement 33: [F5] File fields

**User Story:** As a plugin author, I want a scraped field that points to a file, so that a card can show the poster found inside its folder.

#### Acceptance Criteria

1. THE scraper field types SHALL add `file`, whose value is a Session_Id string.
2. THE Plugin_Host SHALL accept a `file` value only when the Session_Id was issued in the current Location_Session and names the scraped entry itself or an entry below the scraped folder, and SHALL drop any other value with a diagnostic.
3. THE templates SHALL accept a File_Field reference in the Cards_Template's `image`, in `ui.image { entry = ... }` through `data`, and in a column, where a column shows the referenced entry's name.
4. WHEN the referenced entry is removed or renamed, THE Plugin_Host SHALL treat the File_Field value as missing.

### Requirement 47: [F5] Hidden-entry access as a permission

**User Story:** As a user, I want a plugin to read hidden entries such as `.git` only after I allow it, so that a projects view can read git's files while hidden entries stay hidden in every view.

#### Acceptance Criteria

1. THE plugin manifest (plugin.md §5.2) SHALL accept the key `permissions`, a list of Permission names, whose only v1 value is `hidden_entries`; THE Plugin_Host SHALL warn about an unknown name and ignore it, as for unknown manifest keys.
2. THE Plugin_Host SHALL treat a Permission as in effect for a plugin id only while the manifest of that plugin declares it and the Grant_Store holds a Permission_Grant for that id and Permission.
3. WHEN a Save card (Requirement 10.1) is shown for a plugin whose manifest declares a Permission without a Permission_Grant, THE Approval_Card SHALL list each such Permission with a plain description, for `hidden_entries`: `Read hidden files and folders, such as .git, inside the folders you open`; WHEN the card is approved, THE Shell SHALL record a Permission_Grant for each listed Permission.
4. WHEN a Draft's manifest first declares a Permission without a Permission_Grant, THE Panel SHALL show an Approval_Card `Allow draft <id> to <description>` with `Approve` and `Deny`; WHEN approved, THE Shell SHALL record the Permission_Grant for that id; WHEN denied, the Permission SHALL stay ungranted and the Panel SHALL not ask again in that Plugin_Project until the manifest's `permissions` list changes.
5. WHERE a plugin is found in the Bundled_Directory and declares a Permission, THE Shell SHALL record a Permission_Grant for it on first discovery (proposed default PD-28), and SHALL apply the same check of criterion 2 to it as to every other plugin; a bundled plugin that does not declare a Permission SHALL have no access to it.
6. WHERE a plugin is found in the User_Plugin_Directory with a declared Permission and no Permission_Grant, THE Plugin_Landing SHALL show the Permission on the plugin's row with a `Grant` control, and the Permission SHALL stay ungranted until the user presses it and confirms.
7. THE Plugin_Landing SHALL show, for every plugin with a Permission_Grant, the granted Permissions on its row with a `Revoke` control; WHEN the user revokes a Permission_Grant, THE Shell SHALL remove it from the Grant_Store, discard that plugin's cached scrape results, and rescrape the current Location.
8. WHILE the Hidden_Entries_Permission is in effect for a plugin, THE `fs.list`, `fs.find` and `fs.stat` functions SHALL accept the option `include_hidden = true` in the `scrape.run` and `update` phases and SHALL return hidden entries as well as visible ones, with `hidden = true` in their entry tables.
9. IF `include_hidden = true` is passed while the Hidden_Entries_Permission is not in effect for the calling plugin, THEN THE `fs` function SHALL return `nil, err` with code `NotGranted` and the message `hidden entries need the "hidden_entries" permission, which is not granted`, and SHALL return no entries.
10. THE Plugin_Host SHALL keep hidden entries out of `data.entries`, `data.children` and `ctx.sample` whatever the Permission_Grants, so that only the show-hidden toggle of the Location decides which entries a view draws (plugin.md §10.3).
11. IF a File_Field value names an entry that is hidden while the show-hidden toggle is off, THEN THE Plugin_Host SHALL drop the value with a diagnostic, so that a hidden entry is never drawn through a field.
12. IF an `action.open`, `action.select` or `action.open_with` names an entry that is hidden while the show-hidden toggle is off, THEN THE Shell SHALL drop the action with a diagnostic.
13. WHEN a Tool result or an Edit_Report contains a `NotGranted` error, THE Structured_Diagnostic SHALL name the Permission, and THE Instruction_Set SHALL tell the model to declare the Permission in the manifest with `set_manifest` and to tell the user that an approval is needed, and never to retry with a workaround.
14. FOR ALL plugins, Permission_Grant states, show-hidden toggle states and folders with hidden and visible entries, `include_hidden` SHALL return hidden entries only while the Hidden_Entries_Permission is in effect, and `data.entries` SHALL contain exactly the entries that the Location's hidden and name filters let through (property).

### Requirement 48: [F5] Projects example

**User Story:** As a developer with a folder of git projects, I want a table of my projects with branch, commit, last commit, dirty state and an editor button, computed by a plugin from git's own files, so that the boundary between host building blocks and plugin logic is visible.

#### Acceptance Criteria

1. THE Repository SHALL contain the Projects_Example as a plugin package in pure Lua whose manifest declares `permissions = ["hidden_entries"]`, and which uses only public API functions, with no git program, no git library in the host, and no network access.
2. THE Projects_Example SHALL draw a table with the columns Name, Branch, Commit, Last commit, Dirty and a Row_Button_Column `Open in editor`, with one row per visible subfolder of the Location, folders first, and with empty git cells for any other entry of the Location.
3. THE Projects_Example scraper SHALL read `.git/HEAD` and show in Branch the branch name of a `ref: refs/heads/<name>` line, or `detached` with the first 7 hexadecimal characters of the hash when HEAD holds a hash.
4. THE Projects_Example scraper SHALL show in Commit the first 7 characters of the hash read from `.git/refs/heads/<name>`, or, when that file is missing, from the matching line of `.git/packed-refs`, and `—` for a branch with no commit yet.
5. THE Projects_Example scraper SHALL read at most the last 4 KiB of `.git/logs/HEAD` and show in Last commit the time of its last line as a `time` field and the message after the tab as a `text` field, and SHALL leave both empty when the file is missing.
6. THE Projects_Example scraper SHALL parse `.git/index` versions 2 and 3 with `string.unpack`, and SHALL parse version 4 or report `?` for it (proposed default PD-30); for each tracked entry it SHALL compare the size and the modified time with the working-tree file, report a size difference or a missing file as dirty, and, for an equal size with a different modified time or a modified time not older than the index file, confirm by comparing `hash.sha1` of the git blob form of the file with the entry's hash.
7. THE Projects_Example SHALL show Dirty as `yes` when a difference is confirmed or an index entry has a merge stage other than 0, `no` only when every tracked entry was checked and matched, and `?` in every other case, including more tracked entries than the Dirty_Cap of 2,000 (proposed default PD-23), an unreadable or unknown index, a hash input over its bound, an exhausted read budget, and an entry kind the scraper does not check, so that the view never reports clean when it is unsure.
8. WHEN a subfolder's `.git` is a file whose `gitdir:` line points outside that subfolder, THE Projects_Example SHALL show `?` in Branch, Commit, Last commit and Dirty, because the scraper cannot read outside the Location's issued ids; WHEN the `gitdir:` points inside the subfolder, THE scraper SHALL read that directory instead.
9. THE Projects_Example SHALL leave ahead and behind counts, untracked files and staged-only changes out of its required columns; its API_Reference text and README entry SHALL state that Dirty compares the working tree with the index, and that ahead and behind counts are possible with `zlib.inflate` (Requirement 46.10).
10. THE Projects_Example SHALL show `Open in editor` as a Row_Button_Column with the `open_with = "editor"` action, so that a press builds the Open_With_Action for the pressed row's subfolder id and the `editor` Role (Requirement 49.10, 49.11).
11. THE Projects_Example SHALL contain the only git-specific code of this spec, as the Lua package of the `projects` Starter at `crates/app/starters/projects/` (Requirement 44.6); THE Plugin_Host, the Shell and the Readers SHALL contain no git-specific name, file name or format (Requirement 30.9, 44.6).
12. THE way the model reaches the Projects_Example while building a projects view SHALL be decided by OD-7 and recorded in the design.
13. WHEN the `scrape.run` budget of plugin.md §14 would end before the dirty check finishes, THE Projects_Example SHALL return Dirty `?` with the other fields rather than lose the whole row; whether the 20 ms per-entry budget suffices at the Dirty_Cap SHALL be measured and decided by OD-8.

### Requirement 34: [F6] Image rendering support

**User Story:** As a maintainer, I want the image feature of Iced enabled deliberately and documented, so that the dependency change is visible.

#### Acceptance Criteria

1. THE Repository SHALL enable the `image-without-codecs` feature of the workspace `iced` 0.14 dependency, in place of the `image` feature that `.kiro/steering/tech.md` defers to V-019, so that only the decoders of criterion 2 are compiled, and SHALL update `tech.md` in the same change to say that MOR-27 pulls it in.
2. THE Shell SHALL decode images with the `image` crate at the version checked on crates.io when the change is made (0.25.10 on 2026-12-01), with only the png, jpeg, gif, webp, bmp, tiff and ico decoders enabled (proposed default PD-20). SVG files are not decoded: the Shell reads their bounded bytes and the template draws them as vector art.
3. THE `view-host` crate SHALL receive decoded RGBA pixels and SHALL make no filesystem call and decode no file.

### Requirement 35: [F6] Thumbnail pipeline

**User Story:** As a user with a folder of large photos, I want thumbnails that load without freezing the window, so that a poster wall scrolls smoothly.

#### Acceptance Criteria

1. THE Shell SHALL read an image file through the Engine and decode and scale it to at most 256 px on its longer side on a blocking thread of the Async_Runtime, never on the UI_Thread.
2. THE Shell SHALL refuse to decode a file larger than 20 MiB or an image whose header declares more than 40 megapixels (proposed default PD-21), and SHALL show the entry icon instead.
3. THE Thumbnail_Cache SHALL hold at most 64 MiB of decoded pixels (proposed default PD-21), evict the least recently drawn thumbnail first, and key each thumbnail by entry id, size and modified time.
4. THE Shell SHALL decode at most 4 images at a time, only for visible tiles, and SHALL cancel queued decodes for entries that leave the Location. It SHALL persist decoded thumbnails under the data directory keyed by entry id, size and modified time, so a restart reuses them.
5. WHILE a thumbnail is not decoded, THE template SHALL draw the entry icon in its place.
6. IF a decode fails, THEN THE Shell SHALL draw the entry icon and record nothing in the plugin diagnostics, because a broken image is not a plugin error.
7. THE grid template SHALL use the Thumbnail_Cache for image entries, which implements the thumbnail Should of view.md §6.4.
8. THE Shell SHALL read an SVG file of at most 20 MiB through the Engine and hand its bytes to the template, which draws it at the image slot's size; bytes that do not look like SVG SHALL fail to the entry icon like a broken decode.

### Requirement 36: [F6] Image primitive

**User Story:** As a plugin author, I want an image primitive, so that a custom layout can show a picture of an entry.

#### Acceptance Criteria

1. THE Plugin_Host SHALL add the primitive `ui.image { entry = <Session_Id>, size = "sm" | "md" | "lg", width, height }`, available in `render`, drawn through the Thumbnail_Cache.
2. THE `size` tokens SHALL map to 64, 128 and 256 logical pixels on the longer side (proposed default PD-21).
3. IF `entry` is not a Session_Id of the current Location_Session, THEN THE renderer SHALL draw an empty box of the requested size and record one diagnostic per Definition.
4. THE `ui.image` primitive SHALL count as one node against the Definition budget and SHALL accept no path, URL or byte value.

### Requirement 37: [F7] Opening allowlisted URIs

**User Story:** As a user of a games view, I want a "Launch" button that opens the game's URI, so that the view connects to the tools I use, under my control.

#### Acceptance Criteria

1. THE Lua namespace `action` SHALL add `action.open_uri(uri)`, available in `render` only, which builds the reserved action `{ type = "host.open_uri", uri = ... }`.
2. THE Shell SHALL accept a Uri_Action only from a user press on the widget that carries it, as every action is (plugin.md §10.2, D12), and SHALL drop a `host.open_uri` table returned from `update` or built in any other way with a diagnostic.
3. THE Shell SHALL open a Uri_Action only when its scheme is in the Uri_Allowlist `steam`, `http` and `https` (proposed default PD-22), its length is at most 2,048 bytes, and it contains no control character; it SHALL drop any other with a diagnostic and a notification `This view tried to open a link Morph does not allow`.
4. WHEN a widget carries a Uri_Action, THE renderer SHALL show the full URI as the widget's tooltip.
5. WHEN a plugin's first Uri_Action of a scheme in the session is pressed, THE Frame SHALL show a confirmation dialog naming the plugin and the full URI, with `Open` and `Cancel`, and SHALL open the URI through the Opener only after `Open` (proposed default PD-22).
6. THE Uri_Allowlist SHALL be a constant in the Shell, and a plugin SHALL have no way to extend it.

### Requirement 49: [F7] `action.open_with(id, role)`

**User Story:** As a user of a projects view, I want an "Open in editor" button that opens a project in my actual editor, so that the view hands me off to the tool I already use, without the plugin naming a program.

#### Acceptance Criteria

1. THE Lua namespace `action` SHALL add `action.open_with(id, role)`, available in `render` only, which builds the reserved Open_With_Action `{ type = "host.open_with", id = ..., role = ... }`; `role` SHALL be one of the v1 Roles `editor` and, optionally, `terminal` (Requirement 50), and SHALL raise a Lua argument error for any other value.
2. THE Shell SHALL accept an Open_With_Action only from a user press on the widget that carries it, as every action is (plugin.md §10.2, D12), and SHALL drop a `host.open_with` table returned from `update` or built in any other way with a diagnostic.
3. THE Shell SHALL accept `id` only as a Session_Id the host issued for the current Location_Session, naming a file or folder, and SHALL drop any other value with a diagnostic.
4. WHEN a widget carries an Open_With_Action and the Role resolves to a Resolved_Application, THE renderer SHALL show the Resolved_Application's display name in the widget's tooltip, for example `Open in Zed`; WHEN no Resolved_Application exists, THE renderer SHALL show `No editor configured`.
5. WHEN a plugin's first Open_With_Action of a Role in the session is pressed, THE Frame SHALL show a confirmation dialog naming the plugin, the Role and the Resolved_Application, with `Open` and `Cancel`, mirroring Requirement 37.5; subsequent presses of the same Role in the session open directly.
6. WHEN the user confirms, or confirmation already happened in the session, THE Shell SHALL start the Resolved_Application through the Opener with the entry's native path as the only argument, passed without shell interpolation (no shell, pipe or string substitution of any kind), and SHALL start no other process.
7. IF the Role resolves to no Resolved_Application, THEN THE Shell SHALL show a notification `No application is configured for <role>` with a control that opens Settings, and SHALL start no process.
8. THE Open_With_Action SHALL carry no command, executable name or path; a plugin SHALL have no way to name a program directly, only a Role.
9. FOR ALL Open_With_Action values the Shell processes, including ids from other sessions, unknown Roles reaching the Shell through a crafted table, and paths containing shell metacharacters, THE Shell SHALL start at most one process, which is the Resolved_Application for a valid, confirmed Role with the named entry as its only argument, or none (property).
10. THE table and tree templates SHALL accept a Row_Button_Column, a column with a `button = { label, <action> }` instead of a `field`, whose one action key is `open_with = <Role>`, `open_uri = <field reference>` or `open = true`.
11. WHEN the user presses the button of one row of a Row_Button_Column, THE Shell SHALL build the action from the column of the instance's current Definition and the pressed row's entry id (an Open_With_Action for that entry, a Uri_Action from that entry's field value, or an open of that entry), and SHALL apply the same checks as to any pressed action, including criteria 2 to 9 and Requirement 37.
12. IF a Row_Button_Column has no action key, more than one action key or an unknown action key, THEN THE renderer SHALL drop the column and record a diagnostic.

### Requirement 50: [F7] Editor role resolution

**User Story:** As a user, I want Morph to find my editor the way I already have it set up, so that "Open in editor" works without extra configuration on a typical machine.

#### Acceptance Criteria

1. THE Role_Resolver SHALL resolve the `editor` Role by trying, in order, until one yields a Resolved_Application: the Morph setting `open_with.editor` in the Settings_File; on Linux, `$VISUAL` then `$EDITOR` when the named program is a known GUI editor (criterion 2); the first of `code`, `zed`, `subl` found on PATH (on Windows, `code` then `zed`, checked with `.cmd` and `.exe`); otherwise none.
2. THE Role_Resolver SHALL treat `$VISUAL` or `$EDITOR` as usable only when its first word, ignoring arguments, is one of a fixed list of known GUI editors (at least `code`, `zed`, `subl`, `gedit`, `gnome-text-editor`, `kate`), because a terminal editor named there would open with no visible window.
3. THE Settings_File key `open_with.editor` SHALL hold an optional string naming an executable on PATH or an absolute path; THE Shell SHALL define this key and its default (unset) in this spec, whether or not a Settings screen to edit it has shipped, and SHALL record the dependency on the settings story that will expose it in the UI.
4. THE Role_Resolver SHALL resolve at most one Resolved_Application per Role; THE Shell SHALL show no chooser of several applications.
5. THE Role_Resolver SHALL re-resolve a Role on every Open_With_Action press rather than caching it for the process lifetime, so that a changed `open_with.editor` setting takes effect without a restart, while caching the PATH lookup result for the session for performance.
6. A plugin's own choice of editor, independent of the user's Morph setting, is deferred to the settings story (Requirement 50.3) and is out of scope for this spec (recorded as a decision, D-11).
7. THE Repository SHALL contain tests of the Role_Resolver's order with a fake PATH and fake environment variables, covering: the setting present, the setting absent with a known `$VISUAL`, `$VISUAL` naming a terminal editor (skipped), PATH resolution finding `zed` before `subl`, and no application found.

### Requirement 38: [F8] Fixture folders

**User Story:** As a judge, I want sample folders in the repository, so that I can try the demo without my own files.

#### Acceptance Criteria

1. THE Repository SHALL contain `tests/fixtures/demo/bills/` with 8 xlsx bills of invented data (vendor, invoice number, amount, currency, issue date, due date, paid flag), of which at least 2 are overdue relative to 2026-12-04, with differing sheet layouts in at least 2 of them.
2. THE Repository SHALL contain `tests/fixtures/demo/games/` with at least 6 subfolders, each with a `poster.png` generated by the Repository's own code, an `info.json` with `title`, `creator`, `year` and `uri`, and in some a `README.md`, all invented and free of third-party trademarks and artwork.
3. THE Repository SHALL contain `tests/fixtures/demo/office/` with at least one pdf, one docx, two images with EXIF data, one csv and one file of an unknown type.
4. THE Repository SHALL contain the code that generates the binary fixtures, as a Rust test-support binary or a Node script (tech.md: portable tools only), and the generated files, so that a judge needs no generator to run the demo, except `projects/`, which is materialised from the committed `tests/fixtures/demo/projects-src/` (each git directory stored as `dot-git`) by a copy step that needs no git and no generator.
5. THE fixtures SHALL contain no personal data and no copyrighted content, and their README SHALL say that all data is invented.
6. THE fixtures SHALL leave the existing `tests/fixtures/demo/mixed/` and `notes/` folders unchanged, because MOR-26 golden tests use them.
7. THE Repository SHALL contain `tests/fixtures/demo/projects-src/`, which the copy step of criterion 4 materialises as `tests/fixtures/demo/projects/`, with at least 4 subfolders, each a small git repository generated by the Repository's own code: at least one clean, one dirty (an uncommitted change to a tracked file), one with a detached HEAD, and one whose branch commit is found only in `.git/packed-refs`, all with invented content and no personal data.
8. THE generator of criterion 4 SHALL also produce the `projects-src/` fixture of criterion 7, running real git plumbing (or an equivalent that writes the same on-disk layout) only inside the generator, never inside the shipped product.

### Requirement 39: [F8] Prompt checklist

**User Story:** As a maintainer, I want a fixed list of judge-style prompts run against real models, so that I know the assistant generalises beyond the demo.

#### Acceptance Criteria

1. THE Repository SHALL contain `docs/references/plugin-mode-checklist.md` with at least 10 prompts across the fixture folders and the user's own folders, covering: a new table view, adding a column, folder item counts, grouping by a field, a spreadsheet view, a conditional status column, a cards view, an image grid, a document view with titles and page counts, a fork of a bundled view, a repair after an injected error, an unreadable file type, a projects view with branch and dirty state, and a view that reads hidden entries after granting the permission.
2. THE checklist SHALL state for each prompt the folder, the expected outcome, and the pass criterion.
3. THE checklist SHALL record, for each checkpoint that is declared reached, a manual run against at least two real models of different Providers, one of them reachable with a free key (for example Gemini), with the date, the model ids, and the pass or fail result of each prompt as observed.
4. THE README and the submission text SHALL claim only the prompts that passed in the recorded run (hackathon claims policy).

### Requirement 40: [F8] Demo script

**User Story:** As the presenter, I want a scripted demo under three minutes, so that the video shows the core claim end to end.

#### Acceptance Criteria

1. THE Repository SHALL contain `docs/references/demo-script.md` with the steps, the exact prompts and a target time per step, totalling under 3 minutes.
2. THE Demo_Script SHALL contain, in order: open `bills/`; in Plugin mode send `Make a view for these Excel bills: vendor, amount, due date, sorted by due date`; send `Add a status column that says Overdue in red`; send `Show it as cards`; send `Save this plugin`; show the plugin in the view switcher; open `games/` and show a cards view with posters; press a Launch button and show the confirmation dialog; open `projects/` and send `Show my projects with branch, last commit, dirty and an Open in editor button`; grant the hidden-entries permission when asked; and show the resulting table with a press of `Open in editor`.
3. THE Demo_Script SHALL state for each step the checkpoint from which it works, so that a video recorded at an earlier checkpoint uses only the steps that work; WHEN the bills, games and Launch steps alone already reach 3 minutes, or take more than 2 min 10 s of screen time in a rehearsal take, so that the projects segment cannot fit in the remaining time, THE Demo_Script SHALL mark the projects segment `README only` and SHALL describe it in the README instead of the video, rather than cut the bills or games segments.
4. THE Demo_Script SHALL use no third-party trademark, logo or copyrighted music on screen; WHERE a step would show a third-party brand name, THE script SHALL use a generic label such as `Launch`.

### Requirement 41: [F8] README for judges

**User Story:** As a judge, I want instructions that work from a clean checkout with my own key, so that I can try Plugin mode myself.

#### Acceptance Criteria

1. THE README SHALL describe Plugin mode in the assistant section, separate from the "Project status" section that MOR-26 owns (ai-panel Requirement 32.4).
2. THE README SHALL explain how to connect an OpenAI-compatible key and a Google Gemini key, including where to get a free Gemini key, and SHALL state that keys stay in the OS keychain.
3. THE README SHALL list the Fixture_Folders and the Starter_Prompts, and SHALL state the file types the Readers understand at the current checkpoint, the meaning of the Dirty column in the Projects_Example, and which permissions a judge is asked to grant and why.
4. THE README SHALL state where drafts and saved plugins are stored on Linux and Windows.

### Requirement 42: [F9] Documentation write-back

**User Story:** As a judge or a contributor, I want the long-form specs updated with every API change, so that the specs visibly drive the code.

#### Acceptance Criteria

1. THE Repository SHALL contain `.kiro/specs/plugin-mode/` with `requirements.md`, `design.md` and `tasks.md` before the implementation of a checkpoint is merged.
2. THE Repository SHALL update `docs/specs/plugin.md` with the `doc` namespace, `fs.count`, `fs.find`, the `file` field type, folder entries in `wants`, `action.open_uri`, `action.open_with` and its Roles, the `hash` and `zlib` namespaces, the `permissions` manifest key and the Permission model, the Draft_Plugin, the replace and remove capabilities, and the Preview_Worker, each in the checkpoint that adds it.
3. THE Repository SHALL update `docs/specs/view.md` §3.1, §6 and §7 with the column formats, Cell_Rules, Computed_Columns, `group_by`, `visible`, `child_count`, the Cards_Template, the Summary_Strip, the Layout_Props, the thumbnail pipeline and `ui.image`, and §4.8 with the Plugin_Landing and the Project_Screen.
4. THE Repository SHALL update `docs/specs/integration.md` §15 with the Plugin_Project flow, the Draft_Directory, the Project_Store and the threads that run Readers and thumbnail decodes.
5. THE Repository SHALL update `.kiro/steering/tech.md` for the Iced `image-without-codecs` feature (Requirement 34.1) and `.kiro/steering/plugin-boundary.md` for the new namespaces and phases, including `hash`, `zlib`, `action.open_with` and the Permission model.
6. THE Repository SHALL update `docs/specs/engine.md` only if the implementation changes an engine contract, which this spec does not plan.
7. THE design document SHALL record the final value and rationale of every Proposed_Default.

### Requirement 43: [F9] Tests and quality gates

**User Story:** As a maintainer, I want every invariant of this spec tested and the gates passing on both platforms, so that each checkpoint is safe to submit.

#### Acceptance Criteria

1. THE Repository SHALL contain property tests for: patch semantics (Requirement 4.7, 4.8), Draft confinement (11.4), Cell_Rule selection (21.8), number format round trips (20.7), summary aggregates (25.6), Reader totality and bounds (30.7), the project record round trip (18.7), `hash` digest vectors and cross-implementation agreement (45.7), `zlib.inflate` totality, bounds and round trip (46.8, 46.9), the Hidden_Entries_Permission enforcement and entry truthfulness (47.14), and the Open_With_Action process-start property (49.9).
2. THE Repository SHALL contain an E2E_Suite scenario with the Fake_Model that scripts `create_plugin` with the `table` Starter, a `patch_plugin_file` that adds a column, a second Turn that adds a column `Items`, and `save_plugin` with an approved card, and SHALL assert that the saved view appears in `Runtime::offered_views` and that the Recording_Vfs saw no `Vfs` call on the thread that drives the Update_Function; from CP1 to CP2 the second Turn may add the column through a folder-counting scraper over `fs.list`, and from CP3 the second Turn SHALL add the column with `folders = "count"`.
3. THE Repository SHALL contain a Fake_Model test in which an edit introduces a Lua syntax error and the next scripted edit fixes it from the Edit_Report's Structured_Diagnostic.
4. THE Repository SHALL contain Reader tests against the Fixture_Folders for every Reader_Kind, with entries sorted before every assertion.
5. THE Repository SHALL contain `view-host` tests, driven by messages without a window, for the Plugin_Landing and Project_Screen transitions of Requirements 13 and 15.
6. THE Repository SHALL contain the API_Reference sync tests of Requirement 8.5 to 8.7.
7. WHEN a checkpoint is declared reached, THE Quality_Gates SHALL pass on Linux and on the Windows_Machine or, as fallback, the Windows_VM, with the observed results reported in the Jira story.
8. THE new code SHALL contain no `unwrap()` or `expect()` on file contents, plugin values, Tool arguments or user input, and SHALL return typed errors at public boundaries.
9. THE Repository SHALL contain tests of the Projects_Example scraper against the `projects/` fixture of Requirement 38.7, asserting Branch, Commit, Last commit and Dirty for the clean, dirty, detached-HEAD and packed-refs repositories, and asserting Dirty `?` for a repository exceeding the Dirty_Cap in a variant of the fixture built for that test.

### Requirement 44: [F9] Architecture constraints

**User Story:** As a maintainer, I want the new code to keep the crate rules, so that the core stays domain-agnostic and the dependency test stays green.

#### Acceptance Criteria

1. THE Readers, `doc.*`, `fs.count`, `fs.find`, `hash.*`, `zlib.*`, the Permission model and Grant_Store, `action.open_with` and the Role_Resolver, the Draft_Plugin, the Preview_Worker and the replace and remove capabilities SHALL live in `plugin-host`.
2. THE Plugin-mode Tool definitions, the Edit_Report text, the patch function and the API_Reference SHALL live in `ai-host`, which SHALL keep depending on no workspace crate other than `engine-core` and `view-model`.
3. THE Shell SHALL implement every Plugin-mode Tool that needs `plugin-host` or the Engine behind the `ToolEnvironment` trait of `ai-host`, so that `ai-host` gains no dependency on `plugin-host`.
4. THE new template and primitive types, Cell_Rules, formats and the Plugin_Project screen state SHALL be plain data in `view-model`, which SHALL keep its direct dependencies to `thiserror` and `toml`.
5. THE `view-host` crate SHALL draw the Plugin_Landing and Project_Screen from `crates/view-host/src/frame/assistant/` and the new templates from its template modules, and SHALL depend on neither `ai-host` nor `plugin-host`.
6. THE `engine-core` crate SHALL gain no type for Readers, drafts, projects, permissions, Roles or any content kind, including no git-specific type; the Projects_Example's git logic SHALL live entirely in its Lua package (under `plugins/`, the Fixture_Folders or the Starter packages), never in Rust code.
7. THE Repository SHALL keep `crates/view-model/tests/dependency_direction.rs` passing and SHALL extend it when a new crate dependency is added.
8. WHEN a new dependency is added, THE change SHALL use the version checked on crates.io on the day of the change and SHALL record it in the design; the versions checked for this document on 2026-12-01 are `calamine` 0.39.0 (MIT, MSRV 1.89), `csv` 1.4.0 (Unlicense/MIT), `lopdf` 0.47.0 (MIT, MSRV 1.88), `kamadak-exif` 0.6.2 (BSD-2-Clause), `imagesize` 0.15.0 (MIT), `zip` 9.9.0 (MIT, MSRV 1.89), `quick-xml` 0.42.0 (MIT), `image` 0.25.10, `sha1` 0.11.0 (MIT OR Apache-2.0), `sha2` 0.11.0 (MIT OR Apache-2.0), `md-5` 0.11.0 (MIT OR Apache-2.0) and `flate2` 1.1.5 (MIT OR Apache-2.0), and, for fixture generation only, `rust_xlsxwriter` 0.105.0 (MIT OR Apache-2.0).
9. THE Lua state of each plugin, Draft_Plugin and Preview_Worker SHALL stay owned by exactly one thread, and all interaction SHALL go through channels (tech.md).

## Out of Scope

- Editing plugin source by hand inside the window. The diff of a Project_Event is read-only.
- Plugins in languages other than Lua, native plugins and external scraper programs (plugin.md §20, D7).
- Network access by plugins, Readers or Tools. `action.open_uri` hands a URI to the OS and reads nothing back.
- Fetching content from the web, by the host or by a plugin, in any phase. There is no `http`, `fetch` or similar namespace; the only network-shaped action is handing an allowlisted URI to the OS (`action.open_uri`), which reads nothing back.
- A git API, git object model, or any git-specific type in the host. The Projects_Example reads git's on-disk files itself through the general building blocks (`fs.*`, `hash.*`, `zlib.*`); nothing in `engine-core` or `plugin-host` knows what a branch, a commit or an index is.
- Write access for plugins (plugin.md D2).
- OCR of scanned PDFs or images, and reading encrypted or password-protected documents.
- Disk caching of Reader results or thumbnails between sessions.
- A plugin marketplace, sharing, signing or remote installation.
- Undo history of individual edits beyond Revert to the saved version.
- Changes to Assist mode.
- Ahead and behind counts, untracked files, staged-only changes, merges, and any git operation beyond reading: the Projects_Example reports what the index and the logs show, nothing more (Requirement 48.9).
- A chooser of several editors or terminals for `action.open_with`; only one Resolved_Application opens per Role (Requirement 49.4).
- A general permissions settings screen; Requirement 47 defines the Permission model and its approval cards, and the Plugin_Landing controls of 47.6 and 47.7, without a dedicated Settings screen.

## Decisions

### Settled

| ID | Decision | Rationale |
|---|---|---|
| D-1 | The pipeline is Reader (host, Rust) → Scraper (plugin, Lua) → View (plugin, token-styled templates) | Content knowledge stays out of the core; Rust does the parsing Lua cannot do safely or quickly |
| D-2 | Drafts live in a private Draft_Directory and change without per-write approval; only Save and delete ask | A Draft runs sandboxed and cannot touch user files, so per-write cards add friction without safety |
| D-3 | Bundled plugins are read-only; editing one means forking it | The default explorer stays the unprivileged, unchanged proof of the plugin boundary |
| D-4 | No raw Iced types or raw styles reach Lua; the token vocabulary widens instead | Lua values cannot carry Iced types, and plugin.md §10.1 allows tokens only |
| D-5 | Readers live in `plugin-host` and are generic | `engine-core` stays contracts-only; no domain names in Rust |
| D-6 | The Iced `image` feature is pulled forward from V-019 | Poster and photo views need images; `tech.md` is updated in the same change |
| D-7 | `open_uri` is user-click-only and allowlisted | plugin.md D12: actions only come from user interaction |
| D-8 | This spec supersedes ai-panel Requirements 24, 10.7, 18.5 and 25.7 for Plugin mode, without editing that spec | The ai-panel spec records what Assist mode shipped with; this spec owns Plugin mode |
| D-9 | Every Plugin_Project keeps one conversation, continued when reopened | Follow-up edits work in later sessions and the model starts from the plugin as it is |
| D-10 | The host provides general building blocks (`fs.*`, `doc.*`, `hash.*`, `zlib.*`, images, `action.*`) and holds no domain logic; there is no git API and no web fetch in the host | Keeps `engine-core` and `plugin-host` domain-agnostic (`product.md`); the Projects_Example proves a git-shaped view needs no git-shaped host code, the same way the games example proves it for posters |
| D-11 | A plugin cannot choose its own editor independent of the user's `open_with.editor` setting; that is deferred to the settings story | One Role, one user-controlled resolution order, keeps `action.open_with` simple and auditable for v1; per-plugin override is a plausible later extension, not required for the submission |

### Open

| ID | Question | Options | Affects |
|---|---|---|---|
| OD-1 | How a Draft_Plugin is registered beside a Saved_Plugin of the same id, given that a manifest `id` must equal its directory name | A: a draft slot in the Plugin_Runtime keyed by id, whose views shadow the saved ones. B: load the Draft under a derived id such as `<id>--draft` with a rewritten manifest | 12, 17 |
| OD-2 | Whether `preview_render` runs in a Preview_Worker or reads the live Draft_Plugin's last Definition | A: a throwaway Preview_Worker (as agreed; isolates failures, costs a Load). B: the live instance (cheaper, but only for the active view) | 6, 12 |
| OD-3 | PDF and docx parsing | A: `lopdf` for PDF metadata and text, `zip` plus `quick-xml` for docx. B: `pdf-extract` for PDF text. Either way bounded by Requirement 30 | 29, 30 |
| OD-4 | Where images are decoded | A: in the Shell, which hands RGBA to `view-host`. B: in a new decode module of `view-host` fed with bytes by the Shell | 34, 35 |
| OD-5 | How Child_Counts reach the templates | A: the Shell computes them and patches them into the Entry_Store like scraped fields. B: `plugin-host` computes them on the Location_Session | 23 |
| OD-6 | The money format's currency position and negative amounts | A: `1,234.50 EUR`, `-1,234.50 EUR`. B: a per-currency symbol table | 20 |
| OD-7 | How the model reaches the Projects_Example while building a projects view | A: a `projects` Starter that copies the Projects_Example package, like `table`, `tree`, `grid`, `cards` and `blank`. B: a Starter_Prompt that asks the model to write the scraper from the `plugin-api.md`/`examples` topic without a template package. C: both, with the Starter as the fast path and the prompt proving generality | 14, 48 |
| OD-8 | Whether the 20 ms per-entry `scrape.run` budget (plugin.md §14) suffices for the dirty check at the Dirty_Cap of 2,000 tracked files, measured against the `projects/` fixture and a larger synthetic repository | A: the existing budget suffices with `hash.sha1` on only the mismatched entries. B: the Dirty_Cap is lowered. C: a dedicated, larger budget is proposed for folder-scraper entries that declare a cost hint | 46, 48 |

### Proposed defaults

| ID | Value | Used in | Rationale |
|---|---|---|---|
| PD-1 | Draft_Directory `<Data_Directory>/plugin-drafts/<id>/`; Project_Store `<Data_Directory>/plugin-projects/<id>.json` | Glossary, 18 | Morph's own data, outside every Plugin_Directory, so a Draft is never discovered as a plugin |
| PD-2 | Tool descriptions ≤ 300 characters; all Plugin-mode schemas ≤ 16 KiB | 1.4 | Over 25 Tools are sent with every request; free-tier input limits are small |
| PD-3 | Plugin-mode Tool results cut at 4 KiB | 1.5 | Keeps each round trip small for rate-limited keys |
| PD-4 | Starters score 50 in `matches` | 2.5 | Beats the default explorer's 1 and stays below a specialised view's higher score |
| PD-5 | `read_plugin_file` returns at most 200 lines per call | 3.4 | A typical view module fits in one or two calls |
| PD-6 | Draft limits: 32 files, 256 KiB total | 3.6 | The existing `tools::plugin` limits |
| PD-7 | A failed patch suggests at most 3 near lines | 4.3 | Enough for the model to correct whitespace or a stale line |
| PD-8 | Preview and `sample_data` show 5 entries by default, `sample_data` at most 20 | 6.2, 6.6 | Enough to judge a column without sending the folder |
| PD-9 | `test_scraper` takes at most 10 entries | 7.4 | Bounds the content sent to the Provider |
| PD-10 | API_Reference topics: package, manifest, view, ctx-data, templates, primitives, actions, fs, doc, scrape, fmt, budgets, examples, plus `hash`, `zlib` and `permissions` once added | 8.1 | One topic per question a model asks while editing |
| PD-11 | Plugin-mode Instruction_Set addition ≤ 8 KiB | 8.3 | The full API stays available on demand |
| PD-12 | A Draft_Plugin's views are offered for every folder whatever their score | 12.2 | The user must see the draft while building it, even before `matches` is right |
| PD-13 | At most one Draft_Reload per 250 ms | 17.5 | Batches the edits of one model response |
| PD-14 | Number formats: `,` thousands, `.` decimals; `money` 2 decimals plus an optional ISO code; `percent` = value × 100, 1 decimal | 20.3, 20.4 | Locale-neutral, deterministic, testable |
| PD-15 | Child_Count counts at most 10,000 entries, 4 folders at a time | 23.2, 23.3 | Bounds the cost of a folder with many large subfolders |
| PD-16 | `max_width` tokens: `sm` 320, `md` 480, `lg` 640, `xl` 960 px | 26.3 | A readable text width at each step; not scaled by font scale, like spacing |
| PD-17 | `doc.parse_date` accepts `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM[:SS]`, `DD.MM.YYYY`, `MM/DD/YYYY` | 28.5 | The forms common in invoices and CSV exports; ambiguous forms beyond these return nil |
| PD-18 | At most 2 `doc.read` calls per scraped entry | 28.8 | A folder scraper reads one data file and one descriptor |
| PD-19 | Reader limits: 20 MiB input, 2 s, 256 KiB output, 64 MiB inflated, 10,000 archive members | 30 | Matches the thumbnail input bound of view.md §6.4 and stops zip bombs |
| PD-20 | Image decoders: png, jpeg, gif, webp, bmp, tiff, ico; SVG drawn as vector | 34.2 | The formats of view.md §6.5's `image` icon row that the `image` crate decodes, plus SVG which needs no codec |
| PD-21 | Thumbnails: 20 MiB input, 40 megapixels, 256 px, 64 MiB cache, 2 decodes at a time; `ui.image` sizes 64, 128, 256 px | 35, 36 | view.md §6.4 bounds plus a decompression-bomb guard |
| PD-22 | Uri_Allowlist `steam`, `http`, `https`; confirmation on the first use per plugin and scheme per session | 37 | The agreed schemes; a plugin cannot open a link the user has not seen once |
| PD-23 | Dirty_Cap 2,000 tracked files, beyond which Dirty shows `?` | 48.6, 48.7 | Keeps the per-entry scrape budget safe on a large repository without ever reporting a false clean |
| PD-24 | `hash.*` input bound 4 MiB per call, 16 MiB per phase call in total | 45.3, 45.4 | Large enough for a typical tracked file and a git blob, small enough to keep `scrape.run` within budget |
| PD-25 | `zlib.inflate`/`inflate_raw` default `max_out` 1 MiB, `max_ratio` 200, hard input cap 16 MiB | 46.3, 46.6 | Matches typical loose git objects and compressed office members while stopping a decompression bomb |
| PD-26 | `action.open_with` v1 Roles: `editor`, optionally `terminal` | 49.1 | The two application kinds a projects or code view plausibly needs first |
| PD-27 | Editor resolution order: `open_with.editor` setting, then `$VISUAL`/`$EDITOR` if a known GUI editor, then `code`/`zed`/`subl` on PATH, then none | 50.1 | Respects an explicit choice first, then the user's shell environment, then common editors, without guessing at a terminal editor |
| PD-28 | Grant_Store at `<Data_Directory>/plugin-grants.json`; bundled plugins are auto-granted their declared permissions on discovery | Glossary, 47.5 | Mirrors PD-1's placement for Morph's own data; a bundled plugin ships reviewed, so its declared permission needs no separate click |
| PD-29 | `action.open_with` confirmation: once per plugin and Role per session, mirroring PD-22 | 49.5 | Consistency with the existing `open_uri` confirmation rule |
| PD-30 | The Projects_Example reports `?` for a `.git/index` version other than 2 or 3 rather than attempting to parse version 4 | 48.6 | Version 4's prefix-compressed path encoding is materially more complex; `?` is honest and keeps the example a worked example, not a full git implementation |
| PD-31 | `projects/` fixture: at least 4 repositories (clean, dirty, detached HEAD, packed-refs) | 38.7 | Minimum needed to exercise each branch of the Projects_Example scraper and its tests |

## Amendments from the first run with real prompts (2026-12-02)

- **A saved fork is its own plugin.** A fork always gets a new id, and saving it installs it in My plugins without hiding or replacing the Bundled source. Both plugins stay listed, and the switcher offers both sets of views; the copy's draft views carry the `Draft` mark until Save.
- **Save keeps the view.** The draft stays on screen until the Saved_Plugin has loaded, then the host ends the draft and shows the view the user was on. The user never has to switch views to see a saved change.
- **A draft updates live.** Every Edit_Tool reload shows in the view area, including for a plugin that exists only as a draft. A Preview_Worker never changes a plugin's status, views or exit state.
- **A view that reads `child_count` starts the counting.** Choosing a view, reloading a draft and saving each re-check whether the active template needs folder counts.
- **The model knows what is on screen.** The open project section of the Turn context lists the views the plugin installs with the file that holds each, and names the view on screen, even when it belongs to another plugin.
- **The tool-call limit is 150 and a stopped Turn offers `Continue`.**
