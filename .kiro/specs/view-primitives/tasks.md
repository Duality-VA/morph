# Implementation Plan

Feature: view-primitives, Jira MOR-24.

## Overview

The work is all in `view-host`, plus `docs/specs/view.md` and this file.

The order of work:

1. Pure modules: wording, the view-area model, the analysis, drafts and id memory.
2. The Iced view area: renderer, state renderer, overflow guard and session object.
3. The frame overlays: pure modules, reducer wiring, then the overlay UI.
4. Headless tests, the performance check, the Example, the view.md write-back and the
   gates.

The language is **Rust**. Each task leaves `cargo check -p view-host --all-targets`
green.

Do not touch `crates/plugin-host/`, the View_Model schema or
`crates/view-model/tests/dependency_direction.rs`. MOR-21 is changing those in
another worktree (Requirement 1). The one accepted manifest change enables the
existing `iced` `advanced` feature in `crates/view-host/Cargo.toml`, because the
OverflowGuard implements `Widget`; it adds no dependency.

Sub-tasks marked `*` are optional tests. Every task without `*` is implemented.
Property tasks cite a numbered property from the design's Correctness Properties
section and run at least 100 cases, tagged `Feature: view-primitives, Property N`.

## Tasks

- [x] 1. Shared plumbing: icon handles, plugin reference, wording
  - [x] 1.1 Cache one `svg::Handle` per `IconName` in `Assets`
    - Add a private `handles: HashMap<IconName, svg::Handle>` built in `Assets::load`
      from `icon_bytes`, and `pub fn icon_handle(&self, IconName) -> svg::Handle`
    - Leave the frame's `icon_element` unchanged (a design follow-up)
    - Extend `tests/assets.rs`: every `IconName::ALL` value has a handle
    - _Requirements: 3.5, 21.3_
  - [x] 1.2 Add `PluginRef` to `frame::state`
    - Opaque newtype over `String` with `new` and `as_str`, deriving
      `Debug, Clone, PartialEq, Eq, Hash`
    - _Requirements: 1.5_
  - [x] 1.3 Create `view_host::wording` with `cannot_open`, `short_reason` and `name_rule`
    - Implement the three tables of the design exactly, with wildcard arms for later
      `EngineError`, `IoKind` and `NameRule` variants
    - Write control characters as `U+00XX`
    - Never include a path, `Display` text or message field in the output
    - Register the module in `lib.rs` with a `//!` contract doc
    - _Requirements: 10.2, 10.3, 14.9, 14.10, 17.5_
  - [x] 1.4 Unit tests for every wording table row
    - Every `EngineError` variant and every `IoKind` for `cannot_open` and
      `short_reason`
    - Every `NameRule` variant on both `PathStyle`s, including a printable and a
      control `ForbiddenCharacter`
    - _Requirements: 10.4, 14.11_
  - [x]* 1.5 Property test for wording totality and path-freedom
    - **Property 15: Wording is total and path-free**
    - **Validates: Requirements 10.2, 10.3, 14.9**

- [x] 2. View-area model (`view_area::model`)
  - [x] 2.1 Implement `ListingPhase`, `ActiveView`, `ViewFailure`, `ViewAreaState`,
    `LOADING_DELAY`, `resolve` and `first_line_capped`
    - `resolve` follows the design's pseudocode, with `saturating_duration_since` for
      the threshold and a trimmed filter
    - `first_line_capped(text, 200)` cuts at the first line break, then at 200
      characters on a `char_indices` boundary, appending `…` when it cuts
    - Create `view_area/mod.rs` with the module declarations and register
      `view_area` in `lib.rs`
    - _Requirements: 9.1, 10.1, 11.1, 11.5_
  - [x] 2.2 Unit tests for `resolve` and `first_line_capped`
    - One example per state
    - The priority pairs: `Failed` over `ViewFailed`, `ViewFailed` over `Empty`, and
      `Partial` with zero entries gives `Content`
    - 149 ms gives `Blank` and 150 ms gives `Loading`
    - Multi-byte and multi-line reasons for `first_line_capped`
    - _Requirements: 9.1, 11.5_
  - [x] 2.3 Property test for resolution order and the threshold
    - **Property 1: View-area resolution order and threshold**
    - **Validates: Requirements 9.1, 9.9**

