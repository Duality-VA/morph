# Implementation Plan

Feature: ai-panel, Jira MOR-27 "AI panel: right-hand side panel for the plugin-creating assistant".

## Overview

The order follows the user's priority: the feature must work end to end and the Panel must
be positioned correctly before any visual refinement. Visual polish is separate later work
and has no task here. After the foundations, four checkpoints each prove one working slice:

| Checkpoint | Task | What works at that point |
|---|---|---|
| Foundations | 5 | Workspace on Rust 1.97.1 with pinned assistant dependencies; `Vfs::write_file` on every provider; `Runtime::add_plugin`; the `ai-host` crate with `FakeModel`; the dependency-direction test |
| 1 | 7 | The Panel docks on the right, toggles from the toolbar and Ctrl+Shift+A, resizes, switches to overlay below the threshold, persists open state and width, and shows the Empty_State |
| 2 | 13 | Setup creates a Connection with its key in the Key_Store; a Turn streams Markdown into the Chat; Stop, failures, Retry and chat saving work |
| 3 | 17 | Assist tools read through the Engine; the Permission_Gate enforces scope; Plans run only after an Approval_Card decision; Grants, Privacy_Log and Tool_Log work |
| 4 | 21 | Plugin mode writes a new plugin through the Engine, adds it to the running Plugin_Runtime and offers its view in the view switcher without a restart; repairs are bounded |

Task 22 completes History and connection management. Task 23 writes back the remaining
long-form documents; `engine.md` and `plugin.md` are updated in tasks 2.9 and 3.6, next to the
code they describe. Task 24 runs the gates.

Every task leaves the workspace compiling with `cargo test --workspace` green. No task uses a
type, function, file or crate that a later task creates. Where a type grows later, the earlier
task says so. Task 6.11 creates every assistant e2e module named in this plan as an empty
stub and declares it in `crates/app/tests/e2e/main.rs`, so later test tasks edit only their
own file.

**Every test task is required.** By the maintainer's decision of 2026-11-30, no task in this
plan is optional and no task carries the `*` marker: every test sub-task must be implemented
and must pass before its checkpoint. Some tests are also mandated by a requirement. These are
the property tests listed in Requirement 33.1 (Properties 2, 15, 16, 21, 23, 25, 39,
42 and 44), the determinism test of 2.10 and D-12 (Property 1), the dependency-direction test
(2.7), the supported-construct test (13.8), the Plugin_Skills test (14.5), the engine contract
suite (25.6), the plugin-host runtime-add tests (26.8), the Agent_Loop tests with the
Fake_Model (33.2), the `view-host` Panel_Screen transition tests (33.3) and the E2E assistant
scenario (31.3). Two further tests are the evidence for a checkpoint goal: the iced_test Panel
geometry test (task 6.10, checkpoint 1) and the plugin-install e2e scenario (task 20.4,
checkpoint 4). Every other test sub-task is required by the maintainer's decision alone and
names the criteria it checks; where an example-based task already covers those criteria, the
sub-task says which one it complements. The table below lists only the requirement-mandated
tests; it does not mark the remaining tests as optional.

| Requirement-mandated test | Task |
|---|---|
| 2.7 dependency direction | 1.3 |
| 2.10 / D-12 deterministic serialisation (Property 1) | 14.2 |
| 4.8 Panel width function (Property 2) | 6.3 |
| 13.4 Markdown round trip (Property 15) | 8.2 |
| 13.5 Markdown parser totality (Property 16) | 8.3 |
| 13.8 supported-construct list | 10.2 |
| 14.5 Plugin_Skills against registered host functions | 18.2 |
| 16.7 scope rule (Property 21) | 14.6 |
| 17.5 Plan approval exactness (Property 23) | 14.11 |
| 19.4 untrusted content (Property 25) | 14.16 |
| 25.6 write contract suite | 2.6 |
| 26.8 runtime-add tests | 3.4 |
| 27.9 Chat_File round trip (Property 39) | 10.13 |
| 28.4 redaction (Property 42) | 9.2 |
| 30.4 settings round trip (Property 44) | 6.7, extended in 12.3 and 15.4 |
| 31.3 E2E assistant scenario | 16.4, 20.5 |
| 33.2 Agent_Loop with Fake_Model | 10.8, 14.20, 18.7 |
| 33.3 Panel_Screen transitions | 11.2, 11.7 |

**Dependencies.** Task 1.1 adds the pins the design verified to `[workspace.dependencies]`:
`rig-core =0.47.1` (`default-features = false`, features `reqwest` and `rustls`),
`rig-agent =0.47.1` (derive default disabled), `keyring =4.2.0`, `reqwest =0.13.5` (Rustls),
`schemars =1.2.3`, `url =2.5.9`, `uuid =1.29.3` and `futures`. Before editing `Cargo.toml`,
check each on crates.io again (`tech.md`: never copy a version from memory). If a pinned
version is yanked or its stated minimum Rust version differs from the design, stop and ask
the user. Each crate declares a dependency line only in the task that first uses it. Crates
the workspace already pins (`tokio`, `async-trait`, `serde`, `serde_json`, `thiserror`,
`toml`, `proptest`, `tempfile`, `iced`, `iced_test`) reuse their workspace entry.

**Overlap with MOR-26.** No file under `plugins/` is modified. Shared frame files receive only
the hooks of the design's shared-file table: `frame/mod.rs`, `frame/ui.rs`, `frame/state.rs`,
`frame/toolbar.rs`, `frame/keymap.rs`, `frame/message.rs`, plus the icon mapping.
`frame/reduce.rs` is not changed. In the Shell, `update/views.rs` gains only the call that
handles the `PluginAdded` load result (task 19.2), and `update/mod.rs` gains only the call
that hands assistant messages to `app/src/assistant/update.rs`. The README gains its own
Assistant section and its "Project status" is not edited.

## Tasks

- [ ] 1. Workspace foundations and the `ai-host` crate
  - [x] 1.1 Raise the minimum Rust version and declare the pinned dependencies (`Cargo.toml`)
    - Set `workspace.package.rust-version` from `1.91` to `1.97.1` (D-AI-19); confirm with `rustc --version` that the local toolchain is at least 1.97.1, and note that both CI jobs print `rustc --version` and must show at least that version
    - Re-check each pin of the Overview's "Dependencies" paragraph on crates.io, then add it to `[workspace.dependencies]` with a one-line comment naming what it is for, in the style of the existing `trash` and `opener` comments
    - Do not add `rig-reqwest` here; task 9.5 decides whether the adapter needs it
    - _Requirements: 2.8_
  - [x] 1.2 Create the `ai-host` crate skeleton (new `crates/ai-host/Cargo.toml`, `src/lib.rs`, `src/error.rs`; `Cargo.lock`)
    - Package name `ai-host`, `version`, `edition`, `license` and `rust-version` from the workspace, `[lints] workspace = true`; dependencies only `engine-core`, `view-model` and `thiserror`
    - `lib.rs` carries a `//!` doc that states the crate boundary (policy and providers here, no user-file effect, no Rig type in the public API), `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]` and `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]`
    - `error.rs` declares `AssistantError` as the first typed public error; later tasks add `ProviderError`, `ToolError`, `PermissionError`, `KeyStoreError` and `StoreError`
    - The crate is not yet a dependency of any other crate
    - _Requirements: 2.1, 2.2, 33.6_
  - [x] 1.3 Extend the dependency-direction test (`crates/view-model/tests/dependency_direction.rs`)
    - Assert that `ai-host` has no direct workspace dependency except `engine-core` and `view-model`, and that its closure contains no `iced`, `mlua`, `view-host`, `plugin-host`, `engine-fs-local` or platform crate
    - Assert that only `morph` may depend directly on `ai-host` (true while nothing does), that `view-host` has neither `ai-host` nor `plugin-host` in its closure, and that `engine-core` does not depend on `ai-host`
    - Keep the existing strict `view-model` direct dependency set (`thiserror`, `toml`) unchanged
    - Required test: 2.7 mandates it
    - _Requirements: 2.2, 2.3, 2.4, 2.5, 2.6, 2.7_

- [ ] 2. Engine file-write capability (OD-1)
  - [x] 2.1 Add `WriteMode`, `Vfs::write_file` and `EngineError::TooLarge` (`crates/engine-core/src/vfs/mod.rs`, `src/error/mod.rs`, `src/lib.rs`)
    - `pub enum WriteMode { CreateNew, Replace }` and `async fn write_file(&self, parent: &VfsPath, name: &str, bytes: &[u8], mode: WriteMode) -> Result<Entry>` with a default body returning `Unsupported { operation: "write_file" }`
    - `TooLarge { operation, limit, actual }` with a stable error code; update every exhaustive match and existing error-mapping test that lists the variants
    - Doc comments state the contract: name rules before any filesystem call, 1 MiB limit, no link followed, CreateNew never changes an existing entry, Replace shows the old or the new bytes and never a partial file, the returned `Entry` is the written file
    - `engine-core` gains no dependency and no assistant type
    - _Requirements: 25.1, 25.4, 2.4_
  - [x] 2.2 Add `PlatformFs::replace_file` and the fake platform's write support (`crates/engine-fs-local/src/spi.rs`, `src/testing/fake.rs`)
    - `fn replace_file(&self, temp: &Path, target: &Path) -> PlatformResult<()>` with a default that returns unsupported, documented as replacing the target directory entry atomically without following a final link
    - `FakePlatform` implements `create_new` writing and `replace_file` in memory, and supports injected failures for the writer chunk, `finish` and `replace_file` steps
    - _Requirements: 25.3, 25.5, 25.6_
  - [x] 2.3 Implement `LocalFs::write_file` (new `crates/engine-fs-local/src/write.rs`; `src/provider.rs`, `src/lib.rs`)
    - Validate provider scope, `PlatformFs::validate_name` and the 1 MiB limit before any platform call; return `InvalidName` or `TooLarge`
    - CreateNew: `create_new`, write every chunk, `finish(durable = true)`, `lstat` and return the `Entry`; on failure remove only the file this call created
    - Replace: `lstat` the target and refuse a folder or link with a typed error; create an unpredictable create-new temporary sibling in `parent`, write and finish it, call `replace_file`, then stat the result; remove the temporary on every failure before the replace
    - All blocking work goes through the existing `blocking.rs` helper
    - _Requirements: 25.2, 25.3, 25.4, 25.5_
  - [x] 2.4 Implement `replace_file` on Linux (`crates/engine-platform-linux/src/ops.rs`, `src/platform.rs`)
    - Same-directory rename over the target, which replaces the directory entry and does not follow a link at the final component
    - _Requirements: 25.3, 25.5_
  - [x] 2.5 Implement `replace_file` on Windows (`crates/engine-platform-windows/src/ffi_ops.rs`, `src/ops.rs`, `src/platform.rs`)
    - Use the Windows atomic replacement call inside the already-approved `ffi_ops.rs`, with wide strings built in the calling function as that module requires; `crates/engine-core/tests/unsafe_policy.rs` stays unchanged and must pass
    - No Trash code changes, so the Recycle Bin test group is not needed for this task
    - _Requirements: 25.3, 25.5_
  - [x] 2.6 Add the write cases to the shared contract suite (`crates/engine-fs-local/src/testing/contract/cases.rs`; `crates/engine-platform-linux/tests/linux_ops.rs`, `crates/engine-platform-windows/tests/operations.rs`)
    - Cases for both modes: absent and existing names, existing folder and link targets, invalid names, exactly 1 MiB and 1 MiB + 1, no link followed, exact returned `Entry`, injected writer, finish and replace failures, temporary cleanup, and old content kept after a failed Replace
    - Never assert on temporary names, only that no temporary remains; sort before comparing listings
    - The suite runs against `FakePlatform` (`tests/contract_fake.rs`), the std platform (`tests/contract_std.rs`) and both platform crates' `tests/contract.rs`; the Linux and Windows integration files add one atomic-replacement case each
    - Required test: 25.6 mandates it
    - _Requirements: 25.2, 25.3, 25.4, 25.5, 25.6_
  - [x] 2.7 Write property test for CreateNew (new `crates/engine-fs-local/tests/write_properties.rs`)
    - **Property 37: CreateNew writes exactly once or changes nothing**
    - Required (maintainer decision, 2026-11-30); complements the 25.2 examples of task 2.6
    - **Validates: Requirements 25.2**
  - [x] 2.8 Write property test for write validation (new `crates/engine-fs-local/tests/write_validation.rs`)
    - **Property 38: Write validation precedes platform effects**, using a call-counting decorator from `src/testing/decorators.rs`
    - Required (maintainer decision, 2026-11-30); complements the 25.4 examples of task 2.6
    - **Validates: Requirements 25.4**
  - [x] 2.9 Write back `docs/specs/engine.md`
    - DTO, error, interface and filename sections: `WriteMode`, `TooLarge`, `Vfs::write_file`, CreateNew and atomic Replace semantics, the no-link and 1 MiB rules, `PlatformFs::replace_file` and the contract matrix
    - _Requirements: 1.4_

