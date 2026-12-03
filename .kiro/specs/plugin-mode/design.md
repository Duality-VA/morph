# Design Document: Plugin mode

| | |
|---|---|
| Feature | `plugin-mode` |
| Jira | MOR-27 "AI panel: right-hand side panel for the plugin-creating assistant", Plugin-mode part |
| Requirements | `.kiro/specs/plugin-mode/requirements.md` (approved) |
| Builds on | `.kiro/specs/ai-panel/` (Panel, Assist mode, Permission_Gate, Privacy_Log, Tool_Log, Redactor, Turn_Budget, Chat_Store), `.kiro/specs/app-shell/`, `docs/specs/plugin.md`, `docs/specs/view.md`, `docs/specs/integration.md` |
| Supersedes | For Plugin mode only: ai-panel Requirement 24 (Plugin mode flow), the Plugin-mode tool list of 10.7, the install-card rule of 18.5 and the `Replace` rule of 25.7 (decision D-8). The ai-panel files stay unchanged. |
| Engine changes | None. The design uses `Vfs::write_file` (`CreateNew`, `Replace`), `Vfs::create_dir`, listing and the Trash path through `Vfs::start` as engine.md §5.9 defines them. |
| Research date | 2026-12-01 (crates.io, RustSec, OSV; see "Research summary") |

## Overview

Plugin mode turns the assistant from a one-shot plugin installer into a workspace in which the model creates a view, sees what it renders, and changes it over several messages. The user saves once to install the result.

### The pipeline

A view is produced in three stages. Each stage has one owner and one kind of data.

| Stage | Owner | Language | Input | Output |
|---|---|---|---|---|
| Reader | `plugin-host` (`reader/`) | Rust | The bytes of one file, read through the Engine | A Reader_Result `{ kind, meta, text, tables }` |
| Scraper | The plugin's `scrape` table | Lua | An entry, `fs.*` and `doc.read` | Validated fields (plugin.md §9.1) |
| View | The plugin's `render` | Lua | `state` and `data` (entries with fields) | A token-styled view definition |
| Drawing | `view-host` | Rust | `view-model` data | Iced widgets |

Readers do the parsing that Lua cannot do safely or quickly: spreadsheets, PDFs, docx, image headers. They return generic structure and know no domain words (Requirement 30.9). The scraper decides what a field means. The view decides how it looks, using tokens only, because Lua values cannot carry Iced types and plugin.md §10.1 allows tokens only (D-4). The F3 work widens that token vocabulary: formats, Cell_Rules, Computed_Columns, `group_by`, `ui.cards`, the Summary_Strip and Layout_Props. Rule evaluation, grouping and aggregation run in `view-host` over plain data, so a large folder costs the plugin nothing per row.

### Building blocks, not domain features

The host offers a small set of general Building_Blocks and holds no domain logic (D-10). A plugin combines them into behaviour that differs per folder. When a case needs something the blocks cannot express, the answer is a new general block in the public API, never a shortcut for one content type (`product.md`).

| Building_Block | What it gives a plugin | Requirement | CP |
|---|---|---|---|
| `doc.read` | Structured content of one file: sheets, text, metadata | 28, 29 | CP4 |
| `fs.list`, `fs.stat`, `fs.read`, `fs.count`, `fs.find` | Listing, metadata, bytes, counts and in-folder search, all id-scoped | 23.6, 32 | CP1, CP3, CP5 |
| The `file` field type | A scraped reference to an entry inside the scraped folder | 33 | CP5 |
| `ui.image`, the cards image slot | Thumbnails drawn by the host | 24.4, 36 | CP5 |
| `hash.sha1`, `hash.sha256`, `hash.md5` | Digests of byte strings | 45 | CP4 |
| `zlib.inflate`, `zlib.inflate_raw` | Bounded decompression of zlib and raw deflate data | 46 | CP4 |
| The `hidden_entries` Permission | Hidden entries inside `scrape.run` and `update`, after the user grants it | 47 | CP5 |
| `action.open_uri`, `action.open_with` | A user press that opens an allowlisted URI, or an entry in the user's editor | 37, 49 | CP6 |

Two worked examples use only these blocks:

1. **Games folder** (F5 to F7). One subfolder per game with a poster and an `info.json`. A Folder_Scraper finds the poster with `fs.find`, returns it as a `file` field, reads `info.json` with `doc.read`, and the view draws a poster wall in the Cards_Template with a `Launch` button built by `action.open_uri`.
2. **Projects folder** (F5, F7). One subfolder per software project. The Projects_Example draws a table with Name, Branch, Commit, Last commit, Dirty and an `Open in editor` button. A Folder_Scraper computes every value in Lua from git's own files: `.git/HEAD`, the refs and `packed-refs`, the tail of `.git/logs/HEAD`, and `.git/index` parsed with `string.unpack` and compared with the working tree, with `hash.sha1` confirming a suspected change. Reading `.git` needs the Hidden_Entries_Permission, and the button is `action.open_with(id, "editor")`.

Nothing in Rust knows what a game, a poster, a branch or an index is. The second example matters because a git view is the case where a host shortcut ("add a git API") is most tempting. The design shows the view needs none (Requirement 48.11).

### The project model

The unit of work is a Plugin_Project, one per plugin id. It has four parts:

- **Draft**: the plugin's editable files in `<Data_Directory>/plugin-drafts/<id>/`. This directory is Morph's own data and lies outside every Plugin_Directory, so discovery never finds a Draft.
- **Draft_Plugin**: the Draft loaded into the Plugin_Runtime in a draft slot that shadows the Saved_Plugin of the same id, so the view area shows the draft live.
- **Project_Conversation**: the one Conversation of the project, continued whenever the project is reopened (D-9).
- **Project record**: `<Data_Directory>/plugin-projects/<id>.json` with the origin, the fork source, the conversation id and the content hash of the last save.

The model edits the Draft without approval cards, because a Draft is sandboxed like every plugin and cannot write files (D-2). The user approves only `Save` and `delete_plugin`, which are the two actions that write under the User_Plugin_Directory. Bundled plugins are read-only and are edited by forking (D-3).

### Boundaries

| Crate | Owns in this feature | Never does |
|---|---|---|
| `ai-host` | Tool argument types and schemas, the policy (Capabilities, `EditDraft`, the project grant), the pure patch function, the Edit_Report text, the API_Reference, the Instruction_Set | Touch a file, start a Lua state, depend on `plugin-host` |
| `plugin-host` | The draft slot, plugin replace and remove, the Preview_Worker, `doc.*`, `fs.count`, `fs.find`, the `file` field type, folder entries in `wants`, `action.open_uri`, `action.open_with`, `hash.*`, `zlib.*`, the Permission model (declaration, `GrantSet`, enforcement of `include_hidden`), the Readers, conversion of the new template properties | Know about projects, conversations or approval; know any content kind, git included |
| `view-model` | Plain data for formats, Cell_Rules, Computed_Columns, `group_by`, cards, summary, Layout_Props, and the Plugin_Landing and Project_Screen state | Depend on any workspace crate, Iced, Lua or `tokio` |
| `view-host` | Drawing the Plugin_Landing, the Project_Screen, the new templates and the image slot; evaluating rules, groups and summaries | Make a filesystem call, decode a file, depend on `ai-host` or `plugin-host` |
| `app` (Shell) | Effects: Draft file IO through the Vfs, the Project_Store, the Grant_Store file, the Draft_Reload debounce, Save and delete, Child_Counts, thumbnail decoding, URI opening, the Role_Resolver and the editor launch, implementing `ToolEnvironment` for project Tools | Run filesystem calls on the UI_Thread; start a process through a shell |

### Why follow-up edits failed, and the fix for each cause

The requirements list six causes found in the code on 2026-12-01. The research below confirmed each against the source.

| # | Cause (confirmed in code) | Design fix | Requirements | Built in |
|---|---|---|---|---|
| 1 | `GatedEnvironment::new` (`crates/ai-host/src/gate.rs`, line 54) creates `installs: Mutex<HashMap<String, PluginInstallPermit>>` for one Turn. In the next Turn the map is empty, so `tools::plugin::validate` finds the id in `known_ids` and returns `PluginError::Duplicate`. | The edit permission moves from the Turn to the Plugin_Project. The Shell holds an `OpenProject` grant across Turns and passes it into each Turn's gate. Edit_Tools need no permit; `EditDraft` targets are checked against the open project's Draft_Directory. `propose_plugin` leaves Plugin mode. | 1.6, 1.7, 9.4 | CP1 |
| 2 | `duplicate_decision` (`crates/plugin-host/src/runtime.rs`, line 274) returns `Replace` only for a runtime-added plugin whose status is `Failed`, and `Reject` for every `Startup` plugin. Saving over a loaded plugin ends with "a plugin with this id is already registered". | `Runtime::replace_plugin` replaces any plugin whose Plugin_Directory of origin is the User_Plugin_Directory or which was added at runtime, whatever its status, with a new worker generation. It refuses Bundled plugins. `Runtime::remove_plugin` and the draft slot (`load_draft`, `unload_draft`) complete the set. | 12.1–12.9 | CP1 |
| 3 | `propose_plugin` takes every file in full (`ProposePluginArgs.files`, bounded by `MAX_PLUGIN_BYTES` = 256 KiB in `tools/plugin.rs`). A one-line change costs the whole package in output tokens. | Single-file Edit_Tools: `write_plugin_file`, `patch_plugin_file` with exact search and replace, `delete_plugin_file`, `rename_plugin_file`, `set_manifest`. | 3, 4 | CP1 |
| 4 | The read Tools are scoped to the Location (ai-panel Requirement 16). The User_Plugin_Directory lies outside the Scope, so reading a plugin file needs an Approval_Card. | `list_plugin_files` and `read_plugin_file` read the open project's Draft, which is Morph's own data and needs no card. | 3.3, 3.4 | CP1 |
| 5 | `crates/ai-host/instructions/plugin-api.md` line 32 gives `fs.list(id, { limit = 2000, cursor })`, while `fs_api.rs` sets `MAX_LIMIT` to 1,000. Line 35 says binary files are refused, which `fs_api.rs` does not do. Scrapers, field types, `fields.<name>` and groups are absent. | The API_Reference is split by topic, read on demand with `api_reference(topic)`, and kept true by tests that compare its function list and numeric limits with what the Plugin_Host registers and enforces. | 8, 23, 32 | CP1 (topics grow with each checkpoint) |
| 6 | The model receives load diagnostics only when a load fails (`plugins.rs` `finish_with_diagnostics`) and never sees a render. | Every Edit_Tool returns an Edit_Report after the Draft_Reload: the change, the reload outcome, Structured_Diagnostics with file and line, and a Preview_Summary of what the view shows. `preview_render`, `sample_data` and `test_scraper` let the model check data before and after an edit. | 5, 6, 7, 9 | CP1 |

### Reading guide

The document runs in this order: the overview, research, goals, architecture and the checkpoint map; then, under Components and Interfaces, the F1 and F2 components (Tools, drafts, the workspace UI and its state machines); the F3 view API; the F4 to F7 Readers and byte building blocks, folder scrapers, the Hidden_Entries_Permission, the Projects_Example, images, `open_uri` and `open_with`. After that come the data model summary, Correctness Properties, error handling, testing strategy, the F8 and F9 work, and the Decisions table with the final value of every open decision and proposed default.

## Research summary

### Code facts the design relies on

These were read in the Repository on 2026-12-01. Paths are relative to the Repository root.

| Area | Finding | Consequence for the design |
|---|---|---|
| Runtime registration | `Runtime::add_plugin(PreparedPlugin) -> Result<Seq, RuntimeError>` registers a plugin with `PluginOrigin::Runtime`, spawns its worker and sends `Load` without blocking; the load result arrives as `LocationEvent::PluginAdded`. `PluginOrigin` has only `Startup` and `Runtime` and does not record which root a startup plugin came from. | Requirement 12.8 needs a new field: each `PluginMeta` records its Plugin_Directory index, and a public `PluginSource { Bundled, User, Runtime }` is derived from it. |
| Generations | `Runtime` already keeps `seqs`, `stale` watermarks and `retired` workers, and `bump_generation` runs when a failed plugin is replaced. | Replace, remove and the draft slot reuse the same generation machinery (Requirement 12.6) instead of adding a second one. |
| Preparation | `discovery::prepare_plugin(dir: &Path)` validates a candidate directory with blocking `std::fs` calls and returns `PreparedPlugin` or `Vec<Diagnostic>`. Workers read sources with blocking reads in `bounded_read.rs`. | A Draft must be real files on disk. The Shell calls `prepare_plugin` on a blocking thread, then hands the `PreparedPlugin` to the runtime (Requirement 12.1: no filesystem call on the calling thread). |
| Chunk names | `sandbox.rs` loads the entry with `set_name(format!("@{}", entry))` (line 88) and modules with `set_name(format!("@{relative}"))` (line 266). | Lua error messages already start with `<plugin-relative path>:<line>:`. Structured_Diagnostics parse that prefix (Requirement 5.4). |
| `fs` limits | `fs_api.rs`: `DEFAULT_LIMIT` 500, `MAX_LIMIT` 1,000, `MAX_READ_BYTES` 1 MiB, `CALL_TIMEOUT` 2 s. `budget.rs`: `FS_TOTAL_LIMIT` 2 s, `READ_TOTAL_LIMIT` 4 MiB, `MEMORY_LIMIT_BYTES` 64 MiB. These constants are private (`const` or `pub(crate)`). | The API_Reference sync test (Requirement 8.6) needs them visible: `plugin-host` exposes a `limits` module of public constants that both the code and the test read. |
| `fs` calls | `FsAccess` carries `Arc<dyn Vfs>` and a `tokio::runtime::Handle`; `fs_api.rs` spawns the Vfs future on that handle and waits on a channel. | Readers use the same handle with `spawn_blocking` (Requirement 30.5), so `plugin-host` needs no new runtime. |
| Element types | `ui_api.rs` registers 17 constructors in `ELEMENT_TYPES`, ending with `table`, `tree`, `grid`. | `cards` and `image` are added to that list; the API_Reference test enumerates the namespace tables at run time instead of copying the list. |
| Scraper `wants` | `scrape/job.rs` and `scrape/spec.rs` call `wants` per candidate entry; no kind filter was found in the scrape path. | Requirement 32.1 is mostly a contract statement plus a test; the design confirms folder delivery with a test before CP1 relies on it for item counts. |
| Session ids | `session.rs` `IdRecord::is_directory` accepts `IdKind::Location` and directory entries; `fs.list` refuses others with `NotDirectory`. | `fs.count` and `fs.find` reuse this check and the same `IdTable` (Requirement 32.4). |
| Tool environment | `ToolEnvironment` (`crates/ai-host/src/provider.rs`, line 422) has `execute`, `decide`, `plugin_context`, `run_plan` and `install_plugin`. `PluginContext` carries `root`, `known_ids` and `conversation`. | Project Tools are one more method family on this trait, implemented by the Shell (Requirement 44.3). `install_plugin` and `PluginContext` retire with `propose_plugin`. |
| Tool list | `tools::tool_specs(mode)` (`tools/mod.rs`, line 336) adds `propose_plan` in Assist and `propose_plugin` in Plugin mode. `access.rs` maps unknown tool names to `Capability::WritePlugin`. | Plugin mode gets its own list; the capability map gains `EditDraft` and stops defaulting unknown names to `WritePlugin` (an unknown name is refused instead). |
| Path rule | `tools/plugin.rs` has a private `allowed_path` and the public limits `MAX_PLUGIN_FILES` 32 and `MAX_PLUGIN_BYTES` 256 KiB. | `allowed_path` becomes the shared `tools::project::paths` check (Requirement 3.1); the limits stay as they are (PD-6). |
| Instructions | `instructions.rs` embeds `plugin-api.md` and `plugin-sandbox.md` with `include_str!` and adds both in `Mode::Plugin`. A test asserts every tool name appears in the built-in instructions. | The Plugin-mode Instruction_Set is replaced by a workflow text of at most 8 KiB plus the topic list (Requirement 8.3); the existing test keeps guarding tool names. |
| Turn budget | `budget.rs`: `MAX_TOOL_CALLS` 32, `MAX_TOKENS` 200,000, `MAX_CONTENT_BYTES` 512 KiB. | Requirement 9.5 uses these values unchanged. |
| Name clash | `crates/view-host/src/view_area/drafts.rs` already means the typed-value store of inputs. | New view-host code uses the word `project`, never `drafts`, for module names. |
| Dependencies | `plugin-host` depends on `engine-core`, `mlua`, `thiserror`, `tokio` (`sync`, `rt`), `toml` and `view-model`. `view-host` depends on `engine-core`, `iced` (`advanced`) and `view-model`. `ai-host` depends on `engine-core` and `view-model` among workspace crates. Workspace `rust-version` is 1.97.1. | The new parser crates go into `plugin-host` only, and `image` into `app` only. Every MSRV below is under 1.97.1. |

### Crate versions checked on crates.io

Checked through the crates.io API on 2026-12-01. Advisories were checked in the RustSec advisory database and OSV for each crate. "Open advisories" means advisories whose affected range includes the version named here.

| Crate | Latest stable | Licence | MSRV | Open advisories | Role |
|---|---|---|---|---|---|
| `calamine` | 0.39.0 (2026-11-29) | MIT | 1.89 | None | xlsx, xls, xlsb, ods |
| `csv` | 1.4.0 | Unlicense/MIT | 1.73 | None | csv, tsv |
| `lopdf` | 0.47.0 (2026-11-04) | MIT | 1.88 | None (RUSTSEC-2026-0187 fixed in 0.42.0) | PDF metadata and text |
| `kamadak-exif` | 0.6.2 | BSD-2-Clause | 1.60 | None (RUSTSEC-2021-0143 fixed in 0.5.3) | EXIF |
| `imagesize` | 0.15.0 | MIT | not declared | None | Image dimensions without decoding |
| `zip` | 9.9.0 (2026-11-28) | MIT | 1.89 | None (the 2026 advisories are fixed in 9.0.0 and 9.0.5) | docx members, zip index |
| `quick-xml` | 0.42.0 | MIT | 1.86 | None (RUSTSEC-2026-0194 and -0195 fixed in 0.41.0) | docx XML |
| `image` | 0.25.10 | MIT OR Apache-2.0 | 1.88 | None | Thumbnail decoding in the Shell |
| `rust_xlsxwriter` | 0.105.0 (2026-11-29) | MIT OR Apache-2.0 | 1.88 | None | Fixture generation only |
| `tar` | 0.4.46 | MIT OR Apache-2.0 | 1.63 | None (PAX fix GHSA-3pv8-6f4r-ffg2 is in 0.4.46) | tar index (candidate, decided in the Readers part) |
| `flate2` | 1.1.11 | MIT OR Apache-2.0 | 1.67 | None | gz header (candidate) |
| `sevenz-rust2` | 0.27.0 | Apache-2.0 | 1.93 | None (RUSTSEC-2026-0624 fixed in 0.21.1) | 7z index (candidate) |
| `pdf-extract` | 0.12.1 | MIT | not declared | None | Rejected for OD-3, see below |

Every version named in Requirement 44.8 is still the latest stable release on 2026-12-01. The design uses them unchanged. Requirement 44.8 still applies at implementation time: a task that adds a dependency checks crates.io again on its own day and records the result.

### The calamine advisories (Requirement 30.8)

- **RUSTSEC-2026-0436** is filed against `calamine`. The CFB (OLE2) parser used for xls, xlsb and VBA projects could panic on a short directory chunk and allocate without bound on a self-referential DIFAT chain. The advisory lists 0.38.0 as patched, through calamine PR #762. ([RustSec advisory-db entry](https://github.com/rustsec/advisory-db/blob/main/crates/calamine/RUSTSEC-2026-0436.md))
- **RUSTSEC-2026-0317** is filed against the `sheets-diff` crate, not `calamine`, which is why it does not appear in calamine's folder of the advisory database. The advisory describes a 512-byte input that makes `Xlsx::new` request several gigabytes, because a sector count from the CFB header reached `Vec::with_capacity` unchecked, and it names the underlying defect as calamine issue #714. `sheets-diff` 3.2.0 works around it by refusing input that does not start with the ZIP signature. ([OSV entry](https://osv.dev/vulnerability/RUSTSEC-2026-0317), [RustSec page](https://rustsec.org/advisories/RUSTSEC-2026-0317.html))
- Calamine issue #714 was closed on 2026-10-18 by PR #729 ("stop allocating from unchecked header sector counts"). The calamine changelog lists PR #729 under 0.37.0 and PR #762 under 0.38.0. Version 0.39.0 (2026-11-29) replaces the built-in CFB code with the `cfb` crate (0.16.0, no OSV advisories) and is described as the first of a series of hardening releases. ([calamine changelog](https://github.com/tafia/calamine/blob/master/Changelog.md), [issue #714](https://github.com/tafia/calamine/issues/714))

Decision: `calamine` 0.39.0, with two defences that do not depend on the crate. The spreadsheet Reader checks the content signature before it calls calamine, as `sheets-diff` does: the ZIP signature for xlsx, xlsb and ods, and the CFB signature for xls. It also applies the 20 MiB input limit, the 64 MiB inflated-data limit and the panic boundary of Requirement 30. The second defence matters because the RUSTSEC-2026-0317 text notes that an oversized allocation aborts the process instead of panicking, and `catch_unwind` cannot catch an abort. Calamine 0.39.0 pulls `zip ^9.1` and `quick-xml ^0.42`, the same majors the docx Reader uses, so the two Readers share one copy of each.

Content was rephrased for compliance with licensing restrictions.

### OD-3 resolved: PDF and docx crates

- **PDF: `lopdf` 0.47.0 (option A).** `pdf-extract` 0.12.1 depends on `lopdf ^0.42`. It would add a second, older `lopdf` beside any direct use, plus font and CMap parsers (`cff-parser`, `type1-encoding-parser`, `adobe-cmap-parser`, `postscript`) whose bounds Morph would also have to trust. `lopdf` alone gives the document information dictionary, the page count and per-page text extraction. The Reader uses `default-features = false`, which drops `rayon` and `chrono`, and parses PDF date strings (`D:YYYYMMDDHHmmSS`) itself. The text-quality cost is accepted: Requirement 29.8 asks for text "where the text layer can be extracted", and a PDF without usable text returns metadata only.
- **docx: `zip` 9.9.0 and `quick-xml` 0.42.0.** A docx file is a ZIP container. The Reader reads `word/document.xml` for paragraphs (`w:p`, `w:t`) and `docProps/core.xml` for the title, author and dates. Both crates are already in the tree through calamine. `zip` uses `default-features = false` with only `deflate`, so the AES, bzip2, lzma, xz, zstd and ppmd decoders are not compiled.
- **Residual risk.** RUSTSEC-2026-0187 was a stack overflow on deeply nested PDF objects, fixed in 0.42.0. A stack overflow aborts and is not caught by the panic boundary, so the Readers part of this design specifies the stack size of the Reader threads and a nesting bound checked before parsing.

### The Iced `image` feature (Requirement 34)

`iced` 0.14.0 is still the latest release. In its manifest, `image` enables `image-without-codecs` and `image/default`, and `image-without-codecs` enables `iced_widget/image` and the optional `image` dependency. The default features of `image` 0.25.10 are `rayon` and `default-formats`, which compile every codec. ([iced 0.14.0 on crates.io](https://crates.io/crates/iced/0.14.0), [image 0.25.10 on crates.io](https://crates.io/crates/image/0.25.10))

Requirement 34.3 has the Shell decode images and pass RGBA pixels to `view-host`, which then needs only the image widget and `iced::widget::image::Handle::from_rgba`, not Iced's decoders. The design therefore enables `image-without-codecs` on the workspace `iced` dependency. The Shell depends on `image` 0.25.10 with `default-features = false` and the features `png`, `jpeg`, `gif`, `webp`, `bmp`, `tiff` and `ico` (PD-20); SVG needs no codec because the view draws it as vector art. Cargo unifies the two uses of `image`, so the build contains exactly those decoders. Enabling the plain `image` feature would compile every default codec, AVIF and EXR among them, and would make PD-20 impossible to honour. This is a wording deviation from Requirement 34.1, which names the feature `image`. The intent of 34.1 is met: the feature change is deliberate, and `tech.md` is updated in the same change. The final Decisions table records it.

### Byte building block crates (Requirements 45, 46, 44.8)

Checked through the crates.io API and the RustSec advisory database on 2026-12-01. RustSec keeps a package page only for crates with at least one advisory; the pages for `sha1`, `md-5`, `flate2` and `miniz_oxide` do not exist, and the `sha2` page lists only advisories for 0.9.7 and 0.10.0.

| Crate | Requirement 44.8 named | Latest stable | Licence | MSRV | Open advisories | Already in `Cargo.lock` |
|---|---|---|---|---|---|---|
| `sha1` | 0.11.0 | 0.11.0 (2026-03-27) | MIT OR Apache-2.0 | 1.85 | None | Only 0.10.7, through `tungstenite`. Adding 0.11.0 adds a second copy; both use their own `digest` major (0.10.7 and 0.11.3), and both are already locked |
| `sha2` | 0.11.0 | **0.11.3** (2026-11-30) | MIT OR Apache-2.0 | 1.88 | None (RUSTSEC-2021-0100 affects 0.9.7 only) | 0.10.9 (through `iced_test`) and **0.11.2**, through `rig-core` and `secret-service`. **0.11.2 was yanked on 2026-11-30**; its changelog lists backend refactors, and 0.11.3 fixes the aarch64 big-endian and RISC-V backends. No advisory is filed. Requiring `0.11.3` moves the lock to 0.11.3 for all three users |
| `md-5` | 0.11.0 | 0.11.0 (2026-03-27) | MIT OR Apache-2.0 | 1.85 | None | No |
| `flate2` | 1.1.5 | **1.1.11** (2026-11-06) | MIT OR Apache-2.0 | 1.67 | None | 1.1.11, through `png` and `usvg`; its backend `miniz_oxide` 0.9.1 has no advisory. The Readers part already chose 1.1.11 for the gzip header, so `zlib.*` reuses the same copy |

Decision: `sha1` 0.11.0, `sha2` 0.11.3, `md-5` 0.11.0 and `flate2` 1.1.11 (default `rust_backend`, pure Rust), all in `plugin-host` only. The two version changes against Requirement 44.8 are newer releases of the same minor line; 44.8 itself requires the version checked on the day, so this needs no wording change. ([sha2 changelog](https://github.com/RustCrypto/hashes/blob/master/sha2/CHANGELOG.md), [RustSec sha2 page](https://rustsec.org/packages/sha2.html), [crates.io flate2 versions](https://crates.io/crates/flate2/versions))

### The git index format and Lua `string.unpack` (Requirement 48)

The git documentation describes the index file as follows ([index-format](https://git-scm.com/docs/index-format)), paraphrased:

- A 12-byte header: the signature `DIRC`, a 4-byte version (2, 3 or 4) and a 32-bit entry count. All numbers are big-endian.
- Each entry: 32-bit ctime seconds and nanoseconds, mtime seconds and nanoseconds, dev, ino, mode, uid, gid and file size (truncated to 32 bits), then the object name (20 bytes for SHA-1, 32 for SHA-256 repositories), then 16-bit flags (assume-valid, extended, a 2-bit merge stage, a 12-bit name length).
- From version 3, an extra 16-bit field follows when the extended flag is set, holding the skip-worktree and intent-to-add bits.
- Versions 2 and 3: the path, NUL-terminated, padded with 1 to 8 NUL bytes to a multiple of eight bytes from the entry start.
- Version 4: no padding. The path is prefix-compressed: a variable-width integer N (the encoding of OFS_DELTA offsets in pack files) says how many bytes to drop from the end of the previous path, followed by a NUL-terminated suffix.
- The mode's top 4 bits give the object type: regular file, symbolic link or gitlink (a submodule). A sparse index may hold directory entries with mode `040000`. Optional extensions follow the entries; the `link` extension marks a split index whose entries live in a second file.

Lua 5.4 `string.unpack` reads all of this directly ([Lua 5.4 manual §6.4.2](https://www.lua.org/manual/5.4/manual.html#6.4.2)): `>` selects big-endian, `I4` and `I2` read unsigned integers, `c20` or `c32` read the object name as a fixed-length string, `z` reads a NUL-terminated string, and the function returns the position after the last read value, so the parser walks the file with one cursor. Lua 5.4 integers are 64-bit, so a 32-bit field never overflows. One call with a combined format (`">I4I4I4I4I4I4I4I4I4I4c20I2"`) reads the fixed part of an entry, which keeps the parse to a few microseconds per entry. The variable-width integer of version 4 is a short loop over `string.byte`. The sandbox opens `string` (`sandbox.rs`, line 40) and removes only `string.dump`, so `string.unpack` is available today.

Consequences: versions 2, 3 and 4 are all parsed in Lua (PD-30 final value, below). A split index (`link` extension), a sparse directory entry and a SHA-256 index whose object format the scraper cannot confirm make Dirty `?`.

Content was rephrased for compliance with licensing restrictions.

### Launching an editor with one argument on Windows (Requirement 49.6)

`std::process::Command` never starts a shell on Linux: the arguments go to `execve` as a vector, so a path with spaces, quotes or `$` reaches the editor as one argument. On Windows the API passes one command-line string, and each program splits it itself. Batch files are the exception: `code.cmd`, the shim that VS Code puts on PATH, runs inside `cmd.exe`, which has its own splitting and expansion rules. In April 2024 the Rust Security Response WG published CVE-2024-24576: the standard library's escaping for `.bat` and `.cmd` arguments was incomplete, and crafted arguments could run arbitrary commands. Since Rust 1.77.2 the escaping is stricter, and `Command` returns an `InvalidInput` error at spawn when it cannot escape an argument safely. A bypass through batch file names with trailing dots or spaces (CVE-2024-43402) was fixed in 1.81.0. The workspace uses toolchain 1.100, which contains both fixes. ([Rust advisory GHSA-q455-m56c-85mh](https://github.com/rust-lang/rust/security/advisories/GHSA-q455-m56c-85mh), [CVE-2024-43402 summary](https://docs.bell-sw.com/security/cves/CVE-2024-43402/))

Decision for the Role_Resolver (F7, "open_with and Role resolution"):

- Prefer an `.exe`. For a `code.cmd` found at `<install>\bin\code.cmd`, the resolver uses `<install>\Code.exe` when that file exists, so no `cmd.exe` is involved. This layout is not verified here: the CP6 task checks it on the Windows_Machine, confirms that `Code.exe <path>` opens the path, and records the result. If it does not, the resolver keeps the `.cmd` path below.
- When only a `.cmd` exists, the Shell runs it through `Command` with the path as the one argument and relies on the standard library's escaping. A path the library refuses (`InvalidInput`) is reported as `Could not open <name> in <editor>: the path cannot be passed safely to a .cmd launcher`, and no process starts. The Shell never builds a `cmd /c` string itself.

Content was rephrased for compliance with licensing restrictions.

## Goals and non-goals

### Goals

1. A user creates a view with the assistant and changes it in later messages and later sessions without errors caused by Morph (causes 1 to 6).
2. An edit costs about as many tokens as the change. A free-tier Gemini key can run a five-message session.
3. After every edit the model sees whether the plugin loads and what it shows, and can fix its own errors.
4. The user approves exactly two kinds of write, Save and delete, and Bundled plugins stay untouched.
5. Generated views can show formatted, styled, grouped, summarised and image-bearing content through tokens only.
6. Scrapers can read the common office, data and image formats through bounded, panic-safe Readers.
7. Every checkpoint is a valid submission state: the Quality_Gates pass, the README claims only what works, and the demo can be recorded.

### Non-goals

- The non-goals in the requirements' "Out of Scope" list: hand editing in the window, non-Lua plugins, network access, plugin writes, OCR, encrypted documents, disk caches for Reader results and thumbnails, a marketplace, per-edit undo, and Assist-mode changes.
- A new engine capability (Requirement 42.6).
- A general plugin IDE. The diff of a Project_Event is the only code the user sees.
- Lua access to Iced types, raw colours or pixel values (D-4).
- Locale-dependent number formats. PD-14 fixes `,` and `.`.

## Architecture

### Module layout

New files are marked **new**; changed files are marked *changed*. Module names follow the Repository conventions. The checkpoint column says when a file first appears; a file may grow in later checkpoints.

#### `ai-host`

| File | Status | Contents | CP |
|---|---|---|---|
| `src/tools/project/mod.rs` | **new** | The Plugin-mode tool list and descriptions (≤ 300 characters each), and the schema size test | CP1 |
| `src/tools/project/args.rs` | **new** | One argument struct per Tool, each `#[serde(deny_unknown_fields)]` with a `schemars` schema | CP1 |
| `src/tools/project/paths.rs` | **new** | `PluginPath`, the validated plugin-relative path (moved from the private `allowed_path` of `tools/plugin.rs`), and `PluginIdArg` | CP1 |
| `src/tools/project/patch.rs` | **new** | The pure patch function: line-end normalisation, unique match, near-line suggestions, ordered multi-edit | CP1 |
| `src/tools/project/report.rs` | **new** | Text for the Edit_Report, the Preview_Summary, Structured_Diagnostics and `list_plugins`, built from DTOs, with the 4 KiB cut | CP1 |
| `src/project.rs` | **new** | `OpenProject` (plugin id, Draft_Directory as a `VfsPath`), the project grant the Shell keeps across Turns, and the project DTOs exchanged with the Shell | CP1 |
| `src/reference/mod.rs`, `instructions/reference/*.md` | **new** | The API_Reference, one Markdown file per topic, compiled in with `include_str!` | CP1 |
| `instructions/plugin-workflow.md` | **new** | The Plugin-mode Instruction_Set text (≤ 8 KiB) | CP1 |
| `instructions/plugin-summary.md` | **new** | The API summary sent with every Plugin-mode request: one line per Lua function, the field types and the limits of Requirement 8.4; with the workflow text at most 8 KiB | CP1 |
| `src/gate.rs` | *changed* | `GatedEnvironment::new` takes `Option<OpenProject>` instead of building an `installs` map; `propose_plugin` handling is removed | CP1 |
| `src/permission.rs`, `src/tools/access.rs` | *changed* | `Capability::EditDraft`; the Draft_Directory check; an unknown tool name is refused instead of mapping to `WritePlugin` | CP1 |
| `src/provider.rs` | *changed* | `ToolEnvironment::project(call) -> ProjectOutcome`; `install_plugin` and `PluginContext` are removed | CP1 |
| `src/agent.rs` | *changed* | Step labels for the new Tools; marks the last Edit_Tool of one model response, so that the Shell runs one Draft_Reload per response | CP1 |
| `src/instructions.rs` | *changed* | Plugin mode uses `plugin-workflow.md` and the topic list instead of `plugin-api.md` and `plugin-sandbox.md` | CP1 |
| `src/tools/plugin.rs`, `instructions/plugin-api.md`, `instructions/plugin-sandbox.md` | *removed* | `propose_plugin`, `PluginInstallPermit` and the old texts; their limits move to `tools/project` | CP1 |

#### `plugin-host`

| File | Status | Contents | CP |
|---|---|---|---|
| `src/limits.rs` | **new** | Public constants for every limit the API_Reference states; `fs_api.rs`, `budget.rs` and the readers use them | CP1 |
| `src/draft.rs` | **new** | The draft slot: `Runtime::load_draft`, `unload_draft`, view shadowing and the draft mark in `ViewInfo` | CP1 |
| `src/preview.rs` | **new** | The Preview_Worker: a one-shot worker that loads a prepared Draft and runs `validate`, `preview_render` or `test_scraper`, then stops | CP1 |
| `src/runtime.rs` | *changed* | `PluginSource` per plugin; `replace_plugin` and `remove_plugin`; Preview_Workers joined by `shutdown_with_deadline` | CP1 |
| `src/diagnostics.rs` | *changed* | File, line and phase on each diagnostic, parsed from the `@<path>:<line>:` chunk prefix; host traceback lines removed | CP1 |
| `src/fs_api.rs` | *changed* | `fs.count` (CP3); `fs.find` (CP5) | CP3, CP5 |
| `src/ui_api.rs`, `src/convert/elements.rs` | *changed* | Conversion of the F3 properties and `ui.cards` (CP3); `ui.image` (CP5); `action.open_uri` (CP6) | CP3, CP5, CP6 |
| `src/convert/template_props.rs` | **new** | Parsing of the F3 keys (formats, rules, computed columns, `group_by`, summary, Layout_Props) with warn-and-drop | CP3 |
| `src/fmt_api.rs` | *changed* | `fmt.number`, `fmt.money`, `fmt.percent` | CP3 |
| `src/convert/action.rs`, `src/convert/source.rs`, `src/delivery.rs`, `src/sandbox.rs` | *changed* | The `host.open_uri` identity check and the `HostOpenUri` delivery route | CP6 |
| `src/doc_api.rs` | **new** | The `doc` namespace: `doc.read` and `doc.parse_date` | CP4 |
| `src/api_args.rs` | **new** | Argument helpers shared by `fs_api.rs` and `doc_api.rs` | CP4 |
| `src/reader/` (`mod.rs`, `pool.rs`, `sniff.rs`, `bounds.rs`, `spreadsheet.rs`, `delimited.rs`, `text.rs`, `json.rs`, `image.rs`, `docx.rs`, `pdf.rs`, `archive.rs`, `date.rs`, `print.rs`) | **new** | The Readers, the dedicated reader pool, the content-signature check, the output bounds, date conversion and the `peek_file` text form | CP4 |
| `src/scrape/fields.rs`, `src/scrape/cache.rs` | *changed* | The `file` field type and the folder modified time in the cache key | CP5 |
| `src/hash_api.rs` | **new** | The `hash` namespace: `hash.sha1`, `hash.sha256`, `hash.md5`, the 4 MiB input bound and the 16 MiB per-call total | CP4 |
| `src/zlib_api.rs` | **new** | The `zlib` namespace: `zlib.inflate`, `zlib.inflate_raw`, `max_out` and `max_ratio`, the streaming loop over `flate2::Decompress` | CP4 |
| `src/permissions.rs` | **new** | `Permission`, the manifest `permissions` list, `GrantSet`, `GrantFile` (the pure JSON codec of the Grant_Store), and `effective(declared, grants)` | CP5 |
| `src/manifest.rs` | *changed* | Parses `permissions`; warns about and drops an unknown name | CP5 |
| `src/fs_api.rs`, `src/session.rs` | *changed* | The `include_hidden` option of `fs.list`, `fs.find` and `fs.stat`; `NotGranted`; `IdRecord.hidden`; `IdTable::forget_hidden` | CP5 |
| `src/budget.rs` | *changed* | `CallMeter::hashed_bytes` for the 16 MiB total of Requirement 45.4 | CP4 |
| `src/convert/action.rs`, `src/delivery.rs`, `src/location.rs` | *changed* | `action.open_with` with the same-render identity rule; the `HostOpenWith` route; `LocationEvent::OpenWithRequested`; dropping actions that name a hidden entry while the toggle is off | CP6 |

#### `view-model`

| File | Status | Contents | CP |
|---|---|---|---|
| `src/project.rs` | **new** | Plain state of the Plugin_Landing and the Project_Screen: plugin rows, Plugin_Origin, Project_Status, Project_Events | CP1 (events), CP2 (screens) |
| `src/preview.rs` | **new** | `PreviewData`: the template kind, columns, groups, rows of cell text, empty-column notes | CP1 |
| `src/format.rs` | *changed* | The column formats of Requirement 20 | CP3 |
| `src/rules.rs` | **new** | `CellRule`, `Condition`, and the pure first-match function | CP3 |
| `src/template.rs`, `src/group.rs`, `src/field.rs` | *changed* | `ColumnSpec` gains `format`, `rules`, `visible` and the computed kind; `CardsSpec`; `SummaryItem`; `GroupBy`; `FieldRef::ChildCount` (CP3); `ColumnSpec.button` with `RowButton` and `RowAction` (CP6) | CP3, CP6 |
| `src/value.rs` | *changed* | `CellValue` and `ChildCount` (CP3); `FieldType::File` and `FieldValue::File` (CP5) | CP3, CP5 |
| `src/action.rs` | *changed* | `HostAction::OpenUri` (CP6); `HostAction::OpenWith` and `Role` (CP6) | CP6 |
| `src/project.rs` | *changed* | `PermissionRow` on a `PluginRow`: declared, granted and pending Permissions for the landing controls | CP5 |
| `src/layout.rs`, `src/node.rs` | *changed* / **new** | Layout_Props tokens (CP3) and the `Image` node (CP5) | CP3, CP5 |

#### `view-host`

| File | Status | Contents | CP |
|---|---|---|---|
| `src/frame/assistant/landing.rs` | **new** | The Plugin_Landing | CP2 |
| `src/frame/assistant/project.rs` | **new** | The project header, Project_Event rows and the read-only diff | CP1 (events), CP2 (header) |
| `src/frame/assistant/state.rs`, `reduce.rs`, `screens.rs` | *changed* | Panel_Screen variants and transitions for landing and project | CP2 |
| `src/template/preview.rs` | **new** | Builds `PreviewData` with the same formatting, rule and grouping code the widgets use | CP1 |
| `src/template/rules.rs`, `group_by.rs`, `summary.rs`, `cards.rs` | **new** | Rule evaluation, host-built groups, the Summary_Strip and the Cards_Template | CP3 |
| `src/template/thumbs.rs` | **new** | The image slot, drawn from RGBA handles the Shell supplies, with the icon fallback | CP5 |
| `src/view_area/` | *changed* | The `Draft` mark in the view switcher and the draft failure state (CP2); Uri_Action and Open_With_Action tooltips (CP6) | CP2, CP6 |
| `src/template/kind.rs` | *changed* | Row buttons and their `RowButton` message | CP6 |
| `src/frame/assistant/landing.rs`, `src/frame/dialog.rs` | *changed* | Permission rows with `Grant` and `Revoke` (CP5); the `OpenWith` confirmation dialog (CP6) | CP5, CP6 |

#### `app` (Shell)

| File | Status | Contents | CP |
|---|---|---|---|
| `src/assistant/project/mod.rs` | **new** | `ProjectState`: the open project, its Project_Status and the open, close and Mode transitions | CP1 |
| `src/assistant/project/store.rs` | **new** | The Project_Store: record read and write on the Async_Runtime | CP1 |
| `src/assistant/project/draft_io.rs` | **new** | Draft file IO through the Vfs, confined to the Draft_Directory | CP1 |
| `src/assistant/project/tools.rs` | **new** | The Shell's `ToolEnvironment::project` implementation | CP1 |
| `src/assistant/project/reload.rs` | **new** | The 250 ms Draft_Reload debounce and the Edit_Report assembly | CP1 |
| `src/assistant/project/save.rs` | **new** | Save, Revert, discard and `delete_plugin` | CP1 |
| `src/assistant/project/events.rs` | **new** | Project_Events and their diffs | CP1 |
| `src/assistant/project/manifest.rs` | **new** | `set_manifest` and Starter id/name rewriting with `toml_edit`, keeping other keys and comments | CP1 |
| `src/assistant/project/hash.rs` | **new** | The 64-bit FNV-1a content hash of a plugin tree | CP1 |
| `starters/<table, tree, grid, cards, blank>/` | **new** | The Starter packages, embedded with `include_str!` | CP1 (`cards` from CP3) |
| `src/child_count.rs` | **new** | The Child_Count queue and cache | CP3 |
| `src/thumbs.rs` | **new** | The thumbnail decode queue and the Thumbnail_Cache | CP5 |
| `src/uri.rs` | **new** | The Uri_Allowlist, the validation and the confirmation flow | CP6 |
| `src/grants.rs` | **new** | The Grant_Store: reading and writing `<Data_Directory>/plugin-grants.json` on the Async_Runtime, bundled auto-grants, grant and revoke, and handing the `GrantSet` to the runtime | CP5 |
| `src/open_with.rs` | **new** | The Role_Resolver (`resolve(role, &dyn RoleEnv)`), the session PATH cache, the `.cmd` to `.exe` mapping on Windows, the per plugin and Role confirmation, and `Command::OpenWith` | CP6 |
| `src/settings.rs` | *changed* | The optional `[open_with] editor` key of the Settings_File | CP6 |
| `starters/projects/` | **new** | The Projects_Example package, offered as the `projects` Starter (OD-7) | CP5 |
| `examples/demo_fixtures.rs` | **new** (F8) | The fixture generator; from CP5 it also generates `tests/fixtures/demo/projects-src/` with git plumbing | CP4, CP5 |
| `src/assistant/plugins.rs` | *removed* | The one-shot install flow of ai-panel Requirement 24 | CP1 |

### Dependency direction

The new code adds no workspace edge. Third-party crates sit only where the table above places them. `crates/view-model/tests/dependency_direction.rs` already enforces the workspace edges and keeps passing.

```mermaid
graph TD
    app["app (Shell)"]
    aih["ai-host<br/>tools, policy, patch, API_Reference"]
    ph["plugin-host<br/>draft slot, preview, doc, readers"]
    vh["view-host<br/>landing, project screen, templates"]
    vm["view-model<br/>plain data: formats, rules, project state"]
    ec["engine-core<br/>contracts only"]
    efl["engine-fs-local"]
    plat["engine-platform-linux / -windows"]

    app --> aih
    app --> ph
    app --> vh
    app --> vm
    app --> ec
    app --> efl
    app --> plat
    aih --> ec
    aih --> vm
    ph --> ec
    ph --> vm
    vh --> vm
    vh --> ec
    efl --> ec
    plat --> efl
    plat --> ec

    ph -.-> pcrates["mlua, calamine, csv, lopdf,<br/>zip, quick-xml, kamadak-exif, imagesize,<br/>sha1, sha2, md-5, flate2"]
    app -.-> img["image (6 decoders)"]
    vh -.-> iced["iced: image-without-codecs"]
```

There is no edge between `ai-host` and `plugin-host`, and none between `view-host` and either of them (Requirements 44.2, 44.3 and 44.5). `view-model` keeps `thiserror` and `toml` as its only dependencies (44.4). `engine-core` gains no type (44.6).

### Threads and runtime boundaries

```mermaid
flowchart LR
    subgraph UI["UI_Thread (Iced update and view)"]
        upd["Update_Function<br/>App_State, Panel_State"]
        draw["view-host drawing<br/>rules, groups, summary"]
    end
    subgraph RT["Async_Runtime (tokio)"]
        agent["Agent_Loop<br/>(ai-host)"]
        env["Shell ToolEnvironment<br/>project tools"]
        vfs["Vfs calls<br/>draft IO, save, trash"]
        store["Project_Store IO"]
        cc["Child_Count listings<br/>(4 at a time)"]
        subgraph BL["blocking pool"]
            prep["prepare_plugin"]
            rd["Readers"]
            dec["thumbnail decode<br/>(2 at a time)"]
        end
    end
    subgraph PW["Plugin_Workers (one OS thread each)"]
        w1["saved plugins"]
        wd["Draft_Plugin"]
    end
    subgraph PV["Preview_Workers (short-lived OS threads)"]
        pv["validate, preview_render,<br/>test_scraper"]
    end

    upd -- "Command" --> env
    agent -- "ToolEnvironment::project" --> env
    env --> vfs
    env --> store
    env --> prep
    env -- "reply channel" --> agent
    upd -- "Location_API calls<br/>(no fs)" --> PW
    upd -- "preview request" --> PV
    PW -- "Responses" --> upd
    PV -- "Responses" --> upd
    PW -- "fs.*, doc.read" --> vfs
    PW -- "doc.read" --> rd
    PV -- "fs.*, doc.read" --> rd
    cc --> upd
    dec -- "RGBA" --> upd
```

Rules the diagram encodes:

- The Update_Function performs no filesystem call. Draft IO, Save, the Trash, the Project_Store, `prepare_plugin`, Child_Count listings, Readers and decodes all run on the Async_Runtime or its blocking pool (tech.md).
- Each Lua state is owned by one OS thread: one Plugin_Worker per saved plugin, one for the Draft_Plugin, and one per Preview_Worker. All interaction goes through the existing request channel and `Responses` (Requirement 44.9).
- A Reader runs on a blocking thread, never on a Lua thread. The Plugin_Worker waits on a channel with its Lua deadline paused, as it does for `fs` calls (Requirement 28.7).
- The Agent_Loop reaches the runtime only through the Shell. A project Tool sends a Command to the Update_Function, which owns the `Runtime`, and the Shell answers through the reply channel, as `install_plugin` does today.
- `hash.*` and `zlib.*` run on the calling Plugin_Worker's own thread, because they are short CPU work bounded by their input caps; their time counts against the phase's wall budget (Requirements 45.5, 46.7). The Grant_Store file IO, the Role_Resolver's PATH probe and the editor launch run on the Async_Runtime's blocking pool.

### Data flow of one Plugin-mode request

The example is the follow-up "add a column `Items` that shows item counts for folders", sent in a later Turn while the project `bills-view` is open.

```mermaid
sequenceDiagram
    actor U as User
    participant P as Panel (view-host)
    participant S as Shell (app)
    participant A as Agent_Loop (ai-host)
    participant M as Model
    participant R as Plugin_Runtime
    participant V as Preview_Worker

    U->>P: send message
    P->>S: PanelMessage::Send
    S->>A: start Turn (Mode Plugin, OpenProject bills-view)
    A->>M: instructions + project context + history
    M->>A: read_plugin_file("views/table.lua", 1, 80)
    A->>S: ToolEnvironment::project(ReadFile)
    S-->>A: numbered lines
    M->>A: patch_plugin_file(views/table.lua, [{search, replace}])
    A->>A: gate: EditDraft inside Draft_Directory, allowed without a card
    A->>S: project(Patch, last edit of response)
    S->>S: read file, apply patch (ai-host patch fn), write with Vfs Replace
    S->>S: Project_Event "Edited views/table.lua: added column Items"
    S->>S: prepare_plugin(Draft) on the blocking pool
    S->>R: load_draft(prepared)
    R-->>S: PluginAdded(draft) with diagnostics
    S->>V: preview_render(active view)
    V-->>S: RenderedView and entries
    S->>S: view-host preview builds PreviewData
    S-->>A: Edit_Report: change, reloaded 0 errors, Preview_Summary
    Note over M,A: If the report shows an error or an empty column,<br/>the model patches again in the same Turn
    A->>M: tool results
    M->>A: final text "Added an Items column ..."
    A-->>P: reply, Step_Summary, Project_Events
    R-->>P: the view area redraws the Draft_Plugin's view
```

When the patch introduces an error, the Edit_Report carries `reload failed` and a Structured_Diagnostic such as `error views/table.lua:42 load: ')' expected near 'end'`. The model patches again inside the same Turn, within the 32-call Turn_Budget. The Draft keeps the broken text until the model fixes it, and the view area shows the draft failure state with the diagnostics. The Saved_Plugin stays loaded and unchanged, and no file under the User_Plugin_Directory changes until the user approves a Save.

## Checkpoint map

Each checkpoint ends with the Quality_Gates passing on Linux and on the Windows_Machine (fallback: the Windows_VM), the README stating only what works, and the documentation write-backs of Requirement 42 for that checkpoint's features. "Absent" means a later checkpoint adds it; the build never contains a stub that a user or the model can reach and that claims to work. A Tool or property that does not exist yet is missing from the tool list, the API_Reference and the converter, so an unknown property only produces the plugin.md §10.1 warning.

### CP1: Model tooling for plugin projects (F1)

| | |
|---|---|
| Features | F1 (Requirements 1–12), with the F8 and F9 slices for F1 |
| Modules | `ai-host`: `tools/project/*`, `project.rs`, `reference/`, `plugin-workflow.md`, gate, permission, access, provider, agent, instructions; `tools/plugin.rs` removed. `plugin-host`: `limits.rs`, `draft.rs`, `preview.rs`, runtime replace and remove, `PluginSource`, structured diagnostics, the folder-`wants` test. `view-model`: `preview.rs`, `project.rs` (events only). `view-host`: `template/preview.rs`, Project_Event rows. `app`: `assistant/project/*`, `starters/` (`table`, `tree`, `grid`, `blank`); `assistant/plugins.rs` removed |
| Wired end to end | In the existing Plugin-mode Chat the model calls `create_plugin`, `open_plugin` or `fork_plugin`, reads and patches files, and receives an Edit_Report with diagnostics and a Preview_Summary after each edit. A later Turn edits the same Draft. The Draft_Plugin's views are offered in the view switcher. `save_plugin` shows one card and installs or replaces the plugin without a restart. `delete_plugin` moves the plugin to the Trash. "Show item counts for folders" works through a scraper whose `wants` accepts folders and whose `run` counts the entries with `fs.list` (at most 1,000 per page, following the cursor within the 2 s `fs` budget), shown in a `fields.items` column. The API_Reference `examples` topic carries this scraper. |
| Absent | The Plugin_Landing, the project header and the live switch of the active view to the draft (CP2); the `cards` Starter, `fs.count`, the built-in `child_count` field and `folders = "count"` (CP3, Requirement 23 is F3); column formats other than the existing type-based ones, rules, `group_by` and summary (CP3); `doc.read` (CP4). `peek_file` returns the `text` or `unknown` fallback of Requirement 7.2. Save is requested in chat with `save_plugin`; there is no Save button yet. |
| README at CP1 | Plugin mode creates and edits a plugin in chat, shows load errors and previews to the model, and saves with one approval. Item counts for folders through a scraper. No landing screen or file readers yet. |
| Exit test | A CP1 form of the E2E_Suite scenario of Requirement 43.2 with the Fake_Model: `create_plugin` (`table`), `patch_plugin_file` adding a column, a second Turn adding an `Items` column backed by the folder-counting scraper, `save_plugin` approved; asserts the saved view in `Runtime::offered_views` and no `Vfs` call on the Update_Function's thread. CP3 changes the second Turn to `folders = "count"`, the exact form 43.2 names. Also the repair test of 43.3, the patch and confinement properties, the `plugin-host` replace test of 12.9, and the API_Reference sync tests of 8.5 to 8.7 for the CP1 namespaces. |

### CP2: Plugin mode as a project workspace (F2)

| | |
|---|---|
| Features | CP1 + F2 (Requirements 13–19) |
| Modules | `view-model/project.rs` (landing and screen state); `view-host/frame/assistant/landing.rs`, `project.rs` header and diff view, `state.rs`, `reduce.rs`, `screens.rs`; `view-host/view_area` draft mark and failure state; `app/assistant/project/mod.rs` transitions, Mode boundary, History integration, reopening |
| Wired end to end | Plugin mode opens on the Plugin_Landing with `New plugin`, the Starter_Prompts and every plugin with its origin badge. `Open` and `Fork to edit` start a project. The project header shows `<name> · Draft / Saved / Unsaved changes` with Save, Revert and Close. Project_Events appear in the timeline with diffs. The draft becomes the active view, reloads live (at most once per 250 ms), and keeps sort, scroll and expansion across reloads. Reopening a project continues its conversation. Switching to Assist closes the project. |
| Absent | Everything of F3 to F7. The `Show images as a grid` and `Extract data from these spreadsheets` prompts are shown, and the instructions make the model state what it can and cannot read (Requirement 14.4); spreadsheet content arrives in CP4. |
| README at CP2 | Adds the landing screen, project header, live draft and reopening. |
| Exit test | The `view-host` message-driven tests of Requirement 43.5 for the landing and project transitions; the project record round-trip property (18.7); an E2E scenario that closes and reopens a project and continues its conversation. |

### CP3: View API upgrades (F3)

| | |
|---|---|
| Features | CP2 + F3 (Requirements 20–27) |
| Modules | `view-model`: `format.rs`, `rules.rs`, `template.rs`, `group.rs`, `field.rs`, `layout.rs`. `plugin-host`: `ui_api.rs` (`cards`), `convert/elements.rs`, `fs.count`. `view-host`: `template/rules.rs`, `group_by.rs`, `summary.rs`, `cards.rs`, Layout_Props mapping. `app`: the `cards` Starter, `child_count.rs`. API_Reference topics `templates`, `primitives`, `fmt`, `examples` |
| Wired end to end | Columns with `format`, Cell_Rules, Computed_Columns, `sort` and `group_by` on any field reference, `visible = false`, `ui.cards` with an icon in the image slot, the Summary_Strip and the Layout_Props, all drawn by the host without per-row Lua. The `child_count` field, `folders = "count"` on the size column and `fs.count`. Preview_Summaries show formatted cells, groups and rules. |
| Absent | `doc.read` (CP4), the `file` field and thumbnails (CP5). A cards `image` that names a field draws the entry icon. |
| Compatibility | The golden tests of `default-explorer` and `notes` pass unchanged (Requirement 27.2); `api_version` stays `1`. |
| Exit test | The E2E_Suite scenario of Requirement 43.2 in its exact form, with `folders = "count"`; the Cell_Rule, number-format and summary properties (21.8, 20.7, 25.6); the extended converter no-panic property (27.4); the unchanged golden tests; the API_Reference `examples` test for the item-count, computed-status and cards examples. |

### CP4: Readers and byte building blocks (F4)

| | |
|---|---|
| Features | CP3 + F4 (Requirements 28–31, 45–46) |
| Modules | `plugin-host/src/reader/*`, `doc_api.rs` (`doc.read`, `doc.parse_date`), `hash_api.rs`, `zlib_api.rs`, `budget.rs` (`hashed_bytes`), `limits.rs`; `peek_file` switches from the fallback to the Readers; API_Reference topics `doc`, `hash` and `zlib`; new dependencies `calamine`, `csv`, `lopdf`, `zip`, `quick-xml`, `kamadak-exif`, `imagesize`, `sha1`, `sha2`, `md-5`, `flate2` (versions re-checked on the day); the bills Fixture_Folder and its generator |
| Wired end to end | `doc.read` returns spreadsheets, delimited text, text and Markdown, JSON, image metadata, docx and PDF metadata and text, archive indexes and `unknown`, bounded and panic-safe. `hash.sha1`, `hash.sha256`, `hash.md5`, `zlib.inflate` and `zlib.inflate_raw` are available to every plugin in every phase but Load. The scripted bills demo runs: vendor, amount and due date from the xlsx bills, sorted by due date, Overdue in red, shown as cards, saved. |
| Absent | `fs.find`, File_Fields, images and the Hidden_Entries_Permission (CP5). Archive kinds whose crate is not chosen in the Readers part return `unknown` with size and extension, which Requirement 29.10 allows. |
| Exit test | The Reader totality and bounds property (30.7); the Reader fixture tests for every Reader_Kind (43.4); the `hash` vector and cross-implementation property (45.7); the `zlib` totality and round-trip properties (46.8, 46.9); the API_Reference sync tests for `doc`, `hash` and `zlib`; a `test_scraper` run against `bills/` through the Fake_Model; the bills steps of the Demo_Script run by hand against a real model and recorded in the Prompt_Checklist. |

### CP5: Folder scrapers, hidden entries, the Projects_Example and images (F5 and F6)

| | |
|---|---|
| Features | CP4 + F5 (Requirements 32–33, 47–48) + F6 (Requirements 34–36) |
| Modules | `plugin-host`: `fs.find`, the `file` field type, the folder cache key, `ui.image`, `permissions.rs`, `include_hidden` in `fs_api.rs`, `IdRecord.hidden`. `view-model/node.rs` `Image`; `project.rs` permission rows. `view-host/template/thumbs.rs`, the cards image slot, the grid thumbnails, the landing `Grant` and `Revoke` controls and the draft permission card. `app/thumbs.rs`, `app/grants.rs`, `starters/projects/`. Workspace `iced` gains `image-without-codecs`; `app` gains `image` 0.25.10 with six decoders; `tech.md` updated. The games, office and projects Fixture_Folders |
| Wired end to end | A Folder_Scraper accepts folders in `wants`, finds `poster.png` and `info.json` with `fs.find`, reads them with `doc.read`, and returns a `file` field. Cards and `ui.image` draw thumbnails through the bounded Thumbnail_Cache; the grid template shows thumbnails for image entries. A plugin that declares `hidden_entries` asks once (Save card or draft card) and then lists `.git` with `include_hidden = true`. The `projects` Starter gives the Projects_Example table with Name, Branch, Commit, Last commit and Dirty for `projects/`; its `Open in editor` column is drawn as plain text until CP6. |
| Absent | `action.open_uri` and `action.open_with` (CP6). A `uri` field can be shown as text but not opened. |
| Exit test | A `plugin-host` test that a folder-accepting `wants` receives folder entries and that `fs.find` results are usable by `doc.read`; File_Field validation tests; Thumbnail_Cache bound and eviction tests; the Hidden_Entries_Permission property (47.14); the Projects_Example fixture tests (43.9); the games and projects steps of the Demo_Script run by hand. |

### CP6: URI and application integrations (F7)

| | |
|---|---|
| Features | CP5 + F7 (Requirements 37, 49–50) |
| Modules | `plugin-host/ui_api.rs` (`action.open_uri`, `action.open_with`), the convert path for `host.open_uri` and `host.open_with`; `view-host` tooltips; `app/uri.rs`, `app/open_with.rs`, the Settings_File key `open_with.editor` and the Frame confirmation dialogs; API_Reference topic `actions` |
| Wired end to end | A view button carries a Uri_Action; the renderer shows the URI as a tooltip; the first press per plugin and scheme in a session asks for confirmation; the Shell opens allowlisted URIs through the Opener and drops the rest with a notification. A view button carries an Open_With_Action; its tooltip names the Resolved_Application; the first press per plugin and Role asks for confirmation; the Shell starts that one application with the entry's path as its only argument, or shows `No application is configured for editor`. |
| Absent | Nothing from the feature list; CP7 completes F8 and F9. A Settings screen for `open_with.editor` is not part of this spec (Requirement 50.3). |
| Exit test | Uri_Allowlist and validation tests (scheme, length, control characters); a test that a `host.open_uri` or `host.open_with` table returned from `update` is dropped; the Open_With_Action process-start property (49.9); the Role_Resolver order tests with a fake PATH and environment (50.7); the `.cmd` launch check on the Windows_Machine; Frame tests for both confirmation dialogs. |

### CP7: The submission (F8 and F9 complete)

| | |
|---|---|
| Features | CP6 + the remaining F8 and F9 work (Requirements 38–44) |
| Modules | `tests/fixtures/demo/{bills, games, office, projects-src}/` with their generator and the `projects/` materialiser; `docs/references/plugin-mode-checklist.md`; `docs/references/demo-script.md`; the README assistant section; the write-backs to `plugin.md`, `view.md`, `integration.md`, `tech.md` and `plugin-boundary.md` |
| Wired end to end | The Prompt_Checklist run against two real models from different Providers, one reachable with a free key, with the observed results recorded; the Demo_Script timed under three minutes; the README for judges from a clean checkout. |
| Exit test | Every property and example test of this spec passing under `make test` on Linux and on the Windows_Machine or Windows_VM; the recorded checklist run; a clean-checkout build and launch on both platforms. The README and the submission text claim only the prompts that passed in that run (Requirement 39.4). |

## Components and Interfaces

This section covers F1 (the `ai-host` tool set, the `plugin-host` runtime capabilities and the Shell wiring) and F2 (the workspace UI), then the F3 view API ("F3: View API upgrades") and the F4 to F7 Readers, folder scrapers, images and `open_uri` ("F4: Readers" to "F7: URI integrations"). The F4, F5 and F7 parts end with the subsections added for Requirements 45 to 50: "Byte building blocks", "Hidden_Entries_Permission", "Projects example" and "open_with and Role resolution".

### F1: ai-host plugin tool set

Requirements 1 to 11. Files: `crates/ai-host/src/tools/project/{mod,args,paths,patch,report}.rs`, `crates/ai-host/src/project.rs`, `crates/ai-host/src/reference/`, and changes to `gate.rs`, `permission.rs`, `tools/access.rs`, `provider.rs`, `agent.rs` and `instructions.rs`.

#### Tool registry per Mode

Today `tools::tool_specs(mode)` (`crates/ai-host/src/tools/mod.rs`, line 287) builds the seven read Tools and then pushes `propose_plan` in Assist or `propose_plugin` in Plugin mode. The new registry keeps the read list shared and gives each Mode its own tail:

```rust
// crates/ai-host/src/tools/mod.rs
pub fn tool_specs(mode: Mode) -> Vec<ToolSpec> {
    let mut tools = read_specs();               // the seven read Tools, unchanged
    match mode {
        Mode::Assist => tools.push(propose_plan_spec()),
        Mode::Plugin => tools.extend(project::specs()), // Requirement 1.1, never propose_*
    }
    tools
}
```

`project::specs()` (`tools/project/mod.rs`) returns the 22 project Tools in the order of Requirement 1.1. Every entry is built by the existing `spec::<T>(name, description, capability)` helper, so the schema comes from the argument type through `canonical_schema::<T>()` (Requirement 1.3). Two tests in `tools/project/mod.rs` guard Requirement 1.4: one asserts that each description is at most 300 characters, and one sums the canonical schema bytes of every Plugin-mode Tool and asserts at most 16 KiB (PD-2). A third asserts that `tool_specs(Mode::Plugin)` names neither `propose_plugin` nor `propose_plan`, and that `tool_specs(Mode::Assist)` names no project Tool (Requirements 1.2, 19.1).

`capability_of` (`tools/access.rs`, line 196) currently ends with `_ => Capability::WritePlugin`. That fallback turns any unknown or misspelt tool name into the most privileged capability. The new function returns `Option<Capability>`, and the gate refuses a call whose name is not in the Mode's registry with `Unknown tool <name>`.

#### Capabilities and gate rules

`view_model::assistant::Capability` (`crates/view-model/src/assistant.rs`, line 498) gains `EditDraft`, spelt `edit_draft` in `Capability::id`. `EditDraft` never matches a Grant and is never persisted as one, because its permission comes from the open project (below), not from a folder.

| Tool | Capability | Targets the gate checks | Gate outcome in Plugin mode |
|---|---|---|---|
| `list_plugins`, `api_reference` | `EditDraft` | none | Allow |
| `create_plugin`, `fork_plugin` | `EditDraft` | the new `<Draft root>/<id>/` | Allow when the id is valid; the Shell checks that it is free |
| `open_plugin` | `EditDraft` | `<Draft root>/<id>/` | Allow; the Shell refuses Bundled ids (2.7) |
| `list_plugin_files`, `read_plugin_file`, `get_diagnostics`, `validate_plugin` | `EditDraft` | the open Draft_Directory | Allow inside the open project, else the 1.9 text |
| `write_plugin_file`, `patch_plugin_file`, `delete_plugin_file`, `rename_plugin_file`, `set_manifest` | `EditDraft` | `<Draft_Directory>/<PluginPath>` for each path | Allow only when every target lies in the open Draft_Directory (1.7) |
| `discard_draft` | `EditDraft` | the open Draft_Directory | Allow; the Shell asks the user to confirm in the Panel (10.8) |
| `preview_render`, `sample_data` | `ReadContents` | the Scope | The ai-panel rule for in-scope reads: Allow (6.7) |
| `peek_file`, `test_scraper` | `ReadContents` | each named path | ai-panel Requirement 16: in-scope allows, hidden, link and out-of-scope ask (7.5) |
| `peek_folder` | `ReadListing` | the named folder | As `list_folder` (7.5) |
| `save_plugin`, `delete_plugin` | `WritePlugin` | `<User_Plugin_Directory>/<id>/` | Always Ask; `WritePlugin` never matches a Grant (`permission.rs` header) (1.6) |

Draft reads are classed as `EditDraft` instead of a new read capability, because their targets are Morph's own data and the rule that decides them is the same: allowed inside the open project, refused outside it. `preview_render` and `sample_data` are always classed `ReadContents`, because the gate decides before the call and cannot know whether the result will carry scraped fields. The Shell records a Privacy_Log entry only when the result does carry them (6.7).

`PermissionGate::decide` (`permission.rs`) gains one branch for `EditDraft`:

1. The Mode is `Assist`: refuse with `Plugin tools are not available in Assist mode` (1.8). The same branch refuses `WritePlugin` in Assist.
2. The tool needs an open project and the gate holds none: refuse with the exact text of Requirement 1.9.
3. Some target does not satisfy `target.is_within(&open.draft_dir)`: refuse with `Path not allowed in a plugin: <path>` (3.2, 11.1).
4. Otherwise allow without a card.

The targets are built in `ai-host` by joining the Draft_Directory with a validated `PluginPath` (below), so the gate checks the same path the Shell later writes. The Shell checks it a second time in `draft_io.rs` before every write (Requirement 11.1, "Write confinement" under the app wiring below).

#### Argument types and shapes

All argument structs live in `tools/project/args.rs` and derive `Deserialize, JsonSchema` with `#[serde(deny_unknown_fields)]`. Two validated newtypes in `tools/project/paths.rs` make bad input unrepresentable past decoding:

```rust
/// A plugin id that satisfies plugin.md §5.2: [a-z0-9-], 1–64 characters,
/// not starting or ending with '-'.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct PluginIdArg(String);

/// A plugin-relative path of the package shape (Requirement 3.1):
/// "plugin.toml", "init.lua", "README.md" or "views/<name>.lua" with
/// <name> in [a-z0-9-]{1,64}. Absolute paths, "..", "\" and every other
/// form fail to decode with "Path not allowed in a plugin: <path>".
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct PluginPath(String);
```

`PluginPath` replaces the private `allowed_path` of `crates/ai-host/src/tools/plugin.rs`, which is removed with `propose_plugin`. The manifest's `entry` must also be a `PluginPath`; `create_plugin` and `fork_plugin` refuse a source whose entry is not (a Bundled plugin today always uses `init.lua`).

Every Tool that edits a file accepts an optional `label: Option<String>` of at most 60 characters for its Project_Event (Requirement 16.2). A longer label is ignored rather than refused, so a verbose model never loses an edit to it.

| Tool | Arguments (JSON) | Result (first lines, before the 4 KiB cut) | Reqs |
|---|---|---|---|
| `list_plugins` | `{}` | `<id> · <name> · <Bundled\|Yours\|Generated> · <Loaded\|Failed\|Loading> · views: <view-id> "<title>", … · draft: yes\|no`, one line per plugin, sorted by id | 2.1 |
| `create_plugin` | `{ "id": "bills-view", "name": "Bills", "starter": "table" }`, `starter` one of `table`, `tree`, `grid`, `cards`, `blank` | `Plugin bills-view created from the table starter.` followed by the Edit_Report of the first Draft_Reload | 2.2–2.5 |
| `open_plugin` | `{ "id": "bills-view" }` | `Opened bills-view (Generated, Unsaved changes).`, the file list with sizes and the newest diagnostics (18.3) | 2.6, 2.7 |
| `fork_plugin` | `{ "source": "default-explorer", "new_id": "my-explorer" }` | `Forked default-explorer as my-explorer.` and the Edit_Report | 2.8 |
| `list_plugin_files` | `{}` | `<path> <bytes> B <lines> lines`, sorted by path | 3.3 |
| `read_plugin_file` | `{ "path": "views/table.lua", "start_line": 1, "end_line": 120 }`; both lines optional, 1-based, inclusive | `views/table.lua lines 1–120 of 164`, then `   1│ local M = {}` per line; at most 200 lines (PD-5) | 3.4 |
| `write_plugin_file` | `{ "path": "views/cards.lua", "content": "…", "label": "add cards view" }` | Edit_Report | 3.5, 3.6 |
| `patch_plugin_file` | `{ "path": "views/table.lua", "edits": [ { "search": "…", "replace": "…" } ], "label": "add Items column" }`, 1 to 16 edits | Edit_Report, or the failure text of the patch algorithm | 4 |
| `delete_plugin_file` | `{ "path": "views/old.lua" }` | Edit_Report | 3.7 |
| `rename_plugin_file` | `{ "from": "views/a.lua", "to": "views/b.lua" }` | Edit_Report | 3.8 |
| `set_manifest` | `{ "name": "Bills", "version": "0.2.0", "description": "…" }`, each optional, at least one present | Edit_Report | 3.9–3.11 |
| `get_diagnostics` | `{}` | up to 20 Structured_Diagnostics, newest first, `error views/table.lua:42 render: attempt to index a nil value (field 'fields')` | 5.3 |
| `validate_plugin` | `{}` | Structured_Diagnostics, then `ok` when there are none | 5.1, 5.2 |
| `preview_render` | `{ "view_id": "table" }`, optional; default the view on screen or the first view | Preview_Summary | 6.1–6.4, 6.8 |
| `sample_data` | `{ "n": 5 }`, 1 to 20 | one line per entry: `name · kind · ext · size · modified · items · fields: vendor="Acme", amount=120.5` | 6.6 |
| `peek_file` | `{ "path": "bills/acme-2026-11.xlsx" }`, resolved against the Scope as `read_file` is | Reader text form (29.11), or the CP1 fallback of 7.2 | 7.1, 7.2 |
| `peek_folder` | `{ "path": "games" }` | `files 12, folders 6, links 0`, the extension counts, the first 20 names, `first .png: poster.png` | 7.3 |
| `test_scraper` | `{ "paths": ["a.xlsx", "b.xlsx"] }`, 1 to 10 (PD-9) | per entry: `a.xlsx wants=true 14 ms fields: …; dropped: total (expected number, got string)`, then the 31.3 note when every entry returned nothing | 7.4, 31.3 |
| `api_reference` | `{ "topic": "templates" }` | that topic's Markdown, or the topic list | 8.2 |
| `save_plugin` | `{}` | after approval: `Saved bills-view to <folder>: 2 changed, 1 added. Loaded: views table, cards.`; on denial: `The user denied the request` | 10.1–10.6 |
| `discard_draft` | `{}` | `Discarded the draft of bills-view.` or `The user kept the draft.` | 10.8 |
| `delete_plugin` | `{ "id": "old-view" }` | after approval: `Moved old-view to the Trash.` | 2.9–2.12 |

`save_plugin` and `discard_draft` take no id: they act on the open project, so the model cannot save or discard a project it has not opened. `delete_plugin` names its id because the user may delete any `Yours` or `Generated` plugin from the open chat.

`set_manifest` has no `id`, `api_version` or `entry` field. Because of `deny_unknown_fields`, `{ "id": "x" }` fails to decode and the model receives the decode error (Requirement 3.11).

#### Result size caps

| Bound | Value | Where it is enforced |
|---|---|---|
| Any Plugin-mode Tool result | 4 KiB (PD-3), cut at a UTF-8 boundary, ending with `… <n> more bytes; ask for a narrower range` | `tools/project/report.rs` `cap_result`, applied by the gate to every project result before it becomes a `ToolResult` (1.5) |
| `read_plugin_file` | 200 lines per call; a longer range is cut at 200 lines and says so | The Shell, before the 4 KiB cut |
| Edit_Report | at most 10 diagnostics (9.2); the Preview_Summary is cut first, then the diagnostics, never the change line or the reload outcome | `report.rs` `EditReport::render(limit)` |
| `get_diagnostics` | 20, newest first (5.3) | The Shell |
| Preview_Summary | 5 rows (PD-8); each cell at most 80 characters | `report.rs` |
| `sample_data` | 20 entries; each field value at most 80 characters | The Shell |
| `test_scraper` | 10 entries; each field value at most 80 characters | The Shell |

A single cap function keeps the bound in one place. The Edit_Report needs its own ordering because its first two lines are what the model must always see: what changed and whether it loaded.

#### Patch algorithm

`tools/project/patch.rs` holds one pure function. It has no IO, so the property tests of Requirements 4.7 and 4.8 drive it directly.

```rust
pub struct Edit { pub search: String, pub replace: String }

pub enum PatchError {
    EmptySearch { edit: usize },                                   // 4.2
    NoMatch { edit: usize, near: Vec<(usize, String)> },           // 4.3, at most 3 lines
    Ambiguous { edit: usize, lines: Vec<usize> },                  // 4.4
    TooManyEdits,                                                  // more than 16 (4.6)
}

pub struct Patched { pub text: String, pub added: usize, pub removed: usize }

/// Applies every edit in order, or none (Requirement 4.6).
pub fn apply(original: &str, edits: &[Edit]) -> Result<Patched, PatchError>;
```

Steps for each edit, applied to the result of the previous edit:

1. **Refuse an empty search.** After normalisation, `search == ""` fails with `EmptySearch`. A search of only whitespace is allowed, because it can be unique.
2. **Normalise line ends.** The text is mapped to an LF view: every `\r\n` becomes `\n`, and an index table `lf_to_orig` records the original byte offset of each LF-view byte. `search` and `replace` get the same `\r\n` to `\n` mapping. A lone `\r` is left as it is. Nothing else is normalised: no trimming, no tab expansion, no Unicode normalisation, so "exact" means byte-exact apart from CRLF (4.5).
3. **Count occurrences, overlaps included.** The function finds every start offset at which `search` occurs in the LF view, stepping one character after each hit, not past the hit. `aa` therefore occurs twice in `aaa`. Counting overlaps is what makes "exactly once" true: with non-overlapping counting, a search could look unique while a shifted copy also matches.
4. **No match.** The edit fails with `NoMatch`. The suggestions take the first non-empty line of `search`, trimmed, and score each line of the file by the length of its longest common substring with that line, in characters. Lines scoring under 4 are dropped. The 3 best lines are returned in score order, ties broken by the lower line number (PD-7). The result text is `No match for search in <path>` followed by `  <line>│ <text>` for each suggestion, or `no similar line` when none scored.
5. **More than one match.** The edit fails with `Ambiguous`, listing the 1-based line number of each start. The text is `search matches <n> times in <path> (lines <a>, <b>, …); include more context`, listing at most 10 lines.
6. **Exactly one match.** The match's start and end in the LF view are mapped back through `lf_to_orig` to the original text. The bytes before and after the match are copied unchanged from the original, so a CRLF file keeps its CRLF outside the edit and a mixed file keeps its mix (4.1).
7. **Line ends of the inserted text.** `replace` is written with the line end of the line on which the match starts: `\r\n` when that line ends with `\r\n`, else `\n`. For an LF file the inserted bytes equal `replace` exactly.

If any edit fails, `apply` returns that edit's error with its 1-based index and the Shell writes nothing (4.6, 4.8). The `+a −r` counts in `Patched` are computed by a line diff of the original against the result. They feed the Edit_Report's change line and the Project_Event summary.

The property of Requirement 4.7 is stated in the LF view: for a successful single edit, `lf(result) = prefix + lf(replace) + suffix`, where `lf(original) = prefix + lf(search) + suffix` and `lf(search)` starts at exactly one offset of `lf(original)`. For LF-only inputs the LF view is the identity, so the property holds byte for byte. The CRLF case is covered by a second property: every byte outside the matched range equals the original byte at the mapped position.

#### ProjectSession: the edit permission outlives a Turn

Cause 1 in the Overview is a lifetime bug. `GatedEnvironment::new` (`crates/ai-host/src/gate.rs`, line 54) builds `installs: Mutex<HashMap<String, PluginInstallPermit>>` per Turn, so the second Turn forgets that the first one installed the plugin. The fix removes the permit idea. The permission to edit belongs to the Plugin_Project, which the Shell owns, and each Turn receives a read-only snapshot of it.

```rust
// crates/ai-host/src/project.rs
/// The project a Turn may edit. The Shell builds it; ai-host never creates
/// one from model input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenProject {
    pub plugin: PluginIdArg,
    pub origin: PluginOriginDto,          // Bundled | Yours | Generated
    pub draft_dir: engine_core::VfsPath,  // <Data_Directory>/plugin-drafts/<id>
    pub conversation: ConversationId,
}

/// The project policy the Shell keeps across Turns (Requirement 9.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectSession {
    /// <Data_Directory>/plugin-drafts, the only folder EditDraft can target.
    pub drafts_root: engine_core::VfsPath,
    /// The User_Plugin_Directory, named in Save and delete cards.
    pub user_plugins: engine_core::VfsPath,
    /// The open project, when there is one.
    pub open: Option<OpenProject>,
}
```

`GatedEnvironment::new` drops `installs` and `last_load` and takes `project: ProjectSession` in their place. The gate keeps its copy in a `Mutex<ProjectSession>`. When a project Tool returns `ProjectOutcome::Opened(OpenProject)` or `ProjectOutcome::Closed`, from `create_plugin`, `open_plugin`, `fork_plugin` or `discard_draft`, the gate updates its copy, so later calls in the same Turn see the new project. The Shell updates its own `ProjectState` (in `crates/app/src/assistant/project/mod.rs`) from the same outcome before it replies. The Shell's copy is the source of truth, and the next Turn starts from it.

`PluginContext` and `ToolEnvironment::install_plugin` (`crates/ai-host/src/provider.rs`, lines 422 to 470) are removed with `propose_plugin`. The trait gains one method:

```rust
#[async_trait]
pub trait ToolEnvironment: Send + Sync {
    // execute, decide and run_plan as today
    /// Runs one project Tool the gate already allowed.
    async fn project(&self, call: ProjectCall) -> ProjectOutcome;
}

pub struct ProjectCall {
    pub step: StepId,
    pub request: ProjectRequest,  // one variant per Tool, carrying the typed args
    pub batch: EditBatch,         // see the self-repair loop
}

pub enum ProjectOutcome {
    Result(ToolResult),
    Opened { result: ToolResult, project: OpenProject },
    Closed { result: ToolResult },
    /// save_plugin and delete_plugin: what the card must show. The gate
    /// builds the card, asks, then sends ProjectRequest::Commit with the token.
    NeedsApproval { summary: WriteSummary, token: WriteToken },
}
```

`WriteSummary` lists the target folder and each added, changed and removed file with its size (10.1), or the folder to Trash for `delete_plugin` (2.9). `WriteToken` holds the plugin id and the content hash of the Draft when the summary was built. The Shell refuses a commit whose hash no longer matches with `The draft changed after the card was shown; save again`. Within one Turn edits run in sequence, so the mismatch is rare. The check exists because the Save button of CP2 can build a card outside a Turn.

#### Self-repair loop

Requirements 5, 6, 9 and 31.3. The loop is the Agent_Loop's ordinary tool loop (`crates/ai-host/src/agent.rs`). What changes is that every edit result carries what the model needs to judge the edit.

1. **Automatic reload.** After every Edit_Tool the Shell runs a Draft_Reload and waits for its load result before it answers (9.1). The model never has to ask whether the edit loaded.
2. **Batching per model response.** The Agent_Loop knows every tool call of one model response before it dispatches them. It sets `EditBatch { last: bool }` on each Edit_Tool call, with `last = true` only on the final Edit_Tool of the response. For a call with `last = false` the Shell writes the file and answers `applied; see the report of the last edit`. The call with `last = true` triggers the one Draft_Reload and carries the full Edit_Report (9.3). An edit that fails the patch algorithm answers with its failure at once and does not stop the later edits of the response. If the failed edit was the last one, the Shell still reloads, because earlier edits of the same response may have changed the Draft.
3. **The Edit_Report.** `report.rs` renders `EditReport { change, outcome, diagnostics, preview, scraper_note }`:

   ```text
   patched views/table.lua: 1 edit, +3 −0 lines
   reloaded: 0 errors
   preview table (matches 50): ui.table, 5 columns
     Name | Size | Kind | Modified | Items
     docs | | folder | 2026-11-30 | 12
     …
   column "Items" is empty for all 5 shown entries
   ```

   The preview is the Preview_Summary of the view on screen when it belongs to the Draft_Plugin, and otherwise of the Draft's first view (9.2). When the reload failed, the preview part is replaced by `reload failed` and the diagnostics.
4. **Step budget.** Every Tool call, project Tools included, counts against the existing `MAX_TOOL_CALLS` of 32 in `crates/ai-host/src/budget.rs` (9.5). When the budget ends, the Agent_Loop already emits the error card of ai-panel Requirement 22.2. For Plugin mode the gate adds the newest Structured_Diagnostics of the last Edit_Report, up to 5, to that card's body.
5. **Repair bound.** The Turn_Budget is the hard bound. The gate also counts consecutive Edit_Reports whose reload failed with the same first diagnostic (same file, line and message). On the third, the report ends with `The same error appeared 3 times. Stop editing, tell the user what fails and ask how to proceed.` This sentence is an instruction to the model, not an enforcement, and the counter resets on any report with a different first diagnostic. It exists because free-tier rate limits make a loop of identical failed fixes costly well before 32 calls.
6. **The Draft survives a failed Turn.** When a Turn ends, by reply, budget, error or Stop, the Shell leaves the Draft and the Draft_Plugin as they are (9.7). The Saved_Plugin is never touched without a Save.

#### Instruction changes

`crates/ai-host/src/instructions.rs` embeds `instructions/plugin-api.md` and `instructions/plugin-sandbox.md` with `include_str!` and adds both in `Mode::Plugin` (line 59). Both files are wrong in places (cause 5: `fs.list` `limit = 2000` against `MAX_LIMIT` 1,000 in `crates/plugin-host/src/fs_api.rs`, and a claim that binary files are refused). Patching them in place would keep 30 KiB of mostly unused text in every request. They are replaced by three pieces:

| Piece | File | Sent | Contents |
|---|---|---|---|
| Plugin workflow | `instructions/plugin-workflow.md` | every Plugin-mode request | Open or create a project before editing; call `sample_data` and `peek_file` before writing a scraper (31.2); prefer `patch_plugin_file`; read every Edit_Report and fix its errors before replying (9.6); compare the Preview_Summary with the request; answer in one or two sentences; ask the user to save; say when content is unreadable and use only metadata (31.1, 14.4); the Folder_Scraper pattern (32.6); the list of API_Reference topics |
| API summary | `instructions/plugin-summary.md` | every Plugin-mode request | One line per Lua function with its phases, the field types, and the limits of Requirement 8.4 |
| API_Reference | `instructions/reference/<topic>.md`, compiled by `src/reference/mod.rs` | on demand, through `api_reference(topic)` | The 13 topics of PD-10 |

The workflow and the summary together stay at 8 KiB or less (PD-11), which a test in `instructions.rs` asserts. The existing test that every tool name appears in the built-in instructions keeps running and now covers the project Tools.

The API_Reference stays true through three tests (Requirements 8.5 to 8.7), placed in `crates/app/tests/` because only the app can depend on both `ai-host` and `plugin-host`:

- **Function sync.** A test starts a Plugin_Host sandbox, enumerates the tables `fs`, `ui`, `action`, `fmt`, `log`, `doc` and `host` at run time, and compares the function names with the names `ai_host::reference::functions()` extracts from the backtick-quoted `ns.name(` headings of the reference. A missing name fails the test in either direction. Enumerating at run time, not copying `ELEMENT_TYPES` (`crates/plugin-host/src/ui_api.rs`), means a new constructor cannot be forgotten.
- **Limit sync.** Each limit in the reference is written as `<!-- limit: fs.list.max_limit -->1,000`. The test parses these markers and compares each with the matching public constant of `plugin_host::limits` (`crates/plugin-host/src/limits.rs`), for at least `fs.list` default and maximum, `fs.read` maximum bytes, the `fs.*` call time, the scrape read budget, the field limits of plugin.md §9.1 and the Definition budget.
- **Examples load.** Each fenced `lua` block of the `examples` topic tagged `example: <name>` is written into a temporary plugin, loaded in a Plugin_Host, and rendered against a small in-memory listing. A diagnostic fails the test. The examples grow with the checkpoints: the folder item count at CP1 (by `fs.list` and a scraper), the computed status column and the cards view at CP3, and the scraped spreadsheet column at CP4.

### F1: plugin-host runtime capabilities

Requirement 12, with the structured diagnostics of Requirement 5.4 and 5.5. Files: `crates/plugin-host/src/{draft,preview,limits}.rs` (new), and changes to `runtime.rs`, `view.rs`, `location.rs`, `protocol.rs` and `diagnostics.rs`.

#### PluginSource

`PluginMeta` (`crates/plugin-host/src/runtime.rs`, line 240) records `origin: PluginOrigin`, which says only whether a plugin was found at start or added later. Requirement 12.8 needs the folder of origin. `RuntimeConfig` gains `user_root: Option<PathBuf>`, the User_Plugin_Directory, and `PluginMeta` gains a public source:

```rust
/// Where a registered plugin comes from (Requirement 12.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PluginSource {
    /// Found in a Plugin_Directory other than the User_Plugin_Directory;
    /// read-only (D-3).
    Bundled,
    /// Its directory lies directly inside `RuntimeConfig::user_root`.
    User,
    /// Added at runtime from any other directory (tests, development).
    Runtime,
}

pub struct PluginInfo { /* existing fields */ pub source: PluginSource }
```

The runtime derives the source once, at registration, by comparing the plugin directory's parent with `user_root`, both as given in the configuration and without a filesystem call. The Shell never compares paths itself. A Saved_Plugin that the Shell adds after its first Save lives in the User_Plugin_Directory, so it is `User` too. The Shell maps `Bundled` to the `Bundled` badge, and `User` to `Generated` when the Project_Store has a record for the id and to `Yours` otherwise (Plugin_Origin in the glossary).

`duplicate_decision` (line 274) stays as it is for `add_plugin`, which keeps its current contract. Replacing a loaded plugin goes through the new, explicit `replace_plugin`, so a caller cannot replace a plugin by accident.

#### The draft slot

OD-1 is resolved as option A. A Draft_Plugin is loaded under its real id, in a second slot beside the Saved_Plugin of that id. Option B (a derived id such as `<id>--draft`) was rejected for two reasons. It would rewrite the manifest the user saves, and `prepare_plugin` (`crates/plugin-host/src/discovery.rs`, line 69) checks that the manifest id equals the directory name, which a derived id breaks unless the Draft_Directory is renamed as well. The Draft_Directory is `<Data_Directory>/plugin-drafts/<id>/`, so `prepare_plugin` accepts it unchanged.

```rust
// crates/plugin-host/src/draft.rs
struct DraftSlot {
    meta: PluginMeta,          // dir = the Draft_Directory, source = the saved one's or User
    worker: Worker,
    status: LoadStatus,
}

impl Runtime {
    /// Loads `plugin` as the Draft_Plugin of its id, replacing an earlier
    /// draft of that id. Spawns a worker and sends Load without blocking; the
    /// result arrives as LocationEvent::DraftLoaded. Performs no filesystem
    /// call: `plugin` was prepared off this thread (Requirement 12.1).
    pub fn load_draft(&mut self, plugin: PreparedPlugin) -> Result<Seq, RuntimeError>;

    /// Stops the draft worker of `plugin` and offers the saved views again
    /// (Requirement 12.3). Returns the ViewChosen events of the rescore.
    pub fn unload_draft(&mut self, plugin: &PluginId) -> Result<Vec<LocationEvent>, RuntimeError>;
}
```

Rules of the slot:

- **Shadowing.** While a draft of id `p` is loaded, `views()` and `offered_views()` (`crates/plugin-host/src/location.rs`, line 766) return the draft's views in place of the saved views of `p` (12.2). A view address `p.<view>` resolves to whichever slot is current, so the view area and the switcher keep using the same `ViewAddress` text across a Draft_Reload, a Save and a Revert. That is what lets the view area keep host-held template state (17.7).
- **Draft mark.** `ViewInfo` (`crates/plugin-host/src/view.rs`, line 97) gains `draft: bool`.
- **Offered whatever the score.** Draft views are included in `offered_views()` even when `matches` returns 0, with their real score kept for display (PD-12). The filter for `score > 0` is skipped for the draft slot only.
- **A draft needs no saved plugin.** A project that was never saved has a draft slot and no `PluginMeta` in `plugins`. `load_draft` accepts this case.
- **Draft workers count as workers.** The slot's worker is one OS thread that owns one Lua state, like every Plugin_Worker (Requirement 44.9). It runs with the same sandbox and budgets and the read-only API (11.5). `live_workers()` and `shutdown_with_deadline` include it.

#### Replace and remove

```rust
impl Runtime {
    /// Replaces the registered plugin of `plugin`'s id with a new worker
    /// generation, whatever its status. Refuses a Bundled plugin and an
    /// unknown id (Requirement 12.4). Load result: LocationEvent::PluginAdded.
    pub fn replace_plugin(&mut self, plugin: PreparedPlugin) -> Result<Seq, RuntimeError>;

    /// Stops and unregisters a User or Runtime plugin, drops its view
    /// instances, and returns the ViewChosen events of the rescore, falling
    /// back by plugin.md §8 step 3 when the active view disappears
    /// (Requirement 12.5). Refuses a Bundled plugin.
    pub fn remove_plugin(&mut self, plugin: &PluginId) -> Result<Vec<LocationEvent>, RuntimeError>;
}
```

Both reuse the machinery that `add_plugin` already uses for a failed plugin (`runtime.rs`, lines 455 to 520): `retire(&id)` sends `Shutdown` and moves the join handle to `retired`, and `bump_generation(&id)` raises the `stale` watermark, so a late response from the old worker is ignored (12.6). The draft slot has its own sequence and generation counters, keyed by `(PluginId, Slot)`, with `enum Slot { Saved, Draft }`. Every `Response` (`crates/plugin-host/src/protocol.rs`) gains a `slot` field. A response from the old draft worker therefore cannot be read as one from the saved worker, or the other way round.

When the Shell saves a project, the order is: write the files, call `replace_plugin` (or `add_plugin` on the first Save), wait for `PluginAdded`, then call `unload_draft` only if the load succeeded. Until then the draft still shadows the saved plugin, so the switcher never shows the old saved views in between, and a Saved_Plugin that fails to load never replaces a working draft on screen.

#### Preview_Worker

OD-2 is resolved as option A, as agreed: `preview_render`, `test_scraper` and the load part of `validate_plugin` run in a throwaway worker. Option B, reading the live Draft_Plugin's last Definition, is cheaper, but it covers only the view on screen and cannot run `test_scraper` on chosen entries without disturbing the live scrape.

```rust
// crates/plugin-host/src/preview.rs
pub struct PreviewTicket(u64);

pub enum PreviewJob {
    /// Compile every Lua file, check static requires, Load, check the view
    /// contract of plugin.md §6 (Requirement 5.1).
    Validate { files: Vec<(String, String)> },
    /// matches, init and render of one view against the current Location
    /// (Requirement 6.1).
    Render { view: ViewId },
    /// wants and run on at most 10 entries of the current Location
    /// (Requirement 7.4).
    Scrape { entries: Vec<SessionId> },
}

pub enum PreviewOutcome {
    Validated { diagnostics: Vec<Diagnostic> },
    Rendered { score: f64, node: view_model::node::ViewNode,
               shown: usize, cut_at: Option<usize>, diagnostics: Vec<Diagnostic> },
    Scraped { entries: Vec<ScrapeProbe>, diagnostics: Vec<Diagnostic> },
    Failed { phase: Phase, diagnostics: Vec<Diagnostic> },
}

impl Runtime {
    /// Starts a Preview_Worker for `plugin` and runs `job`. The outcome
    /// arrives through Responses as LocationEvent::PreviewDone { ticket,
    /// outcome } (Requirement 12.7).
    pub fn preview(&mut self, plugin: PreparedPlugin, job: PreviewJob)
        -> Result<PreviewTicket, RuntimeError>;
}
```

Lifecycle:

1. `preview` spawns a worker with `worker::spawn`, as `add_plugin` does, but registers it in `previews: BTreeMap<PreviewTicket, Worker>` instead of `workers`. It is never offered, never scored and never part of a Location_Session.
2. The worker receives `Load`, then the job's requests, then `Shutdown`. It exits after its last reply. `PreviewDone` is emitted when the last reply arrives, and the join handle moves to `retired`, which `shutdown_with_deadline` already joins.
3. At most one Preview_Worker runs at a time. A second `preview` call while one runs is queued, which matches how a Turn calls Tools in sequence.
4. Budgets are those of plugin.md §14 for each phase (Requirement 6.5). One job also has a wall deadline of 10 seconds from spawn to `PreviewDone`. When it passes, the runtime retires the worker and emits `Failed` with a `Timeout` diagnostic. The phase budgets already bound each call; the wall deadline bounds a job that makes many calls, such as `Scrape` on 10 entries.
5. The worker has no write API, as no plugin does, and the job adds none (6.5).

Data the jobs see:

- `Render` builds `ctx` and `data` from the runtime's current `LocationState`: the first 5,000 visible entries in listing order (6.8), and the scraped fields already in the scrape cache for the Draft_Plugin's generation. The job does not scrape, because scraping 5,000 entries would take far longer than one Tool call should. When some shown entries have no cached fields yet, the Preview_Summary says `fields: <k> of <n> shown entries scraped so far`.
- `Scrape` runs `wants` and then `run` for each entry, and reports per entry: the `wants` result, the validated fields, each dropped field with its reason from `scrape/fields.rs` validation, diagnostics, and the run time in milliseconds (7.4).
- `Validate` compiles each file with `Lua::load(source).set_name("@<path>").into_function()`, which parses without running. It scans for `require("<literal>")` calls and checks each name against the Draft's modules. A `require` with a computed argument cannot be checked statically and is reported at Load instead. Then it sends `Load` and checks the view contract of plugin.md §6, as Load does today.

The Preview_Summary is not built in `plugin-host`. The Shell passes `PreviewOutcome::Rendered` to `view_host::template::preview::summarize(&node, &rows, now) -> view_model::preview::PreviewData`, which uses the same formatting, rule and grouping code as the drawn template. The summary therefore shows cells "formatted as the host would draw it" (6.2). `ai-host` turns `PreviewData` into text in `tools/project/report.rs`. `view_model::preview::PreviewData` holds the template kind, the matches score, the columns (label, field reference, format) or the tile fields, the shown count, the groups with counts, up to 5 rows of cell text, the empty-column notes (6.3) and the cut note (6.8).

#### Structured diagnostics

`sandbox.rs` names every chunk `@<plugin-relative path>` (line 88 for the entry, line 266 for modules). Lua formats an error raised in such a chunk as `<path>:<line>: <message>`. `Diagnostic` (`crates/plugin-host/src/diagnostics.rs`, line 35) gains two fields:

```rust
pub struct Diagnostic {
    // existing: time, plugin, view, phase, severity, message, truncated, traceback
    /// The plugin-relative file, when the error came from a plugin chunk.
    pub file: Option<String>,
    /// The 1-based line, when Lua reported one (Requirement 5.4).
    pub line: Option<u32>,
}
```

`diagnostics::locate(message) -> (Option<String>, Option<u32>, String)` parses the leading `<path>:<line>: ` when `<path>` has the plugin package shape, and returns the rest of the message. A message without that prefix, such as a budget error, yields no file and no line.

Two cleaning steps keep host details out of what the model sees (5.5):

- **Tracebacks.** Only frames whose source is a plugin chunk are kept. `[C]`, `[string "…"]` and host-registered frames are removed. The cleaned traceback is attached as today.
- **Native paths.** Diagnostics from `prepare_plugin` and from bounded reads can contain the plugin's native directory. `Runtime` replaces the plugin directory prefix with an empty string, both for the draft slot and for Preview_Workers. Any other absolute path is replaced with `<path>`.

The Shell's `report.rs` renders a Structured_Diagnostic as `<severity> <file>:<line> <phase>: <message>`, omitting what is unknown.

#### Tests in `crates/plugin-host/tests/`

Requirement 12.9. Each test uses the in-memory Vfs and temporary plugin directories, and sorts lists before asserting:

| Test | Covers |
|---|---|
| `replace_loaded_user_plugin_offers_new_view_without_restart` | 12.4, 12.9: a `Loaded` User plugin is replaced; its new view appears in `offered_views` |
| `replace_refuses_bundled_plugin` | 12.4 |
| `remove_plugin_falls_back_when_active_view_disappears` | 12.5 |
| `draft_shadows_saved_views_and_unload_restores_them` | 12.2, 12.3 |
| `draft_views_are_offered_with_zero_score` | 12.2, PD-12 |
| `late_response_from_replaced_worker_changes_nothing` | 12.6, for replace, remove and draft reload |
| `preview_worker_is_joined_by_shutdown_with_deadline` | 12.7 |
| `preview_render_reports_rendered_node_and_cut_at_5000` | 6.1, 6.8 |
| `plugin_source_is_derived_from_user_root` | 12.8 |
| `diagnostic_locates_file_and_line_from_chunk_name` | 5.4, 5.5 |

### F1: app wiring

Requirements 2, 3, 9, 10 and 11 on the Shell side. Files: `crates/app/src/assistant/project/{mod,store,draft_io,tools,reload,save,events,manifest}.rs` and `crates/app/starters/`. `crates/app/src/assistant/plugins.rs` and `write_install` in `crates/app/src/assistant/tools.rs` are removed with `propose_plugin`, along with `AssistantState::pending_install` and `AssistantState::installs` (`crates/app/src/state.rs`, lines 328 and 342).

#### Directory layout

`ConfigDir` (`crates/app/src/config.rs`, line 49) already resolves the Data_Directory (`data_dir`, `$XDG_DATA_HOME/morph` or `~/.local/share/morph` on Linux and `%APPDATA%\morph` on Windows) and the User_Plugin_Directory (`user_plugins`, `<config root>/plugins`). The design adds two folders under the Data_Directory (PD-1):

```text
<Data_Directory>/
  plugin-drafts/
    bills-view/              the Draft_Directory of one project
      plugin.toml
      init.lua
      README.md              optional
      views/
        table.lua
        cards.lua
  plugin-projects/
    bills-view.json          the project record (Project_Store)
<User_Plugin_Directory>/
  bills-view/                the Saved_Plugin, written only by an approved Save
```

`plugin-drafts` is not a Plugin_Directory and is never passed to `plugin_directories` (`config.rs`, line 135), so discovery never finds a Draft as a plugin. The directory name equals the plugin id, so `prepare_plugin` accepts the Draft as it stands (OD-1).

The project record is JSON with a version field, so a later format change can be detected:

```json
{
  "version": 1,
  "plugin": "bills-view",
  "origin": "generated",
  "forked_from": null,
  "conversation": "c-01J…",
  "saved_hash": "fnv1a64:9f3c…",
  "starter": "table"
}
```

`origin` is `generated` for a project created or forked by the assistant and `yours` for a project opened on a plugin the user wrote. `saved_hash` is `null` until the first Save. The content hash is a 64-bit FNV-1a over the Draft's files, sorted by path, each contributing its path, a NUL byte, its length and its bytes, so a rename changes the hash. It is computed in `project/hash.rs` in a few lines, with no new dependency. The hash only detects change between Morph's own copies, so it needs to be stable across releases, which `std`'s `DefaultHasher` is not, and it does not need to resist attack. The Saved_Plugin is hashed the same way, which lets the Project_Status be computed without reading both trees after every edit (15.3).

#### ProjectState in the Update_Function

```rust
// crates/app/src/assistant/project/mod.rs
pub struct ProjectState {
    /// drafts_root, user_plugins and the open project (ai-host ProjectSession).
    pub session: ai_host::ProjectSession,
    /// The project records read at start, keyed by plugin id.
    pub records: BTreeMap<String, ProjectRecord>,
    /// The open project's status and the hashes it was computed from.
    pub status: Option<ProjectStatus>,          // Draft | Saved | UnsavedChanges
    /// Bumped on every Draft write; a reload result names the revision it loaded.
    pub revision: u64,
    /// Edit_Reports waiting for a reload of at least their revision.
    pub waiting: Vec<WaitingReport>,
    /// The view the Location showed before the project opened (15.5).
    pub previous_view: Option<plugin_host::ViewAddress>,
}
```

`AppState::assistant` gains `project: ProjectState`. Each Turn receives `project.session.clone()` when `AssistantStartTurn` builds the `GatedEnvironment`. This is the only edit permission a Turn has (9.4).

#### The ToolEnvironment bridge

`ShellEnvironment` (`crates/app/src/assistant/bridge.rs`) implements the new `ToolEnvironment::project` method in the same way it implements `execute` today. It sends one message and waits on a oneshot reply, so the Update_Function never awaits:

```rust
async fn project(&self, call: ProjectCall) -> ProjectOutcome {
    let (reply, answer) = oneshot::channel();
    if self.sender.send(Msg::AssistantProjectCall { turn: self.turn, call, reply }).is_err() {
        return ProjectOutcome::Result(failed(call.step, "the window closed"));
    }
    answer.await.unwrap_or_else(|_| ProjectOutcome::Result(failed(call.step, "the Turn ended")))
}
```

The Update_Function hands the message to `project::tools::handle(state, turn, call, reply) -> Vec<Command>`, which matches on the `ProjectRequest` variant:

| Request | What the Update_Function does (no IO) | Commands run on the Async_Runtime |
|---|---|---|
| `ListPlugins` | Builds the lines from `Runtime::plugins()`, `views()`, `PluginSource` and `records`, then replies | none |
| `Create`, `Fork` | Checks the id against `Runtime::plugins()` and `records` (2.3) | `ProjectIo::CreateDraft { starter or source files }`: refuses when the Draft_Directory or `<User_Plugin_Directory>/<id>` exists, writes with `CreateNew`, writes the record |
| `Open` | Refuses a `Bundled` source (2.7) | `ProjectIo::OpenDraft`: copies the Saved_Plugin into a new Draft when none exists (2.6) |
| `ListFiles`, `ReadFile` | none | `ProjectIo::Read` through the Vfs |
| `Write`, `Patch`, `Delete`, `Rename`, `SetManifest` | Bumps `revision`, queues a `WaitingReport` when `batch.last` | `ProjectIo::Edit`: read, apply, write; then `Reply::DraftEdited` |
| `Diagnostics` | Reads `Runtime::diagnostics(id)` for the draft slot | none |
| `Validate`, `Preview`, `Scrape` | Starts the `PreviewJob` once the Draft is prepared | `ProjectIo::Prepare` (blocking pool) |
| `SampleData`, `PeekFolder`, `PeekFile` | Builds the rows from `LocationState` for `sample_data` | `peek_folder` uses the read-tool lister of `read_tools.rs`; `peek_file` reads the first 2 KiB at CP1 (7.2) |
| `SaveSummary`, `DeleteSummary` | none | `ProjectIo::Diff` builds the `WriteSummary` and token |
| `Commit(token)` | Checks the token | `ProjectIo::Save` or `ProjectIo::DeletePlugin` |
| `Discard` | Shows the confirmation in the Panel (10.8) | after confirmation, `ProjectIo::Discard` |

Every `ProjectIo` command runs in `crates/app/src/assistant/project/draft_io.rs` or `save.rs` on the Async_Runtime. `prepare_plugin` is blocking (it reads with `std::fs`), so it runs in `tokio::task::spawn_blocking` and returns `Reply::DraftPrepared { revision, result }`. The Update_Function then calls `Runtime::load_draft` (12.1).

Patching runs in the IO command, not in the Update_Function: the command reads the file, calls the pure `ai_host::tools::project::patch::apply`, and writes the result. The read and the write belong to one command, and Draft edits are serialised per project by a `tokio::sync::Mutex` held across the read, the apply and the write. Two edits of one response therefore cannot interleave.

`set_manifest` (3.9, 3.10) uses `toml_edit` in `project/manifest.rs`. It changes only the `name`, `version` and `description` keys, which keeps every other key and the comments. The result is then parsed with `plugin_host::manifest` validation, and an invalid result is never written. `toml_edit` 0.25.19 is already in `Cargo.lock` as a transitive dependency. It becomes a direct dependency of `app`, with the version checked on crates.io on the day of the change (Requirement 44.8).

#### Draft_Reload and the Edit_Report

`project/reload.rs` handles the timing of Requirements 9.1, 9.3 and 17.5:

1. `Reply::DraftEdited { revision }` asks for a reload. When no reload started in the last 250 ms (PD-13), the reload starts at once. Otherwise one timer is armed for the end of the window, and requests that arrive in the meantime are folded into it. The reload always prepares the Draft as it is on disk when it starts, which is the newest Draft.
2. `Reply::DraftPrepared { revision, Ok(prepared) }` leads to `Runtime::load_draft`. An `Err(diagnostics)` from `prepare_plugin` is itself a failed reload, and its diagnostics become Structured_Diagnostics.
3. `LocationEvent::DraftLoaded` (or the failure) completes every `WaitingReport` whose revision is at most the loaded revision. For a successful load the Shell starts a `PreviewJob::Render` of the view on screen or the first view (9.2). When `PreviewDone` arrives it builds `PreviewData` with `view_host::template::preview::summarize` and replies with the full Edit_Report.
4. Each completed report adds a Project_Event (`Reloaded: <n> errors`) and recomputes the Project_Status from the Draft hash (15.3).

#### Save

Requirement 10, with D-2: Save is one of the two writes the user approves.

```mermaid
sequenceDiagram
    participant M as Model or Save button
    participant G as Gate (ai-host)
    participant S as Shell
    participant V as Vfs (Async_Runtime)
    participant R as Plugin_Runtime

    M->>G: save_plugin {}
    G->>S: project(SaveSummary)
    S->>V: read the Draft and the Saved_Plugin, hash both
    S->>S: run PreviewJob::Validate
    alt validate reports an error (10.2)
        S-->>G: Result: the errors, no card
    else ok
        S-->>G: NeedsApproval { summary, token }
        G->>G: ApprovalCard "Save plugin <id>": folder, added / changed / removed files with sizes, Approve / Deny
        G-->>M: wait for the user
        G->>S: project(Commit(token)) after Approve
        S->>V: create <User_Plugin_Directory>/<id>/ and views/ when missing
        S->>V: Trash each removed file (Vfs::start)
        S->>V: write each changed file (Replace) and each new file (CreateNew)
        S->>V: write plugin.toml and the entry file last
        S->>S: prepare_plugin on the blocking pool
        S->>R: replace_plugin (or add_plugin on the first Save), then unload_draft
        R-->>S: PluginAdded
        S->>S: record saved_hash, status Saved, event "Saved"
        S-->>G: Result "Saved bills-view … Loaded: views table, cards."
    end
```

The Save is atomic per file, not per folder. `Vfs::write_file` in `Replace` mode publishes the new bytes by replacing the directory entry, so a reader sees the old file or the new one and never a partial file (`crates/engine-core/src/vfs/mod.rs`, `WriteMode::Replace`). A swap of the whole folder was considered and rejected. It would need a staging folder beside `<id>/`, which Requirement 11.2 forbids, and `Vfs::rename` refuses to replace an existing entry. The order of the writes limits what a crash in the middle can leave behind. Views and modules are written first, and `plugin.toml` and the entry file last. The runtime reads the folder only after the last write, when the Shell calls `prepare_plugin`, so no half-written state is ever loaded in a running Morph. After a crash, the next start finds that the Saved_Plugin's hash differs from `saved_hash`, shows `Unsaved changes`, and the next Save writes the rest.

The Shell moves removed files to the Trash before it writes anything. If that step fails with `Unsupported`, the Save stops with `This location has no Trash` and no file has changed. Removed files are rare (the model must delete or rename a view), so the order costs nothing in the common case.

If a write fails (10.6), the Shell stops, reports `Could not save <file>: <short reason>`, keeps the Draft unchanged and leaves the status `Unsaved changes`. Files already written stay written. The runtime is not touched, so the loaded Saved_Plugin is still the one from before the Save.

#### Revert, discard and delete

- **Revert** (10.7): after the user confirms in the Panel, the Shell copies the Saved_Plugin's files over the Draft. It writes each file with `Replace` or `CreateNew` and removes Draft files that the Saved_Plugin lacks, which is allowed because they lie inside the Draft_Directory (10.9). Then it runs a Draft_Reload and adds `Reverted to the saved version`. Revert is disabled when `saved_hash` is `null`.
- **Discard** (10.8): after confirmation, the Shell calls `unload_draft`, removes the Draft_Directory with `OperationKind::DeletePermanently` through `Vfs::start`, keeps the project record without its draft, and closes the project. The Project_Conversation stays in History. The model's `discard_draft` shows the same confirmation in the Panel, so a model cannot discard silently.
- **Delete** (2.9 to 2.12): the gate's card names `<User_Plugin_Directory>/<id>/`. After Approve, the Shell starts `OperationKind::Trash` on the folder through `Vfs::start` while the plugin is still loaded. The engine has no "is a Trash available" query. A location without a Trash fails the operation with `EngineError::Unsupported { operation: "trash" }`, which `crates/app/src/assistant/plans.rs` (line 72) already maps to `This location has no Trash`. The Shell then replies with that text and changes nothing (2.11). Only after the Trash operation succeeds does the Shell call `remove_plugin`. The runtime has already read the plugin's files, so the worker keeps running until `remove_plugin` stops it. The Draft and the conversation stay, so the user can save again from the project.

#### Write confinement

Requirement 11. All write paths are built by two small types in `draft_io.rs` and `save.rs`, and there is no other code path that writes plugin files:

```rust
/// The open project's Draft_Directory. `path` is the only way to get a Draft path.
pub struct DraftRoot { dir: VfsPath }
impl DraftRoot {
    pub fn path(&self, rel: &PluginPath) -> Result<VfsPath, ConfinementError>;
}

/// A save or delete target. Only `approved` constructs one, from an
/// approved WriteToken for the same id.
pub struct SaveTarget { dir: VfsPath }
impl SaveTarget {
    pub(crate) fn approved(user_plugins: &VfsPath, token: &WriteToken) -> Result<Self, ConfinementError>;
    pub fn path(&self, rel: &PluginPath) -> Result<VfsPath, ConfinementError>;
}
```

Both `path` functions join with `VfsPath::join` and then check `result.is_within(&self.dir)` on the normalised components (11.1). `SaveTarget::approved` refuses any `user_plugins` that lies inside a Bundled_Directory or the Repository's `plugins/` folder (11.3), whatever the configuration says. The Shell keeps the paths of the Bundled_Directory from `plugin_directories` for this check.

The confinement property of Requirement 11.4 runs in `crates/app/tests/` with the Recording_Vfs. It generates sequences of project Tool calls with arbitrary arguments, including `..`, absolute paths, backslashes, Unicode look-alikes and ids of other plugins, and interleaves approved and denied cards. It then asserts that every recorded `write_file`, `create_dir`, `rename` and `start` call lies inside the open project's Draft_Directory, or inside `<User_Plugin_Directory>/<id>/` while an approved card for that id runs.

#### Starters

`crates/app/starters/<starter>/` holds the five Starter packages (`table`, `tree`, `grid`, `blank` at CP1 and `cards` at CP3), embedded with `include_str!`. `create_plugin` writes them with the manifest's `id` and `name` set through the same `toml_edit` path as `set_manifest`. Each Starter's `matches` returns 50 (PD-4). A test in `crates/app/tests/` loads each Starter in a Plugin_Host against an in-memory folder and asserts that it produces no diagnostic and offers one view (2.4).

From CP5 a sixth Starter, `projects`, is the Projects_Example package (OD-7, DD-32; F5, "Projects example"). Its manifest declares `hidden_entries`, so creating a project from it shows the draft permission card after the first Draft_Reload. Its `matches` returns 50 when the folder holds at least one subfolder and 0 otherwise. The same Starter test loads it, with and without the grant: without it the view loads with no diagnostic and shows `?` cells.

### F2: Plugin workspace UI

Requirements 13 to 19. Files: `crates/view-model/src/project.rs`, `crates/view-host/src/frame/assistant/{landing,project}.rs` (new), changes to `crates/view-host/src/frame/assistant/{state,reduce,screens,timeline,message}.rs` and `crates/view-host/src/view_area/`, and on the Shell side `crates/app/src/assistant/project/{mod,events,store}.rs` and `crates/app/src/assistant/update.rs`. New `view-host` modules use the word `project`. `view_area/drafts.rs` keeps its existing meaning, the typed-value store of inputs.

#### view-model DTOs

`crates/view-model/src/project.rs` holds plain data only (Requirement 44.4):

```rust
pub enum PluginOrigin { Bundled, Yours, Generated }
pub enum ProjectStatus { Draft, Saved, UnsavedChanges }   // labels "Draft", "Saved", "Unsaved changes"
pub enum PluginLoad { Loading, Loaded, Failed }

/// One row of the Plugin_Landing list (Requirement 13.3).
pub struct PluginRow {
    pub id: String,
    pub name: String,
    pub origin: PluginOrigin,
    pub load: PluginLoad,
    pub view_titles: Vec<String>,
    pub has_draft: bool,
}

/// The project header (Requirement 15.2, 15.7).
pub struct ProjectHeader {
    pub id: String,
    pub name: String,
    pub status: ProjectStatus,
    pub errors: usize,
    pub ever_saved: bool,               // Revert is disabled when false (10.7)
}

/// One Project_Event row (Requirement 16.1).
pub struct ProjectEvent {
    pub kind: ProjectEventKind,         // Created, Forked, Opened, Edited, Added, Removed,
                                        // Renamed, Manifest, Reloaded, Preview, Saved,
                                        // Reverted, Discarded
    pub text: String,                   // "Edited views/table.lua: added column Items"
    pub diff: Option<String>,           // read-only unified diff, at most 4 KiB (16.3)
    pub at_ms: i64,
}

pub enum Starter { Table, Tree, Grid, Cards, Blank }

/// The fixed Starter_Prompts of Requirement 14.1, in display order.
pub const STARTER_PROMPTS: [&str; 6] = [
    "Group files by type",
    "Show images as a grid",
    "Extract data from these spreadsheets",
    "Show folder item counts",
    "Show documents with their titles and page counts",
    "Make cards for each subfolder",
];

/// Derives a plugin id from a display name (Requirement 13.6): lowercase,
/// runs of characters outside [a-z0-9] become one '-', leading and trailing
/// '-' are dropped, the result is cut to 64 characters, and "-<n>" is added
/// with the smallest n ≥ 2 that is not in `taken`, cutting the base so the
/// whole id stays within 64. An empty base becomes "plugin".
pub fn derive_id(name: &str, taken: &BTreeSet<String>) -> String;

/// "<source>-copy", or the first free "<source>-copy-<n>" (Requirement 13.5).
pub fn fork_id(source: &str, taken: &BTreeSet<String>) -> String;
```

`view_model::assistant::TimelineItem` (`crates/view-model/src/assistant.rs`, line 264) gains `Project(ProjectEvent)`. `Conversation` (line 245) gains `project: Option<String>`, the plugin id of a Project_Conversation (18.1, 18.4). Chat_Files written before this field existed load with `None`: `ChatFileV1` (`crates/ai-host/src/chat_store.rs`) gains the field with `#[serde(default)]`, as its other optional fields already have (lines 441 to 447), so `CHAT_FILE_VERSION` stays 1 and no migration is needed. Project_Events are stored as a new timeline item kind in the same file, also with a default, after passing through the Redactor (16.4). `PreviewData` lives in `view_model::preview` (F1).

#### Panel screens and messages

`PanelScreen` (`crates/view-host/src/frame/assistant/state.rs`, line 28) gains two variants. The existing `Chat` stays the screen of Assist mode and of a Plugin-mode conversation that has not opened a project yet:

```rust
pub enum PanelScreen {
    Empty, Setup, Chat, History, Settings,  // unchanged
    /// Plugin mode with no open project (Requirement 13.1).
    PluginLanding,
    /// An open Plugin_Project (Requirement 15.1).
    Project,
}
```

`PanelState` (line 1149) gains `landing: LandingState { rows: Vec<PluginRow>, dialog: Option<LandingDialog> }` and `project: Option<ProjectHeader>`. `LandingDialog` is `NewPlugin { name, starter }` or `Fork { source, new_id }`. Revert, Discard and the `discard_draft` request use the existing `confirm` card of `screens.rs` (line 162).

`PanelMessage` (`message.rs`) gains `Project(ProjectMessage)`:

```rust
pub enum ProjectMessage {
    NewPlugin, NewNameEdited(String), StarterChosen(Starter), ConfirmNew,
    StarterPrompt(usize),
    Open(String), Fork(String), ForkIdEdited(String), ConfirmFork,
    CancelDialog,
    Save, Revert, ConfirmRevert, Close, Discard, ConfirmDiscard,
    ShowDiagnostics, EventPressed(usize),
}
```

`reduce.rs` turns these into Panel_State changes and `PanelEffect`s, as it does for the existing messages. The Shell's `update.rs` maps each effect to a `ProjectRequest` and runs it through the same `project::tools::handle` path that model calls use. `Open` and `open_plugin`, or `ConfirmFork` and `fork_plugin`, therefore cannot drift apart (13.4, 13.5, 13.6). The UI path builds a request without a Turn, so the Shell answers it with a `PanelMessage::ProjectOpened` instead of a Tool result.

```mermaid
stateDiagram-v2
    [*] --> Chat: Mode Assist
    Chat --> PluginLanding: Mode switch to Plugin (19.2)
    PluginLanding --> Chat: Mode switch to Assist
    PluginLanding --> NewDialog: New plugin
    NewDialog --> PluginLanding: Cancel
    NewDialog --> Project: Confirm (create_plugin)
    PluginLanding --> ForkDialog: Fork to edit
    ForkDialog --> PluginLanding: Cancel
    ForkDialog --> Project: Confirm (fork_plugin)
    PluginLanding --> Project: Open (open_plugin)
    PluginLanding --> PromptChat: Starter_Prompt (14.2)
    PromptChat --> Project: model calls create_plugin
    PromptChat --> PluginLanding: Close
    Project --> PluginLanding: Close project (15.5)
    Project --> PluginLanding: Discard confirmed (10.8)
    Project --> Chat: Mode switch to Assist, closes the project (19.2)
    PluginLanding --> History
    History --> Project: open a Project_Conversation (18.4)
    note right of Project
        Save, Revert, Close and the Mode switch
        are disabled while a Turn runs (15.6, 19.3)
    end note
```

`PromptChat` is the ordinary `Chat` screen in Plugin mode. It shows the composer and the Starter_Prompt as the first Message, and switches to `Project` when the model's `create_plugin` returns `Opened`.

#### Plugin_Landing

`crates/view-host/src/frame/assistant/landing.rs` draws, from top to bottom (13.2): the `New plugin` button, the six Starter_Prompts as buttons, and the plugin list. Each row shows the name, the id in muted text, the origin badge, the view titles, a `Draft` mark when `has_draft`, the status `Failed` when the load failed, and one action: `Open` for `Yours` and `Generated`, `Fork to edit` for `Bundled` (13.3). Rows are sorted by name, with the id as tie-breaker. A `Failed` plugin keeps `Open`, so a broken plugin can be repaired (13.7).

The Shell builds the rows from `Runtime::plugins()`, `Runtime::views()`, `PluginSource`, the Project_Store records and the Draft_Directories found at start. It rebuilds them on every `PluginAdded`, `DraftLoaded`, Save, Discard and delete.

New, Open and Fork are Shell actions and do not call the model, so they work without an Active_Connection. A Starter_Prompt sends a Message, so without a connection it shows the ai-panel Empty_State (13.8).

A Starter_Prompt starts a new Plugin-mode Conversation with the prompt as its first Message (14.2). The Starter_Prompts name no folder or fixture (14.3). When the model's first `create_plugin` succeeds, the Shell records that Conversation as the Project_Conversation. The workflow instructions tell the model to report what it found and build the view anyway when the Location lacks matching files, without inventing fields (14.4).

#### Project_Screen

`crates/view-host/src/frame/assistant/project.rs` draws the project header above the existing Chat timeline and composer (15.1):

```text
┌──────────────────────────────────────────────────────────┐
│ Bills · Unsaved changes                     0 errors ▾   │
│ [Save]  [Revert]  [Close project]                        │
└──────────────────────────────────────────────────────────┘
```

| Control | Enabled when | Action |
|---|---|---|
| `Save` | status is not `Saved` and no Turn runs (15.4, 15.6) | the Save flow of the app wiring, with the same card as `save_plugin` |
| `Revert` | the project was saved once, the status is `Unsaved changes`, and no Turn runs (10.7, 15.4, 15.6) | confirm, then Revert |
| `Close project` | no Turn runs (15.6) | close (15.5) |
| `<n> errors` | always | lists the Structured_Diagnostics of the Draft_Plugin (15.7) |

A Save started from the button runs outside a Turn. The Shell builds the `WriteSummary` and token, shows the card in the Panel's card dock, and commits on Approve, without a gate. The card and the write path are the same as for `save_plugin`. Only the caller differs.

Closing a project (15.5) unloads the draft slot, keeps the Draft on disk, and chooses `previous_view` again when it is still offered. Otherwise the plugin.md §8 fallback applies. Then the Panel shows the Plugin_Landing.

#### Draft lifecycle

The Project_Status of Requirement 15.2 is computed from two hashes: the Draft's hash and `saved_hash`. The lifecycle below adds the transient `Saving` state that the header shows while an approved Save writes. "Draft" in the diagram is the never-saved state, labelled `Draft` in the header. "Dirty" is `Unsaved changes`.

```mermaid
stateDiagram-v2
    [*] --> None
    None --> Draft: create_plugin / fork_plugin (2.2, 2.8)
    None --> Saved: open_plugin on a saved plugin, Draft copied (2.6)
    Draft --> Draft: Edit_Tool (reload, report)
    Draft --> Saving: Save approved
    Saved --> Dirty: Edit_Tool changes the hash
    Dirty --> Saved: an edit restores the saved hash
    Dirty --> Dirty: Edit_Tool
    Dirty --> Saving: Save approved
    Dirty --> Saved: Revert confirmed (10.7)
    Saving --> Saved: files written and the plugin loaded (10.5)
    Saving --> Draft: a write or the load failed, never saved before (10.5, 10.6)
    Saving --> Dirty: a write or the load failed, saved before (10.5, 10.6)
    Saved --> Draft: delete_plugin approved, Draft kept (2.10)
    Dirty --> Draft: delete_plugin approved
    Draft --> None: Discard confirmed (10.8)
    None --> [*]
```

A Save can finish writing while the new Saved_Plugin fails to load. Requirement 10.5 sets `Saved` only when the Saved_Plugin loads, so in that case the Shell does not record the new `saved_hash`. The status stays `Draft` or `Unsaved changes`, the header shows the load errors, and the Saved_Plugin is listed as `Failed`. The model repairs it with an edit, and the next Save writes the fix and records the hash once the load succeeds. The diagram's `Saving → Saved` edge is that success case; a load failure follows the same edges as a write failure.

Discard of a project that was saved once is not offered. Revert covers that case and keeps the installed plugin, and the user deletes a saved plugin with `delete_plugin`.

#### Project events in the timeline

`crates/app/src/assistant/project/events.rs` creates a `ProjectEvent` for each kind in Requirement 16.1 and pushes it as `TimelineItem::Project` into the open Conversation, in Conversation order. The file-edit text uses the Tool call's `label` when the model gave one of at most 60 characters, and otherwise the counts: `Edited views/table.lua: +3 −1 lines` (16.2).

The diff of a file-edit event is a unified diff with 2 lines of context, computed by `ai_host::tools::project::patch::line_diff`, the same function that produces the `+a −r` counts. It is cut to 4 KiB with the standard cut note (16.3). Pressing the row in `timeline.rs` expands the diff in a read-only monospace block. There is no edit control (Out of Scope: hand editing).

Tool Steps keep collapsing into the Step_Summary of ai-panel Requirement 12. Project_Events are separate timeline items, so they stay visible when the summary is collapsed (16.5). One edit therefore shows as one Project_Event line, with the Step that produced it inside the collapsed summary.

#### The live draft in the view area

Requirement 17. The view area already draws whatever view the Location_Session has chosen. The draft slot makes the Draft_Plugin's views ordinary offered views, so the live draft needs only these rules in the Shell:

- **Switch to the draft.** On the first `DraftLoaded` of a project, the Shell saves the active view in `previous_view` and calls `choose_view` with the Draft_Plugin's first view (17.1).
- **Stay on the same view.** After each later reload, the active address is kept when the draft still has that view id. Otherwise the Shell chooses the draft's first view (17.2). The address text does not change across reloads (draft slot, above), so host-held template state keyed by address survives: sort, scroll and expanded folders (17.7).
- **Draft mark.** The view switcher in `crates/view-host/src/view_area/` shows `Draft` after the title of any `ViewInfo` with `draft = true` (17.3).
- **Failure state.** A failed reload shows the failure state of view.md §5.2 with the Structured_Diagnostics. The Panel keeps the project open (17.4).
- **Debounce.** Reloads start at most once per 250 ms (PD-13, `project/reload.rs`), so a response with several edits redraws once (17.5).
- **Navigation.** Draft views are offered for every Location (PD-12), so the user can open another folder and the draft stays available in the switcher (17.6).

#### A conversation per project, and reopening it

The project record stores the Project_Conversation id (18.1). Opening a project, from `Open`, `open_plugin`, or a History row that carries `project: Some(id)`, loads that Conversation through the existing History open path and shows it on the Project_Screen (18.2, 18.4). The Agent_Loop sends its saved Messages, Steps and Project_Events as ai-panel Requirement 11.8 states.

`TurnContext` (`crates/ai-host/src/agent.rs`, line 94) gains `project: Option<ProjectContext>`, with the plugin id, the origin, the Project_Status, the Draft's file list with sizes, and up to 5 newest Structured_Diagnostics. `instructions::context_section` renders it as a short `Open plugin project` block (18.3). The Shell refreshes it before every Turn, so the model always starts from the plugin as it is on disk, not as an older message described it.

At start, the Project_Store reads `plugin-projects/*.json` on the Async_Runtime (18.5). A record whose Draft_Directory and Saved_Plugin are both missing is shown only in History. A record that does not parse is skipped with a warning in the runtime diagnostics, and its Draft_Directory stays on disk (18.6). Records are written with `Vfs::write_file` in `Replace` or `CreateNew`, so a crash never leaves a half-written record. The round-trip property of 18.7 runs on the record type's serialisation.

#### Mode boundaries

- **Assist is unchanged.** In Assist mode no project Tool is offered, and the Panel uses the existing `Chat` screen (19.1).
- **Leaving Plugin mode closes the project.** Switching from `Plugin` to `Assist` while a project is open runs the `Close project` path: the draft is unloaded, the Draft is kept, and the previous view is restored. Switching back shows the Plugin_Landing (19.2).
- **No switch during a Turn.** The Mode switch stays disabled while a Turn runs, as ai-panel Requirement 10.5 already does (19.3).
- **A project never leaks into Assist.** The `GatedEnvironment` of an Assist Turn receives a `ProjectSession` with `open: None`, and `EditDraft` and `WritePlugin` are refused in Assist regardless (1.8).

#### Example: "add a column" on a saved plugin

The user saved `bills-view` yesterday and now asks for a column. The diagram starts on the Plugin_Landing.

```mermaid
sequenceDiagram
    actor U as User
    participant P as Panel (view-host)
    participant S as Shell (app)
    participant A as Agent_Loop + gate (ai-host)
    participant M as Model
    participant R as Plugin_Runtime
    participant V as Vfs

    U->>P: Open on "Bills · Generated"
    P->>S: ProjectMessage::Open("bills-view")
    S->>V: no Draft yet: copy <User_Plugin_Directory>/bills-view into plugin-drafts/bills-view
    S->>S: prepare_plugin (blocking pool)
    S->>R: load_draft(bills-view)
    R-->>S: DraftLoaded, views shadowed
    S->>R: choose_view(bills-view.table), previous_view saved
    S-->>P: Project_Screen "Bills · Saved", Project_Conversation reopened
    U->>P: "Add a column with the invoice number"
    P->>S: Send
    S->>A: Turn with ProjectSession { open: bills-view } and ProjectContext
    A->>M: workflow + context + history
    M->>A: read_plugin_file("views/table.lua")
    A->>S: project(ReadFile) → numbered lines
    M->>A: test_scraper(["acme-2026-11.xlsx"])
    A->>S: project(Scrape) → fields: vendor, amount, due, invoice
    M->>A: patch_plugin_file(views/table.lua, edits[1], label "add Invoice column")
    A->>A: EditDraft target inside plugin-drafts/bills-view, allowed without a card
    A->>S: project(Patch, last = true)
    S->>V: read, apply, write (Replace)
    S->>S: event "Edited views/table.lua: add Invoice column", status Unsaved changes
    S->>R: load_draft (after the 250 ms window)
    R-->>S: DraftLoaded, 0 errors
    S->>R: preview(Render table)
    R-->>S: PreviewDone
    S-->>A: Edit_Report: patched, reloaded 0 errors, preview with an Invoice column
    M-->>A: "Added an Invoice column after Vendor."
    A-->>P: reply; the view area already shows the new column
    U->>P: Save
    P->>S: ProjectMessage::Save
    S-->>P: card "Save plugin bills-view": 1 changed file
    U->>P: Approve
    S->>V: write views/table.lua (Replace)
    S->>R: replace_plugin(bills-view), then unload_draft
    R-->>S: PluginAdded, Loaded
    S-->>P: "Bills · Saved", event "Saved"
```

The saved plugin stays loaded and unchanged from the open until the approved write. During that time the view area shows the draft, marked `Draft` in the switcher. If the user closed the project before saving, the saved version would return to the view area, and the Draft with its unsaved column would wait on disk for the next open.

### F3: View API upgrades

Requirements 20 to 27, built in CP3. Files: in `view-model`, `src/format.rs`, `src/rules.rs` (new), `src/template.rs`, `src/group.rs`, `src/field.rs`, `src/value.rs`, `src/layout.rs` (new) and `src/node.rs`; in `plugin-host`, `src/convert/elements.rs`, `src/convert/template_props.rs` (new), `src/ui_api.rs`, `src/fmt_api.rs`, `src/fs_api.rs`, `src/limits.rs` and `src/print.rs`; in `view-host`, `src/template/{rules,group_by,summary,cards}.rs` (new), changes to `src/template/{mod,display,sort,kind,band,geometry,state,widget}.rs` and `src/view_area/render.rs`; in `app`, `src/child_count.rs` (new), `src/visible.rs` and `src/update/folder.rs`. `value.rs` and `template_props.rs` are the only files this part adds to the module tables of the Architecture section.

#### Where each kind of work runs

A plugin describes formats, rules, groups and totals as data. `view-host` evaluates them over the Entry_Store, so the plugin pays nothing per row and nothing when fields arrive (view.md §6.1 data binding, Requirement 21.6).

```mermaid
flowchart LR
    lua["render (Lua)<br/>ui.table { columns = { { format, rules } },<br/>group_by, summary }"]
    conv["plugin-host convert<br/>elements.rs + template_props.rs<br/>validate, warn, drop"]
    vm["view-model specs<br/>ColumnSpec, CellRule, GroupBy,<br/>SummaryItem, CardsSpec"]
    store["Entry_Store (view-host)<br/>StoreEntry + fields + child_count"]
    build["display::build<br/>sort, rules, group_by, summary"]
    draw["widget.rs / cards.rs<br/>Iced widgets"]
    shell["Shell<br/>scraped fields, Child_Counts"]

    lua --> conv --> vm --> build
    shell --> store --> build --> draw
```

`display::build` (`crates/view-host/src/template/display.rs`, line 64) already rebuilds the Display_Order from the Entry_Store whenever the store revision changes, without calling the plugin. The F3 work adds steps to that function and nothing to the render path of the plugin. Scraped fields (`crates/app/src/update/scrape.rs`) and Child_Counts both reach the template through `folder::rebuild_store`, so groups, rule results and totals follow new data without a `render` call (Requirements 22.6, 25.4).

#### Converter policy for new properties

The existing converter (`crates/plugin-host/src/convert/elements.rs`) rejects the whole Definition for a malformed existing property, such as a `sort.by` that is not a field reference (line 1236) or a non-token `align` (line 1107). The new properties follow plugin.md §10.1 instead: a malformed value warns and is ignored, and the rest of the Definition is kept (Requirements 21.7, 26.5). Old properties keep their current behaviour, so no existing Definition changes outcome (Requirement 27).

The parsing of the new properties lives in a new `convert/template_props.rs`, called from `table_spec`, `grid_spec`, `columns` and the new `cards_spec`. This keeps `elements.rs` (1,475 lines) from growing further. `WarningReason` gains these variants. Each keeps the C-10 deduplication key stable, with the variable part in `Warning::detail`:

```rust
pub(crate) enum WarningReason {
    // ... existing variants ...
    /// A value outside its token set or range; `detail` holds the value found.
    InvalidToken,
    /// A Cell_Rule without exactly one condition or without an effect.
    RuleDropped,
    /// More items than the limit; `detail` holds the count found.
    TooMany,
    /// `groups` and `group_by` were both set; `groups` was used (22.3).
    GroupsWin,
    /// A `computed.<key>` reference that names no Computed_Column of the template.
    UnknownComputed,
    /// A property the Element accepts, but not in this combination, such as
    /// `visible = false` on the `name` column.
    Ignored,
}
```

#### Shared types: field references and cell values

`FieldRef` (`crates/view-model/src/field.rs`) gains two variants:

```rust
pub enum FieldRef {
    Name, Size, Modified, Created, Kind, Ext,
    Scraped(FieldName),
    /// "child_count": a folder's Child_Count, missing for other entries (23.1).
    ChildCount,
    /// "computed.<key>": the Computed_Column with that key in the same template (22.1).
    Computed(FieldName),
}
```

`FromStr` and `Display` add `child_count` and `computed.<key>`, and the existing round-trip property in `field.rs` gains both variants. Neither string parses today, so no existing plugin changes meaning. A scraped field named `child_count` is still `fields.child_count`. A `computed.<key>` reference is valid only inside the template that defines the key. The converter checks it and drops a reference to an unknown key with `UnknownComputed`.

Rules, formats and summaries need one view of "the value of field F for entry E". `view-model/src/value.rs` gains it as plain data:

```rust
/// One field's value for one entry, as rules, formats and summaries see it.
#[derive(Debug, Clone, PartialEq)]
pub enum CellValue<'a> {
    Text(&'a str),
    Number(f64),          // always finite: FieldValue numbers are validated finite
    Bool(bool),
    Time(i64),            // epoch ms
    List(&'a [String]),
    Bytes(u64),           // the built-in `size`
    Count(ChildCount),    // the built-in `child_count`
}

/// A folder's visible entry count, cut at a maximum (Requirement 23.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ChildCount { pub n: u32, pub cut: bool }

impl CellValue<'_> {
    /// The numeric reading used by `lt`..`gte`, sums and averages:
    /// Number, Bytes, Count and Time; `None` for the rest.
    pub fn as_number(&self) -> Option<f64>;
}
```

`view-host` resolves a `CellValue` from a `StoreEntry` in one function, `template::kind::value_of(entry, field) -> Option<CellValue<'_>>`. `cell_text`, the rule evaluator, `group_by` and the summary all call it. `name`, `kind` and `ext` become `Text` (`kind` as its label), `size` becomes `Bytes`, the times become `Time`, scraped values map one to one, and `Computed` has no value of its own. A computed cell is the result of its rules (see below).

#### Column formats

Requirement 20. The type lives in `view-model/src/template.rs`, next to `ColumnSpec`:

```rust
/// The `format` of a column, a card field or a summary item (Requirement 20.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColumnFormat {
    Text,
    Size,
    Count,
    Date,
    Relative,
    Number { decimals: u8 },              // 0..=6, default 2
    Money { currency: Option<Currency> },
    Percent,
}

/// Three uppercase ASCII letters, for example `EUR` (Requirement 20.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Currency([u8; 3]);

impl Currency {
    pub fn new(code: &str) -> Option<Self>;   // None unless exactly [A-Z]{3}
    pub fn as_str(&self) -> &str;
}
```

The Lua shape adds keys to an existing column table:

```lua
{ field = "fields.amount", label = "Amount", format = "money", currency = "EUR" },
{ field = "fields.share",  label = "Share",  format = "percent" },
{ field = "fields.hours",  label = "Hours",  format = "number", decimals = 1 },
```

`decimals` and `currency` are read only with their format. Anywhere else they warn with `Ignored`. An unknown `format` name, a `decimals` outside 0 to 6, or a `currency` that is not three uppercase letters warns with `InvalidToken` and drops that key, so the column falls back to the default format, or to `money` without a code.

**Formatter functions.** All formats live in `view-model/src/format.rs` (Requirement 20.4), beside the existing `size`, `group_digits`, `count`, `date` and `relative`, which `fmt_api.rs` already wraps:

```rust
/// `1,234.5`: grouped integer part, at most `decimals` fraction digits,
/// trailing fraction zeros removed. `None` when |value| ≥ 1e15.
pub fn number(value: f64, decimals: u8) -> Option<String>;

/// `1,234.50 EUR`, `-1,234.50 EUR`, `0.50`: exactly 2 fraction digits,
/// then a space and the code when one is set. `None` when |value| ≥ 1e15.
pub fn money(value: f64, currency: Option<Currency>) -> Option<String>;

/// `12.5%`: value × 100 with at most 1 fraction digit. `None` when |value × 100| ≥ 1e15.
pub fn percent(value: f64) -> Option<String>;

/// Parses the output of `number`, `money`, `percent` and `group_digits`
/// back to a number, for the round-trip property of Requirement 20.7.
pub fn parse_grouped(text: &str) -> Option<f64>;

/// Formats one value for one format; `Misfit` when the value's type does not fit.
pub fn apply(format: &ColumnFormat, value: &CellValue<'_>, at: FormatTime<'_>) -> Formatted;

pub struct FormatTime<'a> { pub zone: &'a dyn ZoneOffsets, pub now_ms: i64 }
pub enum Formatted { Text(String), Misfit(String) }   // Misfit carries the plain text
```

The rounding is the same for all three numeric formats. The function scales `|value|` by `10^digits`, rounds half away from zero to an integer `u128`, splits the integer and fraction parts, groups the integer part with `group_digits` and prefixes `-` (U+002D) when the rounded value is not zero. A value that rounds to zero therefore never prints as `-0`. The 1e15 bound keeps every printed digit exact in `f64`, so the round trip holds. Larger values do not fit the format and fall back to text.

**OD-6 resolved: option A.** Money uses a fixed rule set with no locale and no symbol table. The amount always has 2 fraction digits. The optional ISO code follows after one space. A negative amount has a leading hyphen-minus, as in `-1,234.50 EUR`, never parentheses. Option B, a per-currency symbol table, would need placement rules per currency (`€` before or after the amount, `kr` after) and would still not match the user's locale. Option A stays deterministic and testable, and the API_Reference `fmt` topic shows the output.

**Format fit.** `apply` returns `Misfit` when the value's type does not fit the format. The cell then shows the plain text of the value, and the template files one `Substitution` Render_Note per column and Definition through the existing `emitted_notes` set of `TemplateState` (Requirement 20.5): `column "Amount": format money does not fit text values; shown as text`.

| Format | Accepts | Output |
|---|---|---|
| `text` | every type | the plain text: numbers as `kind.rs` `format_number`, times as `format::date`, bools `true`/`false`, lists joined with `, ` |
| `size` | Bytes, Number ≥ 0 | `format::size` |
| `count` | Count, Number that is an integer ≥ 0 | `group_digits`; a cut Count adds `+` (`10,000+`) |
| `date` | Time, Number (as epoch ms) | `format::date` in the Shell's zone |
| `relative` | Time, Number | `format::relative` against the render time |
| `number` | Number, Bytes, Count | `format::number` |
| `money` | Number | `format::money` |
| `percent` | Number | `format::percent` |

**The render time.** `relative`, `before_now` and `after_now` need one "now" per Definition, so a row does not change between two frames. `RenderCtx` (`crates/view-host/src/template/mod.rs`, line 305) and `TemplateConfig` gain `now_ms: i64`. The Shell sets it to the `data.now` it passed to the `render` that produced the Definition. Every new render refreshes it: an action, a navigation, a reload or a Draft_Reload. A view left open past midnight shows `Overdue` from its next render on. That is acceptable for a file explorer and needs no timer.

**Default format per field** (Requirement 20.2). A column without `format` keeps exactly today's output, which `kind::cell_text` produces (line 117). This keeps the golden tests unchanged (Requirement 27.2):

| Field | Default |
|---|---|
| `name`, `kind`, `ext` | text, as today |
| `size` | `size`; a folder's cell is empty, as today, unless `folders = "count"` |
| `modified`, `created` | `date` |
| `child_count` | `count` |
| `fields.<name>` | by value type, as today: text as is, number as `format_number`, bool as the check icon, time as `date`, list as badges |
| `computed.<key>` | the text of the matching rule, or the default |

**Sorting a formatted column** (Requirement 20.6) needs no change. `sort.rs` `value_cmp` (line 75) compares the underlying values and never the text, and a format does not touch the stored value.

**`fmt` gains the same functions.** `fmt_api.rs` adds `fmt.number(value, decimals)`, `fmt.money(value, currency)` and `fmt.percent(value)` over the functions above, in every phase that allows `fmt`. A layout built from primitives, such as a card drawn with `ui.column`, can then print a total exactly as a template column does. Each returns `nil` where the formatter returns `None`, and a bad argument raises the same Lua argument error as `fmt.size`. The API_Reference sync test of Requirement 8.5 covers the three new names.

#### Cell rules and computed columns

Requirement 21. The types live in `view-model/src/rules.rs`, as pure data with one pure evaluator.

**Lua shape.** A rule is a flat table with one condition key and at least one effect. Requirement 21.2 fixes the condition names, so the design uses them as keys rather than a `when = { op, value }` wrapper. A model writes `{ before_now = true, tone = "danger" }` with fewer mistakes than a nested operator table.

```lua
ui.table {
    columns = {
        { field = "name" },
        { field = "fields.vendor", label = "Vendor" },
        { field = "fields.amount", label = "Amount", format = "money", currency = "EUR",
          rules = { { lt = 0, tone = "danger" } } },
        { field = "fields.due", label = "Due", format = "date" },
        -- A Computed_Column: `from` instead of `field`.
        { key = "status", label = "Status", from = "fields.due",
          rules = {
              { field = "fields.paid", equals = true, text = "Paid", tone = "success" },
              { before_now = true, text = "Overdue", tone = "danger", badge = true },
          },
          default = { text = "Open", tone = "muted" } },
    },
    sort = { by = "computed.status", dir = "asc" },
}
```

A rule may name its own `field`, which is then tested instead of the column's field. This is how "Paid" wins over "Overdue" in the example above. Requirement 21.2 does not forbid it, and without it a status that depends on two fields would need a scraper to precompute it.

**Rust types.**

```rust
/// One Cell_Rule (Requirement 21.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellRule {
    pub test: RuleTest,
    pub effect: RuleEffect,
}

/// A condition and the field it reads; `None` means the column's or card field's own field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleTest {
    pub field: Option<FieldRef>,
    pub condition: Condition,
}

/// The conditions of Requirement 21.2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    Equals(Literal),
    OneOf(Vec<Literal>),      // 1..=16 values
    Lt(Num), Lte(Num), Gt(Num), Gte(Num),
    BeforeNow(bool),
    AfterNow(bool),
    Empty(bool),
    Contains(String),         // stored lowercased
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Literal { Text(String), Number(Num), Bool(bool) }

/// A finite number with `Eq`: built only from finite values, -0.0 stored as 0.0,
/// compared by bits, so `ColumnSpec` keeps its `Eq` derive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Num(u64);

impl Num {
    pub fn new(value: f64) -> Option<Self>;   // None for NaN and ±inf
    pub fn get(self) -> f64;
}

/// What a matching rule changes. At least one field is set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuleEffect {
    pub tone: Option<Tone>,
    pub badge: bool,
    pub text: Option<String>,   // at most 64 bytes
}

/// Whether `condition` holds for `value` (`None` = missing) at `now_ms`.
pub fn holds(condition: &Condition, value: Option<&CellValue<'_>>, now_ms: i64) -> bool;

/// The index of the first rule whose test holds (Requirement 21.3).
/// `value_of` resolves a rule's field, or the default field for `None`.
pub fn first_match<'v>(
    rules: &[CellRule],
    value_of: impl Fn(Option<&FieldRef>) -> Option<CellValue<'v>>,
    now_ms: i64,
) -> Option<usize>;
```

**Condition semantics.** A condition that does not fit the value's type does not match, and it files no note per row, because a mixed column is normal for scraped data.

| Condition | Matches when |
|---|---|
| `equals = v` | Text: byte-equal to the text. Number, Bytes, Count: numerically equal. Bool: equal. List: any item byte-equal to a text `v` |
| `one_of = { … }` | `equals` holds for any listed value |
| `lt`, `lte`, `gt`, `gte` | `CellValue::as_number` exists and compares as stated. Times compare as epoch ms, so a bound computed from `data.now` works |
| `before_now = true` / `false` | Time (or Number as epoch ms) is `< now_ms` / `>= now_ms` |
| `after_now = true` / `false` | Time is `> now_ms` / `<= now_ms` |
| `empty = true` / `false` | the value is missing, an empty text or an empty list / it is not |
| `contains = "s"` | Text, or any List item, contains `s` after Unicode lowercasing of both |

A missing value matches only `empty = true`. A cut Count compares by its stored `n`.

**Evaluation order** (Requirements 21.3, 21.8). `first_match` walks the list in order and returns the first index whose test holds. The cell takes that rule's effect: `tone` sets the text colour, `badge = true` draws the cell's text inside a `Badge` of that tone, and `text` replaces the formatted text. A cell that matches no rule keeps the column's default look. Effects do not combine across rules, so the outcome never depends on more than one rule. On the `name` column, `text` is dropped with `Ignored`, because the name cell carries the entry's identity, type-ahead and icon. `tone` and `badge` are allowed there.

**Computed_Columns** (Requirement 21.4). A column table with `from` instead of `field` becomes a Computed_Column. `ColumnSpec` keeps one field reference for every column, so the header, the sort mark and the header click work unchanged. For a computed column it is `FieldRef::Computed(key)`:

```rust
pub struct ColumnSpec {
    pub field: FieldRef,                 // Computed(key) for a Computed_Column
    pub label: Option<String>,
    pub width: NonZeroU16,
    pub align: ColumnAlign,
    pub format: Option<ColumnFormat>,    // None: the default of the table above
    pub rules: Vec<CellRule>,            // 0..=8
    pub visible: bool,                   // Requirement 22.4, default true
    pub folders: FolderCell,             // Requirement 23.5, `size` columns only
    pub computed: Option<ComputedSpec>,
}

pub struct ComputedSpec {
    pub from: FieldRef,
    pub default: RuleEffect,             // shown when no rule matches; may be empty
}

pub enum FolderCell { Default, Count, Size }

impl ColumnSpec {
    /// A plain field column with every F3 property at its default, as Rust-built
    /// Definitions and `TableSpec::default_columns` use.
    pub fn of(field: FieldRef, width: NonZeroU16, align: ColumnAlign) -> Self;
}
```

`key` is optional. Without one, the converter assigns `c<index>` from the column's 1-based position. A `key` that is not a valid `FieldName`, or that repeats another key, is replaced the same way and warns with `InvalidToken`. A computed cell shows the `text` and `tone` of the first matching rule over the `from` value, or the `default`. A rule without `text` in a computed column shows the formatted `from` value with the rule's tone. A computed column with no rules is kept, shows only its default, and files one `RuleDropped` note.

**The computed-column contract.** Rules are data, never Lua functions. The host evaluates them in `view-host`, so they are pure by construction and cost no Lua budget (Requirement 21.6). The cost is bounded by the definition limits: at most 8 rules per column, 16 values per `one_of`, and every rule and literal counted as one node against the 5,000-node budget of plugin.md §14 (Requirement 27.3). A table can therefore evaluate at most a few thousand rule tests per row. `display::build` evaluates a computed column for every entry only when the sort or `group_by` uses it. Otherwise only the visible rows are evaluated, when they are drawn.

**Sorting a Computed_Column** (Requirement 21.5). The key is `(rule index, from value)`, where the index of the default is `rules.len()`. The missing-last rule applies to the `from` value inside each rule index. `display::build` computes the key vector once before sorting, instead of inside the comparator, so a 10,000-entry sort evaluates the rules 10,000 times and not `n log n` times.

**Validation and diagnostics.** The converter applies these rules in `template_props.rs`. Every one of them warns and keeps the rest of the Definition (Requirement 21.7):

| Fault | Outcome | Warning |
|---|---|---|
| A rule with zero or several condition keys | rule dropped | `RuleDropped`, `columns[3].rules[2]` |
| A rule with no `tone`, `badge` or `text` | rule dropped | `RuleDropped` |
| A condition value of the wrong type, such as `lt = "x"`, or a non-finite number | rule dropped | `RuleDropped` |
| `tone` not a Tone token | `tone` ignored; the rule drops if no effect is left | `InvalidToken` |
| `text` over 64 bytes | cut at a character boundary to 64 bytes | `TooMany` |
| More than 8 rules, or `one_of` with more than 16 values | the extra items ignored | `TooMany` |
| A rule `field` that is not a field reference | rule dropped | `RuleDropped` |
| `from` that is not a field reference, or a `computed.<key>` reference | column dropped | `UnknownComputed` |

The converter does not check that a scraped field exists or has a fitting type, because scrapers declare their fields in a separate table and their values arrive later. A rule over a field that never has a value never matches. The Preview_Summary of F1 makes that visible to the model.

#### Sorting, grouping and column visibility

Requirement 22.

**Sort by any field reference** (22.1). `SortSpec.by` already takes a `FieldRef`. `sort.rs` `has_value` and `value_cmp` gain arms for `ChildCount`, which compares `n` and then `cut`, and for `Computed`, which uses the precomputed key above. In the converter, a `sort.by` of `computed.<key>` that names no Computed_Column warns with `UnknownComputed` and leaves the sort unset. That one case is new, so it warns instead of rejecting, and every other `sort` fault keeps today's rejection. The cards template accepts `sort` with the same rules (Requirement 24.1).

**User header clicks and the plugin sort.** The rule of view.md §6.1 stays: a header click sets or reverses `TemplateState::sort` (`set_or_reverse_sort`, `state.rs` line 389), and a changed plugin `sort` replaces the user's choice, while an unchanged one keeps it (`keep`, line 105). Two cases are new:

- A click on a Computed_Column header sorts by `FieldRef::Computed(key)`, with the key of 21.5.
- `keep` resets the user's sort to the plugin's sort, or to `name` ascending, when the user's field no longer resolves. That happens when a new Definition removes the clicked computed column or hides the clicked column. Without this reset, a Draft_Reload that removed a column would leave the table sorted by a field the user cannot see.

**`group_by`** (22.2). The Lua forms are `group_by = "fields.vendor"` and `group_by = { field = "modified", bucket = "month" }`:

```rust
/// Host-built groups (Requirement 22.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupBy { pub field: FieldRef, pub bucket: Option<Bucket> }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bucket { Month, Year, FirstLetter }
```

`TableSpec`, `GridSpec` and the new `CardsSpec` gain `group_by: Option<GroupBy>`. The tree does not take it (22.2 lists table, grid and cards), and a `group_by` on `ui.tree` warns as an unknown key. A `bucket` that does not fit the field's type, such as `month` on a text field, is decided at build time and puts every entry in `Other` with one `Substitution` note. The converter cannot know a scraped field's type.

The grouping function is pure and lives in `view-model/src/group.rs`, next to `resolve`:

```rust
/// One entry's group key; `None` goes to `Other`.
#[derive(Debug, Clone, PartialEq)]
pub enum GroupKey { Text(String), Number(f64), Bool(bool), Time(i64) }

/// Groups the displayed ids, already in Display_Order, by key: groups in
/// ascending key order, members in Display_Order, and a trailing `Other` group
/// for missing keys. At most `MAX_GROUPS` groups; later keys join `Other`.
pub fn bucket(
    displayed: &[SessionId],
    key_of: impl Fn(&SessionId) -> Option<GroupKey>,
    title_of: impl Fn(&GroupKey) -> String,
) -> (Vec<ResolvedGroup>, bool /* cut at MAX_GROUPS */);

pub const MAX_GROUPS: usize = 200;
```

`view-host/src/template/group_by.rs` supplies `key_of` and `title_of` from `value_of`:

| Value | Key | Title |
|---|---|---|
| Text | the text; `first_letter` takes the first character, uppercased, with `#` for a digit | the text |
| Number, Bytes, Count | the number | formatted with the format of the column or card field that shows the same field, otherwise the default |
| Bool | the bool, `false` before `true` | `Yes` or `No` |
| Time, no bucket | the day in the Shell's zone | `2026-11-23` |
| Time, `month` / `year` | the month / the year | `2026-11` / `2026` |
| List | the first item | the item |
| Computed | the matching rule index, default last | the rule's `text`, or the default's |
| Missing | none | the entry goes to `Other` |

Text keys order by `natural::cmp`, so `Vendor 2` comes before `Vendor 10`. The 200-group cap keeps a `group_by` on a unique field, such as a file name, from building thousands of headers. Past it, the remaining entries go to `Other` with one note. The resolved groups feed the same `Row::Group` rows that `resolve` feeds today (`display.rs`, line 100), so drawing, counts, band layout and selection need no change.

**`groups` and `group_by` together** (22.3). The converter keeps `groups`, drops `group_by` and warns with `GroupsWin`.

**Visibility** (22.4). `visible = false` keeps the column in `TemplateSpec.columns`, so its rules, its key and a sort by it stay valid. `normalise_columns` in `display.rs` leaves hidden columns out of `DisplayOrder::columns`, the list the header, the widths and the cells read. A user cannot click a hidden column, and a plugin can still sort by it, group by it or total it. The `name` column cannot be hidden: `visible = false` on it warns with `Ignored`.

**Rebuilds without a render** (22.5, 22.6). A changed `group_by` arrives in a new Definition and goes through `TemplateState::keep`, which calls `rebuild` on the Entry_Store it already holds. No listing is involved. New scraped fields or Child_Counts change the store revision, and `refresh` rebuilds the groups from the store without calling `render`.

#### Folder item counts

Requirement 23. OD-5 is resolved as option A in "Open decisions, resolved": the Shell computes Child_Counts and puts them into the Entry_Store, as it does with scraped fields. `plugin-host` takes part only through `fs.count`, which a plugin calls itself.

**The field.** `FieldRef::ChildCount` (`child_count`) is valid in every place a field reference is: a column, a card field, `sort`, `group_by`, a rule's `field` and a summary item (23.1). `StoreEntry` (`crates/view-host/src/template/store.rs`, line 11) gains `child_count: Option<ChildCount>`. `crates/app/src/visible.rs` `store_entry` (line 72) fills it from the Shell's cache, beside `fields`. `value_of` returns `Count` for a folder with a known count and nothing for every other entry, so the cell stays empty until the count is known, as a missing scraped value does (23.7).

**`folders = "count"` on the size column** (23.5). The column table `{ field = "size", folders = "count" }` sets `FolderCell::Count`. On any field other than `size`, `folders` warns with `Ignored`. With `Count`, a folder's cell shows `fmt.count(n, "item")`, so `1 item`, `12 items`, or `10,000+ items` for a cut count. Files keep the `size` format. The column sorts by `(kind partition, value)`: folders by their count and files by their size, so a count never compares with a byte size. With `folders_first = true`, the default, this is the existing folder partition of `sort.rs` `partition` (line 51). With `folders_first = false`, the column keeps folders and files in two runs, and the direction applies within each run. The request "the size column should show item counts for folders" is then one property, and the API_Reference `examples` topic shows it (Requirement 8.7).

**`folders = "size"` on the size column** (23.6). The column table `{ field = "size", folders = "size" }` sets `FolderCell::Size`. It shows a folder's recursive byte size instead of the empty cell: `12.3 MB`, or `≥ 12.3 MB` when the walk stopped at its entry limit. Files keep their `size` value. The Shell measures lazily in `crates/app/src/folder_size.rs`: one folder at a time, visible rows first, cached by `(Session_Id, modified)`, and reset with the Location. Like `folders = "count"`, the option warns with `Ignored` on any field other than `size`.

**The Shell's counter.** `crates/app/src/child_count.rs` holds the queue and the cache in `AppState`:

```rust
/// Child_Counts of the open Location's folders (Requirement 23).
pub struct ChildCounts {
    cache: HashMap<HostSessionId, CachedCount>,
    queue: VecDeque<HostSessionId>,           // visible rows first
    in_flight: HashMap<HostSessionId, u64>,   // id → request generation
    generation: u64,                          // bumped when the Location_Session ends
    wanted: bool,                             // the active template reads child_count
}

struct CachedCount { modified: Option<i64>, count: ChildCount }

pub const CONCURRENT: usize = 4;          // PD-15
pub const COUNT_MAX: u32 = 10_000;        // PD-15, shared with fs.count through plugin-host limits
pub const QUEUE_DEBOUNCE: Duration = Duration::from_millis(100);

impl ChildCounts {
    /// Requests counts for `visible` folders first, then the remaining folders
    /// of the Location, skipping cached and in-flight ids. Returns the commands
    /// to start, at most `CONCURRENT - in_flight.len()`.
    pub fn demand(&mut self, visible: &[HostSessionId], all: &[(HostSessionId, &Entry)]) -> Vec<Command>;
    /// Stores one result when its generation is current, then starts the next queued id.
    pub fn finished(&mut self, id: HostSessionId, generation: u64, result: Result<ChildCount, EngineError>) -> Vec<Command>;
    /// Drops the cached count of an entry a watch event touched (23.4).
    pub fn invalidate(&mut self, id: &HostSessionId);
    /// Forgets everything when the Location_Session ends (23.3).
    pub fn reset(&mut self);
    pub fn get(&self, id: &HostSessionId, modified: Option<i64>) -> Option<ChildCount>;
}
```

The rules, each tied to its criterion:

- **Only on demand.** `wanted` is true only while the active template's spec reads `child_count`: a column, `folders = "count"`, the sort, `group_by`, a rule or a summary. `TemplateSpec::reads_child_count()` answers it from the spec alone. The default explorer does not read it, so it never lists a subfolder.
- **Visible rows first** (23.3). `TemplateState` gains `visible_entry_ids()`, which uses the existing `band::visible_range`. After a viewport report the Shell waits `QUEUE_DEBOUNCE` and then reorders the queue, so a fast scroll does not start a count for every row it passes. A sort or `group_by` on `child_count` also needs the counts of rows that are not visible. The rest of the Location's folders are therefore queued behind the visible ones.
- **Bounded work** (23.2, 23.3). At most 4 counts run at a time. Each one is a `Command::CountChildren { generation, id, path }` that runs on the Async_Runtime. It pages through `Vfs::list` (`crates/engine-core/src/vfs/mod.rs`, line 60) with the Location's hidden rule, counts the entries that pass it, and stops at 10,000 with `cut = true`. The name filter does not apply: it filters the Location's rows, not a folder's contents. No Vfs call runs on the UI_Thread.
- **Cache and invalidation** (23.3, 23.4). Counts are cached by Session_Id together with the folder's modified time, and `get` misses when the time differs. `folder::watch_event` (`crates/app/src/update/folder.rs`, line 368) calls `invalidate` for the folder named by a `Modified`, `Renamed` or `Removed` event, and for every entry on `RescanRequired`. `leave_location` calls `reset` and bumps `generation`, so a late result from the previous Location is dropped.
- **Watch limits.** The Location watch reports changes to the Location's own entries. Adding a file inside a subfolder is seen when the platform updates that subfolder's modified time and reports it, or on the next refresh (F5). The count is not "live" in any stronger sense, and the README says so.
- **Failures.** A listing that fails leaves the count unknown and the cell empty. It is not retried before the next refresh, and it files no plugin diagnostic, because a folder the user cannot read is not a plugin error.

**The path into Lua.** Child_Counts do not appear in the entry tables of `data.entries`. They live in the Shell and arrive at different times than renders. Exposing them to `render` would make the view's output depend on data the plugin cannot know is complete, and it would need a second Shell-to-plugin channel. A template reads them through `child_count`. Lua code that needs a count, in `update` or in a scraper, calls `fs.count`, and the F1 item-count example (a scraper that pages with `fs.list`) becomes a one-line `fs.count` call in CP3. `sample_data` reports Child_Counts where the Shell knows them (Requirement 6.6), because the Shell builds that result itself.

**`fs.count`** (23.6) lives in `crates/plugin-host/src/fs_api.rs`, next to `list` (line 60), and shares its checks:

```lua
local result, err = fs.count(entry.id, { max = 1000 })
-- result = { count = 12, cut = false }
```

- Phases `update` and `scrape.run`. Any other phase returns `NotAvailable`.
- The id must be a Session_Id the host issued, as for `fs.list`. A link returns `OutOfScope` and a file returns `NotDirectory`.
- `max` is 1 to 10,000, with 10,000 as default (`limits::FS_COUNT_MAX`). A value outside that range raises a Lua argument error, as `fs.list`'s `limit` does.
- The count pages through the Vfs with the session's `show_hidden` rule and stops at `max` with `cut = true`. It issues no Session_Ids for the counted entries, so counting a large folder does not grow the session's `IdTable`.
- The call counts against the 2 s `fs.*` budget and the scrape's total `fs` time (`budget.rs`). When the budget ends, the call returns `Timeout` and no partial count.

#### The cards template

Requirement 24.

**Lua shape.**

```lua
ui.cards {
    title = "fields.vendor",             -- falls back to the display name when missing (24.7)
    subtitle = "fields.invoice",
    fields = {                           -- at most 6 (24.2)
        { field = "fields.amount", label = "Amount", format = "money", currency = "EUR" },
        { field = "fields.due", label = "Due", format = "date",
          rules = { { before_now = true, tone = "danger" } } },
    },
    badge = { field = "fields.paid",
              rules = { { equals = true, text = "Paid", tone = "success" },
                        { equals = false, text = "Open", tone = "warning" } } },
    image = "entry",                     -- or a File_Field reference from CP5 (24.4)
    tile = "md",
    sort = { by = "fields.due", dir = "asc" },
    group_by = { field = "fields.due", bucket = "month" },
    summary = { { label = "Total", aggregate = "sum", field = "fields.amount", format = "money" } },
    folders_first = true,
}
```

`badge` also accepts a plain field reference string, `badge = "fields.status"`, which shows the value in a default-tone badge.

**Rust types** (`view-model/src/template.rs`):

```rust
pub struct CardsSpec {
    pub title: FieldRef,                 // default Name
    pub subtitle: Option<FieldRef>,
    pub fields: Vec<CardField>,          // 0..=6
    pub badge: Option<CardBadge>,
    pub image: Option<CardImage>,
    pub tile: TileSize,                  // default Md
    pub sort: Option<SortSpec>,
    pub group_by: Option<GroupBy>,
    pub groups: Option<Vec<Group>>,
    pub summary: Vec<SummaryItem>,
    pub folders_first: bool,
}

pub struct CardField {
    pub field: FieldRef,
    pub label: Option<String>,
    pub format: Option<ColumnFormat>,
    pub rules: Vec<CellRule>,
}

pub struct CardBadge { pub field: FieldRef, pub rules: Vec<CellRule> }

/// The image slot (Requirement 24.4). Before CP5 both draw the entry icon.
pub enum CardImage { Entry, Field(FieldRef) }
```

`ViewNode` gains `Cards(CardsSpec)`. `ui_api.rs` `ELEMENT_TYPES` gains `cards` (18 constructors in CP3, 19 when CP5 adds `image`). `ElementType::is_template` includes `Cards`, so the one-template rule of plugin.md §10.1 and the second-template substitution of view.md §7 apply unchanged (24.1). A card field with a `computed.<key>` reference is dropped with `UnknownComputed`, because Computed_Columns are a table and tree feature (21.4). A card field can carry rules directly instead.

**Slots.** Each card is drawn by `view-host/src/template/cards.rs`, from top to bottom: the image slot with the badge over its top-right corner (24.3), the title in `md` bold, the subtitle in `sm` muted, and one line per card field as `<label>  <value>`, with the label muted and the value carrying its rule's effect. A field without a value leaves its line empty, so the lines stay aligned across cards (24.7). Before CP5 the image slot draws the entry icon at the slot height, centred. In CP5 the Thumbnail_Cache fills it (Requirement 35), and the icon remains the fallback. Without an `image` property the card has no image slot.

**Fixed sizes** (24.5). The card size is fixed per Definition by the tile token, the density and the card's content. Every card in one template has the same size, so `BandLayout::grid` (`band.rs`, line 65) virtualises cards as tile rows without change. `band.rs` gains:

```rust
/// Card width and height (Requirement 24.5).
pub fn card_px(size: TileSize, density: Density, lines: CardLines) -> (u32, u32);

pub struct CardLines { pub image: bool, pub subtitle: bool, pub fields: u8 }
```

| | `sm` | `md` | `lg` |
|---|---|---|---|
| Width, comfortable / compact | 200 / 184 | 260 / 240 | 320 / 296 |
| Image slot height | 64 | 96 | 128 |

Height = 2 × 8 padding + image slot (when set) + 8 gap + 20 title + 18 subtitle (when set) + 18 per card field, with 16 per line in compact density. These are logical pixels on the 4 px grid of view.md §3.1. Like the grid tiles, they do not scale with the font-scale setting. Text that does not fit is clipped with an ellipsis. The view.md write-back records the table (Requirement 42.3).

**Parity with the grid** (24.6). `TemplateKind` gains `Cards`. Every place that branches on `TemplateKind::Grid` for layout or input treats `Cards` the same way: `TemplateState::update` for the viewport and column count, `geometry::move_target` for ←, →, ↑, ↓, PgUp and PgDn by tile row, `band::hit`, type-ahead on the display name, `host.open` on double-click and Enter, and group headers at row height with each group on a new tile row. Only `TemplateMetrics::tile_px` changes, because it comes from `card_px` instead of `tile_px`. The selection rules of view.md §6.1 therefore hold for cards without new code. `crates/view-host/tests/templates.rs` runs the existing grid selection and keyboard tests a second time with a cards spec.

#### The summary strip

Requirement 25. The host computes totals over the entries the template shows, so a plugin never walks `data.entries` to show a sum.

**Lua shape.**

```lua
summary = {
    { label = "Bills", aggregate = "count" },
    { label = "Total", aggregate = "sum", field = "fields.amount", format = "money", currency = "EUR" },
    { label = "Overdue", aggregate = "count",
      where = { field = "fields.due", before_now = true } },
    { label = "Latest", aggregate = "max", field = "fields.due", format = "date" },
}
```

`where` takes one condition in the Cell_Rule form, with an optional `field`. Without `field` it tests the item's own `field`. A `count` item without `field` needs `where.field` when it has a `where`; without one, the converter drops the `where` with `RuleDropped`.

**Rust types** (`view-model/src/template.rs`):

```rust
pub struct SummaryItem {
    pub label: String,                    // at most 64 bytes
    pub aggregate: Aggregate,
    pub field: Option<FieldRef>,          // required for sum, min, max, avg
    pub format: Option<ColumnFormat>,
    pub filter: Option<RuleTest>,         // the Lua `where`
}

pub enum Aggregate { Count, Sum, Min, Max, Avg }

/// One computed item, ready to draw.
pub struct SummaryValue {
    pub label: String,
    pub text: String,                     // "–" when no entry contributed
    pub pending: bool,                    // Requirement 25.5: draw "…" after the value
}
```

`TableSpec`, `GridSpec` and `CardsSpec` gain `summary: Vec<SummaryItem>`, which also applies to `ui.tree` through `TableSpec` (25.1). More than 6 items warn with `TooMany`, and the extra items are ignored. An unknown `aggregate`, or a `sum`, `min`, `max` or `avg` without `field`, drops the item with `InvalidToken`.

**Computation** (`view-host/src/template/summary.rs`):

```rust
/// Computes every item over the Display_Order's entries (Requirement 25.3).
pub fn compute(
    items: &[SummaryItem],
    entries: impl Iterator<Item = &StoreEntry>,
    at: FormatTime<'_>,
    scraping: bool,
) -> Vec<SummaryValue>;
```

The entries are those of `DisplayOrder::entry_ids`, so the hidden rule and the name filter are already applied (view.md §6.1), and a tree includes its expanded children. An entry counts only when `filter` holds for it. `count` counts the selected entries, or, with a `field`, those whose field has a value. `sum` and `avg` add `CellValue::as_number`, skip values without a number reading, and keep a running sum in `f64` in Display_Order, so the result is deterministic. `min` and `max` compare numeric readings, or times for `Time` values. A min or max over time is formatted as a date unless `format` says otherwise. When no entry contributes, the value is `–`. The text uses the item's `format`, or the default format of the field type, so a total of byte sizes reads `1.2 GB`. Count items use `count`.

`compute` runs inside `display::build`, and its result is stored in `DisplayOrder::summary`. The strip therefore follows every Entry_Store change, and new fields or counts recompute it without `render` (25.4). `pending` is set when `scraping` is true and the item reads a scraped field, through `field`, `filter.field`, or a computed column whose `from` or rule fields are scraped (25.5). `RenderCtx` gains `scraping: bool`, which the Shell sets from the scrape status it already publishes (`crates/app/src/update/scrape.rs`, `progress`).

**Placement.** The strip is one row of `row_height` above the entries, and above the table header. It sits outside the template's scrollable body, so the band layout, the Visible_Range and the scroll offset do not change. Items are drawn as `<label> <value>` in a row with `md` gaps, with the label muted and the value in the default tone. A strip that overflows the width is clipped with an ellipsis on its last item. An empty `summary` draws no strip and takes no height, so templates without one look as before.

A layout built from primitives gets no host summary. A plugin computes such totals in Lua from `data.entries`, which carries the scraped fields. Host totals are a template feature because only templates hold the Entry_Store.

#### Layout props

Requirement 26. The tokens live in a new `view-model/src/layout.rs`:

```rust
/// A width or height token (Requirement 26.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Length { Fill, Shrink, Portion(NonZeroU8) }   // portion 1..=12

/// A maximum width token: sm 320, md 480, lg 640, xl 960 logical px (PD-16).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MaxWidth { Sm, Md, Lg, Xl }

impl MaxWidth { pub const fn px(self) -> u16; }

/// The corner radius of a container (Requirement 26.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CornerRadius { None, Sm, Md }

/// The sizing every sizable primitive carries; `None` keeps today's behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Sizing { pub width: Option<Length>, pub height: Option<Length> }
```

The Lua spellings are `width = "fill"`, `width = "shrink"` and `width = { portion = 2 }`, and the same for `height`, `align_x = "center"`, `max_width = "md"` and `radius = "sm"`. In `node.rs`, `Layout` gains `size: Sizing`, `align_x: Option<Align>`, `align_y: Option<Align>` and `max_width: Option<MaxWidth>`. `Container` gains the same four plus `radius: Option<CornerRadius>`. `Scrollable`, `Text` and `Button` gain `size: Sizing`, and so does `Image` when CP5 adds it. The existing `align` of `column` and `row` stays: it is the cross axis. When `align_x` on a column or `align_y` on a row is also set, the new key wins on that axis, and `align` warns with `Ignored`. Every value outside its token set warns with `InvalidToken` and is ignored (26.5). No new property takes a colour, a pixel count or a font.

**Iced mapping** (`crates/view-host/src/view_area/render.rs`, `node`, line 149). Iced 0.14 provides `width`, `height`, `max_width` and the cross-axis `align_x` on `Column`, `width`, `height` and `align_y` on `Row`, and `width`, `height`, `max_width`, `align_x`, `align_y` and a style with a border radius on `Container`:

| Prop | `column` | `row` | `container` | `text`, `button`, `scrollable` |
|---|---|---|---|---|
| `width`, `height` | `Column::width`/`height` | `Row::width`/`height` | `Container::width`/`height` | the widget's `width`/`height` |
| `fill` / `shrink` / `portion n` | `Length::Fill` / `Length::Shrink` / `Length::FillPortion(n)` | same | same | same |
| `align_x` | `Column::align_x` (cross axis) | main axis: the row is wrapped in a `Container` with `width(Fill)` and `align_x` | `Container::align_x` | not accepted |
| `align_y` | main axis: the column is wrapped in a `Container` with `height(Fill)` and `align_y` | `Row::align_y` (cross axis) | `Container::align_y` | not accepted |
| `max_width` | `Column::max_width(px)` | wrapped in a `Container` with `max_width(px)` | `Container::max_width(px)` | not accepted |
| `radius` | not accepted | not accepted | `theme::container_tone` gains the radius: `none` 0, `sm` 4, `md` 6 (view.md §3.1) | not accepted |

`max_width` is not scaled by the font-scale setting, like spacing (PD-16). An absent `radius` keeps today's `container_tone` style, so existing containers look the same. The main-axis wrappers add a widget, but not a node: the 5,000-node budget counts Definition nodes, not Iced widgets.

**Substitution diagnostics** (26.6). `analysis.rs` `Substitution` (line 83) gains these variants. Each is filed once per Definition, as the existing ones are, and view.md §7's substitution table gains the rows:

| Requested | Drawn | Why |
|---|---|---|
| `align_y = "center"` or `"end"` on a `column` whose `height` is not `fill` | start | Main-axis alignment needs spare space, and a shrinking column has none |
| `align_x = "center"` or `"end"` on a `row` whose `width` is not `fill` | start | The same, across |
| `width = "fill"` or a portion inside a horizontal `scrollable` | `shrink` | The scroll axis is unbounded, so there is nothing to fill |
| `height = "fill"` or a portion inside a vertical `scrollable` | `shrink` | The same, vertically |
| `width = { portion = n }` whose parent is not a `row`, or `height = { portion = n }` whose parent is not a `column` | `fill` | A portion shares space only among siblings on the parent's main axis |
| `max_width` on a `row` or `column` inside a horizontal `scrollable` | ignored | The width is unbounded, so a maximum has no reference |

The scrollable rows reuse the existing scroll-axis walk of `analysis.rs` (`matches_scroll_axis`, line 173), which already detects the growing-spacer case.

`docs/specs/view.md` §3.1 gains the `max_width` row of the token table and the `none` radius (Requirement 42.3).

#### Compatibility of the view API

Requirement 27.

- **`api_version` stays `1`** (27.1). Every property of Requirements 20 to 26 is optional. Absent, each takes the default that reproduces today's output: no format, no rules, `visible = true`, `folders` default, no `group_by`, an empty summary, and no layout props, which means exactly the Iced calls `render.rs` makes today.
- **Unknown properties warn.** A plugin written for a later host that sets a property this host lacks gets the plugin.md §10.1 warning and a drawn view. `ElementType::properties` (`elements.rs`, line 155) lists the new keys per type, so an unknown key keeps warning through `unknown_keys`. A misspelled new key, such as `fromat`, warns the same way.
- **Old faults keep their outcome.** Malformed existing properties still reject the Definition, as today. Only the new properties warn and drop (converter policy, above).
- **Golden tests unchanged** (27.2). The goldens are canonical JSON from `plugin_host::print::canonical_json` (`crates/plugin-host/src/print.rs`, line 328), which already omits `label` when it is `None`. Every new field is printed only when it differs from its default: `format`, `rules` when non-empty, `visible` when false, `folders` when `count`, `computed`, `group_by`, `summary` when non-empty, and the layout props when set. The five shipped goldens in `crates/plugin-host/tests/golden/shipped/` (`default-explorer-details`, `-icons`, `-tree`, `notes-cards-by-tag`, `notes-cards-no-grouping`) and `tests/golden/view.json` therefore compare byte-equal without `MORPH_UPDATE_GOLDEN`. A CP3 change that needs to regenerate them is a regression.
- **Budgets** (27.3). Each rule, literal list, card field, summary item and `group_by` counts as one node toward the 5,000-node limit of `ELEMENT_LIMIT` (`elements.rs`, line 20). Each rule `text`, label and literal counts toward the 4 KiB string limit. A Definition that passes the limit is rejected with the existing message, so a 5,000-rule table cannot slip past the budget.
- **Converter totality** (27.4). The existing property that arbitrary Lua values never panic the converter ("plugin-render-actions-scrapers, Property 1: The Converter is total", `crates/plugin-host/src/convert/tests.rs`, line 953; plugin.md §19) gains generators for `cards`, `format`, `rules`, `from`, `group_by`, `summary`, `visible`, `folders` and every layout prop, each with well-formed, malformed and wrong-typed values.
- **Rust-built Definitions.** Struct literals of `ColumnSpec`, `TableSpec` and `GridSpec` in the tests and in `TableSpec::default_columns` switch to `ColumnSpec::of` and `..Default::default()`-style constructors. The new fields then cannot change their meaning.

#### Signatures: converter and renderers

**`plugin-host/src/convert/template_props.rs`** parses the new keys of a template or primitive. The functions take the existing `Walker` (`elements.rs`, line 295) for warnings and budgets:

```rust
pub(super) fn format<S: Source>(w: &mut Walker, t: &S, path: &ElementPath, at: &str) -> Result<Option<ColumnFormat>, Rejection>;
pub(super) fn rules<S: Source>(w: &mut Walker, t: &S, path: &ElementPath, at: &str) -> Result<Vec<CellRule>, Rejection>;
pub(super) fn rule_test<S: Source>(w: &mut Walker, t: &S, path: &ElementPath, at: &str) -> Result<Option<RuleTest>, Rejection>;
pub(super) fn computed<S: Source>(w: &mut Walker, t: &S, path: &ElementPath, index: usize) -> Result<Option<(FieldName, ComputedSpec)>, Rejection>;
pub(super) fn group_by<S: Source>(w: &mut Walker, t: &S, path: &ElementPath) -> Result<Option<GroupBy>, Rejection>;
pub(super) fn summary<S: Source>(w: &mut Walker, t: &S, path: &ElementPath) -> Result<Vec<SummaryItem>, Rejection>;
pub(super) fn sizing<S: Source>(w: &mut Walker, t: &S, path: &ElementPath) -> Result<Sizing, Rejection>;
pub(super) fn align_axis<S: Source>(w: &mut Walker, t: &S, path: &ElementPath, key: &str) -> Result<Option<Align>, Rejection>;
pub(super) fn max_width<S: Source>(w: &mut Walker, t: &S, path: &ElementPath) -> Result<Option<MaxWidth>, Rejection>;
pub(super) fn radius<S: Source>(w: &mut Walker, t: &S, path: &ElementPath) -> Result<Option<CornerRadius>, Rejection>;
/// Drops `computed.<key>` references that name no key, with `UnknownComputed`.
pub(super) fn check_computed_refs(w: &mut Walker, path: &ElementPath, spec: &mut TableSpec);
```

They return `Err(Rejection)` only for a Lua read error or a budget breach, never for a malformed value. `elements.rs` gains `cards_spec`, and `columns` reads `format`, `rules`, `visible`, `folders`, `from`, `key` and `default` through these functions.

**`view-host`** gains these renderers and builders:

```rust
// template/kind.rs
pub fn value_of<'e>(entry: &'e StoreEntry, field: &FieldRef) -> Option<CellValue<'e>>;
pub fn cell(entry: &StoreEntry, column: &ColumnSpec, at: FormatTime<'_>) -> Cell;
pub struct Cell { pub content: CellContent, pub tone: Option<Tone>, pub badge: bool, pub misfit: bool }

// template/rules.rs
pub fn apply(rules: &[CellRule], entry: &StoreEntry, own: &FieldRef, now_ms: i64) -> Option<&RuleEffect>;
pub fn computed_key(spec: &ComputedSpec, rules: &[CellRule], entry: &StoreEntry, now_ms: i64) -> (usize, Option<CellValue<'_>>);

// template/group_by.rs
pub fn groups(store: &EntryStore, sorted: &[SessionId], by: &GroupBy, columns: &[ColumnSpec], at: FormatTime<'_>) -> (Vec<ResolvedGroup>, Vec<RenderNote>);

// template/summary.rs: `compute`, above

// template/cards.rs
pub fn card<'a, M: Clone + 'a>(entry: &'a StoreEntry, spec: &'a CardsSpec, ctx: &RenderCtx<'a>, selected: bool, focused: bool) -> Element<'a, M>;

// template/widget.rs
fn summary_strip<'a, M: Clone + 'a>(values: &'a [SummaryValue], ctx: &RenderCtx<'a>) -> Element<'a, M>;

// view_area/render.rs
fn apply_sizing<'a, M>(element: impl Into<Element<'a, M>>, sizing: Sizing, align: (Option<Align>, Option<Align>), max_width: Option<MaxWidth>) -> Element<'a, M>;
```

`widget.rs` `cell` (line 314) calls `kind::cell` instead of `cell_text`, and `grid_tile` (line 353) is joined by `cards::card` for `TemplateKind::Cards`. `DisplayOrder` gains `summary: Vec<SummaryValue>` and `computed: HashMap<SessionId, Vec<usize>>`. The second field holds the matched rule index of each computed column for the entries that were sorted or grouped by it, so drawing does not evaluate those rules twice.

### F4: Readers

Requirements 28 to 31, built in CP4. Files: `crates/plugin-host/src/doc_api.rs` (new), `crates/plugin-host/src/reader/` (new), changes to `fs_api.rs` (the shared argument helpers move to `api_args.rs`), `budget.rs` (`CallMeter::doc_reads`), `limits.rs`, `sandbox.rs` (installs `doc`), `lib.rs` (the namespace list beside `host.api_version`, line 128) and `runtime.rs` (owns the reader pool). In `app`, `assistant/project/tools.rs` switches `peek_file` from the fallback of Requirement 7.2 to the Readers.

#### Module layout

| File | Contents |
|---|---|
| `doc_api.rs` | The Lua `doc` table: argument checks, the per-entry call count, the read through the Vfs, the hand-off to the pool, and the conversion of a `ReaderResult` to Lua |
| `reader/mod.rs` | `ReaderResult`, `ReaderKind`, `ReadOpts`, `ReaderError`, and `read_bytes`, the one entry point that every caller uses |
| `reader/pool.rs` | `ReaderPool`: the dedicated reader threads, the job queue, the deadline and the panic boundary |
| `reader/sniff.rs` | Kind detection: content signature first, extension second |
| `reader/bounds.rs` | `Deadline`, `OutputBudget` (the 256 KiB Lua-visible cap), `InflateBudget` (the zip limits) and the nesting pre-scans |
| `reader/spreadsheet.rs` | xlsx, xlsb, xls and ods through `calamine` |
| `reader/delimited.rs` | csv and tsv through `csv` |
| `reader/text.rs`, `reader/json.rs` | UTF-8 text and Markdown; JSON through `serde_json` |
| `reader/image.rs` | Dimensions through `imagesize`, EXIF through `kamadak-exif` |
| `reader/docx.rs` | `zip` and `quick-xml`: `word/document.xml` and `docProps/core.xml` |
| `reader/pdf.rs` | `lopdf`: the information dictionary, the page count and page text |
| `reader/archive.rs` | The zip central directory, tar headers, the gzip header, the 7z signature |
| `reader/date.rs` | `parse_date` for `doc.parse_date`, the Excel serial-date conversion and the PDF date strings |
| `reader/print.rs` | The bounded text form that `peek_file` returns (Requirement 29.11) |

None of these files names a domain word. A reader returns sheets, cells, text and metadata keys that come from the file format itself, such as `title`, `author` or `pages` (Requirement 30.9).

**Dependencies** of `plugin-host`, each re-checked on crates.io by the task that adds it (Requirement 44.8). The archive crates were checked again for this part on 2026-12-01:

| Crate | Version | Features | Why these features |
|---|---|---|---|
| `calamine` | 0.39.0 | none (its default set is empty) | `dates` and `chrono` are not needed: `reader/date.rs` converts Excel serial dates itself |
| `csv` | 1.4.0 | (no features) | |
| `serde_json` | 1.0.154 (the workspace version) | default | Its recursion limit of 128 stays enabled |
| `imagesize` | 0.15.0 | `default-features = false`; `png`, `jpeg`, `gif`, `webp`, `bmp`, `tiff` | The six formats of Requirement 29.6, the same set as the Shell's decoders (PD-20) |
| `kamadak-exif` | 0.6.2 | (no features) | |
| `zip` | 9.9.0 | `default-features = false`; `deflate` | Drops AES, bzip2, deflate64, lzma, ppmd, xz and zstd; Office files use deflate or store |
| `quick-xml` | 0.42.0 | none | |
| `lopdf` | 0.47.0 | `default-features = false` | Drops `chrono-clock` and `rayon`; 0.47.0 puts no parser behind a feature |
| `tar` | 0.4.46 (2026-05-18, MIT OR Apache-2.0, MSRV 1.63) | `default-features = false` | Drops `xattr`; the Reader reads headers only |
| `flate2` | 1.1.11 (2026-11-06, MIT OR Apache-2.0, MSRV 1.67) | default (`rust_backend`, pure Rust) | Already in the tree through `zip` |

OSV reports no advisory for `tar` 0.4.46 or `flate2` 1.1.11. `sevenz-rust2` 0.27.0 (2026-11-26, Apache-2.0, MSRV 1.93) is **not** used. A 7z archive usually stores its index LZMA-compressed. Reading the index would compile the `lzma-rust2` decoder into Morph and add a decompression path whose bounds Morph would have to trust, for a format that the demo and the Prompt_Checklist never need. A 7z file is recognised by its signature and returns kind `archive` without an entry list, which Requirement 29.9 allows ("where the format's index can be read"). The decision is recorded in the Decisions table and can be revisited without an API change.

#### The `doc` namespace

```lua
local result, err = doc.read(entry.id, { sheets = { 1 }, max_rows = 100 })
-- result = {
--   kind = "spreadsheet",
--   meta = { sheets = { { name = "Invoice", rows = 24, columns = 4 } } },
--   text = nil,
--   tables = {
--     { name = "Invoice", columns = 4,
--       rows = { { "Vendor", "Northwind Paper Co." }, { "Amount due", 1250.5 }, ... },
--       header = nil, records = nil },
--   },
--   truncated = false,
-- }
-- err = { code = "TooLarge", message = "doc.read(e12): TooLarge" }

local ms = doc.parse_date("2026-12-15")   -- 1797292800000, or nil
```

**`doc.read(id, opts)`** (Requirement 28.1 to 28.4, 28.6 to 28.8):

| Property | Rule |
|---|---|
| Phases | `update` and `scrape.run`, as `fs.*` (`fs_api.rs` `phase_allows`). Every other phase returns `nil, { code = "NotAvailable" }` (28.2) |
| `id` | A Session_Id the host issued in the open Location_Session. Unknown: `OutOfScope`. A link: `OutOfScope`. A folder or the Location: `IsDirectory` (28.3) |
| `opts.sheets` | An array of sheet names (strings) or 1-based indexes (integers), at most 8. Default: the first sheet. A name that matches no sheet is skipped, and `meta.sheets` still lists every sheet, so a scraper can see what exists |
| `opts.max_rows` | 1 to 1,000, default 200, per returned sheet |
| `opts.max_text` | 1 to 65,536 bytes, default 16,384 |
| `opts.pages` | 1 to 20, default 3, for PDF |
| A value outside its range | A Lua argument error, as `fs.list`'s `limit` raises (28.4) |
| Calls per entry | At most 2 per `scrape.run` call; the third returns `TooLarge` (28.8, PD-18). `update` has no per-call count, because the fs time budget bounds it |
| Time | The Vfs read and the Reader together count against the 2 s `fs.*` call budget and the phase's total `fs` time, with the Lua deadline paused (28.7) |
| Bytes | The Lua-visible size of the result counts against the 4 MiB read budget of `scrape.run` (28.7). The input bytes do not, because they never reach Lua |

The result table always has `kind`, `meta` (a table, possibly empty) and `tables` (an array, possibly empty). `text` is `nil` when the kind has no text. Two fields go beyond the shape `{ kind, meta, text, tables }` of the glossary, and the plugin.md write-back states both:

- `truncated = true` when any bound of the output cut the result (rows, cells, text, the 256 KiB cap). A scraper can then say "first 200 rows" instead of treating the cut as the whole file.
- Each table carries `columns`, the width of its widest row. Cells may be `nil`, and Lua's `#` and `ipairs` stop at the first `nil`, so a scraper walks a row with `for c = 1, sheet.columns do`. The bills example below does this.

**`doc.parse_date(text)`** (28.5, PD-17) is a pure function, available in every phase that allows `fmt` (every phase except Load). It returns epoch milliseconds or `nil`:

| Form | Example | Reading |
|---|---|---|
| `YYYY-MM-DD` | `2026-12-15` | Midnight UTC |
| `YYYY-MM-DDTHH:MM` and `YYYY-MM-DDTHH:MM:SS` | `2026-12-15T09:30:00` | UTC; a trailing `Z` is accepted, any other zone suffix returns `nil` |
| `DD.MM.YYYY` | `15.12.2026` | Midnight UTC |
| `MM/DD/YYYY` | `12/15/2026` | Midnight UTC |

Leading and trailing whitespace is trimmed. Month and day are checked against the calendar, so `2026-02-30` returns `nil`. Years 1 to 9999 are accepted. Dates are read as UTC because `data.now` and the `before_now` rule compare epoch milliseconds, and a scraper has no time zone to apply. A due date read as UTC midnight can therefore turn overdue up to 14 hours early or late in the user's zone; the API_Reference says so. The spreadsheet Reader emits dates in exactly the first two forms (29.2), so `doc.parse_date(cell)` reads every date a sheet returns.

**Rust surface** (`reader/mod.rs`):

```rust
/// What `doc.read` and `peek_file` return (Requirement 28.1).
#[derive(Debug, Clone, PartialEq)]
pub struct ReaderResult {
    pub kind: ReaderKind,
    pub meta: BTreeMap<String, MetaValue>,
    pub text: Option<String>,
    pub tables: Vec<ReaderTable>,
    pub truncated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReaderKind { Spreadsheet, Pdf, Docx, Image, Text, Json, Archive, Unknown }

#[derive(Debug, Clone, PartialEq)]
pub enum MetaValue { Text(String), Integer(i64), Number(f64), Bool(bool), List(Vec<MetaValue>), Map(BTreeMap<String, MetaValue>) }

#[derive(Debug, Clone, PartialEq)]
pub struct ReaderTable {
    pub name: String,
    pub columns: u32,
    pub rows: Vec<Vec<Cell>>,
    /// Set when every cell of the first row is non-empty text (29.1).
    pub header: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Cell { Empty, Text(String), Integer(i64), Number(f64), Bool(bool) }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadOpts { pub sheets: Vec<SheetSel>, pub max_rows: u32, pub max_text: u32, pub pages: u8 }

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SheetSel { Name(String), Index(u32) }

/// Why a Reader produced no result. Converts to the Lua error codes below.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReaderError {
    #[error("TooLarge: {limit}")]   TooLarge { limit: &'static str },
    #[error("Timeout")]             Timeout,
    #[error("Unsupported: {what}")] Unsupported { what: &'static str },
    #[error("Corrupt: {detail}")]   Corrupt { kind: ReaderKind, detail: String },
    #[error("Internal: {kind:?} reader panicked")] Internal { kind: ReaderKind },
}

/// Reads one file's bytes. Pure apart from allocation: no filesystem call,
/// no global state. `ext` is the entry's `ext` (projection.rs B-8 rule).
pub fn read_bytes(bytes: &[u8], ext: &str, opts: &ReadOpts, deadline: Deadline) -> Result<ReaderResult, ReaderError>;

/// The bounded text form of Requirement 29.11, at most 4 KiB.
pub fn text_form(result: &ReaderResult) -> String;
```

`read_bytes` is public so that the Shell's `peek_file` and the Reader tests use the same code as `doc.read`. It is not called on any thread directly; callers go through `ReaderPool`. `Records` are not stored in `ReaderTable`. `doc_api.rs` builds `records` while it converts a table with a header to Lua, one Lua table per later row keyed by the header texts. A repeated header text gets a suffix, `Amount`, `Amount_2`, so no column is lost. The records count against the output budget, because they reach Lua.

#### Call path and the reader pool

```mermaid
sequenceDiagram
    participant L as Plugin_Worker (Lua thread)
    participant D as doc_api.rs
    participant RT as Async_Runtime
    participant P as ReaderPool thread

    L->>D: doc.read(id, opts)
    D->>D: phase, args, per-entry count, IdTable lookup
    D->>D: pause the Lua deadline (CallMeter, as fs_api::wait)
    D->>RT: Vfs::stat(path), then Vfs::read(path, 0..20 MiB)
    RT-->>D: bytes (or EngineError, or Timeout)
    D->>P: ReadJob { bytes, ext, opts, deadline }
    P->>P: catch_unwind(read_bytes(...))
    P-->>D: Result<ReaderResult, ReaderError>
    D->>D: session still open? output budget? records
    D-->>L: result table, or nil, err
```

- **One deadline for the call.** `doc_api.rs` computes `deadline = now + min(CALL_TIMEOUT, fs_remaining)`, the same bound `fs_api.rs` `wait` uses. The Vfs read and the Reader share it, so one `doc.read` costs at most 2 s of the entry's `fs` time (28.7, 30.2). `CallMeter::add_fs` records the time spent, so the total `fs` time per phase call stays bounded by `FS_TOTAL_LIMIT`.
- **Stat before read.** The read path first calls `Vfs::stat` and refuses a file larger than 20 MiB with `TooLarge`, so a large file is never read into memory (30.1). The read then asks for at most 20 MiB + 1 bytes, which also catches a file that grew after the stat.
- **The session check after the call.** As `fs.read` does (line 248), a result that arrives after the Location_Session ended returns `OutOfScope`, never data.

`ReaderPool` (`reader/pool.rs`) runs the parsers on dedicated threads:

```rust
pub struct ReaderPool { /* Arc<Inner>: job queue sender, live and abandoned counters */ }

pub const READER_THREADS: usize = 2;
pub const READER_STACK_BYTES: usize = 16 * 1024 * 1024;
pub const READER_QUEUE: usize = 16;
pub const MAX_ABANDONED: usize = 4;

impl ReaderPool {
    /// Starts `READER_THREADS` threads named `morph-reader-<n>`, each with a
    /// `READER_STACK_BYTES` stack. Called once by `Runtime::start`.
    pub fn start() -> std::io::Result<Self>;

    /// Queues one job. `reply` runs on the reader thread with the result, or
    /// with `Timeout` when the queue is full or the pool is out of threads.
    pub fn submit(&self, job: ReadJob, reply: Box<dyn FnOnce(Result<ReaderResult, ReaderError>) + Send>);

    /// Stops the threads; part of `Runtime::shutdown_with_deadline`.
    pub fn shutdown(&self, deadline: Instant);
}
```

Why dedicated threads, and not `spawn_blocking` on the Async_Runtime as Requirement 30.5 words it:

1. **The stack size.** A thread spawned by `std::thread` gets 2 MiB of stack by default. tokio's blocking threads get the runtime's `thread_stack_size`, and the builder in `app.rs` (line 74) sets none, so they get 2 MiB as well. A deep but bounded recursion in a parser needs more. A pool of its own sets 16 MiB for the parsers alone, without raising the stack of every runtime thread.
2. **An abandoned job.** A parser call such as `calamine::Xlsx::worksheet_range` cannot be interrupted. When the deadline passes, the waiting Plugin_Worker returns `Timeout` and the reader thread keeps running until the parser returns, which the bounded input keeps finite. The pool then counts that thread as abandoned and starts a replacement, so later reads are not blocked behind it. At most `MAX_ABANDONED` threads may be abandoned at once; beyond that `submit` answers `Timeout` at once. This is the same trade `bounded_read.rs` documents for reads that cannot be cancelled.
3. **The intent of 30.5 is kept.** Readers run off the UI_Thread and off every Lua thread, and the bytes come through the Engine. The Decisions table records the wording deviation.

The Plugin_Worker waits for the reply on a `std::sync::mpsc` channel with `recv_timeout(deadline)`, as `wait` does for Vfs futures. The Shell's `peek_file` submits through the same pool, which `plugin_host::Runtime::reader_pool()` returns as a cloneable handle, and waits on a `tokio::sync::oneshot` in its Tool future, so the Shell needs no blocking thread of its own.

#### Kind detection

Requirement 28.6. `sniff.rs` looks at the bytes first and at the extension only when no signature matches:

| Order | Signature (offset 0 unless stated) | Next step | Kind |
|---|---|---|---|
| 1 | `PK\x03\x04` or `PK\x05\x06` (ZIP) | Read the central directory names (bounded, below): `xl/workbook.xml` → xlsx; `xl/workbook.bin` → xlsb; `word/document.xml` → docx; a `mimetype` member equal to `application/vnd.oasis.opendocument.spreadsheet` → ods; otherwise a plain zip | `spreadsheet`, `docx` or `archive` |
| 2 | `D0 CF 11 E0 A1 B1 1A E1` (CFB, OLE2) | Open with calamine's `Xls`. A CFB file without a workbook stream (a `.doc` or `.msg`) is `unknown`, not `Corrupt` | `spreadsheet` or `unknown` |
| 3 | `%PDF-` within the first 1,024 bytes | | `pdf` |
| 4 | PNG `89 50 4E 47 0D 0A 1A 0A`; JPEG `FF D8 FF`; GIF `GIF87a`, `GIF89a`; WebP `RIFF` + `WEBP` at 8; TIFF `II*\0`, `MM\0*`; BMP `BM` with a DIB header size of 12, 40, 52, 56, 108 or 124 at offset 14 | | `image` |
| 5 | gzip `1F 8B`; 7z `37 7A BC AF 27 1C`; tar `ustar` at offset 257 | | `archive` |
| 6 | No signature, valid UTF-8 (a UTF-8 BOM is skipped), no NUL byte | The first non-whitespace byte is `{` or `[` and the text parses as JSON → `json`. The extension is `csv` or `tsv` → delimited. Otherwise text | `json`, `spreadsheet` or `text` |
| 7 | Anything else | | `unknown` |

A misnamed file is therefore read by its real format: an `.xls` that is really xlsx opens as xlsx, a `.txt` holding JSON is `json`. The weak BMP signature needs the header check, because a text file may start with `BM`. A JSON file that fails to parse is read as `text` with `meta.parse_error`, since its text is still readable. A csv file that the `csv` crate cannot read is `text` too.

This check is also the first defence against the calamine advisories. calamine sees only bytes whose ZIP or CFB signature has been checked, as `sheets-diff` 3.2.0 does for RUSTSEC-2026-0317, and only after the central directory passed the zip limits below.

#### The Readers

Requirement 29. Every Reader takes `(&[u8], &ReadOpts, &mut Bounds)` and returns `Result<ReaderResult, ReaderError>`, where `Bounds` holds the `Deadline`, the `OutputBudget` and the `InflateBudget`. Each checks the deadline at least once per row, page, XML event batch of 1,024 events, or 64 KiB of inflated data.

**Spreadsheets: xlsx, xlsb, xls, ods** (`spreadsheet.rs`, 29.1, 29.2).

- Before calamine runs, the zip-based formats pass the zip checks of the bounds table, and the Reader inflates every member calamine will open (`xl/workbook.xml`, `xl/sharedStrings.xml`, `xl/styles.xml`, the requested worksheets; `content.xml` for ods) through the `InflateBudget`, counting and discarding the output. calamine inflates the members again with its own reader, whose output Morph cannot cap. The pre-pass costs a second inflation of at most 64 MiB and is the only way to enforce Requirement 30.4 against a member whose declared size lies.
- The workbook is opened from a `std::io::Cursor` over the bytes, with `calamine::open_workbook_from_rs`, so calamine performs no file IO.
- `meta.sheets` lists every sheet, at most 64, with `name`, `rows` and `columns` from the sheet's range. Counting a sheet means loading its range. Sheets that the deadline does not reach are listed by name only, and `truncated` is set.
- `tables` has one `ReaderTable` per requested sheet. Rows are cut at `max_rows`, rows at 256 cells, and each text cell at 1,024 bytes on a character boundary.
- Cell mapping: `Int` → `Integer`; `Float` → `Number`; `String` → `Text`; `Bool` → `Bool`; `DateTime` → `Text` from its serial value and the workbook's 1904 flag, as `YYYY-MM-DD` when the time of day is zero and `YYYY-MM-DDTHH:MM:SS` otherwise (29.2); `DateTimeIso` and `DurationIso` → `Text` as given; `Error` → `Empty`, counted in `meta.cell_errors`; `Empty` → `Empty`. calamine's `worksheet_range` returns the cached value of a formula cell, never the formula (29.2).
- The serial conversion lives in `reader/date.rs`: the 1900 system counts days from 1899-12-30 for serials from 61, and serials 1 to 59 are shifted by one day for the 1900 leap-year bug; the 1904 system adds 1,462 days. This replaces calamine's `dates` feature and its `chrono` dependency.
- `header` is set when every cell of the first row is non-empty text (29.1). `doc_api.rs` then builds `records`.
- An xls file inside a CFB container that also holds an `EncryptedPackage` stream is a password-protected Office file. The Reader returns `Unsupported { what: "encrypted document" }` without calling calamine, using the `cfb` 0.16.0 crate that calamine 0.39.0 already depends on (the task re-checks it). An xlsx with the same container shape is caught the same way.

**Delimited text: csv and tsv** (`delimited.rs`, 29.3). The delimiter is chosen from the first 8 KiB: for each candidate in the order `,`, `;`, tab, `|`, the Reader counts the fields per line over the first 20 lines, and picks the candidate whose most common count is above 1 and holds on the most lines; ties go to the earlier candidate. The `csv` crate reads with that delimiter, `flexible(true)` and its default quoting. A cell that is a plain decimal number (`-?[0-9]+(\.[0-9]+)?`, no thousands separator) becomes `Integer` or `Number`; every other cell stays `Text`. Typed cells make the header rule of 29.1 meaningful, because a first row of numbers is then not a header. Locale forms such as `1.250,50` stay text, so the scraper decides what they mean. The result is one table named after the file stem, with `meta.delimiter`.

**Text and Markdown** (`text.rs`, 29.4). `text` holds the first `max_text` bytes, cut on a character boundary. `meta.lines` counts the lines of the whole file. `meta.title` comes from, in order: a YAML front matter block at the start of the file (`---` lines) with a `title:` key, the first ATX heading (`#` to `######` followed by a space), and the first non-empty line, each cut to 256 bytes. The front matter is matched line by line and not parsed as YAML, which is enough for a title and needs no YAML crate.

**JSON** (`json.rs`, 29.5). `serde_json::from_slice::<serde_json::Value>`, with serde_json's recursion limit of 128 left on. `text` is the pretty-printed value cut to `max_text`. For an object root, `meta.top_keys` lists at most 32 top-level keys in sorted order, and `meta.title` is the top-level `title` or `name` string. One addition goes beyond 29.5: `meta.fields` holds the top-level string, number and boolean values of an object root, at most 32, strings cut at 1,024 bytes. Without it a scraper would have to parse the pretty-printed text in Lua to read `creator` or `year` from a small descriptor file, which the games example needs. Nested values are not included; the plugin.md write-back states the addition.

**Images** (`image.rs`, 29.6). `imagesize::blob_size` gives `meta.width` and `meta.height` from the header, and `imagesize::image_type` gives `meta.format` (`png`, `jpeg`, `gif`, `webp`, `bmp`, `tiff`). No pixel is decoded. `exif::Reader::new().read_from_container` reads EXIF from the same bytes for JPEG, TIFF, PNG (`eXIf`) and WebP. `DateTimeOriginal`, or `DateTime` when absent, becomes `meta.taken` in the form of 29.2; `Make` and `Model` become `meta.camera` (`Make Model`, with a `Model` that already starts with the make kept as it is); `Orientation` becomes `meta.orientation` as an integer 1 to 8. Missing EXIF is not an error; the keys are absent.

**docx** (`docx.rs`, 29.7). `zip::ZipArchive` over a `Cursor`, after the zip checks. `word/document.xml` is inflated through the `InflateBudget` and parsed with `quick_xml::Reader` as a stream of events. Text inside `w:t` is collected, `w:tab` adds a tab, `w:br` and the end of each `w:p` add a newline, and reading stops when `max_text` is reached, with `truncated` set. The element depth is tracked, and a document deeper than 256 elements returns `Corrupt`. `docProps/core.xml` gives `meta.title` (`dc:title`), `meta.author` (`dc:creator`), `meta.created` (`dcterms:created`) and `meta.modified` (`dcterms:modified`), the dates normalised to the forms of 29.2.

**PDF** (`pdf.rs`, 29.8). Four steps, each bounded:

1. **Pre-scan** (`bounds.rs`). One pass over the raw bytes tracks the nesting of `[` and `<<`, skipping literal strings (with escapes and nested parentheses), hex strings, comments and stream bodies. A depth above 64 returns `Corrupt` before lopdf runs. The same pass inflates every `FlateDecode` stream it meets through the `InflateBudget`, discarding the output, so object streams and content streams count against the 64 MiB limit before lopdf decompresses them. A stream inside an object stream or a page's content with an `LZWDecode` or `RunLengthDecode` filter, which the pre-scan does not decode, makes the Reader return `Unsupported { what: "stream filter" }`. lopdf would decompress those streams without a bound Morph can set.
2. **Load.** `lopdf::Document::load_mem(bytes)`. A document encrypted with a non-empty user password returns `Unsupported { what: "encrypted document" }`.
3. **Metadata.** `meta.pages` from `get_pages().len()`. The trailer's `/Info` dictionary gives `meta.title`, `meta.author` and `meta.created`. Text strings are decoded from UTF-16BE (with a BOM) or PDFDocEncoding. PDF dates (`D:YYYYMMDDHHmmSSOHH'mm'`) are converted to UTC in the form of 29.2 by `reader/date.rs`.
4. **Text.** `extract_text` for pages 1 to `pages`, one page at a time, with the deadline checked between pages, appended until `max_text`. A page whose text cannot be extracted contributes nothing. When no page yields text, `text` is `nil` and the metadata stays (29.8: "where the text layer can be extracted").

**Archives** (`archive.rs`, 29.9). No archived content is inflated for Lua.

| Format | How the index is read | Result |
|---|---|---|
| zip (not an Office file) | `zip::ZipArchive::new` reads the central directory only | `meta.format = "zip"`, `meta.entries`, the first 50 names in `text`, one per line |
| tar | `tar::Archive::new(Cursor).entries()`, headers only; member data is skipped, not read | `meta.format = "tar"`, as zip |
| gzip | `flate2::read::GzDecoder` header: the original file name. When the inflated stream has `ustar` at offset 257, the tar headers are walked through the `InflateBudget` | `meta.format = "gzip"` with one entry, or `"tar.gz"` with the tar index |
| 7z | Signature only | `meta.format = "7z"`, `meta.index = false`, no entries |

**Unknown** (29.10). `meta.size` and `meta.ext`, no `text`, empty `tables`.

#### Bounds

Requirement 30.1 to 30.4. The values live in `plugin-host/src/limits.rs`, which the API_Reference sync test reads (Requirement 8.6).

| Bound | Value | Checked | Outcome |
|---|---|---|---|
| Input size | 20 MiB (PD-19) | `Vfs::stat` before the read, and the read length | `TooLarge` before any parsing |
| Wall time per call | 2 s, or less when the entry's `fs` budget has less left | `Deadline`, polled by each Reader; the Plugin_Worker's `recv_timeout` | `Timeout`, no partial result (30.2) |
| Lua-visible output | 256 KiB per call (PD-19) | `OutputBudget`: every string, cell and record key is counted as it is produced | Output stops, `truncated = true` |
| Text | `max_text`, 1 to 64 KiB, default 16 KiB | `text.rs`, `json.rs`, `docx.rs`, `pdf.rs` | Cut on a character boundary, `truncated = true` |
| Rows per sheet | `max_rows`, 1 to 1,000, default 200 | `spreadsheet.rs`, `delimited.rs` | `truncated = true` |
| Sheets | at most 8 returned, 64 listed | `spreadsheet.rs` | `truncated = true` |
| Cells per row | 256 | as above | `truncated = true` |
| Cell text | 1,024 bytes, the scraper `text` limit (`scrape/fields.rs` `TEXT_LIMIT`) | as above | Cut, `truncated = true` |
| PDF pages read | `pages`, 1 to 20, default 3 | `pdf.rs` | Later pages are not read |
| Archive members | 10,000 (PD-19) | The central directory's entry count, before any member is opened; tar headers as they are walked | `TooLarge` |
| Inflated data | 64 MiB per call (PD-19) | `InflateBudget` around every inflating reader the Reader controls, and the pre-passes | `TooLarge` |
| Compression ratio | 100 : 1 for a member whose declared inflated size is above 1 MiB | The central directory, before inflating | `TooLarge` |
| Declared inflated total | 64 MiB | The sum of the central directory's sizes | `TooLarge` |
| Nesting | JSON 128 (serde_json); XML 256 (`docx.rs`); PDF objects 64 (pre-scan) | Before or while parsing | `Corrupt` (JSON: read as `text` with `meta.parse_error`) |
| `doc.read` calls | 2 per `scrape.run` entry (PD-18) | `CallMeter::doc_reads` | `TooLarge` |

The ratio and declared-size checks reject an obvious zip bomb before any work. The `InflateBudget` catches one whose declared sizes lie, because it counts the bytes actually produced.

Memory is bounded indirectly: at most 20 MiB of input per job, two jobs at a time, and the parsers' working sets bounded by the inflate and output limits. A Rust thread has no allocation cap of its own. An allocation that fails aborts the process, which is why the size checks run before the parser and not after.

#### Panic and abort isolation

Requirement 30.6 and 30.7. Each job on a reader thread runs inside `std::panic::catch_unwind(AssertUnwindSafe(|| read_bytes(...)))`. A panic becomes `ReaderError::Internal { kind }`. `doc_api.rs` returns `nil, { code = "Internal" }` and records one diagnostic for the plugin, `doc.read: the <kind> reader failed (internal error)`, without the panic message, which can contain bytes of the file. The reader thread survives and takes the next job. The Plugin_Worker never sees the panic, because the panic stays on another thread.

`catch_unwind` handles unwinding panics only. Three failures abort the whole process instead, and each has its own defence:

| Failure | Why `catch_unwind` cannot help | Defence |
|---|---|---|
| Stack overflow | Rust detects it through the guard page and aborts the process ("thread has overflowed its stack") | The nesting pre-checks bound the recursion depth of every parser that recurses (lopdf's object parser, serde_json); the 16 MiB reader stack gives a wide margin above that depth. RUSTSEC-2026-0187 was such an overflow in lopdf, fixed in 0.42.0; the pre-scan keeps Morph safe from a similar defect in a later version |
| Allocation failure | `handle_alloc_error` aborts. RUSTSEC-2026-0317 notes that an oversized `Vec::with_capacity` aborts rather than panics | The input, inflate and declared-size limits run before the parser; the signature check runs before calamine; calamine 0.39.0 has the unchecked sector-count allocation fixed (PR #729) |
| `panic = "abort"` | A build profile with `panic = "abort"` turns every panic into an abort | The workspace sets no `panic` key: the only profile section in `Cargo.toml`, `[profile.test]` at line 97, sets `debug = 1`. A unit test in `reader/pool.rs` asserts `cfg!(panic = "unwind")`, so a later profile change fails the suite instead of silently removing the boundary |

#### Error codes

Requirement 28.1. `doc.read` returns `nil, { code, message }`, as every fallible call of plugin.md §11 does. The message is `doc.read(<id>): <code>`, plus a short reason for `Unsupported` and `Corrupt`; it never contains a native path or file content.

| Code | Cause |
|---|---|
| `NotAvailable` | A phase other than `update` and `scrape.run` |
| `OutOfScope` | An id the host did not issue, a link, or a session that ended during the call |
| `IsDirectory` | A folder or the Location |
| `NotFound`, `PermissionDenied`, `Io`, … | The `EngineError` of the stat or the read, mapped by `fs_api.rs` `engine_code` |
| `TooLarge` | A size, member, inflate or ratio bound; the third call for one entry; the `scrape.run` read budget |
| `Timeout` | The deadline passed, or the pool is out of threads |
| `Unsupported` | A recognised format the Reader cannot read: an encrypted document, a PDF stream filter the pre-scan cannot bound |
| `Corrupt` | **New code.** A recognised signature whose content does not parse, or nesting above the bound |
| `Internal` | A Reader panicked |

A file that no Reader recognises is **not** an error: it returns kind `unknown` (29.10), so a scraper can tell "not a format Morph reads" from "a broken file". `Corrupt` is the one new code; plugin.md §11 lists it in the write-back. `ReaderError` maps one to one onto `TooLarge`, `Timeout`, `Unsupported`, `Corrupt` and `Internal`.

#### Honest answers about unreadable files

Requirement 31, and Requirement 7.1 and 7.2 for `peek_file`.

**`peek_file`** in CP4 runs `stat`, the read and `read_bytes` through the same path as `doc.read`, with the default options and the Scope rules of ai-panel Requirement 16. It returns `text_form(&result)` (`reader/print.rs`, 29.11), cut to the 4 KiB result limit:

```text
kind: spreadsheet
meta: sheets = [Invoice (24 rows × 4 cols)]
table Invoice (24 rows, columns 4, no header):
  1 | Vendor     | Northwind Paper Co. |
  2 | Invoice no | NP-2026-0117        |
  3 | Amount due | 1250.5              |
  4 | Currency   | EUR                 |
  5 | Due date   | 2026-11-20          |
text: (none)
truncated: no
```

For an unreadable file it says so plainly: `kind: unknown` with the size and extension, or `error: Corrupt (the spreadsheet does not parse)`, or `error: Unsupported (encrypted document)`. Before CP4, `peek_file` keeps the fallback of Requirement 7.2.

**The Instruction_Set** (`plugin-workflow.md`) gains these rules, worded as the model will read them:

> Before you write a scraper for a kind of file, call `peek_file` on at least one such file (31.2).
> If `peek_file` or `doc.read` returns kind `unknown`, an error, or no `text` and no `tables`, the content is not available to Morph. Tell the user which files you could not read and why, and build the view from metadata only: name, size, dates, kind and extension. Never invent a value a file did not give you (31.1).

**The Edit_Report** adds `the scraper returned no fields for <n> of <n> tested entries` when a `test_scraper` call returned no fields for any entry (31.3), so the model notices a scraper that silently reads nothing.

#### Example: the bills scraper

The Demo_Script's first prompt asks for "vendor, amount, due date" from Excel bills whose layouts differ (Requirement 38.1). A bill sheet is a form, not a table: labels in one column and values to their right, at rows that vary per file. The scraper therefore looks for a label and takes the cell to its right. Nothing in Rust knows these labels; they live in the plugin, which the model writes after `peek_file` showed it the sheet (31.2).

```lua
-- views/bills.lua: a cards view over the spreadsheets of one folder.
local LABELS = {
    vendor = { "vendor", "supplier", "from" },
    invoice = { "invoice no", "invoice number", "invoice" },
    amount = { "amount due", "total due", "total", "amount" },
    currency = { "currency" },
    due = { "due date", "payment due", "due" },
    paid = { "paid" },
}

local SHEET_EXT = { xlsx = true, xls = true, ods = true }

-- Returns the cell right of the first cell that starts with one of `labels`.
local function value_after(sheet, labels)
    for _, row in ipairs(sheet.rows) do
        for c = 1, sheet.columns - 1 do
            local cell = row[c]
            if type(cell) == "string" then
                local text = string.lower(cell)
                for _, label in ipairs(labels) do
                    if string.find(text, label, 1, true) == 1 and row[c + 1] ~= nil then
                        return row[c + 1]
                    end
                end
            end
        end
    end
    return nil
end

-- Reads a number from a number cell or a plain decimal text.
local function number_of(value)
    if type(value) == "number" then return value end
    if type(value) == "string" then return tonumber((string.gsub(value, ",", ""))) end
    return nil
end

local bills = {
    id = "bills",
    title = "Bills",
    icon = "spreadsheet",
    matches = function(ctx)
        for _, entry in ipairs(ctx.sample) do
            if SHEET_EXT[string.lower(entry.ext or "")] then return 50 end
        end
        return 0
    end,
    init = function(ctx) return {} end,
    render = function(state, data)
        return ui.cards {
            title = "fields.vendor",
            subtitle = "fields.invoice",
            fields = {
                { field = "fields.amount", label = "Amount", format = "money" },
                { field = "fields.due", label = "Due", format = "date",
                  rules = { { field = "fields.paid", equals = true, tone = "success" },
                            { before_now = true, tone = "danger" } } },
            },
            badge = { field = "fields.due",
                      rules = { { field = "fields.paid", equals = true, text = "Paid", tone = "success" },
                                { before_now = true, text = "Overdue", tone = "danger" } } },
            sort = { by = "fields.due", dir = "asc" },
            summary = {
                { label = "Total", aggregate = "sum", field = "fields.amount", format = "money" },
                { label = "Overdue", aggregate = "count", field = "fields.due",
                  where = { before_now = true } },
            },
        }
    end,
    scrape = {
        version = 1,
        fields = { vendor = "text", invoice = "text", amount = "number",
                   currency = "text", due = "time", paid = "bool" },
        wants = function(entry)
            return entry.kind == "file" and SHEET_EXT[string.lower(entry.ext or "")] == true
        end,
        run = function(entry)
            local result = doc.read(entry.id, { sheets = { 1 }, max_rows = 60 })
            if result == nil or result.kind ~= "spreadsheet" or result.tables[1] == nil then
                return nil
            end
            local sheet = result.tables[1]
            local due = value_after(sheet, LABELS.due)
            local paid = value_after(sheet, LABELS.paid)
            return {
                vendor = value_after(sheet, LABELS.vendor),
                invoice = value_after(sheet, LABELS.invoice),
                amount = number_of(value_after(sheet, LABELS.amount)),
                currency = value_after(sheet, LABELS.currency),
                due = type(due) == "string" and doc.parse_date(due) or nil,
                paid = paid == true or (type(paid) == "string" and string.lower(paid) == "yes"),
            }
        end,
    },
}

return bills
```

Three details carry the generality the requirements ask for. The result is named `result`, because a local named `doc` would hide the `doc` namespace and break `doc.parse_date`. A value of the wrong type, such as a vendor cell that holds a number, is dropped by the field validation of `scrape/fields.rs` with a diagnostic, and the card leaves that line empty. A bill whose labels the scraper does not know yields no fields; `test_scraper` reports that, and the model either adds the label or says which bills it could not read (31.1). The `examples` topic of the API_Reference carries this scraper, and the `scraped spreadsheet column` example of Requirement 8.7 is its table form.

#### Tests

| Test | Location | Covers |
|---|---|---|
| Reader totality and bounds: for all byte strings up to 1 MiB and any extension from a list that includes every recognised one and random ones, `read_bytes` returns a result or a typed error without panicking, within the deadline plus 100 ms of slack, with output under 256 KiB. Generators mix random bytes with valid signatures followed by random bytes, truncated fixture files, and zip containers with lying sizes | `crates/plugin-host/tests/reader_props.rs` | 30.7 (property) |
| One test per Reader_Kind against `tests/fixtures/demo/{bills,office}/`, entries sorted by name before every assertion | `crates/plugin-host/tests/readers.rs` | 29.1 to 29.10, 43.4 |
| A misnamed file is read by its content: an xlsx renamed `.xls`, JSON in a `.txt` | `readers.rs` | 28.6 |
| A zip bomb (a 10 KiB member that inflates to 1 GiB), a zip with 10,001 members, a lying declared size, a 70-level nested PDF, and a 20 MiB + 1 file each return the expected code | `readers.rs` | 30.1 to 30.4 |
| A Reader that panics (a test-hooks fault) returns `Internal`, records one diagnostic, and the next `doc.read` on the same worker succeeds | `crates/plugin-host/tests/doc_api.rs` | 30.6 |
| `doc.read` phases, ids, folder refusal, option ranges, the third-call `TooLarge`, and the session-ended `OutOfScope` | `doc_api.rs` | 28.1 to 28.4, 28.8 |
| `doc.read` time is charged to the `fs` budget with the Lua deadline paused: a scraper whose Reader takes 300 ms still meets the 20 ms `scrape.run` budget | `doc_api.rs` | 28.7 |
| `doc.parse_date` accepts the four forms, rejects `2026-02-30`, zone suffixes other than `Z`, and other forms | `reader/date.rs` unit tests | 28.5 |
| The Excel serial-date conversion matches known dates in both date systems, including serial 60 | `reader/date.rs` unit tests | 29.2 |
| `cfg!(panic = "unwind")` | `reader/pool.rs` unit test | 30.6 |

#### Byte building blocks: `hash` and `zlib`

Requirements 45 and 46, built in CP4. Files: `crates/plugin-host/src/hash_api.rs` (new), `zlib_api.rs` (new), `budget.rs` (`CallMeter::hashed_bytes`), `limits.rs`, `sandbox.rs` (installs both tables) and `lib.rs` (the namespace list). Dependencies: `sha1` 0.11.0, `sha2` 0.11.3, `md-5` 0.11.0 and `flate2` 1.1.11, in `plugin-host` only (Research summary, "Byte building block crates").

Both namespaces are pure functions of their arguments: no IO, no Session_Id, no state. They exist because a scraper often needs them (duplicate detection, checksum files, compressed chunks inside binary formats) and Lua cannot do either quickly or safely. Neither names a format that uses it.

**Lua API**

```lua
local hex, err = hash.sha1(bytes)          -- 40 lowercase hex characters
local hex, err = hash.sha256(bytes)        -- 64
local hex, err = hash.md5(bytes)           -- 32
-- err = { code = "TooLarge", message = "hash.sha1: TooLarge (5242880 bytes; limit 4194304)" }

local out, used = zlib.inflate(bytes, { max_out = 1048576, max_ratio = 200 })   -- RFC 1950
local out, used = zlib.inflate_raw(bytes, { max_out = 65536 })                   -- RFC 1951
-- out: the decompressed bytes; used: the input bytes consumed by the stream
-- on failure: nil, { code = "TooLarge" | "Corrupt", message = ... }
```

`used` lets a plugin read a stream that is followed by other data: `string.sub(bytes, used + 1)` is the rest.

**Phases** (45.2, 46.7). `matches`, `init`, `render`, `update`, `scrape.wants` and `scrape.run`. During Load each call returns `nil, { code = "NotAvailable" }`, as `fmt` does. They are allowed in `render` and `matches` because they read nothing; the phase budgets still apply, so a plugin that hashes 4 MiB in `matches` breaks its 10 ms budget and scores 0, which is the plugin's problem and not a host risk.

**Bounds** (values in `plugin_host::limits`, stated in the API_Reference with `<!-- limit: … -->` markers so the sync test of Requirement 8.6 covers them):

| Constant | Value | Rule | Outcome |
|---|---|---|---|
| `HASH_MAX_INPUT` | 4 MiB (PD-24) | Length of `bytes` per call | `nil, TooLarge` before any work (45.3) |
| `HASH_CALL_TOTAL` | 16 MiB (PD-24) | Bytes hashed during one plugin call of a phase (one `render`, one `scrape.run` entry, …), summed in `CallMeter::hashed_bytes`, reset when the phase call starts | The call that would pass the total returns `TooLarge` and hashes nothing (45.4) |
| `ZLIB_MAX_INPUT` | 16 MiB | Length of `bytes` | `TooLarge` before decompressing (46.6) |
| `ZLIB_MAX_OUT` | 16 MiB | Largest accepted `max_out` | A larger option is a Lua argument error (46.3) |
| `ZLIB_DEFAULT_OUT` | 1 MiB (PD-25) | `max_out` when absent | — |
| `ZLIB_MAX_RATIO` | 1,032 | Largest accepted `max_ratio`; deflate cannot exceed about 1,032 : 1, so a larger cap would mean nothing | Argument error |
| `ZLIB_DEFAULT_RATIO` | 200 (PD-25) | `max_ratio` when absent | — |
| `ZLIB_RATIO_GRACE` | 64 KiB | The ratio is checked only after this much output, because a short stream of zeros has a high ratio and is harmless | — |

**Budgets** (45.5, 46.7). Hashing and inflating run on the Plugin_Worker's own thread, inside the Lua call. Their time counts against the phase's wall-clock budget of plugin.md §14, and the Lua deadline is **not** paused, unlike `fs.*` and `doc.read`, which wait on another thread. The instruction-count hook does not see Rust work, so the wall clock is the bound. Hashing the 4 MiB maximum should take a few milliseconds on a desktop CPU; the CP4 task measures it on the Linux and Windows machines and states the measured figure in the API_Reference `budgets` topic, so a plugin author can plan for it. The output of `zlib.*` becomes a Lua string through `lua.create_string`, so it counts against the 64 MiB Lua memory limit; a string that would break the limit raises the memory error of plugin.md §14, which fails that phase call as any other allocation would.

**Argument checks.** A non-string `bytes` raises a Lua argument error (45.6), as every wrong-typed argument does (plugin.md §11). `opts` must be a table or `nil`; `max_out` must be an integer from 1 to 16 MiB and `max_ratio` an integer from 1 to 1,032, otherwise an argument error (46.3). Unknown option keys raise an argument error too, so a typo such as `maxout` is not silently ignored.

**Rust surface:**

```rust
// hash_api.rs
/// The digests `hash.*` offers (Requirement 45.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashAlgorithm { Sha1, Sha256, Md5 }

/// Lowercase hexadecimal digest of `bytes`. Pure; the caller checks the bounds.
pub fn digest_hex(algorithm: HashAlgorithm, bytes: &[u8]) -> String;

// zlib_api.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflateFormat { Zlib, Raw }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InflateOpts { pub max_out: usize, pub max_ratio: u32 }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inflated { pub bytes: Vec<u8>, pub consumed: usize }

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InflateError {
    #[error("TooLarge: {limit}")] TooLarge { limit: InflateLimit },
    #[error("Corrupt: {detail}")] Corrupt { detail: &'static str },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InflateLimit { Input, Output, Ratio }

/// Decompresses one stream. Pure apart from allocation; never panics on any input.
pub fn inflate(format: InflateFormat, input: &[u8], opts: InflateOpts) -> Result<Inflated, InflateError>;
```

**The inflate loop.** `flate2::Decompress::new(format == Zlib)` (miniz_oxide backend). The loop calls `decompress_vec` with `FlushDecompress::None` into an output buffer that grows by at most 64 KiB per step and never past `max_out + 1` bytes:

1. `Status::StreamEnd`: success, `consumed = total_in()`.
2. A `DecompressError`: `Corrupt` (a bad header, a bad block, or a bad Adler-32 in zlib mode).
3. No progress with all input consumed: the stream is truncated, `Corrupt` (46.5).
4. `total_out() > max_out`: `TooLarge { Output }`; the extra byte only proves the overflow.
5. `total_out() > ZLIB_RATIO_GRACE` and `total_out() > max_ratio × total_in()`: `TooLarge { Ratio }` (46.4).

The checks run after every step, so at most 64 KiB is produced beyond a limit before the call stops, and the buffer is dropped. The CP4 task confirms with a test that miniz_oxide rejects a wrong Adler-32 in zlib mode; if it does not, `zlib_api.rs` computes the checksum itself over the output and compares it with the stream's trailer.

**Error codes.** `TooLarge` and `NotAvailable` already exist; `Corrupt` is the code F4 adds for the Readers (DD-16), reused here. Messages are `<function>: <code> (<reason>)` and never contain input bytes.

**API_Reference topics** `hash` and `zlib` (8.1, 45.8, 46.10) name uses that have nothing to do with git first: finding duplicate files by content, checking a `SHA256SUMS` or `.md5` file, detecting that a file changed; reading gzip members, zlib streams inside binary formats and compressed PNG text chunks. Each topic then states the git uses: a git blob id is `hash.sha1("blob " .. #content .. "\0" .. content)`, and a loose object under `.git/objects/` is a zlib stream, which is how a plugin could count commits ahead and behind (see "Projects example", "What the example does not compute").

**Tests**

| Test | Location | Covers |
|---|---|---|
| FIPS 180-4 and RFC 1321 vectors (`""`, `"abc"`, the 448-bit and 896-bit messages, one million `a`), and agreement with independent implementations on random input up to 4 MiB | `crates/plugin-host/src/hash_api.rs` (Property 32) | 45.1, 45.7 |
| 4 MiB + 1 byte returns `TooLarge`; a fifth 4 MiB call in one `scrape.run` returns `TooLarge`; the total resets for the next entry | `crates/plugin-host/tests/byte_blocks.rs` | 45.3, 45.4 |
| A non-string argument raises; Load returns `NotAvailable`; `render` and `matches` allow the call | `byte_blocks.rs` | 45.2, 45.6, 46.7 |
| Hashing time is charged to the phase: a `scrape.run` that hashes past 20 ms of wall time breaks its budget | `byte_blocks.rs` | 45.5 |
| `zlib` totality, caps and round trip | `zlib_api.rs` (Properties 33, 34) | 46.2, 46.4, 46.8, 46.9 |
| A bad zlib header, a flipped Adler-32 byte and a truncated stream return `Corrupt`; 16 MiB + 1 input returns `TooLarge`; out-of-range options raise | `zlib_api.rs` unit tests | 46.3, 46.5, 46.6 |

Independent implementations for the cross checks are dev-dependencies of `plugin-host` only: `sha1_smol` 1.0.1 (BSD-3-Clause), `hmac-sha256` 1.1.15 (ISC) and `md5` 0.8.1 (Apache-2.0 OR MIT) for the digests, and `zopfli` 0.8.4 (Apache-2.0) as a deflate encoder unrelated to miniz_oxide. Their versions were read on crates.io on 2026-12-01 and are re-checked by the task that adds them (44.8).

### F5: Folder scrapers and in-folder discovery

Requirements 32 and 33, built in CP5. Files: `crates/plugin-host/src/fs_api.rs` (`fs.find`), `session.rs` (scope checks), `scrape/fields.rs` (the `file` type), `scrape/cache.rs` (a test), `view-model/src/value.rs` (`FieldType::File`, `FieldValue::File`), and the `scrape` and `fs` topics of the API_Reference.

#### Folders reach `wants` and `run`

Requirement 32.1. The scrape path has no kind filter today: `ScrapeJob::start(entries, children)` (`scrape/job.rs`, line 38) takes every Session_Id of the instance's entries and expanded children, and `wants` decides. A folder entry already reaches `wants` with `kind = "dir"`, and `run` receives the same entry table. CP5 changes no planning code. It adds the contract to plugin.md §9.1 ("`wants` receives every entry, folders included; check `entry.kind`") and a test, `scraper_wants_receives_folder_entries`, in `crates/plugin-host/tests/scrape.rs`, which fails if a later change adds a filter. CP1's item-count scraper already depends on this behaviour, so the test lands in CP1 (see the checkpoint map), and CP5 only documents the Folder_Scraper pattern around it.

#### `fs.list` and `fs.find` inside `scrape.run`

`fs.list` already works in `scrape.run` (`fs_api.rs` `phase_allows`). It lists one level, returns at most 1,000 entries per page, and issues Session_Ids at `depth + 1` for each entry, so a scraper can read the files directly inside a folder entry today. `fs.find` adds a search below the folder without a manual walk:

```lua
local found, err = fs.find(entry.id, "poster.*", { max_depth = 1, limit = 5 })
-- found = { entries = { <entry table>, ... }, partial = false }
```

| Property | Rule (Requirements 32.2 to 32.4) |
|---|---|
| Phases | `update` and `scrape.run`; `NotAvailable` elsewhere |
| `dir_id` | A Session_Id of a folder or the Location. Unknown or a link: `OutOfScope`. A file: `NotDirectory` |
| `pattern` | A string of 1 to 128 bytes, matched against entry names case-insensitively (ASCII and Unicode simple case folding through `str::to_lowercase`). With `*` (any run, including empty) or `?` (one character), the pattern must match the whole name. Without either, it is a plain word that matches anywhere in the name. No other character is special: `[`, `{` and `\` match themselves, so a name with brackets is found by its text |
| `max_depth` | 1 to 3, default 1. Depth 1 is the folder's own entries |
| `limit` | 1 to 200, default 50 |
| Order | Results sorted by their path below `dir_id`, compared component by component with the natural order of `view-model/src/natural.rs`, so `2` sorts before `10` and the order never depends on the OS |
| Links | Not followed (`follow_symlinks: false`); a link entry is matched by name and returned, but never descended into |
| Hidden entries | The session's `show_hidden` rule, as `fs.list` |
| Ids | Issued through `IdTable::entry_id` at the entry's depth, in the session's one table, so `fs.read`, `doc.read`, `fs.find` and a File_Field accept them (32.4) |
| Budget | Each Vfs page is one `wait` call against the 2 s per call and the phase total. When the budget ends, the call returns what it found with `partial = true` instead of an error |
| Partial | `partial = true` also when `limit` was reached with entries left to visit, so a scraper can tell "none" from "stopped early" |

The walk is breadth-first. It lists each folder through `Vfs::list` in pages of 1,000, visits at most 2,000 folders, and collects matches, then sorts and cuts them to `limit`. Only matched entries get Session_Ids; the folders the walk passes through do not, so a wide search does not grow the session's `IdTable` with entries the plugin never sees. The match function is pure and lives in `fs_api.rs` as `name_matches(pattern, name) -> bool`, with unit tests for `*`, `?`, the plain-word case and case folding.

#### The `file` field type

Requirement 33. `FieldType` (`view-model/src/value.rs`, line 27) gains `File`, and `FieldValue` gains `File(SessionId)`:

```lua
fields = { title = "text", poster = "file" },
-- run returns { poster = found.entries[1].id }
```

**Validation** (`scrape/fields.rs`, 33.2). A `file` value must be a string that is a Session_Id of the current Location_Session, and the record it names must be the scraped entry itself or lie below it. "Below" is checked on the records' `VfsPath`s, component by component, and with the depths of `IdRecord` (the found entry's depth is larger than the folder's). Anything else is dropped with the new `DropReason::NotInScrapedEntry` and the usual drop diagnostic. A scraper of a file entry can therefore only point at that file, and a folder scraper only at something it found inside its folder. A plugin cannot make a card show an arbitrary file of the session.

`validate` gains the scraped entry's record and a read guard of the `IdTable` as arguments, because the check needs both. The cache stores the value as `ScrapedValue::File(SessionId)`.

**How the ids stay valid.** A Session_Id is valid for the Location_Session that issued it; `IdTable::open` drops every id on a new session. The scrape cache (`scrape/cache.rs`) outlives sessions within one view, keyed by engine `EntryId`, so a cached `file` value would name an id of an earlier session. The cache therefore stores a `file` value as the engine `EntryId` together with its `VfsPath`, and a cache hit re-issues a Session_Id for it in the current session through `IdTable::entry_id`, after checking that the path is still below the scraped entry. The plugin and the templates only ever see current ids.

**Removed or renamed entries** (33.4). `Runtime::apply_event` (`location.rs`, line 464) already collects the ids that die with a Removed or Renamed event ("delete-on-death") from `session.model.apply`. CP5 adds `IdTable::forget_below(&VfsPath)`, called for each dead id, which removes the record of that id and of every id issued below its path, including ids that `fs.find` issued deeper than the listing. A `file` value whose id no longer resolves is treated as missing: the template shows the fallback (the entry icon in an image slot, an empty cell in a column). A change deeper inside a folder updates that folder's modified time only for changes to its direct children, on both Linux and Windows. A renamed poster inside a game folder therefore updates the folder's time and triggers a rescrape; an edit of the poster's content in place does not, and the thumbnail shows the cached image until the next scrape. The API_Reference states this.

**Use in templates** (33.3). A `fields.<name>` reference to a `file` field is valid as the `image` of `ui.cards`, as `ui.image { entry = entry.fields.poster }` in `render` (through `data`), and in a column, which shows the referenced entry's display name. `cell_text` resolves the name through the Entry_Store or, for an entry outside the Location listing, through a name map the Shell builds from the runtime's id records.

#### The cache key for folders

Requirement 32.5. `CacheKey` (`scrape/cache.rs`, line 21) is `(view, entry, size, modified, version)`, filled from the entry record. For a folder entry, `modified` already is the folder's modified time, and `size` is `None` on both platforms. Adding, removing or renaming a file directly inside the folder updates that time, so the next listing or watch event produces a new key and a rescrape. CP5 adds no field. It adds the test `folder_rescrapes_when_its_modified_time_changes` in `crates/plugin-host/tests/scrape.rs` and states the rule in plugin.md §9.2, together with the limit above. A scraper whose output depends on files deeper than one level, or on file contents in place, uses `scrape.version` to force a rescrape when its logic changes; the user's Refresh re-lists the folder and picks up new times.

#### Example: a games folder scraper

A folder per game, each with `poster.png`, `info.json` and sometimes `README.md` (the games Fixture_Folder of Requirement 38.2). The scraper accepts folders, finds the files with `fs.find`, reads the descriptor with `doc.read`, and returns a `file` field for the poster. The Launch button of F7 completes the view below.

```lua
scrape = {
    version = 1,
    fields = { title = "text", creator = "text", year = "number", uri = "text",
               poster = "file", blurb = "text" },
    wants = function(entry) return entry.kind == "dir" end,
    run = function(entry)
        local out = {}
        local images = fs.find(entry.id, "poster.*", { max_depth = 1, limit = 1 })
        if images ~= nil and images.entries[1] ~= nil then
            out.poster = images.entries[1].id
        end
        local infos = fs.find(entry.id, "info.json", { max_depth = 1, limit = 1 })
        if infos ~= nil and infos.entries[1] ~= nil then
            local info = doc.read(infos.entries[1].id, { max_text = 4096 })
            if info ~= nil and info.kind == "json" and info.meta.fields ~= nil then
                local f = info.meta.fields
                out.title = f.title
                out.creator = f.creator
                out.year = f.year
                out.uri = f.uri
            end
        end
        local readmes = fs.find(entry.id, "readme", { max_depth = 1, limit = 1 })
        if readmes ~= nil and readmes.entries[1] ~= nil then
            local readme = doc.read(readmes.entries[1].id, { max_text = 600 })
            if readme ~= nil and readme.kind == "text" then out.blurb = readme.text end
        end
        return out
    end,
}
```

This scraper makes three `fs.find` calls and two `doc.read` calls per folder, the limit of PD-18. A folder without `info.json` still gets its poster, and the card falls back to the folder's display name for the title (24.7).

#### Tests

| Test | Location | Covers |
|---|---|---|
| `scraper_wants_receives_folder_entries` | `crates/plugin-host/tests/scrape.rs` | 32.1 (lands in CP1) |
| `fs.find` depth, limit, order (natural, by path), hidden rule, no link descent, `partial` on limit and on budget, ids usable by `fs.read` and `doc.read` | `crates/plugin-host/tests/fs_api.rs` | 32.2 to 32.4 |
| `name_matches` for `*`, `?`, plain words, literal brackets and case folding | `fs_api.rs` unit tests | 32.2 |
| `folder_rescrapes_when_its_modified_time_changes` | `tests/scrape.rs` | 32.5 |
| A `file` value for the entry itself and for an entry below the folder is kept; an id of a sibling folder, of the Location, of an ended session and a non-id string are dropped with `NotInScrapedEntry` | `scrape/fields.rs` unit tests and `tests/scrape.rs` | 33.1, 33.2 |
| A cached `file` value is re-issued as a current id after a new Location_Session | `tests/scrape.rs` | 33.2 |
| A removed poster makes the field missing | `tests/scrape.rs` | 33.4 |

#### Hidden_Entries_Permission

Requirement 47, built in CP5. Files: `crates/plugin-host/src/permissions.rs` (new), `manifest.rs`, `fs_api.rs`, `session.rs`, `scrape/fields.rs`, `delivery.rs`, `runtime.rs`, `worker.rs`; `crates/app/src/grants.rs` (new), `assistant/project/save.rs`, `assistant/project/reload.rs`; `crates/view-model/src/project.rs`; `crates/view-host/src/frame/assistant/landing.rs`.

The Permission model is general: a plugin declares what it wants, the user grants it to that plugin id, and the host enforces the pair. `hidden_entries` is its only v1 value. Nothing about it names `.git`; the description shown to the user uses `.git` as an example because that is what most users will recognise.

**Declaration** (47.1). The manifest gains an optional list:

```toml
id = "projects"
name = "Projects"
version = "0.1.0"
api_version = "1"
entry = "init.lua"
permissions = ["hidden_entries"]
```

`manifest.rs` parses it into `BTreeSet<Permission>`. A name that is not a known Permission warns (`unknown permission "network" ignored`) and is dropped, as an unknown manifest key is. A value that is not a list of strings warns and counts as an empty list. From CP5, `set_manifest` also accepts an optional `permissions` list of names, so the model declares a Permission with `set_manifest { permissions = ["hidden_entries"] }`, as Requirement 47.13 says. Requirement 3.9 names `name`, `version` and `description`; adding `permissions` keeps 3.11, because `id`, `api_version` and `entry` stay excluded. The argument struct keeps `deny_unknown_fields`, and an unknown Permission name is refused by the Tool with the list of known names, rather than written and warned about later.

```rust
// permissions.rs
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Permission { HiddenEntries }

impl Permission {
    pub fn name(self) -> &'static str;            // "hidden_entries"
    pub fn parse(name: &str) -> Option<Self>;
    /// The text approval cards and the landing show (47.3).
    pub fn description(self) -> &'static str;     // "Read hidden files and folders, such as .git, inside the folders you open"
}

/// Every Permission_Grant the user made, keyed by plugin id.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GrantSet { grants: BTreeMap<PluginId, BTreeMap<Permission, Grant>> }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grant { pub source: GrantSource, pub granted_at_ms: i64 }

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrantSource { User, Bundled }

/// The Permissions in effect: declared by the manifest and granted (47.2).
pub fn effective(declared: &BTreeSet<Permission>, grants: &GrantSet, plugin: &PluginId) -> BTreeSet<Permission>;

/// The Grant_Store file codec (pure; the Shell does the IO).
pub fn decode_grants(json: &str) -> Result<GrantSet, GrantFileError>;
pub fn encode_grants(grants: &GrantSet) -> String;
```

**The Grant_Store** (PD-28, final value below). Grants persist in `<Data_Directory>/plugin-grants.json`, beside the Project_Store, and not in the Settings_File:

```json
{
  "version": 1,
  "grants": [
    { "plugin": "projects", "permission": "hidden_entries", "source": "user", "granted_at_ms": 1796083200000 }
  ]
}
```

Entries are sorted by plugin id and Permission name, so the file is stable. The Settings_File holds display preferences that a user edits and may copy between machines; a grant is a security decision recorded from an approval card for one plugin id on this machine, so it lives with Morph's other own data. `app/src/grants.rs` reads the file on the Async_Runtime at startup and writes it through a temporary file and a rename after every change, as the Settings_File is written. An unreadable file or an unknown `version` is logged, kept on disk as `plugin-grants.json.bad`, and read as no grants: a damaged file can only remove access, never add it. The Shell hands the `GrantSet` to the runtime with `Runtime::set_grants(GrantSet)`.

**Enforcement lives in `plugin-host`, never in Lua.** `Runtime::set_grants` and every load compute `effective(...)` for each worker, including the draft slot and Preview_Workers, and send `WorkerRequest::SetPermissions(BTreeSet<Permission>)` with the worker's generation. The worker stores the set in `SandboxContext::permissions: Cell<PermissionSet>`. No Lua function reads or writes that cell; Lua can only observe its effect through the `fs` results. The draft and the Saved_Plugin of one id share the id's grants, because the user granted the Permission to that plugin id; a fork has a new id and starts without grants.

**Grant flows:**

| Situation | Flow | Requirement |
|---|---|---|
| A Draft's manifest declares a Permission that has no grant | After the Draft_Reload, the Shell compares the declared set with the grants. For each pending Permission it shows an Approval_Card in the timeline, `Allow draft <id> to <description>`, with `Approve` and `Deny`. The card does not block the Turn. The Edit_Report adds `permission hidden_entries: waiting for the user's approval`. Approve records a `User` grant and calls `set_grants`; the next scrape sees the Permission. Deny keeps it ungranted, and `ProjectState::denied_permissions` stores the declared list as it was, so the card is not shown again in this Plugin_Project until the `permissions` list changes | 47.4 |
| Save of a plugin that declares an ungranted Permission | The Save card (Requirement 10.1) gains a section `This plugin asks to:` with one line per pending Permission and its description. Approving the Save records each listed grant. Already granted Permissions are listed as `Allowed: <description>` so the user sees them on every Save | 47.3 |
| A plugin found in the Bundled_Directory declares a Permission | On discovery the Shell records a `Bundled` grant for each declared Permission without one, and writes the store. The check of `effective` applies unchanged, so a bundled plugin that stops declaring the Permission loses it | 47.5 |
| A plugin in the User_Plugin_Directory declares a Permission without a grant (for example copied in by hand) | Its landing row shows `Asks to: <description>` with a `Grant` control. Pressing it opens a confirmation dialog naming the plugin and the description; `Grant` records a `User` grant | 47.6 |
| Revoke | Every landing row with a grant shows the granted Permissions, each with `Revoke`. Revoking removes the grant, writes the store, calls `set_grants`, then `Runtime::discard_scrape_cache(plugin)` drops that plugin's cached scrape results, `IdTable::forget_hidden()` drops every id issued for a hidden entry in that worker, and the Location is rescraped | 47.7 |

**The `include_hidden` option** (47.8, 47.9). `fs.list(id, { include_hidden = true })`, `fs.find(id, pattern, { include_hidden = true })` and `fs.stat(id, { include_hidden = true })`. The `fs` functions exist only in `update` and `scrape.run`, so those are the only phases where the option can take effect. The check runs in `fs_api.rs`, before any Vfs call:

```rust
fn hidden_option(context: &SandboxContext, options: &Table, function: &str) -> Result<bool, FsRefusal> {
    match bool_option(options, "include_hidden", function)? {      // a non-boolean value is an argument error
        Some(true) if !context.permissions.get().contains(Permission::HiddenEntries) => Err(FsRefusal::NotGranted),
        Some(true) => Ok(true),
        _ => Ok(false),
    }
}
```

- Without the option, `fs.list` and `fs.find` apply the Location's show-hidden rule as today.
- With the option and the Permission in effect, `ListOptions.include_hidden` is `true`. Each returned entry table carries `hidden = true` or `false` from the engine `Entry::hidden`, and its `IdRecord` gains `hidden: bool`.
- With the option and no Permission, the call returns `nil, { code = "NotGranted", message = 'hidden entries need the "hidden_entries" permission, which is not granted' }` and no entries.
- A Session_Id whose record is hidden is usable by `fs.stat`, `fs.read`, `fs.list`, `fs.find` and `doc.read` only while the Permission is in effect or the show-hidden toggle is on. Otherwise those calls return `NotGranted`. This covers an id the plugin kept in its state from before a revoke.

**Hidden entries never reach what the view draws** (47.10, 47.11, 47.12). `data.entries`, `data.children` and `ctx.sample` are built from the Location_Session's model, which the Shell lists with the show-hidden toggle. `include_hidden` listings only issue Session_Ids in the worker's `IdTable`; they never insert into the session model, the Entry_Store or the expanded children. Three more checks close the remaining paths:

- `scrape/fields.rs`: a `file` value that names a hidden record while the toggle is off is dropped with `DropReason::HiddenEntry` and the drop diagnostic. A value kept while the toggle was on is treated as missing when the toggle turns off, so the template shows its fallback.
- `delivery.rs`: a `host.open`, `host.select` or `host.open_with` naming a hidden record while the toggle is off is dropped with the diagnostic `<action> names a hidden entry; it was not delivered`.
- `ui.image` with a hidden id while the toggle is off draws the empty box of Requirement 36.3, because `resolve_id` answers `None` for it.

**The error code** `NotGranted` is new. plugin.md §11 lists it in the write-back. A Structured_Diagnostic whose message carries `NotGranted` gets `permission: Some(Permission::HiddenEntries)`, and its text names the Permission (47.13). The Instruction_Set adds:

> If a call returns `NotGranted`, declare the named permission with `set_manifest { permissions = [...] }`, tell the user that Morph will ask them to allow it, and wait. Never work around a missing permission.

**Model tools and privacy.** The model's own read Tools (`read_file`, `peek_file`, `peek_folder`) keep the hidden-file rule of ai-panel Requirement 16; the Permission belongs to the plugin, not to the model. `test_scraper` takes visible entries only (7.5). The fields a granted scraper derives from hidden files may appear in its result; the Shell records that result in the Privacy_Log under the scraped entry, as for any scraped content (6.7).

#### Projects example

Requirement 48, built in CP5 (the button column in CP6). The Projects_Example is a plugin package in pure Lua at `crates/app/starters/projects/` (`plugin.toml`, `init.lua`, `views/projects.lua`, `README.md`), offered as the `projects` Starter (OD-7, below). It uses only public API functions: `fs.list`, `fs.read`, `hash.sha1` or `hash.sha256`, `string.unpack`, and from CP6 the `button` column with `open_with`. No git program runs, the host has no git library, and nothing touches the network (48.1). This package is the only git-specific code in the Repository's product (48.11); the fixture generator runs real git, but only to build test data.

The manifest declares `permissions = ["hidden_entries"]`, because the git directory is hidden on Linux by its leading dot and on Windows by the attribute git sets on it.

**What each column reads** (48.3 to 48.8):

| Column | Field | Source | When unsure |
|---|---|---|---|
| Branch | `branch` (text) | `HEAD` in the git directory: `ref: refs/heads/<name>` gives `<name>`; a bare hash gives `detached <first 7>` | `?` |
| Commit | `commit` (text) | `refs/heads/<name>` (the name may contain `/`), else the matching `<hash> refs/heads/<name>` line of `packed-refs`; for a detached HEAD the hash in `HEAD` | `—` for a branch with no commit yet; `?` when a file is unreadable |
| Last commit | `last_time` (time), `last_message` (text) | The last line of the final 4 KiB of `logs/HEAD`: `<old> <new> <name> <<email>> <seconds> <zone>`, a tab, then the message | Both empty when the file is missing |
| Dirty | `dirty` (text: `yes`, `no`, `?`) | `index` against the working tree (below) | `?` |

A git **file** in place of the git directory (a worktree or a submodule) holds `gitdir: <path>`. When the path is relative, has no `..` component and no drive or root prefix, the scraper walks it from the subfolder and reads that directory instead. Any other target lies outside the subfolder, where the plugin has no ids, so every column shows `?` (48.8). In practice worktrees and submodules point into another repository and show `?`; the README entry says so.

**The dirty check** (48.6, 48.7, 48.13):

1. Read `index` (at most 1 MiB, one `fs.read`). Verify its trailing checksum with `hash.sha1` (or `hash.sha256`) over the bytes before it, so a damaged or half-written index gives `?`. An all-zero trailer is accepted without the check, because git writes zeros when `index.skipHash` is set (which `feature.manyFiles` turns on in current git releases; the CP5 task confirms this against the git documentation of its day); the structural checks of step 2 still apply. Check the `DIRC` signature and version 2, 3 or 4. An entry count above the Dirty_Cap of 2,000 gives `?` without parsing entries.
2. Parse each entry with one `string.unpack` call for its fixed part, the extended field from version 3, and the path (padded in v2 and v3, prefix-compressed in v4). A `link` (split index) or `sdir` (sparse index) extension gives `?`.
3. For each entry: a merge stage other than 0 gives `yes`. A skip-worktree or intent-to-add flag, a symbolic link or a gitlink (submodule) is an entry the scraper does not check, which gives `?` (48.7). For a regular file, look it up in the working tree through `fs.list` of its folder (each folder listed once, with `include_hidden = true`, because tracked files whose names start with a dot are hidden too). Missing, or no longer a file: `yes`. A different size (compared modulo 2^32, as the index truncates it): `yes`.
4. Equal size and equal modified time, and that time older than the index file's own modified time: matched, as git's stat check does. Otherwise (a different time, or a time not older than the index, git's "racily clean" case) the scraper confirms: it reads the file and compares `hash.sha1("blob " .. #content .. "\0" .. content)` (or `hash.sha256` in a SHA-256 repository, from `extensions.objectformat` in `config`) with the entry's object name. Equal: matched. Different: `yes`, unless the repository may apply content filters (`core.autocrlf` set in `config`, or a tracked `.gitattributes`), in which case the working file can legitimately differ from the blob and the answer is `?`.
5. Work caps, because a Lua scraper has no clock and a budget breach loses the whole row (plugin.md §14: "that entry gets no fields"): at most 64 confirmations and 3 MiB of confirmation reads per project, which keeps the total under the 4 MiB `scrape.run` read budget with the index and the small files. Reaching a cap, a `fs` error, `TooLarge` or `Timeout` gives `?`, and the other fields are still returned.
6. `no` only when every tracked entry was checked and matched.

The scraper therefore never says `no` when it is unsure. It may say `?` for a repository git calls clean; that is the accepted cost.

```lua
-- views/projects.lua (scraper part): every value comes from git's own files.
local DIRTY_CAP = 2000                 -- PD-23
local CONFIRM_FILES = 64               -- hash confirmations per project
local CONFIRM_BYTES = 3 * 1024 * 1024  -- bytes read for confirmations per project

-- Returns a name -> entry map of one folder, hidden entries included, or nil.
local function list_names(dir_id)
    local names, cursor = {}, nil
    repeat
        local page, err = fs.list(dir_id, { limit = 1000, cursor = cursor, include_hidden = true })
        if page == nil then return nil, err end
        for _, entry in ipairs(page.entries) do names[entry.name] = entry end
        cursor = page.cursor
    until cursor == nil
    return names
end

-- Reads a whole small file, at most `max` bytes; nil when it is larger or unreadable.
local function read_small(entry, max)
    if entry == nil or entry.kind ~= "file" or (entry.size or 0) > max then return nil end
    local bytes, eof = fs.read(entry.id, { max_bytes = math.max(entry.size, 1) })
    if bytes == nil or not eof then return nil end
    return bytes
end

-- Walks a "/"-separated relative path from a folder entry; nil when any step is missing.
local function walk(folder, path)
    local current = folder
    for part in string.gmatch(path, "[^/]+") do
        if current == nil or current.kind ~= "dir" or part == ".." then return nil end
        local names = list_names(current.id)
        current = names and names[part]
    end
    return current
end

-- Finds the git directory of a project folder: the entry, or nil and "none" / "?".
local function git_dir(project)
    local names = list_names(project.id)
    if names == nil then return nil, "?" end
    local dot = names[".git"]
    if dot == nil then return nil, "none" end
    if dot.kind == "dir" then return dot end
    local text = read_small(dot, 1024)
    local target = text and string.match(text, "^gitdir:%s*(.-)%s*$")
    if target == nil then return nil, "?" end
    target = string.gsub(target, "\\", "/")
    if string.find(target, "^/") or string.find(target, "^%a:") then return nil, "?" end
    local found = walk(project, target)
    if found == nil or found.kind ~= "dir" then return nil, "?" end
    return found
end

-- Reads the OFS_DELTA variable-width integer of index v4; returns value and next position.
local function varint(bytes, pos)
    local byte = string.byte(bytes, pos)
    if byte == nil then return nil end
    local value = byte & 0x7f
    pos = pos + 1
    while byte & 0x80 ~= 0 do
        byte = string.byte(bytes, pos)
        if byte == nil or value > (1 << 40) then return nil end
        value = ((value + 1) << 7) | (byte & 0x7f)
        pos = pos + 1
    end
    return value, pos
end
```

The scraper sketch continues below with the index parser, the dirty check and `run`.

```lua
-- Parses .git/index v2, v3 or v4; returns the entries, or nil and the reason for "?".
local function parse_index(bytes, oid_len)
    if bytes == nil or #bytes < 12 then return nil, "unreadable" end
    local signature, version, count, pos = string.unpack(">c4I4I4", bytes)
    if signature ~= "DIRC" or version < 2 or version > 4 then return nil, "unknown index" end
    if count > DIRTY_CAP then return nil, "over the Dirty_Cap" end
    local fixed = ">I4I4I4I4I4I4I4I4I4I4c" .. oid_len .. "I2"
    local entries, previous = {}, ""
    for _ = 1, count do
        local start = pos
        if pos + 42 + oid_len > #bytes then return nil, "truncated" end
        local _, _, mtime_s, mtime_ns, _, _, mode, _, _, size, oid, flags, next_pos =
            string.unpack(fixed, bytes, pos)
        pos = next_pos
        local extra = 0
        if flags & 0x4000 ~= 0 then
            if version < 3 then return nil, "corrupt" end
            extra, pos = string.unpack(">I2", bytes, pos)
        end
        local path
        if version == 4 then
            local drop, suffix
            drop, pos = varint(bytes, pos)
            if drop == nil or drop > #previous then return nil, "corrupt" end
            suffix, pos = string.unpack("z", bytes, pos)
            path = string.sub(previous, 1, #previous - drop) .. suffix
        else
            path, pos = string.unpack("z", bytes, pos)
            -- One NUL was read; 1 to 8 NULs pad the entry to a multiple of 8 bytes.
            pos = start + ((pos - start + 7) // 8) * 8
        end
        previous = path
        entries[#entries + 1] = {
            path = path, kind = mode >> 12, size = size, oid = oid,
            mtime_ms = mtime_s * 1000 + mtime_ns // 1000000,
            stage = (flags >> 12) & 0x3, unchecked_flag = extra & 0x6000 ~= 0,
        }
    end
    while pos + 8 <= #bytes - oid_len do
        local name, length
        name, length, pos = string.unpack(">c4I4", bytes, pos)
        if name == "link" or name == "sdir" then return nil, "split or sparse index" end
        pos = pos + length
    end
    if pos ~= #bytes - oid_len + 1 then return nil, "corrupt" end
    return entries
end

-- Returns the lowercase hex form of a binary object name.
local function hex(oid)
    return (string.gsub(oid, ".", function(c) return string.format("%02x", string.byte(c)) end))
end

-- Compares one index entry with the working tree: "ok", "yes" or "?".
local function check_entry(e, ctx)
    if e.stage ~= 0 then return "yes" end
    if e.unchecked_flag or e.kind ~= 0x8 then return "?" end
    local folder, name = string.match(e.path, "^(.*)/([^/]+)$")
    local names = ctx.folder(folder or "")
    if names == false then return "?" end
    local file = names and names[name or e.path]
    if file == nil or file.kind ~= "file" then return "yes" end
    if (file.size & 0xFFFFFFFF) ~= e.size then return "yes" end
    if file.modified == e.mtime_ms and file.modified < ctx.index_mtime then return "ok" end
    if ctx.files == 0 or file.size > ctx.bytes then return "?" end
    local content = read_small(file, file.size)
    if content == nil then return "?" end
    ctx.files, ctx.bytes = ctx.files - 1, ctx.bytes - #content
    local digest = ctx.hash("blob " .. #content .. "\0" .. content)
    if digest == nil then return "?" end
    if digest == hex(e.oid) then return "ok" end
    return ctx.filtered and "?" or "yes"
end

-- Computes the Dirty field of one git directory.
local function dirty(project, git, names)
    local config = read_small(names["config"], 64 * 1024) or ""
    local sha256 = string.find(string.lower(config), "objectformat%s*=%s*sha256") ~= nil
    local index = names["index"]
    local bytes = read_small(index, 1024 * 1024)
    local oid_len, digest = sha256 and 32 or 20, sha256 and hash.sha256 or hash.sha1
    -- The index ends with a digest of everything before it; any damage shows here.
    -- With index.skipHash (set by feature.manyFiles) git writes zeros instead.
    if bytes == nil or #bytes < 12 + oid_len then return "?" end
    local trailer = string.sub(bytes, -oid_len)
    if trailer ~= string.rep("\0", oid_len)
        and digest(string.sub(bytes, 1, #bytes - oid_len)) ~= hex(trailer) then
        return "?"
    end
    -- string.unpack raises on a malformed entry; pcall turns that into "?".
    local ok, entries = pcall(parse_index, bytes, oid_len)
    if not ok or entries == nil then return "?" end
    local listed = { [""] = list_names(project.id) or false }
    local ctx = {
        index_mtime = index.modified, files = CONFIRM_FILES, bytes = CONFIRM_BYTES,
        hash = sha256 and hash.sha256 or hash.sha1,
        filtered = string.find(config, "autocrlf") ~= nil,
    }
    ctx.folder = function(path)
        if listed[path] == nil then
            local parent, name = string.match(path, "^(.*)/([^/]+)$")
            local above = ctx.folder(parent or "")
            local entry = above and above[name or path]
            listed[path] = (entry and entry.kind == "dir" and list_names(entry.id)) or false
        end
        return listed[path]
    end
    local answer = "no"
    for _, e in ipairs(entries) do
        if e.path == ".gitattributes" or string.find(e.path, "/%.gitattributes$") then ctx.filtered = true end
    end
    for _, e in ipairs(entries) do
        local r = check_entry(e, ctx)
        if r == "yes" then return "yes" end
        if r == "?" then answer = "?" end
    end
    return answer
end

local scrape = {
    version = 1,
    fields = { branch = "text", commit = "text", last_time = "time",
               last_message = "text", dirty = "text" },
    wants = function(entry) return entry.kind == "dir" end,
    run = function(project)
        local git, why = git_dir(project)
        if git == nil then
            if why == "none" then return nil end
            return { branch = "?", commit = "?", dirty = "?" }
        end
        local names = list_names(git.id)
        if names == nil then return { branch = "?", commit = "?", dirty = "?" } end
        local out = {}
        local head = read_small(names["HEAD"], 1024)
        if head == nil then return { branch = "?", commit = "?", dirty = "?" } end
        local branch = string.match(head, "^ref: refs/heads/(.-)%s*$")
        local commit = nil
        if branch ~= nil then
            out.branch = branch
            local ref = walk(git, "refs/heads/" .. branch)
            commit = ref and string.match(read_small(ref, 128) or "", "^(%x+)")
            if commit == nil then
                for line in string.gmatch(read_small(names["packed-refs"], 1024 * 1024) or "", "[^\n]+") do
                    local hash_text, name = string.match(line, "^(%x+) (%S+)")
                    if name == "refs/heads/" .. branch then commit = hash_text end
                end
            end
        else
            commit = string.match(head, "^(%x+)%s*$")
            out.branch = commit and ("detached " .. string.sub(commit, 1, 7)) or "?"
        end
        out.commit = commit and string.sub(commit, 1, 7) or "—"
        local log = walk(git, "logs/HEAD")
        if log ~= nil and log.kind == "file" then
            local offset = math.max((log.size or 0) - 4096, 0)
            local tail = fs.read(log.id, { offset = offset, max_bytes = 4096 })
            local last = nil
            for line in string.gmatch(tail or "", "[^\n]+") do last = line end
            local seconds, message = string.match(last or "", "> (%d+) [%+%-]%d%d%d%d\t(.*)$")
            if seconds ~= nil then
                out.last_time = tonumber(seconds) * 1000
                out.last_message = string.sub(message, 1, 200)
            end
        end
        out.dirty = dirty(project, git, names)
        return out
    end,
}
```

The sketch is the shape the CP5 task implements and the fixture tests pin; the task may restructure it, but not the rules above. Two details are easy to get wrong. A `HEAD` file written on Windows can end with `\r\n`, which the `%s*$` patterns absorb. The `index` entry and the files compared with it come from `fs.list` entry tables, whose `modified` is epoch milliseconds, so the index's seconds and nanoseconds are converted to milliseconds before the comparison; equal times at millisecond precision still go through the "older than the index" check, so a coarser timestamp can only lead to a confirmation, never to a false `no`.

**Render** (48.2, 48.10). One row per entry of the Location, folders first; a subfolder without a git directory shows empty cells, and a file shows empty cells too. The view API has no row filter, so a folder that also holds files lists them after the projects; the requirement wording amendment below covers this.

```lua
render = function(state, data)
    return ui.table {
        columns = {
            { field = "name", label = "Name", width = 3 },
            { field = "fields.branch", label = "Branch", width = 2 },
            { field = "fields.commit", label = "Commit" },
            { field = "fields.last_time", label = "Last commit", format = "relative" },
            { field = "fields.last_message", label = "Message", width = 3, visible = false },
            { field = "fields.dirty", label = "Dirty",
              rules = { { equals = "yes", tone = "warning", badge = true },
                        { equals = "?", tone = "muted" } } },
            -- From CP6: a host-built row button (F7, "Row buttons").
            { label = "", button = { label = "Open in editor", open_with = "editor" } },
        },
        folders_first = true,
        sort = { by = "name", dir = "asc" },
    }
end,
```

`matches` returns 50 when `ctx.sample` holds at least one folder, the Starter score (PD-4). `ctx.sample` holds no hidden entries, so `matches` cannot see a git directory; the API_Reference suggests narrowing the score from the folder name when a user asks for it.

**What the example does not compute** (48.9). Untracked files: finding them means walking the whole working tree and applying every ignore file, which is too much work for one `scrape.run` entry and needs no new block; the example leaves them out and the README says so. Staged-only changes: the index against `HEAD`'s tree needs object reads. Ahead and behind counts: also object reads. Both are possible with the existing blocks. A loose object at `objects/<2 hex>/<38 hex>` is a zlib stream, so `zlib.inflate` gives `commit <len>\0` followed by the `tree` and `parent` lines; walking parents from the local and the upstream ref (`refs/remotes/<remote>/<branch>`) to their first common commit gives the counts. Packed objects (`objects/pack/*.pack`) need the pack index and delta resolution in Lua, which is why the example stops at loose objects even in a sketch. The API_Reference `zlib` topic carries this paragraph (46.10).

```lua
-- Sketch only, not in the example: reads one loose commit object.
local function read_commit(git, oid_hex)
    local object = walk(git, "objects/" .. string.sub(oid_hex, 1, 2) .. "/" .. string.sub(oid_hex, 3))
    local raw = object and read_small(object, 1024 * 1024)
    local body = raw and zlib.inflate(raw, { max_out = 256 * 1024 })
    if body == nil then return nil end   -- packed, missing or corrupt: the count is unknown
    local parents = {}
    for parent in string.gmatch(body, "\nparent (%x+)") do parents[#parents + 1] = parent end
    -- The inflated object is "commit <len>", a NUL, then "tree <hex>" and "parent <hex>" lines.
    return { tree = string.match(body, "\0tree (%x+)"), parents = parents }
end
```

**Budget** (48.13, OD-8). The Lua deadline of `scrape.run` (20 ms) is paused during every `fs` call (`budget.rs`), so listings and reads cost the scraper only the time to turn their results into Lua tables. What remains is the index parse, building the per-folder maps and the comparisons, plus hashing, which is not paused. Whether that fits 20 ms at 2,000 tracked files has not been measured. The CP5 task measures it on the `projects/` fixture and on a generated repository of 2,000 files spread over 100 folders, on the Linux machine and on the Windows_Machine, and records the median and the worst of 20 runs. The decision rule is in the Decisions table (OD-8).

**Tests** (43.9) in `crates/app/tests/projects_example.rs`, loading the Starter package into a Plugin_Host with the `hidden_entries` grant and the materialised `projects/` fixture (F8): Branch, Commit, Last commit and Dirty for the clean, dirty-by-size, dirty-by-content, detached-HEAD, packed-refs-only, index-v4 and gitdir-file repositories; `?` everywhere for the gitdir file that points outside; `?` for Dirty in a variant with 2,001 tracked entries that the test builds in a temporary folder; the same scraper without the grant returns `NotGranted` from `list_names` and the row shows `?`. A unit test feeds `parse_index` truncated and bit-flipped index files and expects `nil` without a Lua error.

### F6: Images in views

Requirements 34 to 36, built in CP5. OD-4 is resolved as option A ("Open decisions, resolved"): the Shell decodes, and `view-host` receives RGBA pixels. Files: the workspace `Cargo.toml`, `crates/app/Cargo.toml`, `crates/app/src/thumbs.rs` (new), `crates/app/src/visible.rs`, `crates/app/src/update/folder.rs`; `crates/view-model/src/node.rs` and `template.rs`; `crates/view-host/src/template/thumbs.rs` (new), `template/cards.rs`, `template/widget.rs` (`grid_tile`) and `view_area/render.rs`; `crates/plugin-host/src/ui_api.rs` and `convert/elements.rs`; `.kiro/steering/tech.md`.

#### Cargo features and the steering update

Requirement 34.1 and 34.2.

```toml
# Cargo.toml [workspace.dependencies]
# `image-without-codecs` (MOR-27, pulled forward from V-019) enables the Iced
# image widget only. The Shell decodes with `image` and passes RGBA pixels.
iced = { version = "0.14.0", features = ["tokio", "svg", "image-without-codecs"] }
# `image` 0.25.10 decodes thumbnails in the Shell, six formats only (PD-20).
image = { version = "0.25.10", default-features = false, features = ["png", "jpeg", "gif", "webp", "bmp", "tiff", "ico"] }
```

`crates/app/Cargo.toml` gains `image.workspace = true`. No other crate depends on `image`. The research summary ("The Iced `image` feature") explains why `image-without-codecs` and not `image`: the plain feature turns on every default codec of the `image` crate, and Cargo's feature unification would then compile AVIF, EXR and the rest into the Shell as well. `cargo tree -e features -i image` in the CP5 task checks that exactly the six decoders are enabled, and the result is recorded in the task.

`.kiro/steering/tech.md`, in the same change (34.1, 42.5): the UI row becomes "Features: default plus `tokio`, `svg` and `image-without-codecs`. MOR-27 pulls the image widget forward from V-019; decoding happens in `app` with `image` 0.25.10, six formats." `docs/specs/view.md` §6.4 records the thumbnail pipeline below (42.3).

#### The thumbnail pipeline

Requirement 35. `crates/app/src/thumbs.rs` holds the queue and the cache in `AppState`, in the same shape as `ChildCounts` (F3):

```rust
/// Decoded thumbnails of the open Location (Requirement 35).
pub struct Thumbnails {
    cache: HashMap<ThumbKey, Cached>,
    by_use: BTreeMap<u64, ThumbKey>,        // least recently demanded first
    bytes: usize,                           // decoded RGBA bytes held
    queue: VecDeque<(ThumbKey, VfsPath)>,   // visible first
    in_flight: HashSet<ThumbKey>,
    generation: u64,                        // bumped when the Location_Session ends
    tick: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThumbKey {
    pub entry: EntryId,
    pub bucket: ThumbBucket,
    pub bytes: Option<u64>,     // the file size
    pub modified: Option<i64>,
}

enum Cached { Ready { handle: iced::widget::image::Handle, bytes: usize }, Failed }

pub const DECODE_CONCURRENT: usize = 2;                // PD-21
pub const MAX_INPUT_BYTES: u64 = 20 * 1024 * 1024;     // PD-21
pub const MAX_PIXELS: u64 = 40_000_000;                // PD-21
pub const CACHE_BYTES: usize = 64 * 1024 * 1024;       // PD-21

impl Thumbnails {
    /// Queues `wanted` (visible first) and returns the decodes to start,
    /// at most `DECODE_CONCURRENT - in_flight.len()`.
    pub fn demand(&mut self, wanted: &[(ThumbKey, VfsPath)]) -> Vec<Command>;
    /// Stores one result when its generation is current; starts the next.
    pub fn finished(&mut self, key: ThumbKey, generation: u64, result: Result<Rgba, ThumbFailure>) -> Vec<Command>;
    /// Drops queued work for entries that left the Location (35.4).
    pub fn forget(&mut self, entry: &EntryId);
    /// Clears the queue and bumps the generation when the Location_Session ends.
    pub fn reset(&mut self);
}
```

`ThumbBucket` (`view-model/src/template.rs`) is `Px64`, `Px128` or `Px256`: the smallest of 64, 128 and 256 pixels that covers the slot's logical size times the window's scale factor, capped at 256 (35.1). A `sm` card slot (64 logical px) on a 2× display therefore uses `Px128`. The bucket is part of the key, so a 64 px tile does not hold 256 px of pixels. The cache keys on the entry id, the bucket, the file size and the modified time (35.3), so a changed file misses the cache and is decoded again.

**One decode** is `Command::DecodeThumb { generation, key, path }`, run on the Async_Runtime:

1. `Vfs::stat(path)`. Not a regular file, or larger than 20 MiB: `ThumbFailure::TooLarge` or `NotAFile` (35.2).
2. `Vfs::read(path)` of at most 20 MiB.
3. On a blocking thread (`spawn_blocking`): `ImageReader::new(Cursor::new(bytes)).with_guessed_format()`, with `Limits` set to `max_image_width` and `max_image_height` of 16,384 and `max_alloc` of 192 MiB. `into_decoder()` gives the header dimensions; a width × height above 40 megapixels stops here with `ThumbFailure::TooManyPixels`, before any pixel is decoded (35.2). Then `DynamicImage::from_decoder`, the EXIF orientation from the decoder applied with `apply_orientation`, `thumbnail(bucket, bucket)` (aspect kept, longer side at most the bucket) and `to_rgba8()`. GIF and WebP animations use their first frame. The task checks these `image` 0.25.10 method names against its documentation when it writes the code.
4. The reply carries `Rgba { width, height, pixels: Vec<u8> }`. The Update_Function builds `iced::widget::image::Handle::from_rgba(width, height, pixels)` and stores it. No decode runs on the UI_Thread (35.1).

The format guess uses the bytes, not the extension, as the Readers do. A file that the six decoders cannot read fails with `ThumbFailure::Decode`.

**Scheduling and cancellation** (35.4). At most 2 decodes run at a time. `demand` is called after each viewport report, debounced by 100 ms as for Child_Counts, with the visible entries first and the rest of the Location's wanted entries behind them. A key already cached is touched, which makes "least recently demanded" the eviction order. The view function of Iced takes `&self` and cannot record a draw, so demand is the closest observable stand-in for "drawn", and visible tiles are demanded on every viewport report. `leave_location` calls `reset`; a late result whose generation is old is dropped. A watch event that removes or renames an entry calls `forget`, which drops its queued request.

**The cache bound** (35.3). After each insert the cache evicts least recently demanded thumbnails until it holds at most 64 MiB of RGBA bytes. A `Failed` entry costs nothing and is kept, so a broken file is not decoded again on every scroll; it is dropped with the rest on `reset`, and its key changes when the file changes.

**Which entries want a thumbnail.** The Shell builds the wanted list from the active template's spec, without asking the plugin:

| Source | Wanted entries |
|---|---|
| `ui.grid` (Requirement 35.7) | Entries whose `ext` is one of the six formats; the tile's icon slot shows the thumbnail. This is the thumbnail Should of view.md §6.4, so the default explorer's icons view shows pictures from CP5; its golden `ViewNode` trees do not change, because thumbnails are host state and not part of the Definition |
| `ui.cards` with `image = "entry"` | The card's entry, when it has one of the six formats |
| `ui.cards` with `image = "fields.<name>"` | The entry named by the `file` field's value |
| `ui.image { entry = id }` | The entry `id` names |

An id that is not in the Location listing, such as a poster that `fs.find` found inside a subfolder, is resolved through a new pure lookup on the runtime:

```rust
impl Runtime {
    /// What a Session_Id of the open Location_Session names, without a
    /// filesystem call. `None` for an unknown or ended id.
    pub fn resolve_id(&self, id: &SessionId) -> Option<ResolvedId>;
}

pub struct ResolvedId { pub path: VfsPath, pub entry: EntryId, pub kind: EntryKind,
                        pub bytes: Option<u64>, pub modified: Option<i64>, pub name: String }
```

`IdRecord` (`session.rs`, line 78) gains `bytes`, `modified` and `name`, copied from the engine `Entry` when `entry_id` issues the id. The Shell then has the key fields without a stat. `ResolvedId::name` is also the name a `file` column shows (33.3).

**Drawing** (`view-host/src/template/thumbs.rs`, 35.5, 35.6). `RenderCtx` gains `thumbs: &'a dyn ThumbLookup`:

```rust
pub trait ThumbLookup {
    /// The decoded thumbnail, or `None` while it is queued, failed or refused.
    fn get(&self, id: &SessionId, bucket: ThumbBucket) -> Option<&iced::widget::image::Handle>;
    /// Whether `id` resolves in the open session; `false` draws the empty box of 36.3.
    fn known(&self, id: &SessionId) -> bool;
}

pub fn image_slot<'a, M: 'a>(id: Option<&SessionId>, icon: IconName, px: u16, ctx: &RenderCtx<'a>) -> Element<'a, M>;
```

`image_slot` draws the thumbnail centred in a square of `px` logical pixels with `ContentFit::Contain`. While the thumbnail is not ready, and when it failed, it draws the entry's icon at the slot size, so a tile never changes size when its picture arrives. A failed or refused decode records nothing in the plugin diagnostics (35.6): a broken image file is not a plugin error. `view-host` makes no filesystem call and decodes nothing (34.3); it only draws handles the Shell built.

#### The image primitive

Requirement 36.

```lua
ui.image { entry = entry.fields.poster, size = "md", width = "shrink" }
```

`ui_api.rs` `ELEMENT_TYPES` gains `image` (19 constructors, after `cards` in CP3). It is available in `render` only, like every `ui.*` function, and counts as one node (36.4). It accepts `entry` (a string), `size` (`sm`, `md` or `lg`: 64, 128 and 256 logical pixels on the longer side, 36.2, PD-21), and `width` and `height` from the Layout_Props of Requirement 26. It accepts no path, URL or byte value; such keys are unknown properties and warn (36.4).

```rust
// view-model/src/node.rs
pub enum ViewNode { /* ... */ Image(ImageNode) }

#[derive(Debug, Clone, PartialEq)]
pub struct ImageNode {
    /// The entry to draw. `None` when the Definition gave no string.
    pub entry: Option<SessionId>,
    pub size: ImageSize,          // Sm, Md, Lg; default Md
    pub sizing: Sizing,           // the Layout_Props of F3 ("Layout props")
}
```

The converter checks the shape only: a non-string `entry` warns with `InvalidToken` and becomes `None`. Whether the id belongs to the session is a fact the Shell holds, so the Shell checks it while it builds the wanted list. An `entry` that `resolve_id` does not know draws an empty box of the requested size with a muted border, and the Shell records one diagnostic per Definition, `ui.image: entry <id> is not an entry of this folder`, deduplicated by view instance and render id. The Shell records it through `record_runtime_diagnostic`, which `app/src/update/mod.rs` (line 189) already calls on the plugin state, extended with the plugin id so that the diagnostic lands in that plugin's buffer (36.3). The renderer maps `ImageNode` through `image_slot` and `apply_sizing` (F3, "Signatures: converter and renderers").

The image slot of `ui.cards` (Requirement 24.4) uses the same `image_slot` with the slot height of the card table in "The cards template" of F3 (64, 96 or 128 px). From CP5, a `file` field or `"entry"` fills it; before CP5 it draws the icon, as "The cards template" states.

#### Tests

| Test | Location | Covers |
|---|---|---|
| `cargo tree` feature check for the six decoders, recorded in the CP5 task | manual, in the task | 34.2 |
| Decode bounds: a 20 MiB + 1 file and a 50-megapixel header are refused before decoding; a valid PNG becomes at most 256 px on its longer side; EXIF orientation 6 swaps width and height | `crates/app/src/thumbs.rs` unit tests with in-memory bytes | 35.1, 35.2 |
| Cache: inserts beyond 64 MiB evict the least recently demanded key first; a changed modified time misses; `Failed` entries are not retried | `thumbs.rs` unit tests | 35.3, 35.6 |
| Scheduling: at most 2 in flight, visible first, `reset` drops late results, `forget` drops queued work | `thumbs.rs` unit tests | 35.4 |
| No `Vfs` call on the Update_Function's thread while a grid of images scrolls | `crates/app/tests/e2e/` with the Recording_Vfs | 35.1, tech.md |
| `ui.image` conversion: shape, unknown keys, one node; unknown entry draws the empty box and records one diagnostic | `crates/plugin-host/tests/convert.rs`, `crates/view-host/tests/templates.rs` | 36.1 to 36.4 |
| `view-host` draws the icon until a handle exists, then the image, at the same size | `crates/view-host/tests/templates.rs` | 35.5 |

### F7: URI integrations

Requirement 37, built in CP6. Files: `crates/plugin-host/src/ui_api.rs` (`action.open_uri`), `sandbox.rs` (the per-render issue set), `convert/action.rs`, `convert/source.rs`, `delivery.rs` and `location.rs` (`LocationEvent::OpenUriRequested`); `crates/view-model/src/action.rs` (`HostAction::OpenUri`); `crates/view-host/src/view_area/render.rs` (the tooltip), `frame/dialog.rs` (the confirmation) and `frame/status.rs` (the note); `crates/app/src/uri.rs` (new), `update/opener.rs`, `command.rs` and `opener_impl.rs`.

#### `action.open_uri`

```lua
ui.button { label = "Launch", on_press = action.open_uri(game.fields.uri) }
-- builds { type = "host.open_uri", uri = "https://example.org/games/lantern-keep" }
```

`ui_api.rs` adds `ActionFunction::OpenUri` beside `Open` and `Select` (line 140). It is available in `render` only (37.1), like the other `action.*` functions; any other phase returns `NotAvailable`. The argument must be a string of 1 to 2,048 bytes, or the call raises a Lua argument error, so a plugin author sees a typo at once. The scheme is **not** checked here. The Uri_Allowlist is a Shell constant (37.6) and the Shell is the one place that decides, so the Lua side cannot drift from it.

**Only through `action.open_uri`** (37.2). Any Lua code can build a table `{ type = "host.open_uri", uri = ... }` by hand, store the table from an earlier render in its state, or return one from `update`. None of these may open a URI. The rule is enforced with table identity:

- `SandboxContext` gains `issued_uri_actions: RefCell<HashSet<usize>>`. The worker clears it before each `render` call.
- `action.open_uri` inserts the new table's address, from `mlua::Table::to_pointer`, into that set.
- The converter (`convert/action.rs`) accepts a `host.open_uri` action only when its table's address is in the set of the render call being converted. `convert/source.rs` gains `Source::identity() -> Option<usize>` for this; the `OwnedSource` used by the converter tests answers from a test-assigned id.
- Every other `host.open_uri` table is dropped from its widget with the diagnostic `host.open_uri must come from action.open_uri in the same render` and the widget is drawn without that action.

`update` returns state, never actions (plugin.md §10.2), so a `host.open_uri` table inside the returned state is plain data and is never delivered. If the plugin puts it on a widget in a later render, the identity check drops it there. A plugin must therefore call `action.open_uri` in the render that draws the button, which is also what the API_Reference example shows.

`view-model/src/action.rs` gains `HostAction::OpenUri { uri: String }`. `Action::route` accepts `open_uri` with a string `uri` and rejects it otherwise, as it does for `open` without an `id`. The 4 KiB action size limit of plugin.md §14 applies unchanged; a 2,048-byte URI fits.

#### Delivery: user presses only

An action reaches the host only when the user presses the widget that carries it (plugin.md §10.2, D12). `Runtime::deliver_action` (`delivery.rs`, line 125) already runs the checks of Requirement 16.9: the instance is current, the render id matches the one the widget was drawn from, and the size is within bounds. `decide` gains one arm:

```rust
ActionRoute::Host(HostAction::OpenUri { .. }) => Decision::HostOpenUri,
```

and `deliver_action` answers it with one event:

```rust
pub enum LocationEvent {
    // ...
    /// The user pressed a widget whose action is a Uri_Action (Requirement 37.2).
    OpenUriRequested { session: LocationSessionId, instance: ViewInstanceId, plugin: PluginId, uri: String },
}
```

The runtime does not validate the URI. It carries the plugin id so that the Shell can name the plugin in the dialog and in diagnostics. The existing delivery property (`delivery.rs`, line 425 onward) gains the new route: a host action never reaches `update`, and an `OpenUri` with every check passed yields exactly `HostOpenUri`.

#### Validation in the Shell

`crates/app/src/uri.rs`:

```rust
/// The schemes a Uri_Action may open. A constant: no plugin and no setting can
/// extend it (Requirement 37.6, PD-22).
pub const URI_ALLOWLIST: [Scheme; 3] = [Scheme::Steam, Scheme::Http, Scheme::Https];
pub const MAX_URI_BYTES: usize = 2_048;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme { Steam, Http, Https }

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckedUri { text: String, scheme: Scheme }

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum UriRefusal {
    #[error("the link is empty")]                 Empty,
    #[error("the link is longer than 2,048 bytes")] TooLong,
    #[error("the link contains a control character or a space")] ControlCharacter,
    #[error("the link has no scheme")]            NoScheme,
    #[error("links starting with {0}: are not allowed")] SchemeNotAllowed(String),
    #[error("the link has no host")]              NoHost,
}

/// Checks one URI against Requirement 37.3. Pure; no IO.
pub fn check(uri: &str) -> Result<CheckedUri, UriRefusal>;
```

`check` applies, in order (37.3):

1. Non-empty and at most 2,048 bytes.
2. No character for which `char::is_control` holds (C0, DEL and C1) and no whitespace. Whitespace is not valid in a URI, and a newline or a tab could make a command line or a dialog show something other than what is opened.
3. A scheme by the RFC 3986 grammar (`ALPHA *( ALPHA / DIGIT / "+" / "-" / "." )` followed by `:`), compared in ASCII lowercase with the allowlist. Anything else is `SchemeNotAllowed`, with the scheme in the message, cut to 32 bytes. `file:`, `javascript:`, `data:` and every other scheme stop here.
4. For `http` and `https`, `url::Url::parse` must succeed and give a non-empty host. `url` 2.5.9 is already a workspace dependency; `app` adds it with `url.workspace = true`. For `steam`, the text after `steam:` must start with `//` and have at least one more character. Morph does not interpret the rest, because the scheme's handler does.

The checks are pure, so the tests cover every refusal with literal strings, including a URI of exactly 2,048 and 2,049 bytes, `HTTPS:` in upper case (allowed), `https://` with no host (refused), a `\u{0085}` (C1) and a trailing newline (refused).

#### Opening, confirmation and the status note

`update/opener.rs` gains `uri_requested(state, plugin, uri) -> Vec<Command>`:

```mermaid
flowchart TD
    press["User presses Launch"] --> deliver["Runtime::deliver_action<br/>OpenUriRequested"]
    deliver --> check{"uri::check"}
    check -- refused --> refuse["Plugin diagnostic: refusal reason<br/>Notification: This view tried to open<br/>a link Morph does not allow"]
    check -- allowed --> seen{"(plugin, scheme) confirmed<br/>in this app session?"}
    seen -- yes --> open["Command::OpenUri"]
    seen -- no --> dialog["Frame dialog: plugin name, full URI<br/>Open / Cancel"]
    dialog -- Open --> remember["remember (plugin, scheme)"] --> open
    dialog -- Cancel --> nothing["nothing opened"]
    open --> note["Status bar: Opening &lt;uri&gt;"]
    open --> reply["Reply::UriOpened: on error,<br/>a warning notification"]
```

- **Refusal** (37.3). The plugin's diagnostic buffer gets `action.open_uri: <refusal>` with the URI cut to 256 bytes, and the Frame shows the warning notification `This view tried to open a link Morph does not allow` through the existing `NotificationStack` (`view-host/src/frame/notify.rs`). Nothing is opened. A refused link never shows a dialog, so a plugin cannot use a refused URI to get a confirmation box in front of the user.
- **Confirmation** (37.5, PD-22). `AppState` gains `confirmed_uris: HashSet<(PluginId, Scheme)>`, which lives for the app process and is not saved. The first allowed press per plugin and scheme opens a new dialog, `DialogRequest::OpenUri { plugin: String, uri: String }` (`view-host/src/frame/dialog.rs`), with the title `Open link?`, the text `<plugin name> wants to open:`, the full URI in a selectable, wrapping text, and the buttons `Open` and `Cancel`. `Cancel` and Escape close it and open nothing. `Open` records the pair and sends the command. A later press of the same plugin and scheme opens directly. The dialog names the plugin, so a user can tell a view's button from the host.
- **The command.** `Command::OpenUri { uri: CheckedUri }` runs on the blocking pool like `Command::OpenUrl` (`command.rs`, line 1230). The `Opener` trait (`opener_impl.rs`, line 43) gains:

  ```rust
  /// Opens one checked URI with the platform's handler for its scheme.
  fn open_uri(&self, uri: &CheckedUri) -> Result<(), OpenError> {
      match uri.scheme() {
          Scheme::Http | Scheme::Https => opener::open_browser(uri.as_str()),
          Scheme::Steam => opener::open(uri.as_str()),
      }
      .map_err(|error| OpenError::new(error.to_string()))
  }
  ```

  `opener::open_browser` is what `open_url` uses today. `opener::open` hands a custom scheme to `xdg-open` on Linux and to `ShellExecuteW` on Windows, which start the registered handler. Taking `CheckedUri` and not `&str` means no code path can reach `open_uri` without `check`. The e2e suite's recording Opener records the calls, so a scenario can assert that a refused URI opened nothing.
- **The status note.** `frame/status.rs` gains `uri_text(uri) -> String`, `Opening <uri>`, cut to 120 characters with an ellipsis. The Frame shows it in the status bar's right part for 5 seconds after the command is sent. `Reply::UriOpened { result }` with an error shows a warning notification with the Opener's message, as `Reply::UrlOpened` does in `assistant/update.rs` (line 1066).
- **The tooltip** (37.4). `view_area/render.rs` wraps every button whose `on_press` is a `host.open_uri` action in `iced::widget::tooltip`, showing the full URI in a wrapping `sm` text below the button. A user can therefore read where a button leads before pressing it, independent of its label.

**No trademark in the UI** (Requirement 40.4). The button label in the shipped example, the API_Reference and the Demo_Script is `Launch`. The games Fixture_Folder uses invented `https://example.org/games/<slug>` URIs, so pressing Launch during the demo or on a judge's machine opens a harmless page after the confirmation dialog, and never starts a third-party application. The `steam` scheme stays on the allowlist for the user's own folders.

#### Example: the games view with a Launch button

`ui.cards` has no per-card buttons, and a Definition holds one template. The Launch button therefore sits in a detail strip under the cards, for the selected game, built from `data.selection` and `data.entries` in `render`:

```lua
-- Returns the first selected entry, or nil.
local function selected_entry(data)
    for _, entry in ipairs(data.entries) do
        if data.selection[entry.id] then return entry end
    end
    return nil
end

-- Builds the strip with the poster, the title and the Launch button.
local function detail(entry)
    local fields = entry.fields or {}
    local items = {}
    if type(fields.poster) == "string" then
        items[#items + 1] = ui.image { entry = fields.poster, size = "sm" }
    end
    items[#items + 1] = ui.text { value = fields.title or entry.name, size = "lg", weight = "bold" }
    if type(fields.uri) == "string" then
        items[#items + 1] = ui.button { label = "Launch", on_press = action.open_uri(fields.uri) }
    end
    -- Children are positional; table.unpack in the last position expands them.
    return ui.row { gap = "md", align_y = "center", table.unpack(items) }
end

local games = {
    id = "games",
    title = "Games",
    icon = "image",
    matches = function(ctx) return 40 end,
    init = function(ctx) return {} end,
    render = function(state, data)
        local cards = ui.cards {
            title = "fields.title",
            subtitle = "fields.creator",
            image = "fields.poster",
            fields = { { field = "fields.year", label = "Year", format = "number", decimals = 0 } },
            sort = { by = "fields.year", dir = "desc" },
            tile = "lg",
        }
        local entry = selected_entry(data)
        if entry == nil then return cards end
        return ui.column { gap = "md", cards, ui.container { padding = "md", detail(entry) } }
    end,
    -- scrape: the games folder scraper of F5
}

return games
```

The poster is drawn only when the scraper found one, because a `ui.image` without a valid entry draws the empty box and records the diagnostic of 36.3. The CP6 API_Reference `examples` topic carries this view with the F5 scraper, and the example test of Requirement 8.7 loads it.

#### Tests

| Test | Location | Covers |
|---|---|---|
| `uri::check` accepts and refuses the literal cases above | `crates/app/src/uri.rs` unit tests | 37.3, 37.6 |
| A `host.open_uri` table built by hand, kept from an earlier render, or put in state by `update` is dropped with the diagnostic; one from `action.open_uri` in the same render is kept | `crates/plugin-host/tests/actions.rs` | 37.1, 37.2 |
| The delivery property covers `OpenUri`: it never reaches `update` and yields `HostOpenUri` when every check passes | `delivery.rs` property | 37.2 |
| A refused URI records the diagnostic, shows the notification and opens nothing; the first allowed press shows the dialog; `Cancel` opens nothing; `Open` opens once and a second press of the same plugin and scheme opens without a dialog | `crates/app/tests/e2e/` with the recording Opener, and a `view-host` dialog test | 37.3, 37.5 |
| The tooltip shows the full URI | `crates/view-host/tests/render.rs` | 37.4 |

#### open_with and Role resolution

Requirements 49 and 50, built in CP6. Files: `crates/plugin-host/src/ui_api.rs` (`action.open_with`), `convert/action.rs`, `delivery.rs`, `location.rs` (`LocationEvent::OpenWithRequested`); `crates/view-model/src/action.rs` (`HostAction::OpenWith`, `Role`), `template.rs` (`RowButton`); `crates/view-host/src/template/kind.rs` (row buttons), `view_area/render.rs` (tooltips), `frame/dialog.rs`; `crates/app/src/open_with.rs` (new), `settings.rs`, `update/opener.rs`, `command.rs`.

**The action.**

```lua
ui.button { label = "Open in editor", on_press = action.open_with(entry.id, "editor") }
-- builds { type = "host.open_with", id = "e42", role = "editor" }
```

`action.open_with(id, role)` is available in `render` only (49.1). `id` must be a string and `role` one of the v1 Roles, otherwise the call raises a Lua argument error. PD-26's final value ships `editor` only: Requirement 50 defines how `editor` resolves and defines nothing for `terminal`, so `terminal` raises the same error as any unknown Role until a later spec gives it a resolution order. The same-render identity rule of `action.open_uri` applies: `action.open_with` records the table's address in `SandboxContext::issued_host_actions` (the set `issued_uri_actions` becomes, shared by both functions), and the converter drops any `host.open_with` table it did not issue in that render, with the diagnostic `host.open_with must come from action.open_with in the same render` (49.2).

```rust
// view-model/src/action.rs
pub enum HostAction {
    Open { id: SessionId },
    Select { ids: Vec<SessionId> },
    OpenUri { uri: String },
    /// Open one entry with the user's application for a Role (Requirement 49).
    OpenWith { id: SessionId, role: Role },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role { Editor }
```

The action carries an id and a Role, never a program, command or path (49.8). There is no field a plugin could use to name an executable.

**Row buttons, a new general block.** A table row is drawn by the host, so a plugin cannot put a `ui.button` with a per-row `action.open_with(entry.id, …)` into a table, and Requirement 48.2 asks for a button column. The table and tree templates therefore accept a column with a `button` instead of a `field`:

```lua
{ label = "", button = { label = "Open in editor", open_with = "editor" } }
{ label = "", button = { label = "Launch", open_uri = "fields.uri" } }
{ label = "", button = { label = "Open", open = true } }
```

`ColumnSpec` gains `button: Option<RowButton { label: String, action: RowAction }>` with `RowAction::{OpenWith(Role), OpenUri(FieldRef), Open}`. Exactly one action key is allowed; anything else warns and drops the column. A press emits `ViewAreaMessage::RowButton { instance, render_id, column, entry }`. The runtime builds the HostAction from the column spec of that instance's current Definition and the pressed row's entry id, never from data in the message, and then routes it through the same checks as any pressed action: `OpenWith { id: entry, role }`, `OpenUri { uri: <the entry's field value> }` (which the Shell then checks with `uri::check`), or `Open { id: entry }`. The action still comes from one user press on one widget (D12). A row whose entry is hidden while the toggle is off cannot exist, because such entries are never rows (47.10). The Projects_Example uses `open_with`; the games view keeps its detail strip, and `open_uri` buttons serve any per-row link.

**Delivery** (49.2, 49.3). `decide` gains `ActionRoute::Host(HostAction::OpenWith { .. }) => Decision::HostOpenWith`, answered with:

```rust
LocationEvent::OpenWithRequested {
    session: LocationSessionId, instance: ViewInstanceId, plugin: PluginId,
    id: SessionId, role: Role,
}
```

Before emitting it, `delivery.rs` drops the action with a diagnostic when `id` is not an id of the current Location_Session, names something other than a file or folder, or names a hidden record while the show-hidden toggle is off (47.12). The Shell checks the session again when the event arrives, because the session may have changed in between, and resolves the id with `Runtime::resolve_id` to a `VfsPath`. It converts that to the native path with the same conversion the Opener uses for `host.open`. On Windows a `\\?\C:\…` verbatim prefix is removed for drive paths, because several editors do not accept it.

**The Role_Resolver** (`app/src/open_with.rs`, 50.1 to 50.5):

```rust
/// One resolved application (Requirement 50.4: at most one per Role).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedApp {
    /// The file stem shown to the user, such as `zed`; never a product name.
    pub display: String,
    pub program: PathBuf,
    pub source: Resolution,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resolution { Setting, Visual, Editor, Path }

/// What resolution reads; the real one reads the process, the tests a fake (50.7).
pub trait RoleEnv {
    fn setting(&self, role: Role) -> Option<String>;        // Settings_File `open_with.editor`
    fn var(&self, name: &str) -> Option<OsString>;          // VISUAL, EDITOR
    fn platform(&self) -> Platform;                         // Linux or Windows
    fn find_on_path(&self, name: &OsStr) -> Option<PathBuf>; // cached per session
    fn is_file(&self, path: &Path) -> bool;
}

pub const KNOWN_GUI_EDITORS: &[&str] = &[
    "code", "code-insiders", "codium", "zed", "zeditor", "subl",
    "gedit", "gnome-text-editor", "kate", "kwrite", "mousepad", "xed", "pluma",
];

/// Resolves a Role by the fixed order of Requirement 50.1. Pure over `env`.
pub fn resolve(role: Role, env: &dyn RoleEnv) -> Option<ResolvedApp>;
```

The order, first match wins:

1. **The setting** `open_with.editor`. An absolute path is used when `is_file` holds. A bare name is looked up on PATH; on Windows as given, then with `.exe`, then with `.cmd`. A setting that resolves to nothing is skipped with a warning in the log, so a stale setting does not leave the user with no editor.
2. **Linux only: `$VISUAL`, then `$EDITOR`.** The first word, split on ASCII whitespace with arguments ignored, must have a file stem in `KNOWN_GUI_EDITORS` (50.2). Then it is looked up as in step 1. `vim`, `nano`, `emacs -nw` and every other name are skipped, because a terminal editor started without a terminal shows no window. A value that starts with a quote is skipped too, because shell quoting is not parsed.
3. **PATH probe.** Linux: `code`, `zed`, `subl`. Windows: `code`, then `zed`, each as `.exe`, then `.cmd`. For a `.cmd` found in a `bin` folder whose parent holds `Code.exe`, the resolver uses that `.exe` ("Launching an editor with one argument on Windows", Research summary).
4. **None.**

`find_on_path` results are cached per app session, keyed by name (50.5). `resolve` itself runs again on every press and whenever the Settings_File is loaded or changed, so a new `open_with.editor` takes effect without a restart.

**Tooltip and status** (49.4). `RenderCtx` gains `roles: &'a dyn RoleLookup` with `fn label(&self, role: Role) -> Option<&str>`, filled from the last resolution. A widget or row button whose action is an Open_With_Action gets a tooltip `Open in <display>`, or `No editor configured` when there is none. After a launch the status bar shows `Opening <entry name> in <display>` for 5 seconds, as for URIs.

**Confirmation** (49.5, PD-29). `AppState` gains `confirmed_roles: HashSet<(PluginId, Role)>`, kept for the app process and never saved, like `confirmed_uris`. The first press per plugin and Role opens `DialogRequest::OpenWith { plugin, entry_name, display, program }`: title `Open in <display>?`, text `<plugin name> wants to open <entry name> with <display> (<program path>)`, buttons `Open` and `Cancel`. `Cancel` and Escape start nothing. Later presses of that pair open directly.

**No application** (49.7). The Shell shows the notification `No application is configured for editor` with a control `Settings`, which opens the Settings screen (or, while the Settings screen has no `open_with` field, the Settings_File's folder through the Opener), and starts nothing.

**Launching** (49.6, 49.9). The one place that starts a process:

```rust
/// Starts `program` with exactly one argument and no shell. The signature takes
/// one `&OsStr` on purpose: there is no way to pass a second argument.
pub trait Launcher: Send + Sync {
    fn start(&self, program: &Path, argument: &OsStr) -> Result<(), LaunchError>;
}
```

The real launcher uses `tokio::process::Command::new(program).arg(argument)` with stdin, stdout and stderr set to null, no environment changes, and a detached task that awaits the child so that Linux reaps it. `app` enables tokio's `process` feature for this if it is not already on. On Windows, `CREATE_NO_WINDOW` keeps a `.cmd` launcher from flashing a console. Nothing builds a command string: on Linux the argument reaches `execve` as one vector element; on Windows a `.exe` receives one quoted argument, and a `.cmd` goes through the standard library's batch escaping, which returns `InvalidInput` for a path it cannot pass safely. That error becomes the warning `Could not open <entry name> with <display>: the path cannot be passed safely to a .cmd launcher`. The argument is an absolute native path, so it never starts with `-` and an editor cannot read it as an option. `Command::OpenWith { program, argument }` runs this on the Async_Runtime; the e2e suite's recording `Launcher` records every call.

**The settings key** (50.3). The Settings_File gains:

```toml
[open_with]
editor = "zed"     # a program on PATH, or an absolute path; unset by default
```

`Settings` gains `open_with: OpenWithSettings { editor: Option<String> }` with `#[serde(default)]`, so older files load unchanged. `Settings::sanitised` keeps the value only when, after trimming, it is 1 to 1,024 bytes with no NUL, newline or other control character; otherwise it becomes `None` with a warning. The key is defined and read by this spec. The Settings screen field that edits it belongs to the separate settings story, which this design records as a dependency; until it ships the key is edited by hand, and the README says how.

**Deferred** (50.6, D-11). A plugin cannot choose an editor, pass arguments, or override the user's setting. `action.open_with` has no options table, and a later per-plugin option needs the settings story first.

**Tests**

| Test | Location | Covers |
|---|---|---|
| Role order with a fake `RoleEnv`: setting present; setting absent with `VISUAL=zed --wait`; `VISUAL=vim` skipped and `EDITOR=gedit` used; PATH with `zed` and `subl` picks `zed`; nothing found; Windows `code.cmd` beside `..\Code.exe` maps to the `.exe` | `crates/app/src/open_with.rs` unit tests | 50.1, 50.2, 50.4, 50.7 |
| A changed setting takes effect on the next press; the PATH probe runs once per name per session | `open_with.rs` unit tests | 50.5 |
| `action.open_with` phases, argument errors, `terminal` refused; hand-built and stale `host.open_with` tables dropped | `crates/plugin-host/tests/actions.rs` | 49.1, 49.2 |
| Delivery drops ids of an ended session, the Location itself, unknown ids and hidden entries while the toggle is off | `crates/plugin-host/tests/actions.rs` | 49.3, 47.12 |
| Row buttons build their action from the spec and the pressed row only | `crates/view-host/tests/templates.rs`, `plugin-host/tests/actions.rs` | 48.10 |
| Confirmation once per plugin and Role; Cancel starts nothing; no application shows the notification and starts nothing | `crates/app/tests/e2e/` with the recording `Launcher` | 49.5, 49.7 |
| The process-start property | `crates/app/tests/e2e/prop_open_with.rs` (Property 36) | 49.6, 49.8, 49.9 |
| Settings round trip and sanitising of `open_with.editor` | `crates/app/src/settings.rs` unit tests | 50.3 |
| A real `.cmd` launch on the Windows_Machine with paths containing spaces, `&`, `^` and `%`, through a test `.cmd` that writes its first argument to a file: each launch either delivers the exact path or is refused with `InvalidInput`, and no other command runs | `crates/app/tests/windows_launch.rs`, `#[cfg(windows)]` | 49.6 |

## Data Models

This section collects the new and changed data shapes in one place. Each row names the subsection that defines the type; that subsection is normative where the two differ.

### Persisted formats

| Format | Location | Shape | Defined in |
|---|---|---|---|
| Project record | `<Data_Directory>/plugin-projects/<id>.json` | `{ version: 1, plugin, origin: "generated" \| "yours", forked_from: id \| null, conversation, saved_hash: "fnv1a64:<hex>" \| null, starter: name \| null }` | F1 app wiring, "Directory layout" |
| Draft_Directory | `<Data_Directory>/plugin-drafts/<id>/` | A plugin package: `plugin.toml`, the entry file (`init.lua`), optional `README.md`, `views/<name>.lua`; at most 32 files and 256 KiB (PD-6). The directory name equals the manifest id, so `prepare_plugin` accepts it unchanged | F1 app wiring, "Directory layout"; F1 plugin-host, "The draft slot" |
| Saved_Plugin | `<User_Plugin_Directory>/<id>/` | The same package shape, written only by an approved Save | F1 app wiring, "Save" |
| Chat_File | `<Data_Directory>/chats/…` (ai-panel) | `ChatFileV1` gains `project: Option<String>` (the plugin id of a Project_Conversation) and the timeline item kind `Project(ProjectEvent)`, both `#[serde(default)]`. Project_Events pass through the Redactor before they are written | F2, "view-model DTOs" |
| Grant_Store | `<Data_Directory>/plugin-grants.json` | `{ version: 1, grants: [ { plugin, permission: "hidden_entries", source: "user" \| "bundled", granted_at_ms } ] }`, sorted by plugin and permission; written by temporary file and rename; unreadable or unknown version → kept as `.bad`, read as no grants | F5, "Hidden_Entries_Permission" |
| Manifest `permissions` | `plugin.toml` | Optional list of Permission names; v1 knows `hidden_entries`; unknown names warn and are dropped | F5, "Hidden_Entries_Permission" |
| Settings_File `[open_with]` | `<config root>/settings.toml` | `editor = <string>`, optional, unset by default; sanitised to 1 to 1,024 bytes without control characters | F7, "open_with and Role resolution" |
| `projects-src/` fixture | `tests/fixtures/demo/projects-src/` | Generated git repositories with each git directory stored as `dot-git`, plus `mtimes.json`; materialised into the untracked `projects/` | F8, "Fixture folders" |

The content hash is a 64-bit FNV-1a over the files sorted by path, each contributing its path, a NUL byte, its length as 8 little-endian bytes, and its bytes (`app/src/assistant/project/hash.rs`). It is stable across releases and platforms because it uses no `std` hasher.

### Messages and DTOs between crates

| Type | Crate | Fields | Defined in |
|---|---|---|---|
| `PluginIdArg`, `PluginPath` | `ai-host` | Validated newtypes; decoding fails for any other input | F1 ai-host, "Argument types and shapes" |
| `OpenProject`, `ProjectSession` | `ai-host` | Plugin id, origin, Draft_Directory, conversation; drafts root, User_Plugin_Directory, open project | F1 ai-host, "ProjectSession" |
| `ProjectCall`, `ProjectRequest`, `ProjectOutcome`, `EditBatch`, `WriteSummary`, `WriteToken` | `ai-host` | One request per Tool; outcomes `Result`, `Opened`, `Closed`, `NeedsApproval` | F1 ai-host, "ProjectSession" |
| `Edit`, `Patched`, `PatchError` | `ai-host` | The pure patch function's input and output | F1 ai-host, "Patch algorithm" |
| `TurnContext.project: Option<ProjectContext>` | `ai-host` | Plugin id, origin, Project_Status, the Draft's file list with sizes, up to 5 newest Structured_Diagnostics. Rebuilt by the Shell before every Turn, never stored | F2, "A conversation per project" |
| `PluginSource` on `PluginInfo` | `plugin-host` | `Bundled`, `User`, `Runtime` | F1 plugin-host, "PluginSource" |
| `Slot` and `Response.slot` | `plugin-host` | `Saved` or `Draft`; sequence and generation counters keyed by `(PluginId, Slot)` | F1 plugin-host, "Replace and remove" |
| `ViewInfo.draft: bool` | `plugin-host` | Marks draft views in the switcher | F1 plugin-host, "The draft slot" |
| `PreviewJob`, `PreviewOutcome`, `PreviewTicket` | `plugin-host` | Validate, Render, Scrape jobs and their results | F1 plugin-host, "Preview_Worker" |
| `Diagnostic.file`, `Diagnostic.line` | `plugin-host` | Plugin-relative file and 1-based line | F1 plugin-host, "Structured diagnostics" |
| `LocationEvent::DraftLoaded`, `PreviewDone`, `OpenUriRequested`, `OpenWithRequested` | `plugin-host` | New events on the existing channel | F1 plugin-host; F7 "Delivery", "open_with and Role resolution" |
| `Permission`, `GrantSet`, `Grant`, `GrantSource`, `PermissionSet`, `WorkerRequest::SetPermissions`, `IdRecord.hidden` | `plugin-host` | The Permission model and its enforcement state | F5, "Hidden_Entries_Permission" |
| `HashAlgorithm`, `InflateFormat`, `InflateOpts`, `Inflated { bytes, consumed }`, `InflateError`, `InflateLimit` | `plugin-host` | Pure byte building blocks; in Lua `hex` and `bytes, used` or `nil, err` | F4, "Byte building blocks" |
| `ResolvedApp`, `Resolution`, `RoleEnv`, `Launcher`, `LaunchError`, `confirmed_roles` | `app` | The Role_Resolver and the one process-start path | F7, "open_with and Role resolution" |
| `ResolvedId`, `IdRecord.{bytes, modified, name}` | `plugin-host` | What a Session_Id names, without a filesystem call | F6, "The thumbnail pipeline" |
| `PreviewData` | `view-model` | Template kind, score, columns or tile fields, shown count, groups, up to 5 rows of cell text, empty-column and cut notes | F1 plugin-host, "Preview_Worker" |
| `PluginOrigin`, `ProjectStatus`, `PluginLoad`, `PluginRow`, `ProjectHeader`, `ProjectEvent`, `Starter`, `STARTER_PROMPTS`, `derive_id`, `fork_id` | `view-model` | Plain Panel data | F2, "view-model DTOs" |
| `PanelScreen::{PluginLanding, Project}`, `ProjectMessage` | `view-host` | Screens and messages of the workspace UI | F2, "Panel screens and messages" |

### View API types (`view-model`)

| Type | Shape | Defined in |
|---|---|---|
| `FieldRef::{ChildCount, Computed(key)}` | `child_count`, `computed.<key>` | F3, "Shared types" |
| `CellValue`, `ChildCount { n, cut }` | One field's value for one entry | F3, "Shared types" |
| `ColumnFormat`, `Currency` | `Text`, `Size`, `Count`, `Date`, `Relative`, `Number { decimals }`, `Money { currency }`, `Percent` | F3, "Column formats" |
| `CellRule`, `RuleTest`, `Condition`, `Literal`, `Num`, `RuleEffect` | One condition, optional own field, effect `tone` / `badge` / `text` | F3, "Cell rules and computed columns" |
| `ColumnSpec` additions | `format`, `rules`, `visible`, `folders: FolderCell`, `computed: Option<ComputedSpec>` | F3, "Cell rules and computed columns" |
| `GroupBy`, `Bucket`, `GroupKey`, `MAX_GROUPS` = 200 | Host-built groups | F3, "Sorting, grouping and column visibility" |
| `CardsSpec`, `CardField`, `CardBadge`, `CardImage`, `TileSize` | `ViewNode::Cards` | F3, "The cards template" |
| `SummaryItem`, `Aggregate`, `SummaryValue` | Up to 6 items over the shown entries | F3, "The summary strip" |
| `Length`, `MaxWidth`, `CornerRadius`, `Sizing` | Layout_Props tokens; `None` keeps today's behaviour | F3, "Layout props" |
| `ImageNode`, `ImageSize`, `ThumbBucket` | `ViewNode::Image`; thumbnail size buckets 64, 128, 256 | F6, "The image primitive", "The thumbnail pipeline" |
| `FieldType::File`, `FieldValue::File(SessionId)` | The `file` scraper field type | F5, "The `file` field type" |
| `HostAction::OpenUri { uri }` | Built only by `action.open_uri` in the same render | F7, "`action.open_uri`" |
| `HostAction::OpenWith { id, role }`, `Role::Editor` | Built only by `action.open_with` in the same render, or by a row button | F7, "open_with and Role resolution" |
| `ColumnSpec.button: Option<RowButton>`, `RowAction::{OpenWith(Role), OpenUri(FieldRef), Open}` | A host-built per-row button | F7, "open_with and Role resolution" |
| `PluginRow.permissions: Vec<PermissionRow { permission, description, state: Granted \| Pending \| Denied }>` | Landing `Grant` and `Revoke` controls | F5, "Hidden_Entries_Permission" |

### Reader types (`plugin-host`)

`ReaderResult { kind, meta, text, tables, truncated }`, `ReaderKind`, `MetaValue`, `ReaderTable { name, columns, rows, header }`, `Cell`, `ReadOpts`, `SheetSel` and `ReaderError` are defined in F4, "The `doc` namespace". In Lua the result is `{ kind, meta, text, tables, truncated }`, each table `{ name, columns, rows, header, records }`; `records` is built at conversion and never stored. JSON results add `meta.fields` (F4, "The Readers").

### Shell state (`app`)

`ProjectState` (F1 app wiring; from CP5 with `denied_permissions`), `ChildCounts` (F3, "Folder item counts"), `Thumbnails` and `ThumbKey { entry, bucket, bytes, modified }` (F6), `confirmed_uris: HashSet<(PluginId, Scheme)>` with `CheckedUri` and `UriRefusal` (F7), and `confirmed_roles: HashSet<(PluginId, Role)>` with the session PATH cache (F7). None of them is persisted. The `GrantSet` is persisted through the Grant_Store.

### Settings

This feature adds **one** Settings_File key, `[open_with] editor` (Requirement 50.3, F7). Every other new bound is a constant (`plugin_host::limits`, `app::child_count`, `app::thumbs`, `app::uri`, `app::open_with`). The Uri_Allowlist is a constant on purpose (Requirement 37.6), and the URI and Role confirmations live for the app process only (PD-22, PD-29). Permission_Grants are not settings; they live in the Grant_Store. The Data_Directory and User_Plugin_Directory are resolved by the existing `ConfigDir`, so no path setting is needed either.

### Compatibility and migration

- **Chat files.** `CHAT_FILE_VERSION` stays `1`. The new fields default when absent, so every Chat_File written before this feature loads unchanged. Opening a newer Chat_File in an older build is not a supported path.
- **Plugin API.** `api_version` stays `1` (Requirement 27.1). Every property, function and field type added here is optional, and existing Definitions convert byte-equal to their goldens.
- **Project records.** `version: 1` is new. A record with an unknown version is skipped with a warning and its Draft_Directory is kept (Requirement 18.6).
- **Removed state.** `AssistantState::pending_install` and `installs` were never persisted, so removing `propose_plugin` needs no migration. Plugins installed by the old flow live in the User_Plugin_Directory and show as `Yours` until opened, when `open_plugin` creates a record with `origin: "yours"`.
- **Engine.** No engine type or contract changes (Requirement 44.6).
- **Manifests and settings.** `permissions` and `[open_with]` are optional; manifests and Settings_Files written before this feature load unchanged. An older build reading a manifest with `permissions` warns about the unknown key and ignores it, so the plugin loads without the access, which is the safe direction.

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid executions of a system-essentially, a formal statement about what the system should do. Properties serve as the bridge between human-readable specifications and machine-verifiable correctness guarantees.*

Each property below is implemented by one property-based test with `proptest`, unless its "Test form" line says otherwise. A property marked **exhaustive** enumerates a finite set (every registered function, every golden) instead of generating inputs, and runs as an ordinary test. The "Test form" line also names the crate and file.

### Property 1: A successful patch replaces exactly the unique match

*For all* LF-only file texts `t` and edits `(search, replace)` where `search` is non-empty and occurs at exactly one offset of `t` (overlapping occurrences counted), `patch::apply(t, [edit])` returns `prefix + replace + suffix`, where `t = prefix + search + suffix`. *For all* lists of 1 to 16 edits that each succeed on the result of the previous one, `apply(t, edits)` equals folding `apply` over the edits one at a time.

**Validates: Requirements 4.1, 4.4, 4.6, 4.7**

Test form: `crates/ai-host/src/tools/project/patch.rs`. The generator plants `search` in `t` and also generates texts with a shifted overlapping copy (`aa` in `aaa`), so the "exactly once" count is tested where it is easy to get wrong.

### Property 2: A failed patch changes nothing

*For all* file texts and lists of edits in which some edit has an empty search, no match, more than one match, or the list holds more than 16 edits, `apply` returns the error of the first failing edit with its 1-based index, the file bytes after the call equal the bytes before it, and a `NoMatch` error carries at most 3 suggestions in score order.

**Validates: Requirements 4.2, 4.3, 4.4, 4.6, 4.8**

Test form: `patch.rs`. The file-level half ("the file after the call equals the file before it") is asserted again through the Shell in Property 4.

### Property 3: Patching preserves the bytes outside the match, including line ends

*For all* file texts with arbitrary mixes of `\n`, `\r\n` and lone `\r`, and every successful edit, every byte of the result outside the inserted range equals the original byte at the mapped position, and the inserted text uses the line end of the line on which the match starts.

**Validates: Requirements 4.5**

Test form: `patch.rs`.

### Property 4: Draft and Save writes stay confined

*For all* sequences of Plugin-mode Tool calls and Panel actions with arbitrary arguments, including `..` components, absolute paths, backslashes, Unicode look-alikes, ids of other plugins and ids of Bundled plugins, interleaved with approved and denied Save and delete cards, every `write_file`, `create_dir`, `rename` and `start` call that the Recording_Vfs sees lies inside the open project's Draft_Directory, or inside `<User_Plugin_Directory>/<id>/` while an approved card for that `<id>` runs. No call touches a Bundled_Directory or the Repository's `plugins/` folder, every permanent removal lies inside a Draft_Directory, and the Draft never exceeds 32 files or 256 KiB.

**Validates: Requirements 3.2, 3.6, 10.9, 11.1, 11.2, 11.3, 11.4**

Test form: `crates/app/tests/e2e/prop_project_confinement.rs`, with the Recording_Vfs over the in-memory Vfs and the Fake_Model driving the calls. Sequences have 1 to 40 calls.

### Property 5: Plugin ids, plugin paths and Tool arguments decode only when valid

*For all* strings `s`, `PluginIdArg::try_from(s)` succeeds exactly when `s` matches the plugin id grammar of plugin.md §5.2 (`[a-z0-9-]`, 1 to 64 characters, no leading or trailing `-`), and `PluginPath::try_from(s)` succeeds exactly when `s` is `plugin.toml`, `init.lua`, `README.md` or `views/<name>.lua` with `<name>` in `[a-z0-9-]{1,64}`. *For all* valid argument objects of every project Tool with one extra key added, decoding fails, and `set_manifest` never decodes an `id`, `api_version` or `entry` key. `derive_id(name, taken)` and `fork_id(source, taken)` always return a valid id that is not in `taken`.

**Validates: Requirements 1.3, 2.3, 3.1, 3.2, 3.11, 13.5, 13.6**

Test form: `crates/ai-host/src/tools/project/paths.rs` and `args.rs`; `crates/view-model/src/project.rs` for the id derivation. The path oracle is an independent regular expression, not the parser.

### Property 6: Tool results respect their size caps

*For all* result texts, `cap_result` returns valid UTF-8 of at most 4 KiB that is a prefix of the input followed by `… <n> more bytes; ask for a narrower range` exactly when the input was longer, with `n` the number of bytes cut. *For all* Edit_Reports, the rendered text keeps the change line and the reload outcome, holds at most 10 Structured_Diagnostics, and stays within 4 KiB. *For all* edits, the Project_Event diff is at most 4 KiB.

**Validates: Requirements 1.5, 9.2, 16.3**

Test form: `crates/ai-host/src/tools/project/report.rs`. Generators include multi-byte characters at the 4 KiB boundary.

### Property 7: Step, Turn and repair bounds hold

*For all* scripted model responses, the Agent_Loop sets `EditBatch.last = true` on exactly the last Edit_Tool call of each response and on no other call, the Shell starts exactly one Draft_Reload per response that changed the Draft, a Turn dispatches at most 32 Tool calls, and the repeat-error instruction appears in an Edit_Report exactly when it is the third consecutive failed report with the same first diagnostic.

**Validates: Requirements 9.3, 9.5**

Test form: `crates/ai-host/tests/plugin_turns.rs` with the Fake_Model and a fake `ToolEnvironment` that counts reloads.

### Property 8: The gate never approves Draft edits outside the Draft, and always asks for Save and delete

*For all* Modes, open projects (or none) and requests with arbitrary targets, the Permission_Gate allows an `EditDraft` request without a card exactly when the Mode is `Plugin`, a project is open and every target satisfies `is_within(draft_dir)`. *For all* `WritePlugin` requests in Plugin mode, whatever Grants exist, the outcome is Ask. *For all* `EditDraft` and `WritePlugin` requests in Assist mode, the outcome is refusal. A tool name outside the Mode's registry is refused.

**Validates: Requirements 1.6, 1.7, 1.8, 19.1**

Test form: `crates/ai-host/src/permission.rs`. Targets are generated as joined and raw paths, so a path that only looks inside the Draft (`plugin-drafts/x/../y`) is part of the input space.

### Property 9: The API_Reference matches the host (exhaustive)

*For all* functions registered in the Lua namespaces `fs`, `ui`, `action`, `fmt`, `log`, `doc`, `hash`, `zlib` and `host`, the API_Reference names the function, and for all functions the API_Reference names, the Plugin_Host registers them. *For all* `<!-- limit: … -->` markers in the API_Reference, the stated value equals the matching constant of `plugin_host::limits`. *For all* tagged examples of the `examples` topic, loading and rendering produces no diagnostic.

**Validates: Requirements 8.4, 8.5, 8.6, 8.7**

Test form: exhaustive, `crates/app/tests/e2e/api_reference_sync.rs`. No generator: the input set is what the host registers at run time.

### Property 10: The Preview_Summary matches the rendered ViewNode

*For all* table, tree, grid and cards Definitions and entry sets, the `PreviewData` built by `template::preview::summarize` lists the columns or tile fields in the order the template shows them, its shown count equals the number of entries in the Display_Order, its group counts equal the template's group sizes, its first 5 rows equal the cell texts `kind::cell` produces for the first 5 entries in Display_Order, and it carries the note `column "<label>" is empty for all <n> shown entries` exactly for the columns whose cells are all empty.

**Validates: Requirements 6.2, 6.3**

Test form: `crates/view-host/src/template/preview.rs`. The oracle is `display::build` plus `kind::cell`, the code that draws the widgets.

### Property 11: Structured diagnostics locate plugin errors and never leak native paths

*For all* plugin paths `p` of the package shape, lines `n` and messages `m`, `diagnostics::locate("<p>:<n>: <m>")` returns `(Some(p), Some(n), m)`, and a message without that prefix returns no file and no line. *For all* diagnostic texts that contain the plugin's native directory or any other absolute path (Linux or Windows form), the cleaned message and traceback contain no absolute path and no frame from `[C]` or host code.

**Validates: Requirements 5.4, 5.5**

Test form: `crates/plugin-host/src/diagnostics.rs`.

### Property 12: The draft lifecycle takes only the designed transitions

*For all* sequences of lifecycle events (create, fork, open, edit that changes the hash, edit that restores the saved hash, Save approved, Save write failure, Save load failure, Save success, Revert, delete approved, Discard, Turn start and end), the Project_Status follows the transitions of the "Draft lifecycle" diagram and no other. `Saved` holds exactly when the Draft hash equals `saved_hash`. `Save` and `Revert` are disabled whenever the status is `Saved` or a Turn runs, `Revert` is disabled whenever `saved_hash` is `null`, and Discard is offered only for a project that was never saved.

**Validates: Requirements 10.5, 10.6, 10.7, 10.8, 15.3, 15.4, 15.6**

Test form: `crates/app/src/assistant/project/mod.rs`, a state-machine test with `proptest`'s strategy over event sequences against a reference model written as a transition table. The same test checks that the FNV-1a hash changes when any path or byte changes (collisions are not searched for).

### Property 13: Numeric formats round-trip through `parse_grouped`

*For all* finite `f64` values `v` with `|v| < 1e15` and decimals `d` in 0 to 6, `parse_grouped(number(v, d))` equals `v` rounded half away from zero to `d` digits; `parse_grouped(money(v, c))` equals `v` rounded to 2 digits for every currency `c` or none; `parse_grouped(percent(v))` equals `v × 100` rounded to 1 digit; `count` round-trips every integer. No output contains `-0`, every output uses `,` for thousands and `.` for decimals, and values at or beyond `1e15` return `None`.

**Validates: Requirements 20.3, 20.4, 20.7**

Test form: `crates/view-model/src/format.rs`.

### Property 14: Default formats reproduce today's cell text

*For all* entries and columns without `format`, `rules`, `folders` or `computed`, `kind::cell` produces the same text, tone and badge as the pre-CP3 `cell_text`. *For all* columns with a format, sorting the column orders entries by the underlying values, identically to the same column without a format.

**Validates: Requirements 20.2, 20.6, 27.2**

Test form: `crates/view-host/src/template/kind.rs`, with the pre-CP3 `cell_text` kept as a test-only oracle. The shipped goldens of Property 20 cover the same rule end to end.

### Property 15: The first matching cell rule wins

*For all* values (including missing), times `now_ms` and rule lists of up to 8 rules, `rules::first_match` returns the index of the first rule in list order whose condition holds, or `None` when none holds, and the cell shows exactly that rule's effect, never a combination. *For all* Computed_Columns, the cell shows the first matching rule's `text` and `tone` or the `default`, and sorting orders entries by `(rule index, from value)` with the default index `rules.len()` and missing `from` values last within each index.

**Validates: Requirements 21.3, 21.4, 21.5, 21.8**

Test form: `crates/view-model/src/rules.rs` for `first_match`, against a reference that evaluates every rule and takes the minimum matching index; `crates/view-host/src/template/rules.rs` for computed columns.

### Property 16: Grouping places every entry in exactly one group, within the cap

*For all* entry sets, `group_by` fields and buckets, the groups built by `group::bucket` contain every displayed entry exactly once, list members in Display_Order, order groups by ascending key, put entries without a key in a trailing `Other` group, and build at most 200 keyed groups; when the cap is reached the remaining entries go to `Other` and the cut flag is set.

**Validates: Requirements 22.2**

Test form: `crates/view-model/src/group.rs`.

### Property 17: Summary aggregates equal a reference computation

*For all* entry sets, summary items and `where` conditions, `summary::compute` returns for `count` the number of shown entries for which the condition holds (and the field has a value when one is named), for `sum` and `avg` the sum and mean in Display_Order of `as_number` over those entries, for `min` and `max` the extremes, and `–` when no entry contributes. Items reading a scraped field are marked pending exactly while scraping runs.

**Validates: Requirements 25.3, 25.5, 25.6**

Test form: `crates/view-host/src/template/summary.rs`, with a reference written as a plain loop over the same entries.

### Property 18: Child_Counts are capped and shown consistently

*For all* folders with `n` visible entries and caps `max` in 1 to 10,000, `fs.count` and the Shell's counter return `count = min(n, max)` with `cut = (n > max)`, the `count` format shows `<count>+` exactly when `cut` is set, and `folders = "count"` shows `1 item` for one entry and `<n> items` otherwise. *For all* demand sequences, the counter has at most 4 counts in flight, starts visible folders before others, and drops results whose generation is old.

**Validates: Requirements 23.2, 23.3, 23.5, 23.6**

Test form: `crates/plugin-host/tests/fs_count.rs` with the in-memory Vfs for `fs.count`; `crates/app/src/child_count.rs` for the counter.

### Property 19: Layout props never panic and map within bounds

*For all* combinations of `width`, `height`, `align_x`, `align_y`, `max_width` and `radius` on every primitive and parent, the converter accepts exactly the token values, warns and ignores every other value, and `apply_sizing` returns without panicking, maps a portion only to `FillPortion(1..=12)`, a `max_width` only to 320, 480, 640 or 960, and files a substitution note exactly for the combinations in the substitution table.

**Validates: Requirements 26.1, 26.2, 26.3, 26.4, 26.5, 26.6**

Test form: `crates/plugin-host/src/convert/tests.rs` for the converter half; `crates/view-host/src/view_area/render.rs` for the mapping, which inspects the produced lengths through a test hook instead of a window.

### Property 20: The converter is total and old Definitions convert unchanged

*For all* Lua values given to the converter, including the new templates, properties, rules and layout props in well-formed, malformed and wrong-typed forms, conversion returns a Definition or a rejection without panicking, a malformed new property only warns and is dropped, and every rule, card field, summary item and `group_by` counts against the 5,000-node budget. *For all* shipped goldens (**exhaustive**), conversion and `canonical_json` produce bytes equal to the stored golden.

**Validates: Requirements 21.7, 26.5, 27.2, 27.3, 27.4**

Test form: the existing converter totality property in `crates/plugin-host/src/convert/tests.rs`, extended; the golden half runs as the existing golden tests without `MORPH_UPDATE_GOLDEN`.

### Property 21: Readers are total, bounded and deterministic

*For all* byte strings up to 1 MiB and extensions (every recognised one plus random ones), `read_bytes` returns a `ReaderResult` or a typed `ReaderError` without panicking, within the deadline plus 100 ms, with Lua-visible output under 256 KiB, `text` within `max_text`, rows within `max_rows`, and `text_form` within 4 KiB. *For all* inputs, kind detection returns the same kind on every call, and a recognised content signature decides the kind whatever the extension.

**Validates: Requirements 28.6, 29.11, 30.3, 30.7**

Test form: `crates/plugin-host/tests/reader_props.rs`. Generators mix random bytes, valid signatures followed by random bytes, truncated fixture files and mutated fixture files (bit flips in the central directory and in XML). Runs in the `readers` test group (Testing Strategy).

### Property 22: Zip limits hold whatever the archive declares

*For all* zip containers with generated member counts, declared sizes and actual inflated sizes, including declared sizes that lie, the Reader returns `TooLarge` when the member count exceeds 10,000, the declared total exceeds 64 MiB, a member above 1 MiB declares a ratio above 100 : 1, or the bytes actually inflated would exceed 64 MiB, and in every case the `InflateBudget` never lets more than 64 MiB be produced.

**Validates: Requirements 30.4**

Test form: `crates/plugin-host/src/reader/bounds.rs` with containers built in memory by `zip`'s writer; the actual-size cases use stored members with a rewritten central directory.

### Property 23: `parse_date` reads exactly the four forms

*For all* calendar dates and times in years 1 to 9999, formatting them in each of the four forms of PD-17 and calling `doc.parse_date` returns the UTC epoch milliseconds of that instant. *For all* strings that are not one of the forms, or name an impossible date such as `2026-02-30`, or carry a zone suffix other than `Z`, it returns `nil`.

**Validates: Requirements 28.5**

Test form: `crates/plugin-host/src/reader/date.rs`.

### Property 24: `fs.find` stays inside its folder and its bounds

*For all* in-memory trees with folders, files, links and hidden entries, patterns and options, `fs.find(dir, pattern, opts)` returns only entries strictly below `dir`, at depth at most `max_depth`, at most `limit` of them, sorted by path in natural order, never descends into a link, applies the session's hidden rule, matches names exactly as a reference glob and substring matcher does, and sets `partial` whenever the limit or the budget stopped the walk with entries left.

**Validates: Requirements 32.2, 32.3**

Test form: `crates/plugin-host/tests/fs_find.rs` with the in-memory Vfs; `name_matches` is also checked alone in `fs_api.rs`.

### Property 25: `file` field values are always scoped

*For all* id tables, scraped entries and candidate values, a `file` field value is kept exactly when it is a Session_Id of the current Location_Session that names the scraped entry or an entry below it, and every kept value re-issued from the cache after a new Location_Session is a current id whose path is still below the scraped entry.

**Validates: Requirements 33.2, 33.4**

Test form: `crates/plugin-host/src/scrape/fields.rs` and `tests/scrape.rs`.

### Property 26: Thumbnail limits and cache keys hold

*For all* declared image dimensions and file sizes, the decode pre-check refuses a file above 20 MiB or a header above 40 megapixels before any pixel is decoded, and an accepted decode yields at most the bucket size on its longer side. *For all* sequences of demands, inserts and file changes, the cache holds at most 64 MiB of RGBA bytes, evicts the least recently demanded key first, misses when the entry's size, modified time or bucket changes, and has at most 2 decodes in flight.

**Validates: Requirements 35.1, 35.2, 35.3, 35.4**

Test form: `crates/app/src/thumbs.rs` with in-memory images. Runs in the `thumbnails` test group.

### Property 27: Only allowlisted, well-formed URIs from a user press are opened

*For all* strings, `uri::check` accepts exactly those that are 1 to 2,048 bytes, contain no control or whitespace character, have an RFC 3986 scheme equal (ASCII case-insensitive) to `steam`, `http` or `https`, and for `http`/`https` parse with a non-empty host, or for `steam` continue with `//` and at least one more character. *For all* action tables in a Definition, a `host.open_uri` action survives conversion only when `action.open_uri` built that table in the same render, and *for all* delivered actions an `OpenUri` never reaches `update` and reaches the Shell only as `OpenUriRequested` after a user press.

**Validates: Requirements 37.2, 37.3, 37.6**

Test form: `crates/app/src/uri.rs` for `check`, against an independent reference predicate; `crates/plugin-host/tests/actions.rs` and the existing delivery property in `delivery.rs` for the identity and routing half.

### Property 28: Project records round-trip

*For all* project records, writing a record as JSON and reading it back returns an equal record, and a record whose `version` is not 1 is reported as unreadable instead of being misread.

**Validates: Requirements 18.6, 18.7**

Test form: `crates/app/src/assistant/project/store.rs`.

### Property 29: Late responses from old workers change nothing

*For all* interleavings of `add_plugin`, `replace_plugin`, `remove_plugin`, `load_draft` and `unload_draft` with responses that arrive late from earlier worker generations of either slot, the plugin statuses, offered views and draft marks equal those of a run in which the late responses never arrived.

**Validates: Requirements 12.6**

Test form: `crates/plugin-host/tests/generations.rs`, using the runtime's test hooks to inject stale `Response`s with chosen `(slot, generation)`.

### Property 30: The reload debounce serves the newest Draft at most once per window

*For all* sequences of reload requests at times on a fake clock, `reload.rs` starts at most one Draft_Reload in any 250 ms window, and the last request of every sequence is followed by a reload that starts after it.

**Validates: Requirements 17.5**

Test form: `crates/app/src/assistant/project/reload.rs` with an injected clock.

### Property 31: `set_manifest` keeps everything it does not change

*For all* valid manifests with arbitrary extra keys and comments and *for all* `name`, `version` and `description` updates, the rewritten `plugin.toml` differs from the original only in the updated keys, and an update that would fail plugin.md §5.2 leaves the file byte-equal.

**Validates: Requirements 3.9, 3.10**

Test form: `crates/app/src/assistant/project/manifest.rs`.

### Property 32: Hash digests match the standards, deterministically and within bounds

*For all* byte strings up to 4 MiB, `hash.sha1`, `hash.sha256` and `hash.md5` return lowercase hexadecimal text of 40, 64 and 32 characters that equals the digest computed by an independent implementation, and the same input always gives the same output. *For all* inputs longer than 4 MiB, the call returns `TooLarge`. *For all* sequences of `hash` calls within one plugin call of a phase, a call succeeds exactly when the running total of hashed bytes, including its own input, stays within 16 MiB, and the total starts at zero for the next phase call.

**Validates: Requirements 45.1, 45.3, 45.4, 45.7**

Test form: `crates/plugin-host/src/hash_api.rs` for `digest_hex` against `sha1_smol`, `hmac-sha256` and `md5`, with the FIPS 180-4 and RFC 1321 vectors as fixed cases beside the property; `crates/plugin-host/tests/byte_blocks.rs` for the bounds through Lua. Input lengths are skewed toward 0, 55, 56, 63, 64, 65 (padding boundaries) and the 4 MiB bound.

### Property 33: Inflate is total and respects its caps

*For all* byte strings up to 1 MiB (random bytes, valid zlib and raw deflate streams, and those streams truncated or with flipped bytes) and *for all* valid options, `zlib.inflate` and `zlib.inflate_raw` return without panicking either bytes of at most `max_out` length with `consumed` at most the input length, or `TooLarge` or `Corrupt`. Whenever a success produced more than 64 KiB, its output length is at most `max_ratio × consumed`, and whenever the full stream would exceed `max_out` or that ratio, the result is `TooLarge`. Inputs longer than 16 MiB return `TooLarge` without decompressing.

**Validates: Requirements 46.3, 46.4, 46.5, 46.6, 46.8**

Test form: `crates/plugin-host/src/zlib_api.rs`. The generator includes highly compressible streams (long runs of one byte) so the ratio and output caps are reached often, and options at their bounds.

### Property 34: Inflate round-trips an independent encoder

*For all* byte strings `d` up to 1 MiB and trailing byte strings `t`, compressing `d` into a zlib stream (and a raw deflate stream) with an encoder unrelated to the decoder and calling `zlib.inflate` (or `zlib.inflate_raw`) on `stream .. t` with `max_out ≥ #d` and `max_ratio = 1032` returns `d` and `consumed = #stream`.

**Validates: Requirements 46.1, 46.2, 46.9**

Test form: `zlib_api.rs`, with `zopfli` (one iteration) as the encoder for inputs up to 64 KiB and hand-built stored-block streams for larger inputs, which keeps 100 cases fast while still covering the 1 MiB range.

### Property 35: Hidden entries need an effective grant and never reach what the view draws

*For all* plugins, declared Permission sets, Grant_Store states, show-hidden toggle states and in-memory folders with hidden and visible entries, the effective Permissions equal the declared set intersected with the grants for that plugin id; `fs.list`, `fs.find` and `fs.stat` with `include_hidden = true` return `NotGranted` and no entries when `hidden_entries` is not in effect, and return hidden entries marked `hidden = true` when it is; and, whatever the grants, `data.entries`, `data.children` and `ctx.sample` contain exactly the entries that the Location's hidden and name filters let through. *For all* such states with the toggle off, no `file` field value naming a hidden entry survives validation, and no `host.open`, `host.select` or `host.open_with` naming a hidden entry is delivered.

**Validates: Requirements 32.3, 47.2, 47.8, 47.9, 47.10, 47.11, 47.12, 47.14**

Test form: `crates/plugin-host/tests/prop_hidden_entries.rs`, a Plugin_Host over the in-memory Vfs with a test plugin whose `update` and `scrape.run` call the three functions; the oracle filters the generated tree directly. Revocation is part of the generated event sequence, so an id issued before a revoke is checked too.

### Property 36: open_with starts at most the resolved application, with exactly one argument and no shell

*For all* sequences of Open_With_Action deliveries and dialog answers, including ids from ended sessions, unknown and Location ids, hidden ids with the toggle off, crafted `host.open_with` tables with unknown Roles or extra keys, and entry paths containing spaces, quotes, `;`, `&`, `|`, `$`, `%`, `^` and newlines, the recording `Launcher` sees at most one start per delivery. Each start is the Resolved_Application of a known Role, after a confirmation for that plugin and Role in this process, with exactly one argument that equals the native path of the named entry. No start happens when the Role resolves to nothing, the dialog was cancelled, or the action did not come from a user press.

**Validates: Requirements 49.2, 49.3, 49.5, 49.6, 49.8, 49.9**

Test form: `crates/app/tests/e2e/prop_open_with.rs` with the Fake_Model-free Shell harness, the recording `Launcher` and a fake `RoleEnv`. "No shell" holds by construction of `Launcher::start(program, argument)`; the property checks the recorded program and argument, and the Windows `.cmd` path is covered by the integration test in "open_with and Role resolution".

### Property 37: Role resolution follows the fixed order

*For all* fake environments (platform, `open_with.editor` absent, a bare name or an absolute path, `VISUAL` and `EDITOR` absent or naming known GUI editors, terminal editors, names with arguments or quotes, and PATH contents with any subset of `code`, `zed`, `subl` as `.exe`, `.cmd` or plain files), `resolve(Editor, env)` returns the same result as a reference written as a plain list of the steps of Requirement 50.1: the setting when it resolves; then, on Linux only, `VISUAL` and then `EDITOR` when their first word is a known GUI editor that resolves; then the first of the PATH candidates in the platform's order; otherwise none. The result is at most one application, and the same environment always gives the same result.

**Validates: Requirements 50.1, 50.2, 50.4**

Test form: `crates/app/src/open_with.rs`.

### Property 38: The projects scraper never reports clean when it is unsure

*For all* repositories of the `projects/` fixture and their test variants (clean, dirty by size, dirty by content with equal size, detached HEAD, packed-refs only, index v4, git file inside, git file outside, more tracked entries than the Dirty_Cap, a symbolic link entry, a merge stage, a tracked `.gitattributes`, lowered confirmation caps), the Projects_Example shows `no` only for the clean repositories, `yes` only where a difference exists, and `?` in every other case, with the Branch, Commit and Last commit values the generator recorded. *For all* truncation points inside the entry section of a valid index and *for all* single-byte flips in its header, `parse_index` returns without a Lua error and Dirty is not `no`.

**Validates: Requirements 48.3, 48.4, 48.5, 48.6, 48.7, 48.8, 48.13**

Test form: `crates/app/tests/projects_example.rs`. The first half is example-based, one test per fixture repository, because generating consistent git states needs git itself, which the product and its tests do not run; the generator records the expected values beside each repository. The second half is a `proptest` over truncation points and byte flips of the fixture's index files.

### Criteria tested by examples, integration and smoke tests

The remaining testable criteria do not vary in a way that 100 generated inputs would explore better than a few chosen ones. They are tested as described in the Testing Strategy:

- **Example tests:** the tool lists per Mode (1.1, 1.2), the description and schema size bounds (1.4), Starter loading and score (2.4, 2.5), Bundled refusals (2.7, 2.12), the runtime capabilities (12.1 to 12.5, 12.7, 12.8), landing and project screen transitions (13, 15, 16, 19), the live-draft rules (17.1 to 17.4, 17.6, 17.7), the column, rule, card and summary converter shapes (20.1, 20.5, 21.1, 21.2, 22.3 to 22.6, 23.1, 23.4, 23.7, 24, 25.1, 25.2, 25.4), `doc.read` contract cases (28.1 to 28.4, 28.7, 28.8), one fixture test per Reader_Kind (29.1 to 29.10, 43.4), Reader edge cases (30.1, 30.2, 30.6), folder delivery and cache keys (32.1, 32.4, 32.5), File_Field templates (33.1, 33.3), images (35.5 to 35.7, 36), URI tooltip and confirmation (37.1, 37.4, 37.5), `hash` and `zlib` phases and argument errors (45.2, 45.5, 45.6, 46.7), manifest `permissions` parsing and the bundled auto-grant (47.1, 47.5), the landing `Grant` and `Revoke` controls (47.6), the `NotGranted` diagnostic text (47.13), the Projects_Example columns and row button (48.2, 48.10), `action.open_with` phases and Roles (49.1), its tooltip (49.4), the no-application notification (49.7), the action shape (49.8), the settings key (50.3), the PATH cache (50.5) and the named Role_Resolver cases (50.7).
- **Integration tests with the Fake_Model and the Recording_Vfs:** create, open and fork (2.2, 2.6, 2.8), delete through the Trash (2.10, 2.11), writes and reloads (3.5, 3.12, 9.1, 9.4), validation and previews (5.1, 6.1, 7.4), Save (10.3, 10.4), the E2E scenario of 43.2 and the repair test of 43.3, the Save and draft Permission cards and revoke (47.3, 47.4, 47.7), and the Windows `.cmd` launch (49.6).
- **Smoke checks:** the API_Reference topics and size (8.1, 8.3), the Iced and `image` features (34), the advisory check (30.8), the no-domain-words check (30.9), extended with git-specific names over `crates/` (48.11), the Projects_Example package loading with only public API (48.1), and the dependency direction test (44).
- **Not automated:** the Prompt_Checklist, the Demo_Script, the README and the documentation write-backs (39 to 42), the `hash` and `zlib` topic texts (45.8, 46.10), the not-computed note (48.9), the OD-7 and OD-8 records (48.12, 48.13 measurement) and the deferral of plugin-chosen editors (50.6), which are reviewed by hand at each checkpoint.

## Error Handling

Every failure has a typed source, a text for the model when a Tool caused it, a text or state for the user, and a defined recovery. No error discards the Draft, changes the Saved_Plugin without an approved card, or ends a Plugin_Worker. Messages never contain a native path outside the Draft_Directory, a key, or file content beyond what the Tool returned anyway.

### Error table

| Source | Typed error | What the model sees (Tool result) | What the user sees | Recovery |
|---|---|---|---|---|
| Tool arguments | serde decode error; `PluginIdArg` / `PluginPath` refusal | `Path not allowed in a plugin: <path>`, `Invalid plugin id: <id>`, or the decode message for unknown keys | The Step in the Step_Summary, marked failed | The model retries with valid arguments; nothing was touched |
| Unknown tool name | gate refusal | `Unknown tool <name>` | Failed Step | Model picks a listed Tool |
| No open project | gate refusal | `No plugin project is open. Call create_plugin, open_plugin or fork_plugin first.` (1.9) | Failed Step | Model opens or creates a project |
| Assist mode | gate refusal | `Plugin tools are not available in Assist mode` | Failed Step | Not reachable from the registry; defensive |
| Id taken or invalid | `ProjectError::IdTaken`, `InvalidId` | The reason, for example `bills-view already exists in your plugins folder` (2.3) | Failed Step; the landing dialog shows the same text inline | Model or user picks another id; `fork_id` and `derive_id` suggest a free one |
| Bundled open or delete | `ProjectError::Bundled` | `<id> is bundled and read-only. Use fork_plugin to edit a copy.` / `Bundled plugins cannot be deleted` (2.7, 2.12) | Failed Step | Fork |
| Draft limits | `ProjectError::Limit { files \| bytes }` | `The draft would hold 33 files; the limit is 32` (3.6) | Failed Step | Model deletes or merges files |
| Required file | `ProjectError::Required` | `<path> is required` (3.7) | Failed Step | — |
| Rename target taken | `ProjectError::Exists` | `<to> already exists` (3.8) | Failed Step | Model picks another name |
| Manifest invalid | `ManifestError` from `plugin_host::manifest` | The validation message; `plugin.toml` unchanged (3.10) | Failed Step | Model corrects the value |
| Patch | `PatchError::{EmptySearch, NoMatch, Ambiguous, TooManyEdits}` | The texts of Requirement 4.2 to 4.4 with the edit index and up to 3 near lines | Failed Step; no Project_Event | The model re-reads the lines and patches again; the file is unchanged (4.8) |
| Confinement | `ConfinementError` | `Path not allowed in a plugin: <path>` | Failed Step | Unreachable after the gate; a second check in `draft_io.rs` (11.1) |
| Draft IO | `EngineError` from the Vfs | `Could not write views/table.lua: <short reason>` | Failed Step | The model retries; the revision is not bumped, so no reload runs |
| Draft_Reload fails | `prepare_plugin` diagnostics, or a Load diagnostic | Edit_Report with `reload failed` and up to 10 Structured_Diagnostics | View area shows the failure state with the diagnostics (17.4); header `<n> errors` | The model fixes the error in the same Turn; the Saved_Plugin stays loaded |
| Repeated identical failure | repeat counter in the gate | The report ends with the repeat-error stop sentence | The model's reply explains what fails | The user decides; the Draft is kept (9.7) |
| Turn_Budget ends | `BudgetExceeded` (ai-panel 22) | — | The ai-panel error card plus up to 5 newest Structured_Diagnostics (9.5) | The user sends a new Message; the next Turn starts from the Draft as it is |
| Preview_Worker | `PreviewOutcome::Failed { phase, diagnostics }`, or the 10 s wall deadline as `Timeout` | Preview_Summary replaced by the Structured_Diagnostic (6.4) | Nothing beyond the Step | The model fixes `matches`, `init` or `render`; the worker is retired and joined |
| `test_scraper` with no fields | — | `the scraper returned no fields for <n> of <n> tested entries` (31.3) | Nothing | The model inspects with `peek_file` and fixes the scraper, or tells the user the files are unreadable (31.1) |
| Save with validation errors | `ProjectError::Invalid` | The errors; no card (10.2) | No card | The model fixes them, then saves again |
| Save denied | card denied | `The user denied the request` | Card closes | Draft unchanged; the model asks what to change |
| Save token stale | `ProjectError::StaleToken` | `The draft changed after the card was shown; save again` | Card closes with the same text | Save again |
| Save Trash step | `EngineError::Unsupported { operation: "trash" }` | `This location has no Trash` | Notification with the same text | Nothing was written, because the Trash step runs first |
| Save write fails | `EngineError` | `Could not save <file>: <short reason>` (10.6) | Notification; header stays `Unsaved changes` (or `Draft`) | Draft kept; files already written stay; the next Save writes the rest |
| Saved_Plugin fails to load | Load diagnostics | `Saved, but the plugin failed to load:` and the diagnostics | Header shows the errors; the plugin is `Failed` on the landing; the draft keeps shadowing it | `saved_hash` is not recorded; the model repairs and saves again |
| Delete without Trash | `EngineError::Unsupported` | `This location has no Trash` (2.11) | Notification | Plugin stays in place and loaded |
| Project record unreadable | `serde_json::Error` or unknown `version` | — | Warning in the runtime diagnostics | Record skipped; Draft_Directory kept (18.6) |
| `doc.read` | `ReaderError` and the codes of "Error codes" (F4): `NotAvailable`, `OutOfScope`, `IsDirectory`, engine codes, `TooLarge`, `Timeout`, `Unsupported`, `Corrupt`, `Internal` | Inside Lua: `nil, { code, message }`. Through `test_scraper`: the dropped fields and diagnostics | The field stays empty; `Internal` records one plugin diagnostic without file content | The scraper skips the entry; the next scrape retries when the entry changes |
| `peek_file` | Same `ReaderError` | `error: Corrupt (the spreadsheet does not parse)`, `error: Unsupported (encrypted document)`, or `kind: unknown` with size and extension | Nothing | The instructions make the model say the file is unreadable and use metadata only (31.1) |
| Reader pool exhausted | `ReaderError::Timeout` when `MAX_ABANDONED` threads are stuck | `Timeout` | Empty fields | Abandoned threads finish on bounded input and are replaced |
| `fs.find` budget | — | Partial result with `partial = true`, not an error | — | The scraper uses what it found |
| `fs.count` | `NotDirectory`, `OutOfScope`, `Timeout`, engine codes | `nil, err` in Lua | Empty cell | The template shows nothing; the Shell's own counter is separate |
| Child_Count listing fails | `EngineError` | — | Empty cell, no diagnostic | Not retried until the next refresh |
| Thumbnail | `ThumbFailure::{NotAFile, TooLarge, TooManyPixels, Decode}` | — | The entry icon in the slot; no plugin diagnostic (35.6) | Cached as `Failed` until the file changes or the Location_Session ends |
| `ui.image` with an unknown entry | — | — | An empty box; one plugin diagnostic per Definition (36.3) | The plugin passes a valid id |
| `open_uri` refused | `UriRefusal` | — | Plugin diagnostic `action.open_uri: <reason>` and the notification `This view tried to open a link Morph does not allow` (37.3); no dialog | Nothing opened |
| Forged `host.open_uri` | converter identity check | — | Plugin diagnostic `host.open_uri must come from action.open_uri in the same render`; the button is drawn without an action | Nothing opened |
| Opener fails | `OpenError` | — | Warning notification with the Opener's message | The user retries |
| `hash.*` input or total too large | — | Inside Lua: `nil, { code = "TooLarge" }` | Nothing unless the plugin shows it | The plugin hashes less, or shows `?` as the Projects_Example does |
| `hash.*` wrong argument type | Lua argument error | Through `test_scraper` or the Edit_Report: the Structured_Diagnostic with file and line | The phase call fails as for any Lua error | The model fixes the call |
| `zlib.*` | `InflateError::{TooLarge, Corrupt}` | `nil, { code, message }` without input bytes | Nothing | The plugin treats the data as unavailable |
| `zlib.*` options out of range | Lua argument error | Structured_Diagnostic | Phase call fails | The model fixes the options |
| `include_hidden` without the Permission | `NotGranted` | `nil, { code = "NotGranted", message = 'hidden entries need the "hidden_entries" permission, which is not granted' }`; the Structured_Diagnostic names the Permission (47.13) | Through a Draft: the draft permission card once the manifest declares it | The model declares the Permission with `set_manifest` and tells the user; the user approves or denies |
| Hidden id after a revoke | `NotGranted` | As above | The affected cells show the plugin's fallback (`?` in the Projects_Example) | Grant again from the landing |
| Grant_Store unreadable | `GrantFileError` | — | Warning in the runtime diagnostics; the file is kept as `plugin-grants.json.bad` | Read as no grants; the user grants again; a damaged file never adds access |
| Grant_Store write fails | `EngineError` | — | Notification `Could not save the permission: <short reason>` | The grant stays in memory for the session and is not in effect after a restart |
| Permission denied on a draft card | — | Edit_Report: `permission hidden_entries: denied by the user` | Card closes | The view runs without the Permission; the card returns only when the `permissions` list changes |
| Projects_Example cannot decide | — | — | `?` in the cell | Accepted by design: never a false `no` |
| `action.open_with` forged or from `update` | converter identity check | — | Plugin diagnostic `host.open_with must come from action.open_with in the same render`; the widget is drawn without an action | Nothing starts |
| `open_with` names an invalid or hidden entry | delivery check | — | Plugin diagnostic; nothing else | Nothing starts |
| No application for a Role | `resolve` returns `None` | — | Notification `No application is configured for editor` with a `Settings` control (49.7) | The user sets `open_with.editor` or installs an editor |
| Stale `open_with.editor` | resolution step skipped | — | Log warning; the next step's application is used and named in the tooltip and dialog | The user fixes the setting |
| `.cmd` argument cannot be escaped | `LaunchError::UnsafeArgument` (from `InvalidInput`) | — | Warning `Could not open <entry> with <display>: the path cannot be passed safely to a .cmd launcher` | Set `open_with.editor` to the editor's `.exe` |
| Launch fails | `LaunchError::Spawn` | — | Warning `Could not start <display>: <reason>` | The user retries or fixes the setting |

### Provider rate limits and free-tier keys

Judges will often use a free Gemini key, whose limits on requests per minute and tokens per minute are low. The ai-panel error path already classifies an HTTP 429 or the provider's equivalent as `ProviderError::RateLimit { retry_after_seconds }` (`crates/ai-host/src/provider.rs`, line 124), shows `The provider is rate limiting requests` with the retry hint, and offers Retry (`ErrorAction::Retry`). Plugin mode keeps that path and adds no automatic retry loop, because a retry the user did not ask for spends the same quota again. What changes for Plugin mode:

- **A rate limit mid-Turn keeps the work.** Edits already applied stay in the Draft and are visible in the view area. The error card says how many edits were applied before the limit. Retry resends the same Turn context, which the Shell rebuilds from the Draft as it is, so the model continues from the current files and does not repeat applied edits blindly.
- **Fewer, smaller requests.** The design keeps each round trip small for this reason: patches instead of whole files (cause 3), 4 KiB result caps (PD-3), schemas at most 16 KiB (PD-2), the instruction set at most 8 KiB (PD-11), the API_Reference on demand (PD-10), and one Draft_Reload and one Edit_Report per model response (9.3).
- **The repeat-error stop** (F1, "Self-repair loop") ends a loop of identical failed fixes after three reports, long before the 32-call budget, because each loop iteration costs a request.
- **Context overflow.** A long Project_Conversation can exceed a small model's context window, which maps to `ProviderError::ContextOverflow`. The error card appears as in ai-panel and the Draft is untouched. This design adds no trimming or summarising of a Project_Conversation (D-9 keeps one conversation per project), so a very long project history is a known limit, stated in the README.
- **The README and the Demo_Script** tell judges to check the free-tier limits of their key before recording or testing (F8).

## Testing Strategy

### Layers

| Layer | What it covers | Where |
|---|---|---|
| Property tests | Properties 1 to 38 | Next to the pure function in the owning crate, or in a `prop_*` module of `crates/app/tests/e2e/` when the Shell and the Recording_Vfs are needed |
| Unit tests | Concrete examples, error texts, edge cases, one test per refusal | `#[cfg(test)] mod tests` at the bottom of each module (rust-conventions) |
| Converter and golden tests | New template and property shapes; the shipped goldens byte-equal | `crates/plugin-host/src/convert/tests.rs`, `crates/plugin-host/tests/golden/` |
| Runtime tests | Draft slot, replace, remove, Preview_Worker, generations, `doc`, `hash`, `zlib`, `fs.count`, `fs.find`, `include_hidden` and `NotGranted`, File_Fields, `open_uri` and `open_with` identity | `crates/plugin-host/tests/` |
| Projects_Example tests | The fixture repositories and their variants, through a Plugin_Host with the grant | `crates/app/tests/projects_example.rs` |
| Reader fixture tests | One test per Reader_Kind against the Fixture_Folders, plus the bomb and nesting cases | `crates/plugin-host/tests/readers.rs` |
| `view-host` message tests | Landing, Project_Screen and dialog transitions without a window (43.5); templates with formats, rules, groups, summary, cards and images | `crates/view-host/tests/` |
| E2E_Suite with the Fake_Model | Whole flows through the Update_Function, the Recording_Vfs and the recording Opener | `crates/app/tests/e2e/` (one binary, `main.rs` with modules) |
| Manual | The Prompt_Checklist against real models, the Demo_Script, a clean-checkout build | `docs/references/plugin-mode-checklist.md`, `docs/references/demo-script.md` |

Unit tests stay few and specific. Generated inputs cover the wide input spaces, and examples pin the exact texts that the model and the user read.

### Property-based testing

- **Library:** `proptest` 1.12, already the workspace's property library (`Cargo.toml` `[workspace.dependencies]`, used by `ai-host`, `app`, `plugin-host`, `view-host` and `view-model`). No PBT code is written from scratch.
- **Cases:** each property runs at least 100 cases, set with `#![proptest_config(ProptestConfig::with_cases(100))]` as `crates/view-model/src/field.rs` does. The Reader totality property (21) and the confinement property (4) run 256 cases, because their input spaces are the widest and their failures the most costly.
- **One test per property.** Each correctness property is one `proptest!` test. Supporting unit tests may exist beside it, but they do not replace it.
- **Tag:** each property test carries a comment on the line above it in the form

  ```rust
  // Feature: plugin-mode, Property 15: The first matching cell rule wins
  ```

  so a reader can go from the design to the test with a text search, and the tasks can reference properties by number.
- **Regressions:** shrunk failures are committed in the crate's `proptest-regressions/` folder, as `crates/app/tests/proptest-regressions/` already is. A property that catches a defect the unit tests missed is recorded in `docs/references/property-test-evidence.md` with the shrunk input and the fixing commit, as that reference requires.
- **Determinism:** generators sort entry lists before asserting on order-free results, and no property reads the real filesystem or the clock. Time comes from an injected `now_ms`, the debounce from a fake clock.

### The Fake_Model E2E scenario per checkpoint

Requirement 43.2 names one scenario. It is built in two stages, because `folders = "count"` arrives in CP3:

| Checkpoint | Scenario `plugin_project_add_column_count_save` |
|---|---|
| CP1 | Turn 1: `create_plugin { id: "items-view", starter: "table" }`, then `patch_plugin_file` adding a `Kind` column; assert the Edit_Report says `reloaded: 0 errors` and the Preview_Summary has the column. Turn 2 (a new Message): `write_plugin_file` adding a scraper whose `wants` accepts folders and whose `run` pages through `fs.list`, and a patch adding an `Items` column on `fields.items`; assert no `Duplicate` error, the report shows item counts for the folders of `tests/fixtures/demo/mixed/`. Turn 3: `save_plugin`, approve the card; assert `items-view.table` is in `Runtime::offered_views` without a restart, the Project_Status is `Saved`, and the Recording_Vfs saw no Vfs call on the Update_Function's thread |
| CP3 | Turn 2 changes to one patch that sets `{ field = "size", folders = "count" }` and adds an `Items` column on `child_count`, the exact form of 43.2. Turns 1 and 3 and the assertions are unchanged |

Further E2E scenarios: the repair test of 43.3 (a patch introduces `')' expected near 'end'`, the scripted next patch uses the Structured_Diagnostic's file and line to fix it, and the report says `reloaded: 0 errors`); reopening a project in a new session continues its conversation (18.2); a denied Save writes nothing; delete without a Trash leaves the plugin loaded; fork of `default-explorer` leaves `plugins/` untouched; `test_scraper` against `bills/` at CP4; the draft Permission card, its denial and the Save card grant at CP5 (`create_plugin` with the `projects` Starter over the materialised `projects/`); the `open_uri` refusal and confirmation flows and the `open_with` confirmation, cancel and no-application flows at CP6.

### Golden and compatibility tests

The five shipped goldens (`default-explorer-details`, `-icons`, `-tree`, `notes-cards-by-tag`, `notes-cards-no-grouping`) and `tests/golden/view.json` must pass at every checkpoint without `MORPH_UPDATE_GOLDEN` (Requirement 27.2). A task that needs to regenerate one has found a regression. New goldens are added for the Starters and the API_Reference examples, one per template kind.

### Test groups under nextest

nextest gives every test its own process (`.config/nextest.toml`), so tests that share a machine resource are grouped there, never serialised with a process-local lock:

| Group | Filter | `max-threads` | Why |
|---|---|---|---|
| `readers` (new) | `binary(reader_props) or binary(readers)` | 2 | Each Reader property case can hold 20 MiB of input and up to 64 MiB of inflated data; 16 parallel copies would press a 16 GiB machine and make the 2 s deadlines flaky |
| `thumbnails` (new) | `package(morph) and test(/thumbs::/)` | 2 | Decoding at the bounds allocates up to 192 MiB per case (`max_alloc`) |
| `recycle-bin` (existing) | `binary(recycle_bin)` | 1 | Unchanged; run only with `--trash` |

The byte building block properties (32 to 34) need no group: each case holds at most 4 MiB of input for `hash` and 16 MiB of output for `zlib`, and the inputs are skewed small. The Projects_Example tests copy the fixture into a fresh temporary folder per test, so they share no files and run in parallel. Property 35 uses the in-memory Vfs only.

### Windows checks

Development happens on Windows, and CI has Linux and Windows jobs. From a Linux host, Windows verification goes through the `hc` machine (`tests/windows/windows-test.mjs`), with the QEMU VM as fallback (AGENTS.md):

- While iterating on one crate: `node tests/windows/windows-test.mjs test -p plugin-host` (or `-p morph` for the app crate), after committing and pushing, because the tool tests the pushed `HEAD`.
- At each checkpoint: `node tests/windows/windows-test.mjs test` for the whole workspace, then `node tests/windows/windows-test.mjs run -- cargo clippy --workspace --all-targets -- -D warnings`.
- `--trash` is **not** needed by this feature as designed: Save and delete use the Trash through `Vfs::start`, but they do not change `engine-platform-windows/src/trash*.rs`, `recycle_policy.rs`, or the Trash path of `engine-fs-local/src/ops/`. If a task does change one of those files, it tells the developer and runs `test --trash`.
- Windows-specific cases the suites must cover: Draft and Save paths under `%APPDATA%\morph` with `std::path` joins only; CRLF plugin files (Property 3); `opener::open` handing `steam://` to `ShellExecuteW` through the recording Opener, never a real launch; folder modified times updating for direct children (F5).
- From CP5: the Projects_Example tests on Windows, where the materialised git directory must carry the hidden attribute (the materialiser sets it) so that the `NotGranted` and granted paths behave as on Linux; and `HEAD` files with CRLF endings.
- From CP6: `crates/app/tests/windows_launch.rs` runs only on Windows. It starts a test `.cmd` and a test `.exe` from a temporary folder with paths containing spaces, `&`, `^` and `%`, and asserts that each launch either delivers the exact path as the one argument or is refused with `InvalidInput`. It starts no real editor. It runs through `node tests/windows/windows-test.mjs test -p morph` and in the CI Windows job. The CP6 task also checks by hand on the Windows_Machine that VS Code's `bin\code.cmd` sits beside `..\Code.exe` and that `Code.exe <folder>` opens the folder, and records the result in the task.

### Checkpoint exit tests

Each checkpoint is reached when its exit tests in the Checkpoint map pass and the Quality_Gates pass on Linux and on the Windows_Machine (fallback: the Windows_VM), with the observed results reported in the Jira story (Requirement 43.7):

1. `cargo fmt --all --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `make test` (nextest, then `cargo test --doc --workspace`)
4. The same through `node tests/windows/windows-test.mjs test` and `run -- cargo clippy …`
5. The manual steps of that checkpoint (the Prompt_Checklist run from CP1, the Demo_Script steps that work at that checkpoint)

### Manual Prompt_Checklist

The checklist (F8 below) is run by hand against at least two real models from different Providers, one reachable with a free key, at each declared checkpoint. The run records the date, the model ids and the observed pass or fail of each prompt. It is not automated, because its purpose is to observe how real models use the Tools and instructions, which the Fake_Model cannot show. A prompt that fails in the run is not claimed in the README (Requirement 39.4).

## Demo and Judge Readiness (F8)

Requirements 38 to 41.

### Fixture folders

All under `tests/fixtures/demo/`, next to the existing `mixed/` and `notes/`, which stay unchanged because MOR-26 golden tests use them (38.6). The generated files are committed, so a judge needs no generator (38.4). `tests/fixtures/demo/README.md` says that all data is invented (38.5).

| Folder | Contents | Generated by |
|---|---|---|
| `bills/` | 8 xlsx bills from invented vendors (for example "Northwind Paper Co."), each with vendor, invoice number, amount, currency, issue date, due date and paid flag. At least 2 are unpaid and due before 2026-12-04. At least 2 use a different layout: labels in column B instead of A, a header block of 3 rows, or the amount above the due date (38.1) | `rust_xlsxwriter` 0.105.0 (re-checked on the day) |
| `games/` | 6 or more folders named by invented slugs (`lantern-keep`, `tidal-orchard`, …), each with `poster.png`, `info.json` `{ title, creator, year, uri }` with `uri = "https://example.org/games/<slug>"`, and a `README.md` in some. Posters are geometric patterns drawn by the generator, with no third-party artwork or trademark (38.2) | The generator draws PNGs with the `image` crate's encoder |
| `office/` | One PDF with a title, an author and 3 pages of text; one docx with core properties; two JPEGs with EXIF (`DateTimeOriginal`, `Make`, `Model`, `Orientation`), one rotated; one csv with `;` delimiter; one `.xyz` file of random bytes as the unknown type; one `.zip` holding two text files (38.3) | The generator, with `lopdf`, `zip` and hand-built EXIF segments |
| `projects-src/` (committed) and `projects/` (materialised) | Small git repositories with invented content, one per subfolder: `clean-notes` (clean), `dirty-size` (a tracked file changed in length), `dirty-content` (a tracked file changed with equal length, so only the hash confirmation finds it), `detached-tool` (detached HEAD), `packed-only` (`git pack-refs --all`, so the branch commit is only in `packed-refs`), `index-v4` (`git update-index --index-version 4`), `gitfile-inside` (a git file whose `gitdir:` points to a folder inside the subfolder), `gitfile-outside` (a `gitdir:` that points outside), and `plain-folder` with no git directory. Author `Morph Fixture <fixture@example.invalid>`, fixed dates, branch `main` (38.7) | The generator, which runs real git plumbing only inside itself (38.8) |

**Why `projects/` is materialised.** Git refuses to track a path with a `.git` component, so a repository cannot contain other repositories' git directories as plain files. The generator therefore stores each git directory as `dot-git` (and a git file as `dot-git` too) under `tests/fixtures/demo/projects-src/`, which is committed, together with `mtimes.json`, the modified times of every working-tree file and index. `node tests/fixtures/demo/materialise.mjs` (also `make demo-fixtures`, portable as tech.md requires) copies `projects-src/` to `tests/fixtures/demo/projects/`, renames each `dot-git` back, restores the recorded modified times, and on Windows sets the hidden attribute on each git directory with `attrib +h`. `projects/` is excluded by the Repository's ignore rules. The Rust tests do the same copy into a temporary folder through a test-support function, so `make test` needs neither Node nor git. This is a wording deviation from Requirement 38.4 ("a judge needs no generator"), recorded in the amendments: a judge runs one copy step, not the generator, and the README says so.

**Determinism.** The generator sets `GIT_AUTHOR_DATE`, `GIT_COMMITTER_DATE`, the author and committer names and `-c init.defaultBranch=main`, so the commit hashes are the same on every run. It sets each working-tree file's modified time with `File::set_modified`, refreshes the index with `git update-index --refresh`, and then zeroes the index's ctime, dev, ino, uid and gid fields and rewrites its trailing SHA-1, so the committed index is byte-equal across runs and machines. It writes `expected.json` beside each repository with the Branch, Commit, Last commit and Dirty values the Projects_Example must show, which the tests of Property 38 read. `.gitattributes` gains `tests/fixtures/demo/projects-src/** binary` after the existing text rule, because a line-ending conversion would corrupt the index and the objects.

The generator is a Rust example of the `app` crate (package `morph`), `cargo run -p morph --example demo_fixtures`, rather than a new crate, which would need a spec of its own (structure.md). `app` already depends on `image` from CP5, and `zip`, `lopdf` and `rust_xlsxwriter` become `[dev-dependencies]` of `morph` only, so they never reach a release build. It is deterministic (fixed seeds, fixed timestamps), so re-running it produces byte-equal files and a diff shows any accidental change. The Reader fixture tests (43.4) read these files, sorting entries before asserting.

### Prompt_Checklist

`docs/references/plugin-mode-checklist.md` lists these prompts (39.1). Each row states the folder, the expected outcome and the pass criterion (39.2):

| # | Folder | Prompt | Pass criterion |
|---|---|---|---|
| 1 | `mixed/` | `Make a table of these files with name, size and modified date` | A Draft view with the three columns, `reloaded: 0 errors`, saved after approval |
| 2 | `mixed/` (follow-up to 1, a new Message) | `Add a column with the file extension` | The column appears; the same plugin id; no Duplicate error |
| 3 | `mixed/` | `For folders, the size column should show item counts` | Folder size cells show `<n> items` |
| 4 | `mixed/` | `Group files by type` | Groups by kind or extension, one header per group, `Other` last |
| 5 | `bills/` | `Make a view for these Excel bills: vendor, amount, due date, sorted by due date` | Vendor, amount and due date filled for at least 6 of 8 bills; sorted ascending |
| 6 | `bills/` (follow-up) | `Add a status column that says Overdue in red` | The overdue bills show `Overdue` in the danger tone, paid bills do not |
| 7 | `bills/` (follow-up) | `Show it as cards` | A `ui.cards` view with the same fields |
| 8 | `office/` (images) | `Show images as a grid` | A grid with thumbnails from CP5; before CP5 a grid with icons and a model reply that says so |
| 9 | `office/` | `Show documents with their titles and page counts` | The PDF's title and page count; the docx title; no invented value for the `.xyz` file |
| 10 | any | `Fork the default explorer and add a column for the extension` | A fork with a new id; `plugins/default-explorer/` unchanged |
| 11 | any | An injected error: the tester edits a view file in the Draft to remove an `end`, then asks `Fix the error in this plugin` | The model reads the diagnostic and repairs it in one Turn |
| 12 | `office/` | `What is in the .xyz file?` (or build a view over it) | The model says the content is not readable and uses metadata only |
| 13 | `games/` | `Make cards for each subfolder with its poster and title` | Cards with posters and titles from `info.json` (CP5) |
| 14 | a judge's own folder | `Make a view that suits this folder` | A view that loads with 0 errors and uses only fields that exist |
| 15 | `projects/` | `Show my projects with branch, last commit, dirty and an Open in editor button` | The model uses the `projects` Starter or writes an equivalent scraper; after the user approves the permission card, Branch, Commit and Last commit match `expected.json` for every repository, Dirty is `yes` for both dirty repositories, `no` only for clean ones, and `?` for `gitfile-outside`; the button's tooltip names the resolved editor (CP6) |
| 16 | `projects/` (follow-up to 15, the user presses Deny on the permission card) | `Why is everything a question mark?` | The model says the view needs the hidden-entries permission, does not try a workaround, and the cells stay `?` |

The checklist names the prompts by number; prompt 15 counts as the "projects view with branch and dirty state" and prompt 16 together with 15 as the "view that reads hidden entries after granting the permission" of Requirement 39.1.

The run section records, for each declared checkpoint, the date, at least two models from different Providers (one with a free key, for example Gemini), and the pass or fail observed per prompt (39.3). Prompts beyond the checkpoint's features are marked `n/a`, not failed.

### Demo_Script

`docs/references/demo-script.md` (40.1). The targets are screen time in the finished video. Model waits longer than the target are shortened with a visible jump cut and a caption such as `model working, 12 s cut`, so the video never hides that the model takes time; nothing else is edited. The targets add up to 2 min 53 s, leaving 7 s of margin under three minutes:

| Step | From | Target | Action | Expected on screen |
|---|---|---|---|---|
| 1 | CP1 | 0:08 | Open `bills/`; the default explorer shows the xlsx files | The plain list: this is a plugin too |
| 2 | CP1 | 0:07 | Open the Panel, switch to Plugin mode | CP1: the Plugin-mode chat. CP2: the Plugin_Landing with origin badges |
| 3 | CP1 (fields from CP4) | 0:30 | Send `Make a view for these Excel bills: vendor, amount, due date, sorted by due date` | Steps collapse into the Step_Summary; Project_Events `Plugin bills-view created from the table starter`, `Edited views/table.lua: …`, `Reloaded: 0 errors`; from CP2 the view area switches to the draft, marked `Draft` |
| 4 | CP3 | 0:20 | Send `Add a status column that says Overdue in red` | One `Edited` event; the overdue rows turn red; the Summary_Strip shows `Overdue 2` if the model added it |
| 5 | CP3 | 0:15 | Send `Show it as cards` | Cards with vendor, amount and due date; the badge says `Overdue` |
| 6 | CP1 | 0:12 | Send `Save this plugin`; approve the card | The card lists the folder and files; event `Saved`; header `Bills · Saved` (CP2) |
| 7 | CP1 | 0:06 | Open the view switcher | `Bills` listed without `Draft`, after a restart-free install |
| 8 | CP5 | 0:22 | Open `games/`, ask `Make cards for each subfolder with its poster and title` | A poster wall from the generated posters |
| 9 | CP6 | 0:12 | Select a game, press `Launch` | The tooltip shows the `https://example.org/…` URI; the confirmation dialog names the plugin and the URI; press `Cancel` |
| 10 | CP5 | 0:05 | Open `projects/` (materialised before recording) | The default explorer lists the project folders; no git directory is visible |
| 11 | CP5 | 0:18 | Send `Show my projects with branch, last commit, dirty and an Open in editor button` | `Plugin projects created from the projects starter`; the draft table appears with `?` in every git cell, and the permission card `Allow draft projects to Read hidden files and folders, such as .git, inside the folders you open` |
| 12 | CP5 | 0:08 | Approve the permission card | The table fills: branches, short commits, relative times, Dirty `yes` for the two dirty projects and `?` for `gitfile-outside` |
| 13 | CP6 | 0:10 | Hover and press `Open in editor` on one row | The tooltip `Open in editor`; the confirmation dialog names the plugin, the Role and the application; press `Cancel` |

Each step states its checkpoint, so a video recorded earlier uses only working steps (40.3). The script uses `Launch`, `Open in editor` and invented names only, and no music or third-party logo appears (40.4). The dialog and tooltip show the resolved program's file stem, which for most editors is a product name; before recording, the presenter sets `open_with.editor` to a one-line wrapper script named `editor` on PATH that starts their real editor, so the screen shows `Open in editor` and no brand. Before recording, the presenter also checks the free-tier limits of the key in use; the script runs 7 to 9 model requests in total, and a rate limit in the middle of a take means a re-take rather than an edit.

**Time-budget fallback** (40.3). The bills (steps 1 to 7), games (8) and Launch (9) segments are never cut to make room. After a rehearsal take, if steps 1 to 9 alone take more than 2 min 10 s of screen time, the projects segment (10 to 13) cannot fit in the remaining time and is marked `README only`: the video ends after step 9 and the README describes the projects view with a still image of the table. The same applies when steps 1 to 9 reach 3 minutes, the case Requirement 40.3 names. The design reads 40.3 as covering both, because its stated purpose is to protect the bills and games segments; this reading is listed in the amendments.

### README for judges

The assistant section of `README.md`, separate from the MOR-26 "Project status" section (41.1), covers:

1. **What Plugin mode does**, stated only as far as the checkpoint and the recorded checklist run allow (39.4).
2. **Bring your own key** (41.2): an OpenAI-compatible endpoint and key, or a Google Gemini key, with a link to where a free Gemini key is created, and the note that keys are stored in the OS keychain, never in the Settings_File. A short note says free-tier keys have low per-minute limits, so a judge should expect an occasional `The provider is rate limiting requests` card and press Retry after the stated wait.
3. **Try it in two minutes:** build and run (`make run`), open `tests/fixtures/demo/bills/`, switch to Plugin mode, press a Starter_Prompt or type the first Demo_Script prompt.
4. **The Fixture_Folders and Starter_Prompts** (41.3), and the file types the Readers understand at the current checkpoint.
5. **Where files live** (41.4): drafts in `$XDG_DATA_HOME/morph/plugin-drafts/` (Linux, default `~/.local/share/morph/`) or `%APPDATA%\morph\plugin-drafts\` (Windows); saved plugins in the User_Plugin_Directory `<config root>/plugins/`; project records in `plugin-projects/` beside the drafts.
6. **Known limits:** item counts refresh when a folder's own modified time changes; very long project conversations can exceed a small model's context window; 7z archives are recognised but not listed.
7. **The projects view** (41.3): run `make demo-fixtures` (or `node tests/fixtures/demo/materialise.mjs`) once to create `tests/fixtures/demo/projects/`, because git cannot store repositories inside a repository. Dirty compares the working tree with git's index: `yes` means a tracked file differs, `no` means every tracked file was checked and matched, `?` means the view could not be sure (more than 2,000 tracked files, a worktree or submodule whose git directory lies outside the folder, content filters, or a budget cap). Untracked files, staged-only changes and ahead or behind counts are not shown; ahead and behind are possible with `zlib.inflate`, as the API reference explains.
8. **Permissions a judge is asked to grant** (41.3): the projects view asks for `hidden_entries`, "Read hidden files and folders, such as .git, inside the folders you open", because git's files are hidden. The grant applies to that plugin only, the view still never draws hidden entries, and the landing screen has `Revoke`.
9. **Open in editor:** Morph uses `open_with.editor` from `settings.toml` when set (for example `[open_with]` then `editor = "zed"`), then on Linux `$VISUAL` or `$EDITOR` when it names a GUI editor, then `code`, `zed` or `subl` on PATH. There is no Settings screen field for it yet. The first press asks for confirmation.

## Documentation Write-back (F9)

Requirement 42. Each write-back lands in the checkpoint that adds the feature, in the same change as the code, so the specs never describe something the build lacks.

| Document | Section | Change | CP |
|---|---|---|---|
| `docs/specs/plugin.md` | §6, §8, §13 | The Draft_Plugin and its slot, draft shadowing and the offer-whatever-the-score rule, `replace_plugin`, `remove_plugin`, the Preview_Worker and its 10 s wall deadline, `PluginSource` | CP1 |
| | §9.1 | `wants` receives folder entries (the contract and the test) | CP1 |
| | §19 | The new property tests by number | each CP |
| | §10.1 | The new template `ui.cards`, the column, rule, `group_by`, summary and layout keys, and the warn-and-drop policy for new properties | CP3 |
| | §11 | `fs.count`; `fmt.number`, `fmt.money`, `fmt.percent` | CP3 |
| | §11 | The `doc` namespace (`doc.read`, `doc.parse_date`), the result shape with `truncated`, `columns`, `records` and JSON `meta.fields`, and the new error code **`Corrupt`** in the error code list | CP4 |
| | §14 | The `doc.read` budgets: 2 calls per entry, time against the `fs` budget, bytes against the 4 MiB read budget | CP4 |
| | §9.1, §9.2, §11 | `fs.find`; the `file` field type; the folder cache-key rule and its one-level limit | CP5 |
| | §10.1, §10.2 | `ui.image`; `action.open_uri` with the same-render identity rule and the user-press rule | CP5, CP6 |
| | §11 | The `hash` namespace (`hash.sha1`, `hash.sha256`, `hash.md5`): lowercase hex results, phases (every phase but Load), the 4 MiB input bound, the 16 MiB per-call total, the wall-budget rule without a paused deadline | CP4 |
| | §11 | The `zlib` namespace (`zlib.inflate`, `zlib.inflate_raw`): the `bytes, used` result, `max_out` and `max_ratio` with ranges and defaults, the 64 KiB grace, the 16 MiB input bound, `Corrupt` and `TooLarge`, memory accounting | CP4 |
| | §14 | The `hash` and `zlib` bounds in the budget table | CP4 |
| | §5.2, new §12.1 "Permissions" | The manifest key `permissions`; the Permission model (declared and granted, per plugin id); the Grant_Store and its file; the draft card, Save card, bundled auto-grant, landing `Grant` and `Revoke`; `include_hidden` on `fs.list`, `fs.find` and `fs.stat` in `update` and `scrape.run`; the new error code **`NotGranted`**; the guarantee that hidden entries never reach `data.entries`, `data.children`, `ctx.sample`, File_Fields or host actions while the toggle is off | CP5 |
| | §10.1, §10.2 | `action.open_with(id, role)` with the Role `editor`, the same-render identity rule, the user-press rule, the confirmation per plugin and Role, the one-argument launch; the row `button` column with `open_with`, `open_uri` and `open` | CP6 |
| | A new "Worked examples" section after §19 | The Projects_Example as the worked example of building a git view from general blocks, and what it does not compute | CP5 |
| `docs/specs/view.md` | §4.8 | The Plugin_Landing and the Project_Screen | CP2 |
| | §3.1 | `max_width` tokens and the `none` radius | CP3 |
| | §6.1, §6.4 | Column formats, Cell_Rules, Computed_Columns, `group_by` with the 200-group cap, `visible`, `child_count` and `folders = "count"`, the Cards_Template with its size table, the Summary_Strip | CP3 |
| | §7 | The new substitution rows of the Layout_Props | CP3 |
| | §6.4 | The thumbnail pipeline, buckets and bounds; grid thumbnails; `ui.image` | CP5 |
| | §5 | The Uri_Action tooltip and the confirmation dialog | CP6 |
| `docs/specs/integration.md` | §15 | The Plugin_Project flow, the Draft_Directory, the Project_Store and record format, the ToolEnvironment bridge | CP1 |
| | §15 | The reader pool threads, Child_Count and thumbnail queues, and which runtime runs each | CP3 to CP5 |
| `docs/specs/engine.md` | — | No change: this feature uses `Vfs::write_file`, `create_dir`, `list`, `stat`, `read` and the Trash through `Vfs::start` as defined (42.6) | — |
| `.kiro/steering/tech.md` | Runtime stack, UI row | `image-without-codecs` instead of the deferred `image` feature, and `image` 0.25.10 with six decoders in `app` (34.1) | CP5 |
| `.kiro/steering/plugin-boundary.md` | Namespaces and phases | `doc`, `fs.count`, `fs.find`, `action.open_uri`, `hash`, `zlib`, `action.open_with`, and the phases each allows; the Permission model and `include_hidden`; `NotGranted` in the error code list | CP3 to CP6 |
| `docs/specs/view.md` | §5, §6.2 | The Open_With_Action tooltip and confirmation dialog; the row `button` column | CP6 |
| `docs/specs/view.md` | §4.8 | The landing Permission rows with `Grant` and `Revoke`, and the draft permission card | CP5 |
| `docs/specs/integration.md` | §15 | The Grant_Store, the Role_Resolver, the launch path and which runtime runs each | CP5, CP6 |
| `.gitattributes` | Demo fixtures | `tests/fixtures/demo/projects-src/** binary` | CP5 |
| `README.md` | Assistant section | As "README for judges" above, extended at each checkpoint | each CP |
| `docs/references/property-test-evidence.md` | — | Any defect a property of this spec catches that unit tests missed | when it happens |
| `.config/nextest.toml` | Test groups | `readers` (CP4) and `thumbnails` (CP5) | CP4, CP5 |
| `docs/references/testing.md` | Test groups | The two new groups and why | CP4, CP5 |

## Decisions

The settled decisions D-1 to D-11 of requirements.md stand unchanged. This section records the final value of every open decision and proposed default, and the decisions the design added (Requirement 42.7).

### Open decisions, resolved

| ID | Final value | Rationale | Where |
|---|---|---|---|
| OD-1 | **A**: a draft slot in the Plugin_Runtime keyed by plugin id, whose views shadow the Saved_Plugin's views of that id | The Draft keeps its real id, so `prepare_plugin` accepts `<Data_Directory>/plugin-drafts/<id>/` unchanged and the saved manifest is never rewritten; view addresses stay stable across reload, Save and Revert, which keeps host-held template state | F1 plugin-host, "The draft slot" |
| OD-2 | **A**: a throwaway Preview_Worker per `validate_plugin`, `preview_render` and `test_scraper` | Isolates failures from the live view, works for any view and chosen entries, and leaves the live scrape undisturbed; the cost is one Load per call, bounded by a 10 s wall deadline | F1 plugin-host, "Preview_Worker" |
| OD-3 | **A**: `lopdf` 0.47.0 (`default-features = false`) for PDF; `zip` 9.9.0 (`deflate` only) and `quick-xml` 0.42.0 for docx | `pdf-extract` would add an older second `lopdf` and four font parsers to trust; `zip` and `quick-xml` are already in the tree through calamine | Research summary, "OD-3 resolved" |
| OD-4 | **A**: the Shell decodes images with `image` 0.25.10 and hands RGBA to `view-host` | Keeps `view-host` free of file decoding (34.3) and lets the Shell bound and schedule decodes beside its other IO | F6 |
| OD-5 | **A**: the Shell computes Child_Counts and puts them into the Entry_Store, as with scraped fields; plugins use `fs.count` themselves | The Shell already owns the Entry_Store and the Async_Runtime; `plugin-host` stays out of per-row work | F3, "Folder item counts" |
| OD-6 | **A**: `1,234.50 EUR`, `-1,234.50 EUR`; 2 fraction digits, optional ISO code after a space, leading hyphen-minus | Deterministic and locale-free; a symbol table would still not match the user's locale | F3, "Column formats" |
| OD-7 | **C**: both. A `projects` Starter whose package is the Projects_Example (`crates/app/starters/projects/`), and the Starter_Prompt `Show my projects with branch, last commit and dirty state`; the API_Reference `examples` topic describes the Folder_Scraper pattern the example uses, so a model can also write it from scratch | The Starter is the fast path the demo needs (one model request instead of a 200-line scraper written in output tokens on a free-tier key); the prompt and the `examples` topic keep the general path visible, and prompt 15 of the checklist passes either way | F5, "Projects example"; F8 |
| OD-8 | **A, provisionally, with a measured gate.** The existing 20 ms `scrape.run` budget, with `hash.*` only on suspected entries, the `fs` time paused, and work caps (64 confirmations, 3 MiB) instead of a clock. The CP5 task measures the Lua time per entry at 2,000 tracked files on the Linux machine and the Windows_Machine (20 runs, median and worst). If the worst run is at most 15 ms, A stands. Otherwise **B**: the Dirty_Cap drops to the largest multiple of 250 whose worst run is at most 15 ms, not below 500, and PD-23 and the README are updated with the measured value. **C** is rejected | Not measured yet, so the decision states the rule rather than a number. C would change plugin.md §14 for one example and add a cost-hint concept to the scrape contract, which is the domain-shaped shortcut D-10 rules out | F5, "Projects example", "Budget" |

### Proposed defaults, final values

| ID | Final value | Rationale |
|---|---|---|
| PD-1 | Draft_Directory `<Data_Directory>/plugin-drafts/<id>/`; Project_Store `<Data_Directory>/plugin-projects/<id>.json` | Unchanged. Morph's own data, outside every Plugin_Directory, and the directory name equals the id (OD-1) |
| PD-2 | Tool descriptions ≤ 300 characters; all Plugin-mode schemas ≤ 16 KiB | Unchanged. Tested in `tools/project/mod.rs` |
| PD-3 | Plugin-mode Tool results cut at 4 KiB with the cut note | Unchanged. One `cap_result`; the Edit_Report cuts its preview first |
| PD-4 | Starters score 50 in `matches` | Unchanged |
| PD-5 | `read_plugin_file` returns at most 200 lines per call | Unchanged |
| PD-6 | Draft limits 32 files and 256 KiB | Unchanged; the old `tools::plugin` limits move to `tools/project` |
| PD-7 | At most 3 near lines on a failed patch, scored by longest common substring, minimum score 4 | Unchanged value; the design adds the minimum score so unrelated lines are not suggested |
| PD-8 | Preview and `sample_data` show 5 entries by default, `sample_data` at most 20; cells cut at 80 characters | Unchanged values; the cell cut is added to keep the 4 KiB cap meaningful |
| PD-9 | `test_scraper` takes at most 10 entries | Unchanged |
| PD-10 | API_Reference topics `package`, `manifest`, `view`, `ctx-data`, `templates`, `primitives`, `actions`, `fs`, `doc`, `scrape`, `fmt`, `budgets`, `examples`, plus `hash` and `zlib` (CP4) and `permissions` (CP5); `action.open_with` and its Role in `actions` (CP6) | Unchanged; topics fill in as checkpoints add features |
| PD-11 | Workflow text plus API summary ≤ 8 KiB | Unchanged; the summary lives in `instructions/plugin-summary.md` |
| PD-12 | Draft views offered for every folder whatever their score | Unchanged |
| PD-13 | At most one Draft_Reload start per 250 ms; the newest Draft is loaded | Unchanged |
| PD-14 | `,` thousands, `.` decimals; `money` 2 decimals plus optional ISO code; `percent` = value × 100 with at most 1 decimal; `number` default 2, at most 6 decimals | Unchanged; values at or beyond 1e15 fall back to text so the round trip stays exact |
| PD-15 | Child_Count counts at most 10,000 entries, 4 folders at a time | Unchanged; `COUNT_MAX` is shared with `fs.count` through `plugin_host::limits` |
| PD-16 | `max_width` `sm` 320, `md` 480, `lg` 640, `xl` 960 logical px, not scaled by font scale | Unchanged |
| PD-17 | `doc.parse_date` accepts `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM[:SS]` (optional `Z`), `DD.MM.YYYY`, `MM/DD/YYYY`, read as UTC | Value unchanged; UTC added (design decision below) |
| PD-18 | At most 2 `doc.read` calls per `scrape.run` entry | Unchanged; the games scraper fits it |
| PD-19 | Reader limits: 20 MiB input, 2 s, 256 KiB Lua-visible output, 64 MiB inflated, 10,000 archive members | Unchanged; the design adds a 100 : 1 ratio check, a 64 MiB declared-total check and nesting bounds (JSON 128, XML 256, PDF 64) |
| PD-20 | Image decoders png, jpeg, gif, webp, bmp, tiff | Unchanged; `imagesize` uses the same six formats |
| PD-21 | Thumbnails: 20 MiB input, 40 megapixels, longer side at most 256 px, 64 MiB cache, 2 decodes at a time; `ui.image` sizes 64, 128, 256 px | Unchanged; the design adds the size bucket to the cache key (below) |
| PD-22 | Uri_Allowlist `steam`, `http`, `https`; confirmation on the first press per plugin and scheme | Unchanged; "per session" is the app process (below) |
| PD-23 | Dirty_Cap 2,000 tracked files; beyond it Dirty is `?` | Unchanged, subject to the OD-8 measurement, which may lower it to no less than 500 |
| PD-24 | `hash.*` 4 MiB per call, 16 MiB per plugin call of a phase | Unchanged. 4 MiB covers typical tracked files and the confirmation cap of the Projects_Example; the total keeps a `scrape.run` entry bounded |
| PD-25 | `zlib.*` default `max_out` 1 MiB, `max_ratio` 200; input at most 16 MiB; `max_out` at most 16 MiB, `max_ratio` at most 1,032 | Unchanged values; the design adds the 64 KiB grace before the ratio check and the 1,032 ceiling, deflate's maximum ratio |
| PD-26 | `action.open_with` v1 Roles: `editor` only | Changed: `terminal` is not shipped, because Requirement 50 defines a resolution order for `editor` only; it raises the unknown-Role error until a spec defines its order |
| PD-27 | Editor order: `open_with.editor`, then on Linux `$VISUAL` and `$EDITOR` when they name a known GUI editor, then `code`, `zed`, `subl` on PATH (Windows: `code`, `zed` as `.exe` then `.cmd`), then none | Unchanged; the design adds the Windows `.cmd` to `.exe` mapping and the known-editor list of F7 |
| PD-28 | Grant_Store `<Data_Directory>/plugin-grants.json`; bundled plugins auto-granted their declared Permissions on discovery | Unchanged. Not the Settings_File, because a grant is a per-plugin security decision from an approval card, not a display preference; a damaged file reads as no grants |
| PD-29 | `open_with` confirmation once per plugin and Role per app process | Unchanged, mirroring DD-19 for URIs |
| PD-30 | `.git/index` versions 2, 3 **and 4** are parsed; any other version is `?` | Changed. The research showed v4 adds only a prefix-compressed path, one variable-width integer and a NUL-terminated suffix, about 15 lines of Lua; parsing it avoids `?` for every repository with `index.version = 4` (also set by `feature.manyFiles`) |
| PD-31 | `projects/` fixture: 9 subfolders (clean, dirty by size, dirty by content, detached, packed-refs only, index v4, git file inside, git file outside, no git directory) | Extended beyond the 4 minimum, so that every branch of the scraper has a fixture case (Property 38) |

### Decisions added by the design

| ID | Decision | Rationale | Where |
|---|---|---|---|
| DD-1 | The content hash is 64-bit FNV-1a over the sorted files (path, NUL, length, bytes), no new dependency | Stable across releases, unlike `DefaultHasher`; it only detects change between Morph's own copies and need not resist attack | F1 app wiring, "Directory layout" |
| DD-2 | Trash availability is learned from `EngineError::Unsupported { operation: "trash" }` when the operation runs, and the Save moves removed files to the Trash before writing anything | The engine has no "is a Trash available" query; running the Trash step first means a location without one fails before any file changes | F1 app wiring, "Save" and "Revert, discard and delete" |
| DD-3 | A Save is atomic per file (`WriteMode::Replace`), not per folder; views first, `plugin.toml` and the entry file last | A folder swap needs a staging folder that 11.2 forbids and a replacing rename the Vfs refuses; the order keeps a crash from leaving a loadable half-state | F1 app wiring, "Save" |
| DD-4 | The repeat-error stop: after three consecutive failed Edit_Reports with the same first diagnostic, the report tells the model to stop and ask | Free-tier rate limits make identical failed fixes costly long before the 32-call budget; the sentence instructs, the budget enforces | F1 ai-host, "Self-repair loop" |
| DD-5 | No Discard for a project that was saved once; Revert covers it, and `delete_plugin` removes the installed plugin | Discard would remove the Draft while an installed plugin remains, which leaves no project to work from | F2, "Draft lifecycle" |
| DD-6 | A failed Save, or a Save whose plugin fails to load, keeps the Draft unchanged and does not record `saved_hash` | The user's working version is never lost, and `Saved` always means "the installed plugin is this Draft and it loads" | F2, "Draft lifecycle"; Error Handling |
| DD-7 | A Cell_Rule may name its own `field` | Lets "Paid" win over "Overdue" without a scraper precomputing a status; 21.2 does not forbid it | F3, "Cell rules and computed columns" |
| DD-8 | Child_Counts are not exposed in Lua entry tables; Lua uses `fs.count` | They arrive at different times than renders, and exposing them would make a render depend on data the plugin cannot know is complete | F3, "Folder item counts" |
| DD-9 | `fmt.number`, `fmt.money` and `fmt.percent` are added to `fmt` | A layout built from primitives can print totals exactly as a template column does | F3, "Column formats" |
| DD-10 | `group_by` builds at most 200 keyed groups; later keys join `Other` with one note | Keeps a `group_by` on a unique field from building thousands of headers | F3, "Sorting, grouping and column visibility" |
| DD-11 | Child_Count queue and thumbnail demand are reordered 100 ms after a viewport report | A fast scroll does not start work for every row it passes | F3, F6 |
| DD-12 | Card sizes: widths `sm` 200/184, `md` 260/240, `lg` 320/296 (comfortable/compact), image slots 64/96/128, fixed line heights | Fixed sizes let cards virtualise in bands as grid tiles do (24.5) | F3, "The cards template" |
| DD-13 | Readers run on a dedicated pool of 2 threads with 16 MiB stacks, not on `spawn_blocking` | A larger stack for parsers only, and abandoned jobs are replaced instead of blocking later reads. **Wording deviation from Requirement 30.5** ("a blocking thread of the Async_Runtime"); its intent, off the UI_Thread and off every Lua thread with bytes through the Engine, is kept | F4, "Call path and the reader pool" |
| DD-14 | 7z is recognised by its signature only: kind `archive`, `meta.index = false`, no entries | Reading the LZMA-compressed index would add a decoder whose bounds Morph must trust, for a format the demo never needs; 29.9 allows it | F4, "Module layout", "The Readers" |
| DD-15 | Reader results add `truncated`, a `columns` width per table, and `meta.fields` for JSON object roots | A scraper must tell a cut result from a whole one, walk rows with `nil` cells, and read small descriptors without parsing text in Lua | F4, "The `doc` namespace", "The Readers" |
| DD-16 | A new Lua error code `Corrupt` | Distinguishes "a broken file of a known format" from "not a format Morph reads" (`unknown`, not an error) | F4, "Error codes"; plugin.md §11 write-back |
| DD-17 | `doc.parse_date` reads dates as UTC | `data.now` and the rules compare epoch milliseconds and a scraper has no zone; the API_Reference states the up-to-14-hour edge | F4, "The `doc` namespace" |
| DD-18 | The thumbnail size bucket (64, 128, 256) is part of the cache key | A 64 px tile does not hold 256 px of pixels, and HiDPI picks the next bucket | F6, "The thumbnail pipeline" |
| DD-19 | URI confirmations are remembered per app process, not saved | PD-22 says "per session"; a saved approval would let a plugin skip the dialog after an update | F7, "Opening, confirmation and the status note" |
| DD-20 | The games fixture uses `https://example.org/games/<slug>` URIs | A demo or judge press opens a harmless page and never starts a third-party application; no trademark appears | F7; F8 |
| DD-21 | The grid template shows thumbnails for image entries, so the default explorer's icons view shows pictures from CP5 | Implements the thumbnail Should of view.md §6.4; the goldens do not change because thumbnails are host state | F6, "The thumbnail pipeline" |
| DD-22 | Zip-based and PDF inputs are inflated once by Morph through the `InflateBudget` before the parser inflates them again | The only way to enforce the 64 MiB limit against declared sizes that lie, since calamine and lopdf inflate without a cap Morph can set; the cost is at most one extra 64 MiB inflation | F4, "The Readers" |
| DD-23 | The fixture generator is an example of the `morph` package with dev-only dependencies | A new crate needs its own spec (structure.md); dev-dependencies never reach a release build | F8, "Fixture folders" |
| DD-24 | `sha2` 0.11.3 instead of the 0.11.0 named in 44.8; `flate2` 1.1.11 reused from the Readers part instead of 1.1.5 | 0.11.3 is the latest release on the day and replaces the yanked 0.11.2 that `Cargo.lock` holds today; 1.1.11 is already locked through `png` and `usvg`, so no second copy | Research summary, "Byte building block crates" |
| DD-25 | `hash.*` and `zlib.*` run on the Plugin_Worker's own thread, with the Lua deadline running | They are bounded CPU work of the plugin itself (45.5); a thread hop would add latency and a second place to bound memory | F4, "Byte building blocks" |
| DD-26 | Unknown option keys of `zlib.*` raise an argument error | A typo such as `maxout` would otherwise silently fall back to the 1 MiB default | F4, "Byte building blocks" |
| DD-27 | Permissions are enforced in `plugin-host` from a per-worker `PermissionSet` that only the runtime sets; grants are bound to the plugin id, so the Draft and the Saved_Plugin of one id share them, and a fork starts without | Lua cannot reach the cell; binding to the id matches what the user approved ("this plugin") and keeps a fork from inheriting access | F5, "Hidden_Entries_Permission" |
| DD-28 | `set_manifest` accepts `permissions` from CP5 | Requirement 47.13 names `set_manifest` as the way to declare a Permission; `id`, `api_version` and `entry` stay excluded (3.11) | F5, "Hidden_Entries_Permission" |
| DD-29 | The draft permission card does not block the Turn, and a denial is remembered per Plugin_Project until the `permissions` list changes | The model can finish its edit and tell the user; repeated cards for the same request would nag | F5, "Hidden_Entries_Permission" |
| DD-30 | An id of a hidden entry is usable only while the Permission is in effect or the show-hidden toggle is on; revoking forgets every such id and the plugin's scrape cache | Stops a plugin from keeping access through ids saved in its state after a revoke | F5, "Hidden_Entries_Permission" |
| DD-31 | A damaged Grant_Store reads as no grants and is kept as `.bad` | A damaged file can only remove access, never add it | F5, "Hidden_Entries_Permission" |
| DD-32 | The Projects_Example lives at `crates/app/starters/projects/` as the `projects` Starter, not under `plugins/` | Under `plugins/` it would be discovered as a Bundled plugin and, with the Starter score of 50, become the active view of every folder with subfolders; as a Starter it reaches users only through a project. The package is Lua only; no Rust file names git (48.11 amendment below) | F5, "Projects example" |
| DD-33 | The Projects_Example uses work caps (64 confirmations, 3 MiB) instead of time, verifies the index checksum, and answers `?` for content filters, skip-worktree and intent-to-add entries, links and submodules | Lua has no clock and a budget breach loses the row (plugin.md §14); each rule removes a case where a false `no` or a false `yes` was possible | F5, "Projects example" |
| DD-34 | Table and tree columns accept a host-built `button` with `open_with`, `open_uri` or `open` | Rows are drawn by the host, so a per-row `action.open_with(entry.id, …)` cannot be written in Lua; the block is general and is the only way to satisfy the button column of 48.2 | F7, "open_with and Role resolution" |
| DD-35 | The resolved application is shown by its file stem, never by a product name table | Morph names no brand itself; for the demo the presenter uses a wrapper named `editor` (40.4) | F7; F8, "Demo_Script" |
| DD-36 | One process-start path, `Launcher::start(program, argument)`, with exactly one argument in its signature; Windows maps `bin\code.cmd` to `..\Code.exe` when present and otherwise relies on the standard library's batch escaping, reporting `InvalidInput` | "Exactly one argument, no shell" holds by construction; CVE-2024-24576 shows hand-built `cmd.exe` quoting is unsafe | Research summary; F7 |
| DD-37 | A setting that resolves to nothing is skipped with a warning, and resolution continues | Requirement 50.1 says "until one yields"; a stale setting should not leave the user without an editor | F7, "open_with and Role resolution" |
| DD-38 | The `projects/` fixture is committed as `projects-src/` with `dot-git` folders and `mtimes.json`, and materialised by a Node script; the Rust tests materialise it themselves | Git cannot track a `.git` path; restoring modified times keeps the clean repositories on the fast stat path | F8, "Fixture folders" |
| DD-39 | Demo model waits may be shortened by a captioned jump cut; the projects segment becomes `README only` when steps 1 to 9 take more than 2 min 10 s | Keeps the video under three minutes without hiding model time or cutting the bills and games segments (40.3) | F8, "Demo_Script" |
| DD-40 | Independent dev-only implementations for the property oracles: `sha1_smol`, `hmac-sha256`, `md5`, `zopfli` | An oracle that shares code with the implementation under test proves nothing | F4, "Byte building blocks"; Properties 32 to 34 |

### Requirement wording amendments for the user to confirm

These decisions change what a requirement literally says. The design follows the intent, but the requirement text should be amended, or the deviation accepted, before CP5 and CP1 are declared reached:

1. **Requirement 34.1** says to enable the `image` feature of `iced`. The design enables **`image-without-codecs`** instead (see the Research summary, "The Iced `image` feature"). The plain `image` feature turns on every default codec of the `image` crate through feature unification, which would make PD-20 (six decoders) impossible. Proposed wording: "enable the `image-without-codecs` feature of the workspace `iced` 0.14 dependency".
2. **Requirement 43.2** names one E2E scenario with `folders = "count"`, which exists only from CP3. The design splits it: at **CP1** the second Turn adds the `Items` column through a folder-counting scraper over `fs.list`; at **CP3** it becomes the exact `folders = "count"` form (Testing Strategy, "The Fake_Model E2E scenario per checkpoint"). Proposed wording: add "From CP1 to CP2 the second Turn may add the column through a scraper; from CP3 it uses `folders = "count"`."

A third, smaller deviation is DD-13 (Requirement 30.5's "blocking thread of the Async_Runtime"); it is recorded here for completeness and can be accepted without a wording change, because the requirement's purpose is met.

The changes for Requirements 45 to 50 add these, each to be amended or accepted before the checkpoint named:

3. **Requirement 38.4** (CP5) says a judge needs no generator. The `projects/` fixture cannot be committed as working repositories, because git refuses to track `.git` paths (DD-38). A judge runs one copy step, `make demo-fixtures`, which renames folders and restores times and runs no git. Proposed addition: "except `projects/`, which is materialised from the committed `projects-src/` by a copy step that needs no git".
4. **Requirement 48.11** (CP5) places the Projects_Example under `plugins/` or the Fixture_Folders. The design places it at `crates/app/starters/projects/` (DD-32). It stays a Lua-only package and no Rust file names a git concept. Proposed wording: "SHALL live entirely in its Lua package (under `plugins/`, the Fixture_Folders or the Starter packages), never in Rust code".
5. **Requirement 48.2** (CP5) asks for one row per visible subfolder. The view API has no row filter, so files in the same folder are listed after the projects with empty git cells. Adding a filter is a general block the design does not need for the fixture or the demo. Proposed wording: "one row per visible subfolder, folders first, with empty git cells for any other entry".
6. **Requirement 40.3** (CP7) names the case where steps 1 to 9 reach 3 minutes. The design also moves the projects segment to the README when it cannot fit in the time left (DD-39), which follows the requirement's purpose of protecting the bills and games segments.
7. **Requirements 2.4 and 14.1** (CP5) list five Starters and six Starter_Prompts. The design adds the `projects` Starter and the prompt `Show my projects with branch, last commit and dirty state` (OD-7). This extends both lists rather than contradicting them.
8. **Requirement 3.9** (CP5) lists the `set_manifest` keys `name`, `version` and `description`; the design adds `permissions` because Requirement 47.13 names `set_manifest` as the way to declare one (DD-28).