- [x] 3. Definition analysis (`view_area::analysis`)
  - [x] 3.1 Implement the analysis types and `analyze` with an explicit stack
    - Types: `Analysis`, `NodeInfo`, `IdEntry`, `IdKind`, `Axis`, `Substitution`,
      `RenderNote`, `RenderNoteKind` and `LimitBreach`
    - `analyze` walks pre-order and stops at more than 5,000 nodes or more than
      32 levels
    - First occurrence owns an id, with `widget_id` `morph.view.<id>`; later
      duplicates get one `DuplicateId` note per id, sorted
    - Record the four substitutions of the design table, with Id_Path text
      `root/i/j` in the notes
    - Set `root_scrolls` when the root is a scrollable or a template
    - No recursion, so arbitrarily deep input cannot overflow the stack
    - _Requirements: 6.2, 6.7, 7.1, 7.2, 7.3, 7.4, 21.2_
  - [x] 3.2 Unit tests
    - Each substitution case, a duplicate id, `root_scrolls`
    - Node counts of 5,000 (ok) and 5,001 (breach), depths of 32 (ok) and 33 (breach)
    - A 100,000-deep chain returns `Depth` without overflowing
    - _Requirements: 6.7, 7.2, 7.4_
  - [x]* 3.3 Property test for deterministic analysis and single id owners
    - **Property 5: Analysis is deterministic and assigns ids once**
    - **Validates: Requirements 6.7, 7.1, 7.3**
  - [x]* 3.4 Property test for limits without recursion
    - **Property 6: Limits are enforced without recursion**
    - **Validates: Requirements 7.4**

- [x] 4. Drafts (`view_area::drafts`)
  - [x] 4.1 Implement `DraftValue` and `Drafts`
    - Methods: `edit`, `reconcile`, `retain`, `shown` and `clear`
    - `reconcile` applies the four-way rule of the design; `sent` is capped at 32,
      oldest dropped
    - Comparing a `Select` value treats `None` as never equal to a `Choice`
    - Unit tests for the typing main flow in the design and the "plugin ignores
      input" case
    - _Requirements: 5.1, 5.2, 5.3, 5.4, 5.5, 5.6, 5.7_
  - [x]* 4.2 Property test for no lost input
    - **Property 2: Drafts never lose input**
    - **Validates: Requirements 5.1, 5.2, 5.3, 5.8**
  - [x]* 4.3 Property test for plugin-set values
    - **Property 3: Plugin-set values win**
    - **Validates: Requirements 5.5, 5.9**
  - [x]* 4.4 Property test for the history bound
    - **Property 4: Draft history is bounded**
    - **Validates: Requirements 5.7**

- [x] 5. Id memory (`view_area::memory`)
  - [x] 5.1 Implement `IdMemory` and `RestoreOp`
    - Methods: `scrolled`, `edited`, `next_definition`, `clear` and `blurred`
    - `next_definition` compares owner ids' kinds and paths with the previous
      analysis
    - It emits `Focus` only for the moved focused input, and `ScrollTo` for moved or
      reappearing scrollables with a recorded offset
    - It drops the focused id when that id leaves the Definition
    - Unit tests for same path, moved input, moved scrollable and reappearing
      scrollable
    - _Requirements: 6.3, 6.4, 6.5, 6.6_
  - [x]* 5.2 Property test for restoring only what moved
    - **Property 12: Restore only what moved**
    - **Validates: Requirements 6.1, 6.4, 6.5**

- [x] 6. Primitive_Renderer (`view_area::render`) and styles
  - [x] 6.1 Add the new style functions to `theme.rs`
    - `primitive_button(palette, ButtonStyle)`, `container_tone(palette, SurfaceTone,
      border)`, `badge(palette, Tone)`, `tone_progress(palette, Tone)`,
      `dialog_card`, `backdrop`, `notification(palette, Tone)` and `drawer`
    - All colours come from the palette (no literals outside `theme.rs`)
    - Make `col`, `px`, `space` and `BOLD` in `frame/ui.rs` `pub(crate)` for reuse
    - _Requirements: 1.6, 2.2, 3.3, 3.4, 4.1_
  - [x] 6.2 Implement `Cx` and the recursive `node` renderer
    - One fixed widget shape per variant (design table), whatever the property values
    - Borrow text from the Definition; icons come from `assets.icon_handle`
    - Read substitutions and widget ids from `NodeInfo` by pre-order index, and show
      drafts in place of Definition values for draft owners
    - Messages carry `(generation, node)`; `on_press`, `on_input` and `on_submit`
      are attached only when the action exists
    - `on_scroll` only on id-owning scrollables
    - A `Choice<'a>` wrapper with `Display` drives `pick_list`
    - Template_Nodes go to the Template_Slot, or to a placeholder naming the kind
    - _Requirements: 2.1, 2.2, 2.3, 2.4, 2.5, 2.6, 2.7, 3.1, 3.2, 3.3, 3.4, 3.6, 4.1, 4.2, 4.5, 4.6, 4.9, 6.2, 7.5_