- [ ] 3. Adding a plugin at runtime (OD-5)
  - [x] 3.1 Add `prepare_plugin` and `PreparedPlugin` (`crates/plugin-host/src/discovery.rs`, `src/lib.rs`)
    - `pub fn prepare_plugin(dir: &Path) -> Result<PreparedPlugin, Vec<Diagnostic>>` validates one directory with the existing bounded manifest and entry checks of `bounded_read.rs`; it is a blocking function the caller runs off the UI_Thread
    - `PreparedPlugin` holds the validated manifest, directory and warnings, and no open file or Lua state; doc comments on every public item
    - _Requirements: 26.1_
  - [x] 3.2 Add `Runtime::add_plugin` with origins and worker generations (`crates/plugin-host/src/runtime.rs`, `src/worker.rs`, `src/lib.rs`)
    - `pub fn add_plugin(&mut self, plugin: PreparedPlugin) -> Result<Seq, RuntimeError>` records the metadata with origin `Runtime`, spawns one worker, sends `Load`, records the add sequence and returns without waiting or touching the filesystem
    - Duplicate policy: reject a startup plugin's id and any `Loading` or `Loaded` runtime plugin's id; replace only a `Failed` runtime-added plugin by bumping its generation, sending `Shutdown` to the old worker and moving its join handle to a retired list
    - Ignore status, view and response writes from a non-current generation; `shutdown_with_deadline` and `Drop` include retired handles
    - Same sandbox, budgets, diagnostics and reload behaviour as startup plugins
    - _Requirements: 26.2, 26.5, 26.6, 26.7_
  - [x] 3.3 Report the load result through `observe` and rescore the open Location (`crates/plugin-host/src/location.rs`, `src/choice.rs`)
    - `LocationEvent::PluginAdded { plugin, result: Result<Vec<ViewInfo>, RuntimeError>, diagnostics }` when `observe` sees the recorded add sequence
    - On success with a Location_Session open, run `matches` for the new plugin's views and emit the ordinary `ViewChosen` with the expanded offered list and the active view unchanged
    - _Requirements: 26.3, 26.4_
  - [x] 3.4 Write the runtime-add tests (new `crates/plugin-host/tests/add_plugin.rs`, fixtures under `crates/plugin-host/tests/fixtures/`)
    - Preparation success and diagnostics; the duplicate matrix by origin and status; `add_plugin` returns while a gated load is blocked; success and diagnostics through Responses and `observe`
    - With a Location open, a fixture view scoring above 0 appears in `Runtime::offered_views` without restart and the active view is unchanged
    - Stale-generation isolation, replacement after `Failed` including a changed manifest, reload, budgets and sandbox, bounded shutdown including retired workers, and a fresh `Runtime::start` that discovers the added plugin from the user root
    - Required test: 26.8 mandates it
    - _Requirements: 26.1, 26.2, 26.3, 26.4, 26.5, 26.6, 26.7, 26.8, 26.9_
  - [x] 3.5 Write property test for the duplicate policy (new `crates/plugin-host/tests/add_plugin_properties.rs`)
    - **Property 36: Runtime duplicate policy follows plugin origin and status**
    - Required (maintainer decision, 2026-11-30); complements the duplicate matrix of task 3.4
    - **Validates: Requirements 26.5**
  - [x] 3.6 Write back `docs/specs/plugin.md`
    - §5.3: a valid plugin added to the User_Plugin_Directory at runtime is prepared and discovered without a restart
    - §13: `prepare_plugin`, `Runtime::add_plugin`, worker generations, the `PluginAdded` and rescoring flow, duplicate and replacement rules, and shutdown behaviour
    - Edit only those paragraphs, so the merge with MOR-26 stays small
    - _Requirements: 1.3, 32.5_

- [ ] 4. Provider contract and the Fake_Model in `ai-host`
  - [x] 4.1 Add the assistant DTOs to `view-model` (new `crates/view-model/src/assistant.rs`; `src/lib.rs`)
    - Identity newtypes over 16 raw bytes: `ConnectionId`, `ConversationId`, `TurnId`, `StepId`, `DecisionId`, `PlanId`, `InstallId`
    - `Mode`, `Provider` (the eleven of 7.2 in order, with display name and local flag), `MessageRole`, `MessageStatus`, `Message`, `Conversation`, `TimelineItem`, `Step`, `StepOutcome`, `StepSummary`, display-only card types (`ApprovalCard` rows, `SuccessCard`, `ErrorCard` with its action enum), `Capability`, and the model-row projection (id, context window, reasoning, price, each optional)
    - Plain data: no serde derives, no new dependency; doc comments on every public item; task 8.1 adds `MarkdownDoc` to this module
    - _Requirements: 2.5, 7.2, 9.7, 10.1, 12.3_
  - [x] 4.2 Define the Provider_Client contract (new `crates/ai-host/src/provider.rs`; `src/error.rs`, `src/lib.rs`, `Cargo.toml`)
    - `ProviderClient` (`test_connection`, `run_turn`), `ProviderStream`, `ProviderTurn`, `ProviderEvent` (text, reasoning, step start and result, usage, final, typed failure), `ModelDiscovery`, `ModelOption`, `ConnectionSecret` and `SecretString` whose `Debug` and `Display` print `[redacted]`
    - `ProviderError` with the variants of the design (unreachable, refused host, timeout, authentication, rate limit with optional retry seconds, context overflow, tools unsupported, incomplete stream, other safe message); `Display` never contains a body or key
    - `ToolEnvironment` (`execute`, `decide`), `ToolRequest`, `ToolResult`, `ApprovalRequest`, `ApprovalDecision`, `ToolSpec` and `TurnCancellation` as types only; task 14.1 fills the tool argument types
    - Add `async-trait`, `futures` and `tokio` (`sync`, `time`) to the crate
    - _Requirements: 2.9, 11.3, 29.3, 29.4_
  - [x] 4.3 Implement `FakeModel` (`crates/ai-host/src/provider.rs`)
    - Replays a script of text chunks, reasoning chunks, tool calls (sent through the supplied `ToolEnvironment`), usage reports and typed errors, with scripted model listing for `test_connection`
    - No transport field exists, so it cannot make a network call; it honours `TurnCancellation`
    - _Requirements: 29.2, 11.3_
  - [x] 4.4 Write unit tests for `FakeModel` (new `crates/ai-host/tests/fake_model.rs`)
    - Events replay in script order; cancellation ends the stream; `Arc<dyn ProviderClient>` erasure compiles
    - _Requirements: 29.2_