- [x] 7. View area session, state renderer and overflow guard
  - [x] 7.1 Implement `ViewArea`, `ViewAreaMessage`, `ViewAreaOutput`, `Applied`,
    `TemplateSlot` and `restore_task`
    - `set_definition` bumps the generation and analyses once. On a breach it stores
      `too_large` ("The view is too large to draw") and a `Limit` note. Otherwise it
      reconciles and retains drafts, runs memory, and resets `overflow_reported`
    - `update` drops stale generations and, when `captures_input` is true, primitive
      messages
    - It looks up the node by a pre-order walk and clones only that action, calling
      `with_value` for input changes and submits (string), toggles (bool) and selects
      (option value)
    - It maps `ClearFilter`, `Details`, `Retry`, `UseDefaultExplorer` and
      `OpenPluginDirectory` to `Frame` and `Request` outputs
    - `reset` clears the Definition, drafts and memory
    - `subscription` is `time::every(50 ms)` only while pending under 150 ms
    - `restore_task` maps `Focus` to `focus` plus `move_cursor_to_end`, and
      `ScrollTo` to `scroll_to`
    - _Requirements: 4.2, 4.3, 4.4, 4.7, 4.8, 4.10, 5.6, 6.6, 7.1, 7.4, 7.6, 9.8, 11.2, 11.3, 11.4, 11.7, 12.10, 21.4, 21.5_
  - [x] 7.2 Implement the `OverflowGuard` widget (`view_area::overflow`)
    - Delegate every `Widget` method to the child
    - In `layout`, walk the computed child nodes once to compare the union of their
      bounds with the guard's own bounds, and keep the flag in the widget's tree state
    - On `RedrawRequested`, publish `Overflowed` when the flag changes
    - `ViewArea::update` turns the first `true` per generation into a note, unless
      the root is a scrollable or a template
    - _Requirements: 8.2, 8.3, 8.4_
  - [x] 7.3 Implement the state renderer (`view_area::ui`) and `ViewArea::view`
    - The design's layout table for every View_Area_State, the 2 px progress line
      when more pages are coming, and a clipping container around every state
    - _Requirements: 8.1, 9.2, 9.3, 9.4, 9.5, 9.7, 10.1, 11.1, 11.6_
  - [x] 7.4 Unit tests for `ViewArea`
    - Stale-generation drop and drops while capturing
    - Payloads: string for input change and submit, bool for toggle, option value for
      select, unchanged for button
    - A too-large Definition resolves `ViewFailed`; `reset` clears drafts and memory
    - The overflow note appears once per generation
    - _Requirements: 4.2, 4.3, 4.4, 4.7, 4.8, 7.4, 8.3, 12.10_

- [x] 8. Checkpoint
  - Run `cargo test -p view-host` and `cargo clippy -p view-host --all-targets -- -D warnings`;
    ensure all tests pass, ask the user if questions arise

- [x] 9. Dialogs (`frame::dialog`)
  - [x] 9.1 Implement the dialog types and helpers
    - Types: `DialogRequest`, `Dialog`, `NameDialog`, `ConfirmDialog` and
      `DialogMessage`
    - Helpers: `new_folder_name`, `stem_range`, `grapheme_range` (through
      `text_input::Value`), `confirm_enabled`, and the title and body text functions
      for the delete dialogs
    - _Requirements: 13.1, 13.2, 13.3, 13.7, 14.1, 14.4, 14.8, 15.1, 15.2, 15.3_
  - [x] 9.2 Unit tests for the story examples
    - `report.pdf` → `report`, `archive.tar.gz` → `archive.tar`; the whole name for
      `.bashrc`, `file.`, `README` and a folder `photos.2024`
    - A multi-byte stem's grapheme range
    - `New folder (2)`, a Windows case-insensitive collision, and every candidate
      taken → `New folder`
    - Delete titles for one and many items, and `and <k> more`
    - _Requirements: 13.1, 13.2, 13.3, 14.2, 14.4, 15.1, 15.2, 15.3_
  - [x]* 9.3 Property test for the preselection range
    - **Property 7: Rename preselection is a valid prefix**
    - **Validates: Requirements 14.1, 14.3, 14.4**
  - [x]* 9.4 Property test for fresh folder names
    - **Property 8: New folder names are fresh**
    - **Validates: Requirements 13.1, 13.3, 13.4**

- [x] 10. Notifications (`frame::notify`)
  - [x] 10.1 Implement `DetailLine`, `NotificationSpec`, `NotificationId`,
    `Notification`, `NotificationStack`, `FailedItem` and `result_notification`
    - The stack has `LIMIT` 5 and `AUTO_CLOSE` 5 s, with eviction order as in the
      design
    - `result_notification` follows the text, tone and details rules of the design,
      with reasons from `wording::short_reason`
    - _Requirements: 16.1, 16.3, 16.4, 16.5, 16.6, 16.7, 17.1, 17.2, 17.3, 17.4, 17.5_
  - [x] 10.2 Unit tests
    - 4.9 s kept and 5.0 s removed, details kept forever, eviction order
    - One result text per kind, plus mixed failed, skipped and cancelled cases
    - _Requirements: 16.3, 16.4, 16.7, 17.2, 17.3, 17.4_
  - [x] 10.3 Property test for expiry and the limit
    - **Property 9: Notification expiry and limit**
    - **Validates: Requirements 16.3, 16.4, 16.7, 16.9**
  - [x]* 10.4 Property test for result text and tone
    - **Property 10: Result text and tone**
    - **Validates: Requirements 17.2, 17.3, 17.4, 17.5**

- [x] 11. Diagnostics panel model (`frame::diagnostics`)
  - [x] 11.1 Implement `DiagnosticRow` and `DiagnosticsPanel`
    - Methods: `set_rows` (reverse, then a stable sort by time descending), `rows`
      and `retry_targets`
    - Constants and helpers: `SHOWN` 500, the 1,000-character display cut, and the
      `<k> older diagnostics not shown` text
    - Unit tests for ordering, the retry strip, and an empty panel
    - _Requirements: 19.2, 19.3, 19.4, 19.5, 19.7_
  - [x]* 11.2 Property test for order and retry targets
    - **Property 11: Diagnostics order and retry targets**
    - **Validates: Requirements 19.2, 19.3**

- [x] 12. Frame state, messages and reducer
  - [x] 12.1 Add the state and message types
    - New `FrameState` fields `dialog`, `notifications` and `diagnostics`, plus
      `captures_input()`
    - The new variants of `FrameMessage`, `HostRequest`, `HostUpdate`, `Effect`
      (`SelectRangeInField`) and `FieldSlot` (`DialogName`) listed in the design
    - Keep the existing derives and fix every exhaustive match in the crate and the
      Example
    - _Requirements: 11.2, 11.3, 11.7, 12.9, 13.6, 14.7, 15.5, 19.6_
  - [x] 12.2 Wire the new messages into `reduce`
    - The dialog table of the design: open, name change, submit with the pending
      guard, same-name rename, cancel, rejected, closed
    - The dialog gate at the top of `reduce_key` and in `TextFocusResolved`
    - `Notification` and `Tick` messages, `Notify` and `Diagnostics` updates
    - `OpenDiagnostics` now also opens the drawer; `CloseDiagnostics`, `RetryPlugin`
      and `ClearFilter`
    - The Esc cascade gains `CloseDialog` first and `CloseDiagnostics` after the
      popover
    - _Requirements: 9.6, 12.1, 12.3, 12.4, 12.5, 12.6, 12.7, 12.8, 13.6, 13.8, 14.6, 14.7, 15.5, 16.1, 16.3, 16.5, 16.6, 19.1, 19.2, 19.6, 19.8, 20.1, 20.2_
  - [x] 12.3 Reducer unit tests
    - Each row of the dialog table, including Enter captured versus uncaptured
    - The Esc order with every overlay open
    - No MOR-22 command fires while a dialog is open
    - `OpenDiagnostics` sets `open` and still emits the request
    - `ClearFilter`, `Tick` expiry, and the MOR-22 reducer tests still passing
    - _Requirements: 12.3, 12.4, 12.5, 12.6, 12.7, 14.6, 19.1, 20.1, 20.2_
  - [x]* 12.4 Extend the reducer totality property with the new messages and overlay
    states
    - **Property 13: Reduce stays total with overlays**
    - **Validates: Requirements 12.3, 12.6, 20.2, 20.3**
  - [x]* 12.5 Property test for the Esc cascade order
    - **Property 14: Esc closes the newest overlay first**
    - **Validates: Requirements 20.1**