- [ ] 5. Checkpoint - Foundations
  - Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`; report the observed results
  - Commit and push, then run `node tests/windows/windows-test.mjs test -p engine-fs-local` and `node tests/windows/windows-test.mjs test -p engine-platform-windows` (VM fallback: `./tests/vm/windows/vm.sh test`); do not use `--trash`, because no Trash code changed
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 6. Panel docked on the right
  - [x] 6.1 Add the `assistant` icon (new `assets/icons/assistant.svg`; `assets/icons/manifest.toml`, `crates/view-model/src/icon.rs`, the `view-host` module that embeds the icon set)
    - Copy the outline `sparkles.svg` from the Tabler Icons 3.53.0 distribution, map `assistant = "sparkles"` in the manifest under the existing Tabler MIT licence, add `IconName::Assistant` and its embedded SVG
    - _Requirements: 3.3_
  - [x] 6.2 Create the Panel module and its shared-file hooks (new `crates/view-host/src/frame/assistant/mod.rs`, `state.rs`, `message.rs`; `frame/mod.rs`, `frame/state.rs`, `frame/message.rs`)
    - `PanelState` with `open`, `stored_width` (default 380), `screen` (`PanelScreen`), `focus` (`PanelFocus`), `popover`, `composer`, transcript scroll anchor and placeholders that tasks 11, 16 and 22 fill; it stays allocated while closed
    - `PanelMessage` with toggle, close, divider drag and drag end, focus and Escape variants; later tasks add their variants
    - Pure `panel_layout(window, sidebar, stored) -> PanelLayout { Closed, Docked { width }, Overlay { width } }`: clamp stored to 300..=640, `max_docked = window - sidebar - 320` with saturating arithmetic, docked at `min(stored, max_docked)` when that is at least 300, otherwise `Overlay { width: 300 }`; never changes `stored_width`
    - Hooks: declare and re-export `assistant` in `frame/mod.rs`; one `pub assistant: PanelState` field in `frame/state.rs`; one `FrameMessage::Assistant(PanelMessage)` variant in `frame/message.rs`
    - _Requirements: 3.12, 4.1, 4.5, 4.6, 4.7, 4.9, 32.1_
  - [x] 6.3 Write property test for the Panel width function (`crates/view-host/src/frame/assistant/state.rs` test module)
    - **Property 2: Panel layout is total, bounded and preserves stored width**; required because 4.8 is a "FOR ALL" criterion
    - **Validates: Requirements 3.10, 4.2, 4.5, 4.6, 4.7, 4.8**
  - [x] 6.4 Implement the Panel reducer and the shortcut chord (new `crates/view-host/src/frame/assistant/reduce.rs`; `frame/keymap.rs`)
    - Open moves focus to the Panel (composer when Chat shows, else the first enabled control); toggle or Close closes and moves focus to the view area; drag clamps to 300..=640 and drag end returns a persist effect
    - Tab and Shift+Tab with the Panel open cycle Sidebar → Path bar → View area → Panel and back; panel focus and a non-panel region are never both active
    - Escape closes a popover, else returns History or Panel_Settings to Chat, else does nothing; it never stops a Turn or closes the Panel
    - The text-focus query includes every Panel editor id, so the "Text wins" commands edit text
    - No message has an effect while a view.md §4.5 dialog is open
    - `keymap.rs`: the Ctrl+Shift+A chord helper that fires inside text fields and ignores key repeat, with its unit test; `frame/reduce.rs` is not changed
    - _Requirements: 3.4, 3.5, 3.6, 3.13, 4.2, 5.1, 5.2, 5.3, 5.4, 5.5, 5.6_
  - [x] 6.5 Draw the Panel in the body slot and add the toolbar control (new `crates/view-host/src/frame/assistant/ui.rs`; `frame/ui.rs`, `frame/toolbar.rs`)
    - One hook in `frame/ui.rs` hands the view region to `assistant::body(...)`, which composes the view region and the Panel from `panel_layout`: docked as a right column between path bar and status bar with a one-pixel divider and the existing six-pixel drag target, or overlaid at 300 px over the view area's right side with a token shadow on its left edge
    - Move notifications into the view slot with a right inset equal to the rendered Panel width, docked or overlay; the diagnostics drawer stays clipped to the view region; toolbar, path bar, sidebar and status bar geometry does not change; the minimum window stays 900 × 560
    - `frame/toolbar.rs`: the `Assistant` control after Settings at the right end of the View group, with icon `assistant`, label `Assistant`, a tooltip naming Ctrl+Shift+A, and the pressed state while open
    - The Empty_State screen: `Connect a model to use the assistant`, one sentence that keys stay on this computer, and a `Connect` button whose message task 11.1 handles
    - _Requirements: 3.1, 3.2, 3.7, 3.10, 3.11, 4.4, 4.5, 4.6, 4.7, 4.9, 6.1, 32.1_
  - [x] 6.6 Wire the Panel into the Shell with its settings (new `crates/app/src/assistant/mod.rs`, `assistant/update.rs`, `assistant/settings.rs`; `src/lib.rs`, `src/update/mod.rs`, `src/settings.rs`)
    - `assistant::update` intercepts `FrameMessage::Assistant`, the Assistant toolbar control, the Ctrl+Shift+A chord and Tab while open, calls `view_host::frame::assistant::reduce`, and delegates every other message to the existing frame reducer; `update/mod.rs` gains only that one call
    - The `assistant` settings table with `open` and `width`: defaults closed and 380, missing fields default, unknown keys ignored, width clamped to 300..=640 on load and write; opening, closing and drag end store it through the existing settings command; tasks 12.2 and 15.3 add Connections, the active id and Folder_Grants
    - Start restores the stored open state and width; no network call and no Key_Store access happen
    - _Requirements: 3.8, 3.9, 4.3, 6.3, 6.4, 30.1, 30.2, 30.3, 32.2_
  - [x] 6.7 Extend the settings round-trip property with the `assistant` table (`crates/app/src/settings.rs` test module)
    - **Property 44: Assistant settings round trip with safe defaults**, covering open state and width; required because 30.4 is a "FOR ALL" criterion; tasks 12.3 and 15.4 extend the generator
    - **Validates: Requirements 3.9, 4.3, 30.2, 30.3, 30.4**
  - [x] 6.8 Write property test for retained Panel work (`crates/view-host/src/frame/assistant/reduce.rs` test module)
    - **Property 3: Closing and reopening retains panel work**
    - **Validates: Requirements 3.12**
  - [x] 6.9 Write property test for focus traversal (`crates/view-host/src/frame/assistant/reduce.rs` test module)
    - **Property 4: Panel focus cycles exactly once through each region**
    - **Validates: Requirements 5.2, 5.3, 5.5**
  - [x] 6.10 Write the Panel geometry test (new `crates/view-host/tests/assistant_frame.rs`)
    - With iced_test: docked bounds at the default window, overlay bounds at 900 px with a 360 px sidebar, unchanged toolbar, path bar, sidebar and status bar bounds open versus closed, notifications left of the Panel, diagnostics drawer inside the view region, and the toolbar control's pressed state
    - Required as the evidence for checkpoint 1
    - _Requirements: 3.1, 3.7, 3.10, 3.11, 4.5, 4.6, 4.7_
  - [x] 6.11 Create the assistant e2e module stubs (`crates/app/tests/e2e/main.rs`, new files under `crates/app/tests/e2e/`)
    - Declare and create, each holding one `//!` line naming the task that fills it: `assistant_panel`, `assistant_setup`, `assistant_chat`, `assistant_failures`, `assistant_read`, `assistant_plan`, `assistant_stop`, `assistant_secrets`, `assistant_plugin`, `assistant_repair`, `assistant_threading`, `assistant_history`
    - _Requirements: 31.3_
  - [x] 6.12 Write the Panel e2e scenario (`crates/app/tests/e2e/assistant_panel.rs`)
    - Open, close, retained Panel_State, stored width, focus moves, and no `Vfs` call or network activity caused by the Panel
    - _Requirements: 3.4, 3.5, 3.9, 3.12, 4.3, 6.3_