- [x] 13. Frame overlay UI
  - [x] 13.1 Implement `frame::overlay_ui`
    - The dialog card for each Dialog, with the Name_Field id for `DialogName`, the
      always-present error line, and disabled confirm while pending or empty
    - The notification column with the close button, `Details` and the expanded
      scrollable at most 240 px high
    - The diagnostics drawer: header, retry strip, row list, overflow line and
      empty text
    - _Requirements: 13.5, 13.7, 14.5, 14.8, 15.4, 16.2, 16.6, 19.3, 19.4, 19.5, 19.7_
  - [x] 13.2 Extend `frame::ui`
    - In `view`, stack the drawer over the bottom 40 % of the View_Area region, the
      notifications over the body above the Status_Bar, and the dialog backdrop
      (`opaque` plus `mouse_area`) with the card on top
    - In `subscription`, add `time::every(250 ms)` while a timed notification exists
    - In `run_effects`, handle `SelectRangeInField` and the `DialogName` field id
    - _Requirements: 12.2, 16.2, 16.8, 19.3, 21.4_

- [x] 14. Checkpoint
  - Run `cargo test -p view-host` and `cargo clippy -p view-host --all-targets -- -D warnings`;
    ensure all tests pass, ask the user if questions arise

- [x] 15. Headless widget tests
  - [x] 15.1 `tests/primitives.rs`: every primitive renders, and every interaction
    emits its action
    - A Definition with every Primitive at 900 × 560: find each text, badge, button,
      input and toggle label
    - Click the button, type into the input, submit it, flip the toggle and choose a
      select option
    - Feed the mapped messages to `ViewArea::update` and assert each action's `type`
      and `value`
    - _Requirements: 22.1, 22.2_
  - [x] 15.2 Re-render keeps focus and cursor
    - Drive `iced_test::runtime::UserInterface` directly
    - Build, focus the input with a widget operation, type, move the cursor left,
      `into_cache`, and rebuild with a Definition that changes only property values
    - Type again and assert the character is inserted at the earlier cursor position
    - _Requirements: 6.1, 22.3_
  - [x] 15.3 `tests/overlays.rs`
    - Every View_Area_State, each Dialog, a Notification with Details and the open
      drawer, in both themes at 900 × 560, finding their key text
    - The three view-failed buttons emit `RetryPlugin`, `UseDefaultExplorer` and the
      open-diagnostics message
    - With a dialog open, clicks on a Toolbar control and a View_Area button emit
      nothing
    - The operation text with `+N queued` shows, and Cancel emits `CancelOperation`
    - _Requirements: 18.1, 18.2, 18.3, 22.4, 22.5, 22.6, 22.7_

- [x] 16. Performance check
  - Add the ignored test `render_5000_nodes_under_budget` from the design's Testing
    Strategy
  - Run `cargo test -p view-host --release -- --ignored render_5000_nodes_under_budget`
    and record the observed median and the host in the "Performance record" section
    below
  - If the budget is missed, report the measurement and the hot spot instead of
    loosening the assertion
  - _Requirements: 21.1, 21.3, 24.2_

- [x] 17. Example
  - Extend `examples/frame.rs`:
    - Show a fake Definition using every Primitive, and echo each emitted action to
      stdout and into the Definition
    - Answer New folder, Rename, Delete and Shift+Delete with the matching Dialog
    - Answer dialog submits with `DialogClosed` and a result Notification, or with
      `DialogRejected(InvalidName { Separator })` for names containing `/`
  - Add demo keys, documented in the header comment, to show each View_Area_State, a
    Notification with Details, a running operation with a queue, and the drawer with
    fake rows
  - Build it with `cargo build -p view-host --example frame`. Do not run it here: it
    opens a window
  - _Requirements: 23.1, 23.2, 23.3_

- [x] 18. view.md write-back
  - Edit `docs/specs/view.md` §4.4, §4.5, §5.1, §5.2 and §7 with every row of the
    design's write-back table
  - Bump "Last updated"
  - Change no other section
  - _Requirements: 24.1_

- [x] 19. Final checkpoint — quality gates
  - Run `cargo fmt --all -- --check`,
    `cargo clippy --workspace --all-targets -- -D warnings` and
    `cargo test --workspace --locked` on this host, and record the observed result
    below
  - On a Linux host, run Windows through `node tests/windows/windows-test.mjs test`.
    It tests the pushed commit, so commit and push only with the user's go-ahead. The
    fallback is `tests/vm/windows/vm.sh test`
  - On a Windows host, plain `cargo` is the Windows run (AGENTS.md)
  - Do not run the Recycle Bin group: this story changes no trash code
  - Confirm `git diff --stat` shows no change under `crates/plugin-host/`, in any
    `Cargo.toml` except the accepted `crates/view-host/Cargo.toml` feature
    activation, or in `crates/view-model/`
  - Ensure all tests pass, ask the user if questions arise
  - _Requirements: 1.1, 1.2, 1.3, 1.4, 25.1, 25.2, 25.3, 24.2_

## Performance record (task 16)

Measured on this Linux host with `cargo test -p view-host --release --test
performance -- --ignored render_5000_nodes_under_budget --nocapture`:

- Definition: 4,996 nodes (one column root, 999 rows, four children per row).
- Median `ViewArea::view` time over 100 builds: **583.740 µs** (0.584 ms) on the
  exact task command (`median ViewArea::view time for 4,996 nodes`), well inside
  the 8 ms budget. An earlier run of the same test measured 572.954 µs.
- Host: `/home/cryon/Projects/morph/worktrees/MOR-24`, Linux, release profile,
  `iced` 0.14.0.

## Final checkpoint record (task 19)

Observed on this Linux host, re-run after both PR #12 review rounds (`6dd384f`):

- `cargo fmt --all -- --check`: passed (exit 0).
- `cargo clippy --workspace --all-targets -- -D warnings`: passed.
- `cargo test --workspace --locked`: passed, **1005 passed, 0 failed** across the
  workspace (the two performance tests are `ignored` by design). `view-host` ran
  141 unit tests, 4 asset tests, 6 headless tests, 12 overlay tests and 8 primitive
  tests.
- `cargo test -p view-host --release --test performance -- --ignored --nocapture`:
  element build **586.47 µs** median and layout (record + measurement passes)
  **2.038 ms** median for 4,996 nodes, against 8 ms and 16 ms budgets.
- Windows: after both review rounds, run from Linux through the developer's Windows
  machine in the MOR-24 worktree (`hc` session `windows/t5`,
  `D:\Projects\morph\worktrees\MOR-24`) at `6dd384f`:
  - `cargo test --workspace --no-fail-fast`: **997 passed, 0 failed, 4 ignored,
    exit 0** (summed from the per-target `test result` lines in job
    `20261127-142115-run`). `view-host` ran 141 unit, 4 asset, 6 headless,
    12 overlay and 8 primitive tests — the same split as Linux.
  - `cargo clippy --workspace --all-targets -- -D warnings`: exit 0 at `ddd916a`
    (job `20261127-135833-run`; the second round changed tests and docs only). The
    only output is the `crates/app` manifest's pre-existing "unused dependency"
    warnings, which are cargo warnings and not lint errors.
  - The Recycle Bin group was not run, as required.