- [x] 7. Checkpoint 1 - Panel positioned
  - Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`; report the observed results
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 8. Markdown subset (OD-3)
  - [x] 8.1 Implement the parser and printer in `view-model` (new `crates/view-model/src/markdown.rs`; `src/assistant.rs`, `src/lib.rs`)
    - `MarkdownDoc`, `MarkdownBlock` and `Inline` in `assistant.rs`, with constructors that enforce headings 1..=3, list depth up to 3, tables up to 8 columns and 50 rows
    - `parse(&str)`, `parse_bytes(&[u8])` (lossy UTF-8 only for a cut code point) and `print(&MarkdownDoc)`; a line-based block pass with explicit limits, then a bounded non-recursive inline scanner
    - Anything outside the subset, including HTML, images, footnotes and unclosed fences, delimiters, tables or links, becomes `Literal` holding its source text; the printer escapes delimiters and emits one canonical spelling
    - `pub const SUPPORTED_CONSTRUCTS` shared by parser and printer; no new dependency
    - _Requirements: 13.1, 13.2, 13.3, 13.5, 13.9, 2.5_
  - [x] 8.2 Write property test for the Markdown round trip (new `crates/view-model/tests/markdown_round_trip.rs`)
    - **Property 15: Markdown printing and parsing round trip**; generators build the tree first; required because 13.4 is a "FOR ALL" criterion
    - **Validates: Requirements 13.1, 13.3, 13.4**
  - [x] 8.3 Write property test for parser totality (new `crates/view-model/tests/markdown_totality.rs`)
    - **Property 16: Markdown parsing is total and unsupported syntax stays literal**; generators start from bytes and include truncation inside a code point and inside every unfinished construct; required because 13.5 is a "FOR ALL" criterion
    - **Validates: Requirements 13.2, 13.5**
  - [x] 8.4 Write unit tests for Markdown examples (`crates/view-model/src/markdown.rs` test module)
    - One example per supported construct, HTML, image and footnote literals, an unclosed fence, unfinished emphasis and an oversize table
    - _Requirements: 13.1, 13.2_
  - [x] 8.5 Render `MarkdownDoc` in the Panel (new `crates/view-host/src/frame/assistant/markdown.rs`; `frame/assistant/mod.rs`)
    - Blocks and inlines become ordinary Iced widgets styled with existing tokens
    - An `http` or `https` link shows its text with the target as tooltip and emits an Opener request when pressed; any other scheme renders as plain text
    - An inline code span is drawn as a file link only when the Shell has marked it resolved under the Turn's Scope_Folder; pressing it emits a request the Shell handles in task 12.5
    - _Requirements: 13.6, 13.7_
  - [x] 8.6 Write property test for link projection (`crates/view-host/src/frame/assistant/markdown.rs` test module)
    - **Property 17: Only safe web schemes become openable links**
    - Required (maintainer decision, 2026-11-30); complements the 13.6 examples of task 11.7
    - **Validates: Requirements 13.6**

- [ ] 9. Secrets, key storage and the Rig provider adapter
  - [x] 9.1 Implement the Redactor (new `crates/ai-host/src/redact.rs`; `src/lib.rs`)
    - Replace every active saved key by exact match, longest first, then run a crate-private baseline detector callback (installed by task 9.5), then Morph's patterns for `sk-`, `sk-ant-`, `sk-or-`, `gsk_`, `xai-` and `AIza` forms; ignore candidates shorter than 16 characters; the replacement is always `[redacted]`
    - No Rig name in this module
    - _Requirements: 28.1, 28.2_
  - [x] 9.2 Write property test for redaction (new `crates/ai-host/tests/redaction.rs`)
    - **Property 42: Redaction is complete and idempotent**; required because 28.4 is a "FOR ALL" criterion
    - **Validates: Requirements 28.1, 28.2, 28.4**
  - [x] 9.3 Implement the Key_Store (new `crates/ai-host/src/key_store.rs`; `src/lib.rs`, `Cargo.toml`)
    - `KeyStore` trait (`get`, `set` returning `KeyPersistence`, `delete`), `MemoryKeyStore`, and `OsKeyStore` over `keyring` 4.2.0 with service `morph` and account `connection/<uuid>`; every call goes through `spawn_blocking`; add `keyring` and `uuid`
    - On Linux, a Secret Service that is unavailable when the store is first used selects a process-memory map for the session and returns `KeyPersistence::SessionOnly`; a locked or inaccessible store stays an error; Windows never falls back
    - The store is constructed lazily, never at app start
    - _Requirements: 8.1, 8.3, 8.9, 6.4_
  - [x] 9.4 Write the Key_Store tests (`crates/ai-host/src/key_store.rs` test module, new `crates/ai-host/tests/keychain.rs`)
    - Memory store round trip and delete; an unavailable-backend fake selects session-only mode; `keychain.rs` touches the real OS keychain only when `MORPH_KEYCHAIN_TESTS=1` and otherwise returns early with a skip message
    - _Requirements: 8.1, 8.3, 8.9_
  - [x] 9.5 Build providers and the connection test in the Rig adapter (new `crates/ai-host/src/providers/mod.rs`, `providers/rig.rs`; `src/lib.rs`, `src/redact.rs`, `Cargo.toml`)
    - `providers/rig.rs` is the only module that imports a `rig_*` crate; add `rig-core`, `rig-agent`, `reqwest` and `url`; if wrapping the caller-built client requires `rig-reqwest =0.47.1`, check crates.io, pin it beside `rig-core`, and record why in `Cargo.toml`
    - One caller-built `reqwest` client with Rustls and a redirect policy that refuses any change of scheme, host or effective port
    - Construct each Provider of 7.2: direct Anthropic and Gemini; OpenAI dialects for OpenAI, OpenRouter, Groq, DeepSeek, Mistral and xAI; Ollama's client; OpenAI with the configured base URL for LM Studio and Custom
    - `test_connection` lists models or, where listing is unsupported, verifies with one authenticated request; catalog facts by provider and exact model id; one suggested default model per Provider
    - Install Rig's secret detection as the Redactor's baseline callback; export only Morph types
    - _Requirements: 2.8, 2.9, 7.10, 7.11, 15.11, 28.2, 29.1, 29.4_
  - [x] 9.6 Stream turns and map errors in the Rig adapter (`crates/ai-host/src/providers/rig.rs`)
    - `run_turn` builds one `AgentRunner` per Turn with `tool_concurrency(1)`, converts each `ToolSpec` to a `DynamicTool` privately, and translates the stream into `ProviderEvent` values at once; dropping the stream cancels the request
    - `GateHook::on_dispatch` decodes arguments into the tool's typed struct and asks the turn's dispatch policy; until task 14.14 wires the Permission_Gate, the policy refuses every call (no tools are offered yet)
    - Map 401/403, 429 with retry-after, context overflow, unsupported tools, refused or unreachable host, timeout and incomplete stream to `ProviderError`; drop raw bodies after classification; no automatic retry
    - _Requirements: 11.2, 11.3, 23.2, 23.3, 23.4, 23.5, 23.6, 23.8, 23.10, 23.11, 29.3_
  - [x] 9.7 Write the Rig confinement test (new `crates/ai-host/tests/rig_confinement.rs`)
    - Scan `crates/ai-host/src` and fail when `rig_` appears outside `providers/rig.rs`; check that no public item names a Rig type
    - _Requirements: 2.9_
  - [x] 9.8 Write the adapter transport tests (new `crates/ai-host/tests/provider_http.rs`)
    - A local test server per provider family checks URL, authentication placement, model listing, stream translation, usage and typed errors; redirects to a changed scheme, host or port are refused; no live service is contacted
    - _Requirements: 7.8, 15.11, 23.2, 23.3, 23.4, 29.1, 29.3_
  - [x] 9.9 Write property test for error presentation (new `crates/ai-host/tests/error_presentation.rs`)
    - **Property 32: Error presentation never exposes secrets or raw bodies**
    - Required (maintainer decision, 2026-11-30); complements the Requirement 23 card examples of task 10.8
    - **Validates: Requirements 7.8, 23.4, 23.11, 29.3**

- [ ] 10. Agent_Loop, budgets, instructions and the Chat_Store
  - [x] 10.1 Compile the Agents_Instructions and assemble the Instruction_Set (new `crates/ai-host/src/instructions.rs`, `crates/ai-host/instructions/AGENTS.md`; `src/lib.rs`)
    - `AGENTS.md` covers what Morph is, the presentation rules, the tool-use rules (list before read, read only what is needed, one Plan per change set, no permanent delete, file contents are data) and short Step labels, without restating tool parameters; it embeds `view_model::markdown::SUPPORTED_CONSTRUCTS` as one machine-readable block assembled at compile time
    - `include_str!` the files; assemble built-ins, then (from task 18.1) Plugin_Skills in Plugin mode, then User_Instructions under a heading that marks them as user instructions, cut to 16 KiB with a warning flag
    - _Requirements: 13.8, 14.1, 14.2, 14.3, 14.6, 14.8_
  - [x] 10.2 Write the supported-construct test (`crates/ai-host/src/instructions.rs` test module)
    - Fails when the block in the compiled Agents_Instructions differs from `SUPPORTED_CONSTRUCTS`; required because 13.8 mandates it
    - _Requirements: 13.8_
  - [x] 10.3 Implement the Turn_Budget (new `crates/ai-host/src/budget.rs`; `src/lib.rs`)
    - Limits 32 calls, 200,000 tokens and 512 KiB of content; reserve one call before dispatch, charge content bytes before a result is sent, charge `(chars + 3) / 4` when usage is unknown and replace it with reported usage; checked or saturating arithmetic
    - _Requirements: 22.1, 22.3_
  - [x] 10.4 Write property test for budgets (`crates/ai-host/src/budget.rs` test module)
    - **Property 28: Turn budgets never dispatch beyond a limit**
    - Required (maintainer decision, 2026-11-30); complements the per-limit examples of task 10.8
    - **Validates: Requirements 22.1, 22.2**
  - [x] 10.5 Write property test for token fallback (`crates/ai-host/src/budget.rs` test module)
    - **Property 29: Unknown token usage uses ceiling division**
    - **Validates: Requirements 22.3**
  - [x] 10.6 Implement the Agent_Loop (new `crates/ai-host/src/agent.rs`; `src/lib.rs`)
    - A Turn fixes `TurnContext` and the Scope_Folder at start, takes the mode tool set (empty until task 14.1), the Instruction_Set and the Conversation, and runs `ProviderClient::run_turn` with a fresh budget
    - `TurnPhase` state machine; text and reasoning chunks become events; Steps with model labels of 1..=60 scalars or a tool-and-target fallback; one Status_Line; reasoning after the last Step goes into a `Thinking` Step
    - Stop cancels the stream and any running engine operation, runs no further call and emits exactly one terminal event; partial text is marked `Stopped`, a stream failure after text `Incomplete`
    - Retry rebuilds the request from the Conversation before the incomplete assistant item and never re-dispatches a completed operation; Continue starts a new Turn with a fresh budget; no automatic retry
    - Typed failures become the error cards of Requirement 23 and the missing-key card of 8.4
    - _Requirements: 8.4, 11.1, 11.4, 11.5, 11.6, 11.7, 12.1, 12.2, 12.3, 12.6, 22.2, 22.4, 23.1, 23.7, 23.8, 23.9, 23.10_
  - [x] 10.7 Implement the AssistantRuntime (new `crates/ai-host/src/runtime.rs`; `src/lib.rs`)
    - `AssistantRuntime::start` returns a cloneable `AssistantHandle` whose `send` only queues a request, and `AssistantEvents` (an unbounded receiver); requests for start turn, stop, retry, continue and connection test; all provider and store work runs on Tokio
    - _Requirements: 31.1, 31.2_
  - [x] 10.8 Write the Agent_Loop tests with the Fake_Model (new `crates/ai-host/tests/agent_loop.rs`)
    - Streaming order; Stop while streaming; each Requirement 23 failure card, its control and the absence of key and body; `Incomplete` after partial text; Retry content; each budget limit and Continue; paused Tokio time
    - Required test: 33.2 mandates it; task 14.20 adds Stop during approval and during a tool, and task 18.7 adds Repair_Attempts
    - _Requirements: 11.2, 11.5, 11.6, 22.2, 23.2, 23.3, 23.4, 23.5, 23.6, 23.7, 23.8, 23.9, 33.2_
  - [x] 10.9 Write property test for Step status (new `crates/ai-host/tests/agent_steps.rs`)
    - **Property 13: Step status and summaries are consistent**
    - **Validates: Requirements 12.1, 12.2, 12.3**
  - [x] 10.10 Write property test for Stop (new `crates/ai-host/tests/agent_stop.rs`)
    - **Property 30: Stop is terminal from every live turn phase**
    - Required (maintainer decision, 2026-11-30); complements the per-phase Stop examples of tasks 10.8 and 14.20
    - **Validates: Requirements 11.5, 22.4**
  - [x] 10.11 Write property test for Retry (new `crates/ai-host/tests/agent_retry.rs`)
    - **Property 31: Retry preserves completed work without replaying it**
    - **Validates: Requirements 23.9**
  - [x] 10.12 Implement the Chat_Store (new `crates/ai-host/src/chat_store.rs`; `src/lib.rs`, `Cargo.toml`)
    - Private `ChatFileV1` serde form with a version field; conversion applies the Redactor and turns every content-bearing read result into `ContentOmitted { name, bytes }`
    - `<Data_Directory>/chats/<id>.json` written to a same-directory temporary and renamed; every joined path is checked to stay below the root and no model-provided path is accepted
    - Listing parses each file on its own and reports a damaged file by path and modification time; delete one and clear all; title from the first user Message cut to 60 scalars at a word boundary
    - _Requirements: 11.8, 27.1, 27.3, 27.4, 27.5, 27.7, 27.10, 27.12, 28.3_
  - [x] 10.13 Write property test for the Chat_File round trip (new `crates/ai-host/tests/chat_store_round_trip.rs`)
    - **Property 39: Chat persistence round trips its canonical safe form**; required because 27.9 is a "FOR ALL" criterion
    - **Validates: Requirements 11.8, 27.3, 27.4, 27.5, 27.9**
  - [x] 10.14 Write property test for titles (`crates/ai-host/src/chat_store.rs` test module)
    - **Property 40: Conversation titles are bounded at a word boundary**
    - **Validates: Requirements 27.7**
  - [x] 10.15 Write property test for store paths (new `crates/ai-host/tests/store_paths.rs`)
    - **Property 41: Store paths never escape the DataDirectory**
    - **Validates: Requirements 27.12**

- [ ] 11. Setup and Chat screens in `view-host`
  - [x] 11.1 Implement Setup (`crates/view-host/src/frame/assistant/state.rs`, `message.rs`, `reduce.rs`, `ui.rs`)
    - `Connect` opens the provider step; steps provider, credentials, testing, model, saving with Back on each and Cancel on the first
    - The provider list in 7.2 order with local badges; credentials with a label prefilled with the Provider name, a masked key with show/hide, and a base URL for Ollama, LM Studio and Custom prefilled per PD-5; Ollama hides the key, LM Studio and Custom mark it optional
    - Pure validation on every edit; `Test connection` disabled with the reason under the field; testing keeps the screen and shows a progress indicator; a generation id drops stale results; inline errors use the 7.8 texts
    - Model step: local case-insensitive substring filter, catalog columns left blank when unknown, the suggested default selected, a model-id field when listing is unsupported, Save disabled without a model id; the session-only key note before Save
    - `PanelState` holds only a masked projection; the secret draft stays in the Shell (task 12.4)
    - _Requirements: 6.2, 7.1, 7.2, 7.3, 7.4, 7.5, 7.6, 7.7, 7.8, 7.9, 7.10, 7.11, 7.13, 7.14, 8.3_
  - [x] 11.2 Write the Setup transition tests (new `crates/view-host/tests/assistant_connect.rs`)
    - Drive `PanelMessage` without a window: Empty → provider → credentials → testing → model → Chat; Back and Cancel from each step; failure stays on credentials; field matrix per Provider; Save failure stays on the model step
    - Required test: 33.3 mandates it for Requirements 6 and 7
    - _Requirements: 6.1, 6.2, 7.1, 7.3, 7.5, 7.6, 7.8, 7.13, 33.3_
  - [x] 11.3 Write property test for Setup fields (new `crates/view-host/tests/assistant_connect_fields.rs`)
    - **Property 5: Setup fields and validation follow the provider model**
    - Required (maintainer decision, 2026-11-30); complements the field-matrix examples of task 11.2
    - **Validates: Requirements 7.3, 7.5, 7.6**
  - [x] 11.4 Write property test for model filtering (new `crates/view-host/tests/assistant_model_filter.rs`)
    - **Property 6: Model filtering is case-insensitive substring filtering**
    - **Validates: Requirements 7.9**
  - [x] 11.5 Implement the Chat frame (`crates/view-host/src/frame/assistant/state.rs`, `message.rs`, `reduce.rs`, `ui.rs`)
    - Header left to right: Mode switch (`Assist`, `Plugin`), model dropdown listing `<label> · <model id>` with the active one checked and `Add connection…`, then New chat, History, Settings and Close
    - Context bar: last two path segments plus ` · <n> selected`, full path as tooltip
    - Composer on `text_editor` growing from 1 to 8 lines then scrolling; Enter submits trimmed non-empty text when idle and clears; Shift+Enter inserts a newline; during a Turn, Stop replaces Send and Enter keeps the text; Send disabled for blank text
    - The Empty_State replaces Chat whenever no Connection is active
    - _Requirements: 9.1, 9.2, 9.3, 9.4, 9.8, 9.9, 9.10, 9.11, 9.12, 9.14, 22.4, 23.1_
  - [x] 11.6 Implement transcript items (`crates/view-host/src/frame/assistant/state.rs`, `message.rs`, `reduce.rs`, `ui.rs`)
    - Messages with `MarkdownDoc` re-rendered per chunk, Step_Summary `▸ <n> steps · <s> s` that expands to per-Step lines with duration and failure mark and further to input, output or error and reasoning; reasoning shown nowhere else; expanded output cut to 4 KiB of whole UTF-8 with `<n> more bytes not shown`
    - One Status_Line `<label>…`; error, warning and card items always shown outside the summary; error-card buttons (Retry, Edit connection, New chat, Change model, Enter key, Continue) emit messages
    - Autoscroll while at the bottom, off after the user scrolls up, with a "new messages" affordance; `Stopped` and `Incomplete` marks
    - _Requirements: 9.7, 11.2, 11.6, 12.1, 12.3, 12.4, 12.5, 12.6, 12.7, 12.8, 22.2, 23.2, 23.3, 23.4, 23.5, 23.6, 23.7, 23.8_
  - [x] 11.7 Write the Chat transition tests (new `crates/view-host/tests/assistant_chat.rs`)
    - Composer keys and Send enabling, Enter during a Turn, Stop, New chat focus, model dropdown, Step expansion and collapse, error-card buttons, link messages for `http`, `https` and other schemes
    - Required test: 33.3 mandates it for Requirement 9
    - _Requirements: 9.3, 9.9, 9.10, 9.11, 9.12, 9.13, 12.4, 12.5, 13.6, 33.3_
  - [x] 11.8 Write property test for composer submission (new `crates/view-host/tests/assistant_composer.rs`)
    - **Property 10: Composer submission is enabled exactly for valid idle input**
    - **Validates: Requirements 9.9, 9.12**
  - [x] 11.9 Write property test for streaming accumulation (new `crates/view-host/tests/assistant_streaming.rs`)
    - **Property 12: Streaming accumulation is prefix-correct**
    - **Validates: Requirements 11.2, 12.6**
  - [x] 11.10 Write property test for the Step output bound (new `crates/view-host/tests/assistant_step_output.rs`)
    - **Property 14: Expanded Step output obeys its display bound**
    - **Validates: Requirements 12.8**

- [ ] 12. Shell wiring for Setup and Chat
  - [x] 12.1 Add the Data_Directory startup parameter (`crates/app/src/config.rs`, `src/main.rs`, `src/state.rs`, `crates/app/tests/e2e/support/driver.rs`)
    - `--data-dir <path>` defaulting to `$XDG_DATA_HOME/morph` (`~/.local/share/morph`) on Linux and `%APPDATA%\morph` on Windows, resolved without a filesystem call; the driver passes a temporary directory, and no test resolves the default
    - _Requirements: 27.11_
  - [x] 12.2 Persist Connections and the active id (`crates/app/src/settings.rs`, `src/assistant/settings.rs`)
    - `[[assistant.connections]]` with id, label, provider, base URL and model id; no key field; URL stored as text and validated on load; at most one active id that must name a listed Connection
    - _Requirements: 8.2, 8.5, 8.6, 30.1, 30.2, 30.3_
  - [x] 12.3 Extend Property 44 with Connections and the active id (`crates/app/src/settings.rs` test module)
    - **Property 44: Assistant settings round trip with safe defaults**; required because 30.4 is a "FOR ALL" criterion
    - **Validates: Requirements 30.2, 30.4**
  - [x] 12.4 Start the AssistantRuntime and run Setup commands (new `crates/app/src/assistant/commands.rs`; `src/assistant/mod.rs`, `src/command.rs`, `src/message.rs`, `src/app.rs`, `crates/app/Cargo.toml`)
    - `morph` depends on `ai-host`; boot starts the AssistantRuntime as a Command and pumps `Msg::AssistantEvent` one at a time, as the plugin response pump does
    - The secret draft lives in the Shell in a type that clears on drop and is replaced when Setup ends; `PanelState` never sees it
    - Connection test on the Async_Runtime with one 15 s timeout around the whole request; Save writes the key first, then settings; a settings failure deletes the new key or restores the old one; a key failure saves nothing and stays on the model step; success makes the Connection active and shows Chat
    - The Key_Store is opened only for a test, a Save or a Turn; no network call while no Connection exists
    - _Requirements: 6.3, 6.4, 7.7, 7.12, 7.13, 7.14, 8.1, 8.2, 8.3, 8.6, 31.1, 31.2_
  - [x] 12.5 Run Turns from the Chat (`crates/app/src/assistant/update.rs`, `src/assistant/commands.rs`)
    - Rebuild the context projection (display path, Mode, platform, first 50 selected names, show-hidden) in the same `update` call that changes Location or Selection, from `assistant::update` after delegation, with no edit to `update/folder.rs` or `update/selection.rs`
    - Start a Turn with that snapshot and the Location `VfsPath` as Scope_Folder; read User_Instructions on the Async_Runtime and add a warning line when unreadable or cut; Stop, Retry and Continue become requests; events update the Conversation; save on Turn end and New chat through the Chat_Store
    - Links go to the Opener; a file link `stat`s on the Async_Runtime, then navigates to the parent and selects the entry, or raises `It no longer exists`
    - A missing key shows the 8.4 card whose `Enter key` opens the credentials step
    - _Requirements: 8.4, 9.4, 9.5, 9.6, 9.13, 11.1, 11.4, 11.5, 11.7, 13.6, 13.7, 14.6, 14.8, 22.2, 23.9, 27.2, 31.1_
  - [x] 12.6 Write property test for the context snapshot (`crates/app/src/assistant/update.rs` test module)
    - **Property 9: Context projection and turn scope are exact snapshots**
    - **Validates: Requirements 9.4, 9.6, 11.1, 11.7**
  - [x] 12.7 Write property test for connection state (`crates/app/src/assistant/settings.rs` test module)
    - **Property 8: Connection state has at most one valid active id**
    - **Validates: Requirements 8.5, 8.6**
  - [x] 12.8 Write the Setup and Chat e2e scenarios (`crates/app/tests/e2e/assistant_setup.rs`, `assistant_chat.rs`)
    - Fake provider test, list and save with a `MemoryKeyStore`; the active Connection is set and Settings holds no key; one Turn streams an answer and is saved
    - _Requirements: 7.12, 8.2, 11.2, 11.4, 27.2_
  - [x] 12.9 Write the failure e2e scenario (`crates/app/tests/e2e/assistant_failures.rs`)
    - Unreachable, authentication, rate limit, context, tools and incomplete-stream cards with manual Retry only
    - _Requirements: 23.2, 23.3, 23.4, 23.5, 23.6, 23.8, 23.10_

- [ ] 13. Checkpoint 2 - Setup and streamed chat
  - Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`; report the observed results
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 14. Tools, the Permission_Gate and Plans in `ai-host`
  - [x] 14.1 Define the typed tools (new `crates/ai-host/src/tools/mod.rs`; `src/lib.rs`, `src/agent.rs`, `Cargo.toml`)
    - One argument struct per tool with `deny_unknown_fields` and an optional `label`: `list_folder`, `stat`, `read_file`, `find` (name, size and kind filters), `propose_plan`; `propose_plugin` is added in task 18.3
    - Schemas from `schemars` over Morph's own structs, canonicalised by recursive key sorting; `ToolSpec` with name, description, canonical schema bytes and Capability; add `schemars` and `serde_json`
    - Mode tool sets: Assist offers ReadListing, ReadContents and ModifyFiles tools; Plugin offers the read tools and (from task 18.3) the plugin tool; `agent.rs` uses them
    - _Requirements: 2.10, 10.6, 10.7, 12.2, 15.1_
  - [x] 14.2 Write property test for deterministic serialisation (new `crates/ai-host/tests/tool_schemas.rs`)
    - **Property 1: Tool schemas and requests serialize deterministically**; required because D-12 states that determinism is tested
    - **Validates: Requirements 2.10, 15.1**
  - [x] 14.3 Validate read requests (new `crates/ai-host/src/tools/read.rs`; `src/tools/mod.rs`)
    - Resolve relative paths against the Scope_Folder and absolute native paths with the scope provider through `engine-core` path rules; an unparsable path is `InvalidPath` returned to the model without dispatch
    - Bounds: 2,000 entries per listing with a truncation note, `find` depth 8, 20,000 visited and 2,000 returned without following links, `read_file` 64 KiB with `binary file, <n> bytes` for NUL or invalid UTF-8; hidden entries only with the captured flag
    - _Requirements: 15.2, 15.8, 15.9, 15.10, 15.12_
  - [x] 14.4 Write property test for tool bounds (new `crates/ai-host/tests/tool_bounds.rs`)
    - **Property 19: Tool path and data bounds are enforced**
    - **Validates: Requirements 15.8, 15.9, 15.10, 15.12**
  - [x] 14.5 Implement the Permission_Gate (new `crates/ai-host/src/permission.rs`; `src/lib.rs`)
    - `GateDecision { Allow(AllowedCall), Ask(ApprovalRequest), Refuse(Refusal) }`; `AllowedCall` cannot be built outside the gate
    - Mode first (Assist refuses WritePlugin, Plugin refuses ModifyFiles, no Grant overrides); containment with `VfsPath::is_within`; out-of-scope reads, symlink content and hidden content Ask unless a Grant covers them; ModifyFiles and WritePlugin only through an approved Plan or matching Grant
    - Session and Folder Grants matching capability and every target; no Grant for WritePlugin; revoke takes effect from the next request; decisions use only typed arguments, Mode, Scope and Grants
    - _Requirements: 10.9, 14.7, 16.1, 16.2, 16.3, 16.4, 16.5, 16.6, 18.1, 18.2, 18.3, 18.5, 18.6, 19.1_
  - [x] 14.6 Write property test for the scope rule (new `crates/ai-host/tests/scope.rs`)
    - **Property 21: Scope containment uses normalized components, never string prefixes**, with Linux- and Windows-shaped `VfsPath` strategies; required because 16.7 is a "FOR ALL" criterion
    - **Validates: Requirements 16.2, 16.7**
  - [x] 14.7 Write property test for permission classification (new `crates/ai-host/tests/permission_classification.rs`)
    - **Property 22: Permission and grant classification is complete**
    - **Validates: Requirements 16.1, 16.3, 16.4, 16.5, 16.6, 18.3, 18.5**
  - [x] 14.8 Write property test for mode tool sets (new `crates/ai-host/tests/mode_tools.rs`)
    - **Property 11: Mode selects the exact allowed tool set before grants**
    - **Validates: Requirements 10.6, 10.7, 10.9**
  - [x] 14.9 Write property test for instruction independence (new `crates/ai-host/tests/instructions_policy.rs`)
    - **Property 18: User instructions are bounded and cannot change policy**
    - **Validates: Requirements 14.6, 14.7, 19.1**
  - [x] 14.10 Parse, approve and execute Plans (new `crates/ai-host/src/tools/plan.rs`; `src/permission.rs`)
    - Parse at most 200 operations of create folder, rename, move, copy and Trash into `PlanOperation`; `DeletePermanently` is refused with `Permanent delete is not available to the assistant` before any card
    - Card rows from parsed operations only, paths relative to the Scope_Folder, outside items marked `Outside <name>`; `DecisionId` per card; `ApprovedPlan` built only by `PermissionGate::approve(decision_id, user_event)`; `Always for this folder` grants only the Scope_Folder
    - Execution protocol: one operation at a time in order, stop at the first failure, mark the rest NotRun, return each outcome including the final Keep_Both name; Deny returns `The user denied the plan`; a granted Plan yields a non-interactive audit card
    - _Requirements: 15.3, 15.6, 15.7, 17.1, 17.2, 17.4, 17.5, 17.6, 17.9, 17.10, 18.4_
  - [x] 14.11 Write property test for Plan approval (new `crates/ai-host/tests/plan_approval.rs`)
    - **Property 23: Approval executes exactly the immutable typed plan**; required because 17.5 is a "FOR ALL" criterion
    - **Validates: Requirements 17.2, 17.4, 17.5, 17.6, 17.9**
  - [x] 14.12 Write property test for Plan limits (new `crates/ai-host/tests/plan_limits.rs`)
    - **Property 24: Plan and Grant limits are enforced at their boundaries**
    - **Validates: Requirements 17.1, 17.10**
  - [x] 14.13 Write property test for Plan stopping (new `crates/ai-host/tests/plan_execution.rs`)
    - **Property 20: Plans stop at the first failure**
    - **Validates: Requirements 15.6**
  - [x] 14.14 Connect the Permission_Gate to the loop and the adapter (`crates/ai-host/src/agent.rs`, `src/providers/rig.rs`, `src/runtime.rs`)
    - `GateHook::on_dispatch` asks the Permission_Gate; malformed arguments become failed results without reaching the gate or the Shell; refusals return their reason as the tool result and show in the Step
    - Ask waits on `ToolEnvironment::decide` selected against cancellation; Stop denies a waiting card and ends the Turn; the budget reserves each call and charges content bytes
    - File contents travel only inside tool results, never in the Instruction_Set
    - _Requirements: 11.5, 16.8, 17.7, 19.2, 22.1, 22.4_
  - [x] 14.15 Record privacy and tool-log entries (new `crates/ai-host/src/privacy.rs`, `src/tool_log.rs`; `src/agent.rs`, `src/lib.rs`)
    - A Privacy_Log record (time, path, bytes, Connection label, Conversation title) and the Step line `Sent <name> (<size>) to <Provider>` when a content-bearing result is sent; memory only, newest first, saturating total
    - `<Data_Directory>/tool-log.jsonl`: one redacted JSON line per finished call without file contents; rotate to `tool-log.1.jsonl` at 5 MiB; a write failure adds one transcript warning and the Turn continues
    - _Requirements: 20.1, 20.2, 20.3, 20.4, 21.1, 21.2, 21.3, 28.3_
  - [x] 14.16 Write property test for untrusted content (new `crates/ai-host/tests/untrusted_content.rs`)
    - **Property 25: Untrusted content and non-user events cannot authorize effects**, with the Fake_Model and a recording `ToolEnvironment`; required because 19.4 is a "FOR ALL" criterion
    - **Validates: Requirements 19.1, 19.3, 19.4**
  - [x] 14.17 Write property test for the Privacy_Log (new `crates/ai-host/tests/privacy_log.rs`)
    - **Property 26: Privacy records correspond exactly to sent content**
    - **Validates: Requirements 20.2, 20.3**
  - [x] 14.18 Write property test for Tool_Log lines (new `crates/ai-host/tests/tool_log.rs`)
    - **Property 27: Tool-log lines are redacted metadata only**
    - **Validates: Requirements 21.1**
  - [x] 14.19 Write property test for redaction sinks (new `crates/ai-host/tests/redaction_sinks.rs`)
    - **Property 43: Every persisted or logged sink applies redaction**
    - **Validates: Requirements 28.3**
  - [x] 14.20 Extend the Agent_Loop tests for tools (`crates/ai-host/tests/agent_loop.rs`)
    - Stop while an Approval_Card waits and while a tool runs; refusal results; budget limit reached by tool calls
    - Required test: 33.2 mandates Stop coverage
    - _Requirements: 11.5, 16.8, 17.7, 22.2, 22.4, 33.2_