- Windows pre-review, for the record: job `20261127-123711-test` on `c538441`
  summarised **967 passed, 3 ignored, exit 0**; the reviewer's own host reported
  **975** at the same commit. The 8-test gap is the runner summary's known
  counting difference (the same as MOR-22's 878 vs 886): the per-target summary
  undercounts by eight while the raw `test result` lines add up to 975. The final
  raw sum, 997, is 967 + 22 added `view-host` tests + the same 8, so both numbers
  are consistent.
- Accepted deviation (Requirement 1.3): `crates/view-host/Cargo.toml` enables
  the existing `iced` `advanced` feature, which the OverflowGuard's `Widget`
  impl needs. It adds no dependency or workspace member, so Requirement 1.3
  still holds. No `plugin-host`, `view-model` or dependency-direction file
  changed.
- Accepted deviation (Requirement 8.4, amended): the OverflowGuard detects
  overflow with one bounded record pass plus one unbounded measurement pass; see
  the PR review resolutions below.

## Manual verification (developer)

These checks need a person at a desktop (Requirement 25.4). Run
`cargo run -p view-host --example frame` and record for each item whether it appeared
with the layout the requirements describe:

- Every primitive in the fake Definition; typing quickly into the input loses no
  characters
- Each View_Area_State through the demo keys; Loading never flashes on a fast switch
- New folder, Rename (stem selected), Delete permanently and No Trash dialogs; Esc and
  Enter; nothing behind a dialog reacts
- A Notification closing after 5 s, one with Details staying and expanding
- The running operation with `+N queued` and Cancel
- The diagnostics drawer with fake rows and a Retry strip

Result: observed by the developer on a desktop session; all listed checks passed.

## PR review resolutions (PR #12)

Review verdict was **request changes**; every finding is addressed:

- **B1 (blocking) — the OverflowGuard could not detect overflow** and fired on
  nested `scrollable` layouts. Rewritten per the review's mechanism: the guard now
  lays the content out twice in one `layout` call — a bounded **record pass** the
  widgets keep (nested scrollables still scroll inside their share) and an
  unbounded-main-axis **measurement pass** whose non-fluid extents are compared with
  the guard's own height; fluid subtrees and content positioned after them are
  skipped. Headless tests prove both halves: a 40-row column reports overflow, and
  `Column[header, Scrollable[40 rows]]` does not. Requirement 8.4 is amended to allow
  the measurement pass (the original "no second layout" wording cannot detect
  compression, which is exactly what 8.2 exists for).
- **S1 — focus was never released.** `IdMemory::blurred()` and `ViewArea::blurred()`
  drop the remembered focused input; the Example calls it on `Effect::BlurFields`, so
  an open dialog's field never has a plugin input steal the focus back
  (Requirement 6.3 amended).
- **S2 — disabled controls looked enabled or unreadable.** `theme::primitive_button`
  maps `(Primary, Disabled)` to muted text on `surface_alt`; the dialog confirm
  labels take their colour from the button style instead of forcing `on_accent`.
  Theme unit tests pin both arms.
- **S3 — `New folder (1,000)`.** Candidates use ungrouped digits (`New folder (n)`,
  Requirement 13.1); the freshness property and a dedicated test pin the format.
- **S4 — a rejection hit whichever dialog was open.** `DialogRejected` now applies
  only while `dialog.pending()` (Requirement 12.7); a late rejection after a
  replacement is ignored (unit test).
- **S5 — a `Select` without `on_select` recorded a draft it never told the plugin
  about.** `apply_edit` records nothing and emits nothing without `on_select`
  (Requirement 4.11 added).
- **S6 — a submit-only `Input` was drawn disabled.** `on_input` is attached when
  either action exists, so only the no-action input is read-only (Requirement 4.5).
- **S7 — primitive tests were too weak.** New headless tests: an icon, progress,
  divider and spacer must take layout space (dropping any fails); choosing Beta from a
  menu holding Alpha emits `b`, not a re-echo of the current `a`; the overflow guard
  (both cases above); `Clear filter` and `Open plugin folder` reach the frame/host.
  `ScrollTo` restore is pinned by a unit test.
- **S8 — the too-large card could not retry.** `set_definition` takes a `ViewSource`
  (plugin, plugin name, view title), so the too-large `ViewFailed` names the plugin
  and `Retry` emits `RetryPlugin` with it (Requirements 11.1/11.2).
- **Decisions recorded as intended:** Esc closes a dialog whose request is in flight
  (Requirement 12.4 amended; the late rejection is dropped by the pending check);
  the Application must not navigate while a dialog is open (Requirement 12.11
  added); the 4 KiB per-text budget stays with MOR-21's plugin runtime and is not
  re-enforced by the analysis (design, Security Considerations); Requirement 10.2's
  closing clause is corrected to send unknown `IoKind`s to `The device is not ready`,
  which is what the code and view.md's table do.
- **Accepted requirement changes (second review round):** Requirement 8.2 is
  narrowed to the main axis and 8.4 is rewritten to allow the measurement pass.
  Both are recorded in `requirements.md` under Requirement 8 as explicit accepted
  changes from the original story text. 8.4 is the requirement moving to match
  Iced: bounded limits compress content, so the natural size is only visible in an
  unbounded measurement. The consequence — every plugin view pays two layouts per
  frame — is now measured, not just asserted: the ignored release test
  `layout_5000_nodes_under_budget` builds a 4,996-node interface (guard's record and
  measurement passes included) at a median **2.038 ms**, against a 16 ms (2 × 8 ms)
  budget; Requirement 21.1's own 8 ms test still measures element building only.
- **Second-round test gaps closed:** Requirement 9.7 now has a widget assertion —
  a partial listing shifts the same Definition's content down by exactly 2 px
  compared with a complete one, so the accent progress line must be drawn;
  `restore_task`'s `ScrollTo` branch is applied the way the Iced runtime applies it
  (its task stream is driven and each `Action::Widget` run through
  `UserInterface::operate`), and the scrollable at `morph.view.list` reports the
  recorded offset, so the `morph.view.<id>` targeting is covered from production
  through application. The button row's `xs` gap now applies only when both the icon
  and the label slot have content.
- **Nits fixed:** button rows drop the icon gap when the icon slot is empty; the
  spacer substitution zeroes only the scroll axis (the payload now names the axis);
  an unsupported `ViewNode` variant produces one `Unsupported` note; the duplicate-id
  note no longer claims a scrollable gets a draft; `LimitBreach` messages name the
  limit, not a tree size they cannot know, and both messages are tested; the
  analysis-determinism and id-memory properties generate nested trees and blur
  states; `HISTORY_LIMIT` and `IdMemory::focused()` are no longer unused public API.
- **Documentation:** all thirteen optional property-test sub-tasks are checked;
  12.4 (reducer totality with overlays) now has its dedicated property. The separate
  `.kiro/specs/view-primitives/` directory is an accepted deviation: it avoids
  colliding with MOR-23's spec work.
- **Windows count reconciliation:** the pre-review Windows run summarises **967**
  where the reviewer's host reports **975** at the same commit (`c538441`) — the
  runner's per-target summary undercounts by eight, the same difference seen in
  MOR-22 (878 vs 886). The post-review raw `test result` sum, 995, is exactly
  967 + the 20 added `view-host` tests + that same eight, so the record above
  carries both the runner summary and the raw sum.

## Notes

- Sub-tasks marked `*` are optional and can be skipped for a faster MVP. The test
  sub-tasks without `*` are required because they prove a MOR-24 acceptance criterion
  directly:
  - 1.4: every listing error and every `NameRule` has a message
  - 2.3: loading is a pure function of time
  - 9.2: the rename examples
  - 10.3: details stay, others close after 5 s
  - 12.3: dialogs capture input
  - 15.1 to 15.3: primitives, the re-render, the failed card, dialog capture
- Code tasks run one at a time: every code task compiles `view-host`, so a parallel
  half-finished module would break the others. Only the view.md write-back (18) shares
  a wave, with the performance check (16), because it changes no code.
- Each task references the requirements it satisfies.
- The checkpoints record real output. Never report a gate as passing unless it was
  observed (hackathon.md claims policy).
- Widget operations returned by `restore_task` run against the interface Iced builds
  after the update that returned them. Task 15.2 covers the positional case
  headlessly. The moved-id restore is covered by unit tests (focus with and without a
  blur, scroll offsets) and checked by eye in the Example.

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1.1"] },
    { "id": 1, "tasks": ["1.2"] },
    { "id": 2, "tasks": ["1.3"] },
    { "id": 3, "tasks": ["1.4"] },
    { "id": 4, "tasks": ["1.5"] },
    { "id": 5, "tasks": ["2.1"] },
    { "id": 6, "tasks": ["2.2"] },
    { "id": 7, "tasks": ["2.3"] },
    { "id": 8, "tasks": ["3.1"] },
    { "id": 9, "tasks": ["3.2"] },
    { "id": 10, "tasks": ["3.3"] },
    { "id": 11, "tasks": ["3.4"] },
    { "id": 12, "tasks": ["4.1"] },
    { "id": 13, "tasks": ["4.2"] },
    { "id": 14, "tasks": ["4.3"] },
    { "id": 15, "tasks": ["4.4"] },
    { "id": 16, "tasks": ["5.1"] },
    { "id": 17, "tasks": ["5.2"] },
    { "id": 18, "tasks": ["6.1"] },
    { "id": 19, "tasks": ["6.2"] },
    { "id": 20, "tasks": ["7.1"] },
    { "id": 21, "tasks": ["7.2"] },
    { "id": 22, "tasks": ["7.3"] },
    { "id": 23, "tasks": ["7.4"] },
    { "id": 24, "tasks": ["8"] },
    { "id": 25, "tasks": ["9.1"] },
    { "id": 26, "tasks": ["9.2"] },
    { "id": 27, "tasks": ["9.3"] },
    { "id": 28, "tasks": ["9.4"] },
    { "id": 29, "tasks": ["10.1"] },
    { "id": 30, "tasks": ["10.2"] },
    { "id": 31, "tasks": ["10.3"] },
    { "id": 32, "tasks": ["10.4"] },
    { "id": 33, "tasks": ["11.1"] },
    { "id": 34, "tasks": ["11.2"] },
    { "id": 35, "tasks": ["12.1"] },
    { "id": 36, "tasks": ["12.2"] },
    { "id": 37, "tasks": ["12.3"] },
    { "id": 38, "tasks": ["12.4"] },
    { "id": 39, "tasks": ["12.5"] },
    { "id": 40, "tasks": ["13.1"] },
    { "id": 41, "tasks": ["13.2"] },
    { "id": 42, "tasks": ["14"] },
    { "id": 43, "tasks": ["15.1"] },
    { "id": 44, "tasks": ["15.2"] },
    { "id": 45, "tasks": ["15.3"] },
    { "id": 46, "tasks": ["16", "18"] },
    { "id": 47, "tasks": ["17"] },
    { "id": 48, "tasks": ["19"] }
  ]
}
```