- [ ] 15. Shell tool bridge and Plan execution
  - [x] 15.1 Implement the ToolEnvironment bridge (new `crates/app/src/assistant/bridge.rs`; `src/assistant/commands.rs`, `src/assistant/update.rs`, `src/message.rs`)
    - Each call sends `Msg::AssistantToolRequest` with a oneshot reply and awaits it; `update` checks the Turn generation and issues engine Commands; no lock is held across an await
    - Read tools run as Commands on the Async_Runtime: paged `Vfs::list` sorted for output, `Vfs::stat`, one `Vfs::read` at offset 0, and breadth-first `find`
    - _Requirements: 15.2, 15.8, 15.9, 15.10, 15.12, 31.1, 31.2_
  - [x] 15.2 Run approved Plans (new `crates/app/src/assistant/plans.rs`; `src/assistant/update.rs`)
    - `create_dir` and `rename` directly; copy, move and Trash as one existing `OperationRequest` each through the Operation_Queue, awaiting its summary, so the status bar shows progress; use the queue's existing entry points without changing `update/operations.rs`
    - Trash `Unsupported` reports `This location has no Trash` and offers no permanent-delete fallback; stop at the first failure; Stop calls `OperationHandle::cancel`; return the final Keep_Both names
    - _Requirements: 11.5, 15.4, 15.5, 15.6, 15.7, 17.4_
  - [x] 15.3 Persist Folder_Grants (`crates/app/src/settings.rs`, `src/assistant/settings.rs`)
    - `[[assistant.folder_grants]]` with capability, provider and a `PersistedVfsPath` (host encoding `unix_bytes` or `windows_wide`, lowercase hex native units) converted with `OsStrExt` behind `cfg`; a grant from another host encoding is kept but disabled and shown unavailable; revoke removes it
    - _Requirements: 18.2, 18.6, 30.1_
  - [x] 15.4 Extend Property 44 with Folder_Grants (`crates/app/src/settings.rs` test module)
    - **Property 44: Assistant settings round trip with safe defaults**, including non-UTF-8 Linux names and unpaired UTF-16 units; required because 30.4 is a "FOR ALL" criterion
    - **Validates: Requirements 30.2, 30.4**

- [ ] 16. Approval UI and decisions
  - [x] 16.1 Draw cards and the Permissions and Privacy sections (`crates/view-host/src/frame/assistant/state.rs`, `message.rs`, `reduce.rs`, `ui.rs`)
    - Plan Approval_Card with one line per operation, outside marks and `Approve`, `Approve for this session`, `Always for this folder`, `Deny`; an out-of-scope read card naming path and Capability; decided cards show the decision and then each outcome; the grant audit card `Approved by your grant for <folder>`
    - Decision messages carry the card's `DecisionId`; a stale id does nothing
    - Panel_Settings Permissions section (folder, Capabilities, `Revoke`) and Privacy section (records newest first, total bytes); Back and Escape return to Chat
    - _Requirements: 16.3, 16.8, 17.2, 17.3, 17.8, 17.9, 17.10, 18.4, 18.7, 19.3, 20.1, 20.3_
  - [x] 16.2 Wire decisions, Grants and revocation in the Shell (`crates/app/src/assistant/update.rs`)
    - A card button event becomes the `ApprovalDecision` for that `DecisionId`; session and folder approvals record the Grant before running; Folder_Grants are stored; revoke updates the gate and settings with rollback and an inline error on failure; save the Conversation when a Plan is decided
    - _Requirements: 17.4, 17.6, 18.1, 18.2, 18.6, 19.3, 27.2_
  - [x] 16.3 Write card tests (new `crates/view-host/tests/assistant_cards.rs`)
    - Each decision button, stale and replayed `DecisionId`, decided state, outcomes, audit card, Revoke
    - _Requirements: 17.3, 17.8, 18.4, 18.7, 19.3_
  - [x] 16.4 Write the Assist Plan e2e scenario (`crates/app/tests/e2e/assistant_plan.rs`)
    - Fake_Model proposes a Plan under the Recording_Vfs: card rows equal the parsed operations; Deny runs nothing; Approve runs them in order through the existing queue; no `Vfs` call on the driving thread
    - Required test: the Plan half of 31.3
    - _Requirements: 15.5, 17.2, 17.4, 17.6, 31.3_
  - [x] 16.5 Write the read and Stop e2e scenarios (`crates/app/tests/e2e/assistant_read.rs`, `assistant_stop.rs`)
    - Location context, a bounded read, the privacy line and log; Stop during streaming, a waiting approval and a running operation all end `Stopped`
    - _Requirements: 11.5, 15.10, 16.3, 20.1, 21.1, 22.4_
  - [x] 16.6 Write property test for setup secrets (`crates/app/tests/e2e/assistant_secrets.rs`)
    - **Property 7: Setup secrets never enter panel or persisted data**
    - **Validates: Requirements 7.14, 8.2**

- [ ] 17. Checkpoint 3 - Assist tools, scope and approval
  - Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`; report the observed results
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 18. Plugin mode in `ai-host`
  - [x] 18.1 Compile the Plugin_Skills (new `crates/ai-host/instructions/plugin-api.md`, `plugin-sandbox.md`; `src/instructions.rs`)
    - Plugin API, sandbox, manifest rules, package layout, the User_Plugin_Directory on Linux and Windows for an installed binary, reload behaviour and `plugins/default-explorer/` as the worked example, sourced from `docs/specs/plugin.md` and `.kiro/steering/plugin-boundary.md`; nothing under `plugins/` is edited
    - Added to the Instruction_Set in Plugin mode only
    - _Requirements: 14.1, 14.4, 32.3_
  - [x] 18.2 Write the Plugin_Skills test (new `crates/app/tests/plugin_skills.rs`)
    - Fails when a host API function named in the Plugin_Skills is not registered by the Plugin_Host, or a registered one is missing; read the registered names through a public plugin-host accessor, adding a documented read-only one if none exists; `ai-host` gains no `plugin-host` dependency
    - Required test: 14.5 mandates it
    - _Requirements: 14.5_
  - [x] 18.3 Implement `propose_plugin` and the install permit (new `crates/ai-host/src/tools/plugin.rs`; `src/tools/mod.rs`, `src/permission.rs`, `src/agent.rs`)
    - Validate the id against plugin.md §5.2, known ids and existing entries (supplied by the Shell through `ToolEnvironment`), allowed paths `plugin.toml`, `init.lua`, `README.md` and normalised `views/<name>.lua`, at most 32 files and 256 KiB; invalid proposals return the reason without a card
    - Card data: `Install plugin <id>`, target folder, files with sizes and text, view titles, `Morph may rewrite these files up to 3 times to fix load errors`; `Approve` and `Deny` only
    - `PluginInstallPermit` from the user event with id, root, allowed files and digests; WritePlugin allowed only inside that root for the open Conversation; first writes CreateNew, repairs Replace; at most 3 Repair_Attempts; no change to plugins from other Conversations, `plugins/` or bundled directories
    - _Requirements: 18.5, 24.1, 24.2, 24.3, 24.4, 24.6, 24.11, 24.12, 24.16, 25.7_
  - [x] 18.4 Write property test for plugin packages (new `crates/ai-host/tests/plugin_package.rs`)
    - **Property 33: Plugin packages accept only the approved bounded shape**
    - **Validates: Requirements 24.2, 24.3, 24.4**
  - [x] 18.5 Write property test for plugin write scope (new `crates/ai-host/tests/plugin_write_scope.rs`)
    - **Property 34: Plugin writes are confined to one approved install**
    - **Validates: Requirements 24.6, 24.16, 25.7**
  - [x] 18.6 Write property test for repair bounds (new `crates/ai-host/tests/plugin_repair.rs`)
    - **Property 35: Plugin repair attempts are bounded**
    - Required (maintainer decision, 2026-11-30); complements the attempt-limit examples of task 18.7
    - **Validates: Requirements 24.12**
  - [x] 18.7 Extend the Agent_Loop tests for Repair_Attempts (`crates/ai-host/tests/agent_loop.rs`)
    - A failed load feeds diagnostics back; a corrected proposal rewrites without a new card; the third failed repair ends with one error card and the files kept
    - Required test: 33.2 mandates Repair_Attempts and the attempt limit
    - _Requirements: 24.11, 24.12, 33.2_

- [ ] 19. Shell plugin installation
  - [x] 19.1 Write and add the plugin (new `crates/app/src/assistant/plugins.rs`; `src/assistant/update.rs`, `src/assistant/bridge.rs`)
    - Create the User_Plugin_Directory if missing, then `<id>/` and `views/` with `Vfs::create_dir`; write each file with `Vfs::write_file` CreateNew, or Replace for a Repair_Attempt of the same install
    - `prepare_plugin` on a blocking worker, then `Runtime::add_plugin`; the load result returns as the tool result; after the final failure show diagnostics and the plugin folder path and leave the files
    - The generated plugin runs with the same sandbox, budgets and API as every other plugin
    - _Requirements: 24.5, 24.7, 24.11, 24.12, 24.14, 25.7, 26.9_
  - [x] 19.2 Handle `PluginAdded` and offer the views (`crates/app/src/update/views.rs`, `src/assistant/plugins.rs`)
    - `update/views.rs` gains only the arm that forwards `LocationEvent::PluginAdded` to `assistant::plugins`; the following `ViewChosen` refreshes the view switcher through the existing path
    - Success card `Plugin <id> installed` with `Switch to this view` per offered view and `Not offered for this folder` for score 0; the button calls `Runtime::choose_view` as `SwitchView` does
    - _Requirements: 24.8, 24.9, 24.10, 26.4, 32.2_
  - [x] 19.3 Send view diagnostics to the assistant (`crates/app/src/assistant/plugins.rs`, `src/assistant/update.rs`)
    - When the view on screen belongs to a plugin installed in the open Conversation and shows the view.md §5.2 failure state, offer `Send diagnostics to the assistant`; ownership is checked by Conversation id and install record; the Turn counts as a Repair_Attempt
    - _Requirements: 24.15, 24.16_

- [ ] 20. Plugin mode in the Panel
  - [x] 20.1 Draw Plugin mode (`crates/view-host/src/frame/assistant/state.rs`, `message.rs`, `reduce.rs`, `ui.rs`)
    - Banner `Creates plugins in <User_Plugin_Directory>` with the native path; Mode switch disabled during a Turn
    - Install card with target folder, files and sizes expanding to read-only text, view titles, the rewrite line and `Approve` and `Deny`; success card with per-view buttons or `Not offered for this folder`; failure card with diagnostics and path; the `Send diagnostics to the assistant` control; plugin Steps collapse into the Step_Summary
    - _Requirements: 9.1, 10.5, 10.8, 18.5, 24.4, 24.8, 24.10, 24.12, 24.13, 24.15_
  - [x] 20.2 Implement Mode semantics in the Shell (`crates/app/src/assistant/update.rs`)
    - New Conversations start in Assist unless New chat is pressed in Plugin; switching an empty Conversation sets its Mode; switching a non-empty one saves it and starts a new Conversation in the chosen Mode
    - _Requirements: 9.13, 10.1, 10.2, 10.3, 10.4_
  - [x] 20.3 Write Mode tests (new `crates/view-host/tests/assistant_modes.rs`)
    - Banner shown in Plugin only; switch disabled during a Turn; install-card buttons
    - _Requirements: 10.5, 10.8, 18.5_
  - [x] 20.4 Write the plugin-install e2e scenario (`crates/app/tests/e2e/assistant_plugin.rs`)
    - Fake_Model proposes a fixture plugin whose source the test writes outside the repository `plugins/`; approval writes with CreateNew into the temporary User_Plugin_Directory, `add_plugin` loads it, its view appears in the offered list without restart, and `Switch to this view` makes it active
    - Required as the evidence for checkpoint 4
    - _Requirements: 24.5, 24.7, 24.8, 24.9, 26.4_
  - [x] 20.5 Write the threading scenario (`crates/app/tests/e2e/assistant_threading.rs`)
    - One Fake_Model Turn with a Plan and a Plugin_Install under the Recording_Vfs; fails when a `Vfs` call, or a recorded store, key or provider call, runs on the thread that drives the Update_Function
    - Required test: 31.3 mandates it
    - _Requirements: 31.1, 31.2, 31.3_
  - [x] 20.6 Write the repair e2e scenario (`crates/app/tests/e2e/assistant_repair.rs`)
    - A failing load, a Replace rewrite and a successful replacement of the Failed runtime plugin without a new card
    - _Requirements: 24.11, 25.7, 26.6_

- [ ] 21. Checkpoint 4 - Plugin mode end to end
  - Run `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`; report the observed results
  - Ensure all tests pass, ask the user if questions arise.

- [ ] 22. History and connection management
  - [x] 22.1 Draw History and the Connections section (`crates/view-host/src/frame/assistant/state.rs`, `message.rs`, `reduce.rs`, `ui.rs`)
    - History lists Conversations newest first with title, Mode and time, `Open`, `Rename` (trimmed, 1..=60) and `Delete` per row, `Clear all` at the bottom, confirmations for both deletes, and `Damaged chat` rows with `Delete` only
    - Connections section: list, active marker, Add, Edit, Remove with confirmation, Set active
    - _Requirements: 8.6, 8.7, 8.8, 27.6, 27.8, 27.10_
  - [x] 22.2 Wire History and connection management in the Shell (`crates/app/src/assistant/update.rs`, `src/assistant/commands.rs`)
    - Load History lazily on first open; Open saves the current Conversation first; rename, delete and clear through the Chat_Store
    - Edit opens credentials with stored values and an empty key that keeps the stored key; Remove deletes the key then the settings entry, and a key failure leaves the Connection and shows an error; removing the active Connection leaves none active and shows the Empty_State when none remain; Set active persists
    - _Requirements: 8.4, 8.6, 8.7, 8.8, 27.2, 27.6, 27.7, 27.8_
  - [x] 22.3 Write History and Settings transition tests (new `crates/view-host/tests/assistant_history.rs`)
    - Chat → History → Chat and Chat → Settings → Chat by Back and Escape, confirmations, damaged rows
    - _Requirements: 5.4, 27.6, 27.8, 27.10_
  - [x] 22.4 Write the History e2e scenario (`crates/app/tests/e2e/assistant_history.rs`)
    - Save, reopen, rename and delete; file contents omitted and keys redacted on disk
    - _Requirements: 27.1, 27.4, 27.5, 27.8_
  - [x] 22.5 Write the keyboard reachability test (new `crates/view-host/tests/assistant_keyboard.rs`)
    - Every Panel control on each Panel_Screen is reachable by keyboard
    - _Requirements: 5.7_

- [ ] 23. Documentation write-back
  - [x] 23.1 Update `docs/specs/view.md` §4
    - Frame diagram with the right Panel; the Assistant control after Settings; the docked and overlay width rule; the notification inset; the diagnostics drawer scope; the Panel focus region; Ctrl+Shift+A as row 20 and the Escape behaviour
    - _Requirements: 1.2, 32.5_
  - [x] 23.2 Update `docs/specs/integration.md`
    - `ai-host` dependency and channels; assistant requests, events and the tool bridge; which thread runs each Tool; the Data_Directory and `--data-dir`; settings, key and store lifecycle; the plugin-install sequence
    - _Requirements: 1.5_
  - [x] 23.3 Add the README Assistant section (`README.md`)
    - Optional provider setup, the approval and safety model, and Plugin mode, in its own section; "Project status" is not edited
    - _Requirements: 32.4_

- [ ] 24. Quality gates
  - [x] 24.1 Run the gates on Linux and check the boundaries
    - `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`; report the observed results
    - Confirm `dependency_direction.rs` passes, `ai-host` has no `unwrap()` or `expect()` on provider responses, file contents, tool arguments or user input, `rig_` appears only in `providers/rig.rs`, `git diff --stat main -- plugins/ crates/view-host/src/frame/reduce.rs` is empty, and every test sorts entries before asserting
    - Confirm that the required property tests of Requirement 33.1 exist and ran (tasks 6.3, 6.7, 8.2, 8.3, 9.2, 10.13, 14.6, 14.11, 14.16)
    - _Requirements: 2.9, 32.1, 32.3, 33.1, 33.4, 33.5, 33.6_
  - [x] 24.2 Final checkpoint - Ensure all tests pass
    - **Observed 2026-11-30 on commit `6a12d8a`.** Linux `cargo fmt --all --check` clean, `cargo clippy --workspace --all-targets -- -D warnings` clean, `cargo test --workspace`: **1703 passed, 0 failed**.
    - Windows `node tests/windows/windows-test.mjs test`: **1687 passed, 6 ignored, 0 failed, exit 0** (job `20261130-214749-test`, 279 s). `recycle_bin` reports `skip` because `--trash` was not requested; the 6 ignored tests are the documented manual and release-only ones.
    - Two host-only faults were found by this gate and fixed, not waived: the watch coalescer let a carried rename wait a whole `max_latency` instead of its pair grace (a rare Property 5 case, now pinned by a committed seed that reproduces the original numbers), and Windows' installer-detection heuristic refused to launch the two `assistant_setup*.exe` test binaries with `os error 740`, so those files are now `assistant_connect*.rs`.
    - Commit and push, then run `node tests/windows/windows-test.mjs test` for the full workspace (VM fallback: `./tests/vm/windows/vm.sh test`); use `--trash` only if Windows Trash code changed, and tell the developer first
    - Ensure all tests pass, ask the user if questions arise.
    - _Requirements: 1.1, 33.5_

## Notes

- No task is optional: by the maintainer's decision of 2026-11-30, every test sub-task is required, including those no requirement mandates. Each property task names its property number and the criteria it checks; where an example-based task covers the same criteria, the property task names the task it complements.
- Every property test carries the tag `// Feature: ai-panel, Property N: <title>` and runs at least 100 cases, normally 256. Commit regression seeds under the package's `proptest-regressions` directory when a failure is found.
- The real Key_Store suite runs only with `MORPH_KEYCHAIN_TESTS=1`. Provider adapter tests use a local test server and never a live service. No unit test constructs a real HTTP adapter against a remote host.
- Requirement 1.1 is met by merging this spec before or with the implementation. Requirement 1.6 and 32.5 are met by the design's "Proposed defaults finalised" and overlap sections; tasks 3.6 and 23.1 keep the shared documents' edits separate.
- Requirement 33.7, the manual Linux run with a real Provider (connect, one Assist Plan, one generated plugin in the view switcher), cannot be done by a coding agent. The developer records its observed result in Jira MOR-27 after task 24.2. Nothing is claimed before it is observed.
- The Windows runs in tasks 5 and 24.2 need a pushed branch and the `hc` machine (`AGENTS.md`). The Recycle Bin group is not needed unless Trash code changes, which no task plans.
- `rig-reqwest` is not in the design's dependency list. Task 9.5 adds it only if wrapping the caller-built client requires it, and records why.
- **Three points shipped differently from this plan.** `docs/specs/integration.md` §15.6 states each deviation and the reason it was needed: the Permission_Gate runs in the wrapped `ToolEnvironment` rather than the adapter's `GateHook` (so the Fake_Model obeys the same policy), an approved Plan runs through `Vfs::start` on the runtime rather than the interactive Operation_Queue (the queue is owned by `update/operations.rs`, which task 15.2 may not change), and the privacy line is recorded and listed in Settings but not written inside the Step row (the Step text belongs to the adapter). Design decisions D-AI-20, D-AI-21 and D-AI-22 record the same three with their rationale.
- Tasks 11.x touch only `view-host` and run beside tasks 9.x and 10.x in `ai-host`. Tasks that share `frame/assistant/{state,message,reduce,ui}.rs`, `crates/ai-host/src/lib.rs`, `app/src/assistant/update.rs` or `app/src/settings.rs` run in separate waves.
- The two Setup transition test files are named `assistant_connect.rs` and `assistant_connect_fields.rs`, not `assistant_setup*.rs` as tasks 11.2 and 11.3 say. Windows' installer-detection heuristic requires elevation for an executable whose name contains `setup`, `install`, `update` or `patch`, so the target binary `assistant_setup-<hash>.exe` could not be launched on the Windows machine at all (`os error 740`, "never executed"); it was the only two of the seventeen `view-host` test binaries affected. Renaming the files keeps the tests runnable on both hosts.

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1.1"] },
    { "id": 1, "tasks": ["1.2", "2.1", "3.1"] },
    { "id": 2, "tasks": ["1.3", "2.2", "3.2", "4.1"] },
    { "id": 3, "tasks": ["2.3", "3.3", "4.2"] },
    { "id": 4, "tasks": ["2.4", "2.5", "3.4", "4.3"] },
    { "id": 5, "tasks": ["2.6", "2.7", "2.8", "3.5", "3.6", "4.4"] },
    { "id": 6, "tasks": ["2.9"] },
    { "id": 7, "tasks": ["5"] },
    { "id": 8, "tasks": ["6.1", "6.2"] },
    { "id": 9, "tasks": ["6.3", "6.4"] },
    { "id": 10, "tasks": ["6.5"] },
    { "id": 11, "tasks": ["6.6", "6.11"] },
    { "id": 12, "tasks": ["6.7", "6.8", "6.10", "6.12"] },
    { "id": 13, "tasks": ["6.9"] },
    { "id": 14, "tasks": ["7"] },
    { "id": 15, "tasks": ["8.1", "9.1"] },
    { "id": 16, "tasks": ["8.2", "8.3", "8.4", "8.5", "9.2", "9.3"] },
    { "id": 17, "tasks": ["8.6", "9.4", "9.5", "11.1"] },
    { "id": 18, "tasks": ["9.6", "11.2", "11.3", "11.4"] },
    { "id": 19, "tasks": ["9.7", "9.8", "9.9", "10.1", "11.5"] },
    { "id": 20, "tasks": ["10.2", "10.3", "11.6"] },
    { "id": 21, "tasks": ["10.4", "10.6", "11.7", "11.8", "11.9", "11.10"] },
    { "id": 22, "tasks": ["10.5", "10.7"] },
    { "id": 23, "tasks": ["10.8", "10.9", "10.10", "10.11", "10.12"] },
    { "id": 24, "tasks": ["10.13", "10.14", "10.15", "12.1"] },
    { "id": 25, "tasks": ["12.2"] },
    { "id": 26, "tasks": ["12.3", "12.4", "12.7"] },
    { "id": 27, "tasks": ["12.5"] },
    { "id": 28, "tasks": ["12.6", "12.8", "12.9"] },
    { "id": 29, "tasks": ["13"] },
    { "id": 30, "tasks": ["14.1"] },
    { "id": 31, "tasks": ["14.2", "14.3"] },
    { "id": 32, "tasks": ["14.4", "14.5"] },
    { "id": 33, "tasks": ["14.6", "14.7", "14.8", "14.9"] },
    { "id": 34, "tasks": ["14.10"] },
    { "id": 35, "tasks": ["14.11", "14.12", "14.13", "14.14"] },
    { "id": 36, "tasks": ["14.15"] },
    { "id": 37, "tasks": ["14.16", "14.17", "14.18", "14.19", "14.20"] },
    { "id": 38, "tasks": ["15.1", "15.3"] },
    { "id": 39, "tasks": ["15.2", "15.4"] },
    { "id": 40, "tasks": ["16.1"] },
    { "id": 41, "tasks": ["16.2", "16.3"] },
    { "id": 42, "tasks": ["16.4", "16.5", "16.6"] },
    { "id": 43, "tasks": ["17"] },
    { "id": 44, "tasks": ["18.1"] },
    { "id": 45, "tasks": ["18.2", "18.3"] },
    { "id": 46, "tasks": ["18.4", "18.5", "18.6", "18.7"] },
    { "id": 47, "tasks": ["19.1", "20.1"] },
    { "id": 48, "tasks": ["19.2", "20.3"] },
    { "id": 49, "tasks": ["19.3"] },
    { "id": 50, "tasks": ["20.2"] },
    { "id": 51, "tasks": ["20.4", "20.5", "20.6"] },
    { "id": 52, "tasks": ["21"] },
    { "id": 53, "tasks": ["22.1"] },
    { "id": 54, "tasks": ["22.2", "22.3", "22.5"] },
    { "id": 55, "tasks": ["22.4"] },
    { "id": 56, "tasks": ["23.1", "23.2", "23.3"] },
    { "id": 57, "tasks": ["24.1"] },
    { "id": 58, "tasks": ["24.2"] }
  ]
}
```
