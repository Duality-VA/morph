# Implementation Plan

Feature: view-frame, Jira MOR-22.

## Overview

Build the `view-model` crate of plain data first (tokens, palettes, schema, actions,
formatters, filter), then the `view-host` pure frame modules (state, breadcrumbs,
places, status, keymap, toolbar, settings), then the assets, the Iced shell and the
example. The language is **Rust** (the design uses Rust signatures throughout; no
language choice is open). Each task leaves `cargo check --workspace --all-targets`
green. Sub-tasks marked `*` are optional tests; every task without `*` is implemented.

Property tasks reference a numbered property from the design's Correctness Properties
section.

## Tasks

- [ ] 1. Create the `view-model` crate skeleton
  - Add `crates/view-model/Cargo.toml` (deps `thiserror`, `toml`; dev-dep `proptest`;
    `[lints] workspace = true`) and register `view-model` in the root
    `[workspace.dependencies]`
  - `lib.rs` with `#![forbid(unsafe_code)]`, `#![warn(missing_docs)]`, a `//!` contract
    doc, and empty modules `tokens`, `palette`, `icon`, `field`, `node`, `template`,
    `action`, `selection`, `format`, `filter`, each with a `//!` doc
  - Confirm `cargo check -p view-model` passes
  - _Requirements: 1.1, 1.10_

- [ ] 2. Tokens and scales (`tokens` module)
  - [ ] 2.1 Token enums, `Rgb`, `FontScale`, scale functions
    - All enums from design §tokens with `ALL`, `as_str`, `from_name`; `Tone::color`;
      `text_px`/`space_px`/`radius_px`/`row_height_px`; `LINE_HEIGHT`; `Rgb::from_hex`/
      `to_hex`; `contrast_ratio`
    - _Requirements: 3.1, 3.2, 3.3, 3.4, 3.5, 3.6, 3.7, 3.8, 3.9, 3.10, 4.10_
  - [ ]* 2.2 Unit tests: the G7 size table, tone→color rows, step saturation, the hex
    parser, and `contrast_ratio` for black/white and equal colours
    - _Requirements: 3.4, 3.5, 3.7, 3.8, 3.10_
  - [ ]* 2.3 Property test for the font-scale domain and `text_px`
    - **Property 2: Font-scale domain**
    - **Validates: Requirements 3.6, 3.8**
  - [ ]* 2.4 Property test for `contrast_ratio`
    - **Property 5: Contrast ratio is a well-formed metric**
    - **Validates: Requirements 4.10**

- [ ] 3. Palettes and theme files (`palette` module)
  - [ ] 3.1 `Palette`, `ThemeMode`, `ThemeChoice`, `SystemMode`, `ThemeError`,
    `from_toml`, `to_toml`, `ThemeChoice::resolve`. Parse into `toml::Table` and walk
    it; no `serde` derive, because Requirement 1.2 allows only `thiserror` and `toml`
    - _Requirements: 4.2, 4.3, 4.4, 4.5, 4.6, 4.7, 4.8, 4.9, 5.4_
  - [ ] 3.2 Write `assets/themes/light.toml` and `dark.toml` with the design's hex values
    - _Requirements: 4.1_
  - [ ]* 3.3 Unit tests: both bundled files parse to the expected palette; `resolve` for
    all nine choice/system combinations; one example per `ThemeError` variant
    - _Requirements: 4.1, 4.3, 4.4, 4.5, 4.6, 4.7, 5.4_
  - [ ] 3.4 Unit test: every contrast pair in the design table meets its target in both
    bundled themes, recomputing ratios with `contrast_ratio`
    - _Requirements: 4.11, 4.12_
  - [ ]* 3.5 Property test for palette round-trip
    - **Property 3: Palette round-trip**
    - **Validates: Requirements 4.8, 4.9**
  - [ ]* 3.6 Property test for palette error reporting
    - **Property 4: Palette error reporting**
    - **Validates: Requirements 4.4, 4.5, 4.6**

- [ ] 4. Field references, icons, actions, selection and the view schema (`field`,
  `icon`, `action`, `selection`, `node`, `template`)
  - [ ] 4.1 `FieldRef`, `FieldName`, `ElementId`, `Fraction` with parsers, printers and
    constructors
    - _Requirements: 7.3, 7.4, 7.5, 7.6, 7.7, 7.8_
  - [ ] 4.2 `IconName` (45 values) with `ALL`, `as_str` and `from_name`
    - _Requirements: 6.5, 6.6_
  - [ ] 4.3 `SessionId`, `ActionKey`, `ActionValue`, `Action`, `ActionRoute`,
    `HostAction`, `ActionError`, `Action::open`/`select`/`with_value`/`route`;
    `Selection` with `replace`/`clear`/`retain`/`contains`/accessors
    - _Requirements: 8.1, 8.2, 8.3, 8.4, 8.5, 8.6, 8.7, 8.8, 8.9, 8.10, 8.11_
  - [ ] 4.4 `ViewNode` and every primitive's props; `TableSpec`, `ColumnSpec`,
    `SortSpec`, `GridSpec`, `Group`, the small enums, `TableSpec::default_columns`;
    `as_str`/`from_name` on each schema enum. Uses the types from 4.1–4.3 and the tokens
    - _Requirements: 7.1, 7.2, 7.9_
  - [ ]* 4.5 Unit tests: `default_columns`; `IconName::ALL` length; one routing example
    per `ActionRoute` variant
    - _Requirements: 7.2, 8.3, 8.4, 8.5, 8.6_
  - [ ]* 4.6 Property test for named-enum round-trips (token enums, schema enums and
    `IconName`)
    - **Property 1: Named enums round-trip**
    - **Validates: Requirements 3.3, 6.6, 7.9**
  - [ ]* 4.7 Property test for field-reference round-trips
    - **Property 6: Field references round-trip and never panic**
    - **Validates: Requirements 7.3, 7.4, 7.5, 7.6**
  - [ ]* 4.8 Property test for validated newtypes
    - **Property 7: Validated newtypes accept exactly their domain**
    - **Validates: Requirements 7.7, 7.8**
  - [ ]* 4.9 Property test for action construction and routing
    - **Property 8: Action construction and routing**
    - **Validates: Requirements 8.2, 8.3, 8.4, 8.5, 8.6, 8.7, 8.8**
  - [ ]* 4.10 Property test for selection invariants
    - **Property 9: Selection invariants**
    - **Validates: Requirements 8.10, 8.11**

- [ ] 5. Formatters and the name filter (`format`, `filter`)
  - [ ] 5.1 `size`, `count`, `group_digits`, `date`, `relative`, `ZoneOffsets`,
    `FixedOffset`, and `name_matches`. `date` uses integer civil-date arithmetic and no
    date crate (Requirement 1.2)
    - _Requirements: 9.1, 9.2, 9.3, 9.4, 9.5, 9.6, 10.1, 10.2, 10.3, 10.4, 10.5, 11.1, 11.2, 11.3, 11.4, 11.5, 12.1, 12.2, 12.3, 12.4, 12.5, 13.1, 13.2, 13.3_
  - [ ]* 5.2 Unit tests: the formatter example rows (0, 999, 1000, 1049, 999 499,
    999 950, `u64::MAX`; epoch, pre-epoch, `i64` extremes; each relative threshold edge;
    plural rules; empty noun)
    - _Requirements: 9.1, 9.5, 10.5, 11.4, 12.1, 12.3_
  - [ ]* 5.3 Property test for the size formatter
    - **Property 10: Size formatter is faithful and ordered**
    - **Validates: Requirements 9.1, 9.2, 9.3, 9.4, 9.5, 9.6**
  - [ ]* 5.4 Property test for the count formatter
    - **Property 11: Count formatter**
    - **Validates: Requirements 10.1, 10.2, 10.3, 10.4**
  - [ ]* 5.5 Property test for the date formatter
    - **Property 12: Date formatter round-trips the civil date**
    - **Validates: Requirements 11.1, 11.2, 11.5**
  - [ ]* 5.6 Property test for the relative formatter
    - **Property 13: Relative formatter is monotone and total**
    - **Validates: Requirements 12.1, 12.2, 12.3, 12.5**
  - [ ]* 5.7 Property test for the name filter
    - **Property 14: Name filter is empty-inclusive, narrowing and context-free**
    - **Validates: Requirements 13.1, 13.2, 13.3**

- [ ] 6. Checkpoint — Ensure all tests pass
  - Run `cargo test -p view-model`; ensure all tests pass, ask the user if questions arise

- [ ] 7. Add Iced to the workspace and the `view-host` manifest
  - Recheck crates.io: confirm `iced` 0.14.0 and `iced_test` 0.14.0 are current; add
    `iced = { version = "0.14.0", features = ["tokio", "svg"] }` and
    `iced_test = "0.14.0"` to `[workspace.dependencies]`
  - Update `crates/view-host/Cargo.toml`: deps `engine-core`, `iced`, `view-model`;
    dev-deps `iced_test`, `proptest`, `toml`; add `#![forbid(unsafe_code)]` and
    `#![warn(missing_docs)]` to `lib.rs`
  - Confirm `cargo check -p view-host` passes and `Cargo.lock` resolves `iced` 0.14.0
  - _Requirements: 1.10, 2.1, 2.2, 2.3, 2.4_

- [ ] 8. Frame metrics, state and messages (`frame::metrics`, `frame::state`,
  `frame::message`)
  - [ ] 8.1 Define the state and message types
    - `FrameState`, `PaneState`, `DisplaySettings`, `SidebarWidth`, `FontScale` reuse,
      `Location`, `LocationPath` (with `from_vfs`, `root_label`, `host_style`,
      `display_string`, `starts_with`, `depth`), `History`, `ListingSummary`,
      `SelectionSummary`, `ViewChoice`, `PathEdit`, `WatchState`, `ClipboardState`,
      `OperationStatus`, `ScrapeStatus`, `Place`, `PlaceKind` with `from_root_kind`
      (kinds the engine adds later map to `Drive`), `FocusRegion`, `Popover`,
      `FrameState::new`
    - `FrameMessage`, `HostRequest`, `HostUpdate`, `Effect`, `FieldSlot`, `NavTarget`,
      `NavKind`, `FrameCommand`; all metric constants from the design table
    - The plain types the messages name, without their behaviour: `ToolbarControl` and
      `ToolbarGroup` in `frame::toolbar`; `KeyChord`, `KeyName` and `Mods` in
      `frame::keymap`. Tasks 10.2 and 11.1 add the keymap table and the toolbar rules
    - _Requirements: 14.2, 14.5, 14.6, 16.3, 16.4, 19.4, 23.1_
  - [ ]* 8.2 Unit tests: `root_label` for `/`, `C:\`, `\\?\C:\`, `\\server\share\` and
    `\\?\UNC\server\share`; `starts_with` for both styles on `LocationPath` values built
    directly; `from_vfs` with the host's own paths under `#[cfg(unix)]` and
    `#[cfg(windows)]`; `SelectionSummary::from_entries`; `History` back/forward/visit
    - _Requirements: 14.6, 16.3, 16.4, 20.2_

- [ ] 9. Breadcrumbs and places (`frame::breadcrumbs`, `frame::places`)
  - [ ] 9.1 `Crumb`, `CrumbKind`, `breadcrumbs`, `collapse`, `CrumbMetrics`, `Collapse`,
    `estimate_crumb_width`
    - _Requirements: 16.1, 16.2, 16.3, 16.5, 16.7, 16.8, 16.9, 16.11_
  - [ ] 9.2 `Place::from_parts`, `Place::from_root`, `sections`, `current_place`
    - _Requirements: 19.1, 19.2, 19.3, 19.4, 19.5_
  - [ ] 9.3 Unit tests: the breadcrumb label table (Home-relative, home itself, outside
    home, Windows drive root, other drive, case-insensitive home match, UNC, verbatim);
    `collapse` hides nothing when the crumbs fit or there are at most three, and keeps
    the first crumb and the last two whenever it hides some; the place label table
    through `Place::from_parts`; `current_place` with nested places. Build
    `LocationPath` values directly so every case runs on Linux and on Windows; a test
    that needs a `VfsPath` or a `Root` uses the host's own paths under `#[cfg(unix)]`
    or `#[cfg(windows)]`
    - _Requirements: 16.1, 16.2, 16.3, 16.4, 16.7, 16.8, 16.9, 19.2, 19.3, 19.5_
  - [ ]* 9.4 Property test for breadcrumb collapse
    - **Property 15: Breadcrumb collapse keeps the ends and loses nothing**
    - **Validates: Requirements 16.7, 16.8, 16.9**

- [ ] 10. Status bar and keymap (`frame::status`, `frame::keymap`)
  - [ ] 10.1 `left_text`, `operation_text`, `scrape_text`, `issues_text`,
    `watch_indicator`
    - _Requirements: 20.1, 20.2, 20.3, 20.4, 20.5, 20.6, 20.7, 20.8_
  - [ ] 10.2 `InTextField`, `KeyBinding`, the 19-row `KEYMAP`, `lookup`, `resolve`
    (`KeyChord`, `KeyName`, `Mods` and `FrameCommand` come from 8.1)
    - _Requirements: 21.1, 21.2, 21.3, 21.4, 21.5, 21.6_
  - [ ] 10.3 Unit tests: status text for no selection, files only, mixed, folders only,
    operation by bytes and by items, queued, Live, Not live, Inactive; one per §4.7 row
    inside and outside a text field, including Backspace in a field; repeat and
    exact-modifier rules
    - _Requirements: 20.1, 20.2, 20.3, 20.4, 20.8, 21.2, 21.3, 21.4, 21.6_
  - [ ]* 10.4 Property test for keymap text-field precedence
    - **Property 17: Keymap text-field precedence**
    - **Validates: Requirements 21.2, 21.3, 21.4, 21.5, 21.6**

- [ ] 11. Toolbar rules (`frame::toolbar`)
  - [ ] 11.1 `ToolbarControl::ALL`, `group`, `icon`, `label`, `is_enabled`, `is_active`,
    `tooltip` (key labels from `KEYMAP`), `LabelMode` and `label_mode` (labelled width
    from `estimate_crumb_width`)
    - _Requirements: 15.1, 15.2, 15.3, 15.4, 15.5, 15.6, 15.7, 15.8, 15.9, 15.11, 15.12, 15.13_
  - [ ] 11.2 Unit tests: one per §4.1 row of `is_enabled`, including the no-location case
    - _Requirements: 15.2, 15.3, 15.4, 15.5, 15.6, 15.7, 15.8_

- [ ] 12. Reducer and settings (`frame::reduce`, `frame::settings`)
  - [ ] 12.1 `reduce`, `resolve_escape`, `EscapeAction`, `sidebar_width_for_cursor`, the
    font-scale step handling, and the popover model; wire toolbar/crumb/place/key/
    setting/divider/host messages to the state changes and effects in the design,
    including the history and location update on `Navigated` and the focused-region
    rules (path-bar interactions, `RegionPressed`)
    - _Requirements: 14.7, 14.9, 14.10, 15.10, 16.6, 16.10, 17.1, 17.2, 17.3, 17.4, 18.2, 18.3, 19.6, 20.7, 20.9, 21.7, 21.8, 21.9, 21.10, 22.1, 22.2, 22.3, 22.4, 22.5, 22.6, 22.8, 22.9, 22.10, 23.2, 23.3, 23.4, 23.5, 23.6, 23.7, 23.8, 23.10, 23.11, 23.12_
  - [ ] 12.2 Unit tests: Esc cascade order; edit-mode enter/reject/cancel; navigation
    clears filter and path edit; a setting message changes only its field; disabled
    command emits no request; sidebar clamp and non-finite guard; `SetTheme` and
    `SetFontScale` leave every other `FrameState` field unchanged and return no effect
    (MOR-22: switching theme or font scale does not rebuild app state; `reduce` takes
    no assets, so they cannot change); an uncaptured `TextWins` key emits
    `QueryTextFocus` with `path_editor` false outside edit mode and true in edit mode;
    `Navigated` with `New`, `Back` and `Forward` updates the history so that Back and
    Forward enablement follows it; path-bar interactions and `RegionPressed` set the
    focused region
    - _Requirements: 14.9, 14.10, 17.1, 17.3, 18.3, 21.8, 21.10, 22.1, 22.2, 22.3, 22.4, 22.9, 22.10, 23.3, 23.6, 23.7, 23.10_
  - [ ]* 12.3 Property test that `reduce` is total
    - **Property 16: Reduce is total**
    - **Validates: Requirements 23.3, 23.4, 23.7, 23.10**

- [ ] 13. Checkpoint — Ensure all tests pass
  - Run `cargo test -p view-model -p view-host`; ensure all tests pass, ask the user if
    questions arise

- [ ] 14. Assets, icons and the dependency-direction test
  - [ ] 14.1 Add the font: `assets/fonts/Inter/Inter-Regular.ttf`, `Inter-Bold.ttf`,
    `OFL.txt` from Inter 4.1
    - _Requirements: 6.1_
  - [ ] 14.2 Add the icons: one SVG per `IconName` at `assets/icons/<name>.svg` from
    Tabler 3.53.0 outline, `assets/icons/LICENSE`, `assets/icons/manifest.toml`,
    `assets/README.md`, using the design's name mapping (all 45 source files were
    confirmed to exist at the v3.53.0 tag)
    - _Requirements: 6.2, 6.3, 6.4_
  - [ ] 14.3 `view-host::assets`: `include_bytes!`/`include_str!` of fonts, icons and both
    palettes; `Assets`, `Assets::load`, `INTER_REGULAR`, `INTER_BOLD`, icon lookup by
    `IconName`
    - _Requirements: 5.1, 5.2, 6.8_
  - [ ] 14.4 Tests in `crates/view-host/tests/assets.rs` (Requirement 1.9 bans `std::fs`
    under `src`): both bundled palettes parse (`bundled_palettes_parse`);
    `manifest.toml` names exactly `IconName::ALL`; both licence files exist
    - _Requirements: 5.2, 6.7_
  - [ ] 14.5 `crates/view-model/tests/dependency_direction.rs`: run `cargo metadata`
    with `--format-version 1 --locked --offline --filter-platform <host>` and the
    `cargo` from `env!("CARGO")`, taking `<host>` from the `host:` line of `rustc -vV`
    (the `rustc` next to that `cargo`, else `rustc` on `PATH`). The filter is
    required: without it, `--offline` fails on crates for other platforms, such as
    `inotify` on Windows. Walk the closures, assert rules 1–5 and the `std::fs` scan;
    messages name the offending chain. Add `serde_json` to the root
    `[workspace.dependencies]` (recheck crates.io; 1.0.154 was the newest on
    2026-11-25) and as a `view-model` dev-dependency
    - _Requirements: 1.2, 1.3, 1.4, 1.5, 1.6, 1.7, 1.8, 1.9, 2.2_

- [ ] 15. Update steering and write back to view.md
  - [ ] 15.1 `.kiro/steering/structure.md`: add `view-model` to the layout and the
    "Where things belong" rows
    - _Requirements: 27.1_
  - [ ] 15.2 `.kiro/steering/tech.md`: the dependency rule (`view-host` → `view-model`
    now; `plugin-host` → `view-model` allowed, added by MOR-21), the
    standalone-`view-model` rule, the no-mutual-dependency rule, the test that enforces
    them per platform, and the Iced feature set
    - _Requirements: 27.2_
  - [ ] 15.3 `docs/specs/view.md` and `docs/specs/plugin.md`: apply every row of the
    design's "view.md write-back" table except §10, which task 16.2 writes once the
    simulator outcome is known
    - _Requirements: 27.3_
  - [ ] 15.4 Update the crate-count comments in the root `Cargo.toml` and
    `crates/engine-core/tests/unsafe_policy.rs` to name every crate that forbids unsafe
    - _Requirements: 27.4_

- [ ] 16. Iced shell and theme (`frame::ui`, `theme`)
  - [ ] 16.1 `color`, `iced_theme`, the per-component style functions, `chord_from_iced`,
    `subscription` (keys always; window mouse only while dragging; `system::theme` and
    `system::theme_changes`), `run_effects`, and `view` building the whole frame from the
    design's layout and visual-states tables, with a caller-supplied `view_area` element.
    This includes the path-edit rejection text in `danger`, the 200 px filter field,
    sidebar rows at the density row height, the operation progress bar and Cancel
    control, and the focus ring; pressing a crumb must not enter edit mode.
    `run_effects` asks `is_focused` only about fields that are drawn (the filter always,
    the path editor only when `path_editor` is true) and joins the answers into one
    `TextFocusResolved`. The sidebar and the view area sit inside a `mouse_area` that
    sends `RegionPressed` for presses no child widget captured
    - _Requirements: 5.5, 5.6, 5.7, 5.8, 14.1, 14.3, 14.4, 14.7, 14.8, 17.3, 17.5, 18.1, 19.7, 20.3, 21.8, 21.9, 21.11, 22.7, 22.10, 23.9, 24.1, 24.2, 24.3, 24.4, 24.5_
  - [ ] 16.2 Headless `iced_test` smoke tests: the frame builds at 900 × 560 in both
    themes and every font scale; `Home` and the status item-count text are found; an
    enabled toolbar click yields its message and a disabled one yields none. If the
    simulator needs a GPU in CI, set `ICED_TEST_BACKEND=tiny-skia` in
    `.github/workflows/ci.yml` and `bitbucket-pipelines.yml`, as Iced's own CI does; if
    it still cannot run, record the cause here and keep the pure tests as evidence.
    Either way, write the outcome into `docs/specs/view.md` §10 (the design's
    write-back row for §10)
    - _Requirements: 25.1, 25.2, 25.3, 27.3_

- [ ] 17. Frame example (`crates/view-host/examples/frame.rs`)
  - A fake folder tree and fake places for the host platform; `iced::application` wired to
    `reduce`/`view`/`subscription`, Inter fonts registered and default, window 1200 × 760
    min 900 × 560; a view-area placeholder showing the item count and the Location's
    name in `text_muted`; answer navigation `HostRequest`s from the tree, apply
    `name_matches` for the listing count, reject non-folder typed paths, keep its own
    history of fake-tree paths to answer Back and Forward, print other requests; print
    a `ThemeError` and exit 1 if `Assets::load` fails
  - Build it with `cargo build -p view-host --example frame`. Do not run it: it opens a
    window (see "Manual verification (developer)")
  - _Requirements: 5.3, 14.2, 14.4, 26.1, 26.2, 26.3, 26.4, 26.5_

- [ ] 18. Final checkpoint — quality gates
  - Run `cargo fmt --all -- --check`,
    `cargo clippy --workspace --all-targets -- -D warnings` and
    `cargo test --workspace --locked` (as CI does) on this host and record the observed
    result. On a Windows host this is the Windows run: record that it was plain `cargo`
    on the Windows dev machine (AGENTS.md), because MOR-22's acceptance criterion names
    the Windows VM. On a Linux host, run Windows through
    `node tests/windows/windows-test.mjs test`, which tests the pushed commit (push
    first, only with the user's go-ahead), with `tests/vm/windows/vm.sh test` as the
    fallback
  - Linux: record the result of the `Test and lint (Linux)` job in
    `.github/workflows/ci.yml` for this branch, or of the same commands on a Linux
    machine. The job runs only after a push to GitHub: ask the user, and never push
    without their go-ahead.
    If no Linux result exists yet, record that. Both Linux jobs install
    `libxkbcommon-dev`, which Iced needs. If another system library is missing, add it
    to `.github/workflows/ci.yml` and `bitbucket-pipelines.yml` and report it
    (`libgtk-3-dev` is only for Iced's `rfd` dialogs, which Morph does not use)
  - Do not run `cargo run -p view-host --example frame`; it opens a window and would
    block. `cargo test` and clippy `--all-targets` already build it
  - Ensure all tests pass, ask the user if questions arise
  - _Requirements: 28.1, 28.2_

## Manual verification (developer)

These checks need a person at a desktop. Record each result here.

- Linux: run `cargo run -p view-host --example frame` in a Linux desktop session and
  confirm the window opens (MOR-22 acceptance criterion; Requirement 28.3). Result:
  not yet run. The development host for this pass is Windows (AGENTS.md), so no Linux
  desktop session was available.
- Windows: run the example with the Windows app theme set to dark, then to light, and
  confirm the `System` theme follows it, including whether the first frame is drawn
  light in dark mode (Requirement 28.4). Result: not yet run. The GUI was not opened
  during this pass, so neither the follow behaviour nor the first-frame colour was
  observed.

## Final checkpoint record (task 18)

Host: Windows (`win32`), plain `cargo` from the repository root, as AGENTS.md directs
for a Windows host. This is the Windows quality-gate run required by Requirement 28.2
(the Windows VM route is for Linux hosts only).

| Command | Observed result |
|---|---|
| `cargo fmt --all -- --check` | Passed, no output (exit 0) |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed (exit 0). Cargo prints pre-existing `unused_dependencies` notes for `crates/app` and `engine-platform-linux`; they come from Cargo's own lint, not rustc, and do not fail the gate |
| `cargo test --workspace --locked` | Passed (exit 0). Every suite reports 0 failed; `view-host` has 49 unit, 3 asset and 4 headless tests; `view-model` has 77 unit and 2 dependency-direction tests. Two tests are ignored by design: `cross_volume_move_manual` (needs a second volume via `MORPH_XVOL_DIR`) and `measure_the_lua_cost_of_data` (a manual Lua measurement) |
| `cargo build -p view-host --example frame` | Passed (exit 0). Built, not run: the example opens a window (task 17) |

Linux (Requirement 28.1): no result yet. The `Test and lint (Linux)` job runs only
after a push to GitHub, and this branch has not been pushed in this pass. There is no
Linux machine available here either, so no local Linux result exists. Both Linux jobs
install `libxkbcommon-dev`; the GitHub test steps (Linux and Windows) and the Bitbucket
Linux job now also set `ICED_TEST_BACKEND=tiny-skia` so the headless `iced_test`
simulator uses the software renderer on a GPU-less runner. The first CI run on a pushed
commit will supply the recorded Linux result.

## Notes

- Sub-tasks marked `*` are optional and can be skipped for a faster MVP; running all
  tasks skips them. These test sub-tasks are required because each proves a MOR-22
  acceptance criterion or a requirement that names a test: 3.4 (contrast), 9.3
  (breadcrumbs), 10.3 (status bar and keymap), 11.2 (toolbar), 12.2 (settings and
  reducer), 14.4 (icon manifest and licence files) and 16.2 (headless smoke tests,
  whose outcome answers one of the story's open questions and goes into view.md §10).
- Code tasks run one at a time. Every code task compiles the same crates, so a
  half-finished module from a parallel task would break the others' builds. Only the
  asset downloads (14.1, 14.2) and the documentation edits (15.1–15.4) share a wave,
  because no task in those waves changes code that another task in the wave compiles.
- Each task references the requirements it satisfies for traceability.
- Property tests each cite a property from the design's Correctness Properties section
  and run at least 100 cases.
- Tasks 14.1 and 14.2 download licensed assets from the recorded sources; they create
  files but write no code.
- The quality-gate task records real output; never report a gate as passing unless it was
  observed (hackathon.md claims policy).
- `iced::system::theme()` is a `Task` while `iced::system::theme_changes()` is a
  `Subscription`, so `frame::ui::subscription` carries the changes and the frame exposes
  `frame::ui::system_theme()` for the application's boot task; the example uses it.

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1"] },
    { "id": 1, "tasks": ["2.1"] },
    { "id": 2, "tasks": ["2.2"] },
    { "id": 3, "tasks": ["2.3"] },
    { "id": 4, "tasks": ["2.4"] },
    { "id": 5, "tasks": ["3.1"] },
    { "id": 6, "tasks": ["3.2"] },
    { "id": 7, "tasks": ["3.3"] },
    { "id": 8, "tasks": ["3.4"] },
    { "id": 9, "tasks": ["3.5"] },
    { "id": 10, "tasks": ["3.6"] },
    { "id": 11, "tasks": ["4.1"] },
    { "id": 12, "tasks": ["4.2"] },
    { "id": 13, "tasks": ["4.3"] },
    { "id": 14, "tasks": ["4.4"] },
    { "id": 15, "tasks": ["4.5"] },
    { "id": 16, "tasks": ["4.6"] },
    { "id": 17, "tasks": ["4.7"] },
    { "id": 18, "tasks": ["4.8"] },
    { "id": 19, "tasks": ["4.9"] },
    { "id": 20, "tasks": ["4.10"] },
    { "id": 21, "tasks": ["5.1"] },
    { "id": 22, "tasks": ["5.2"] },
    { "id": 23, "tasks": ["5.3"] },
    { "id": 24, "tasks": ["5.4"] },
    { "id": 25, "tasks": ["5.5"] },
    { "id": 26, "tasks": ["5.6"] },
    { "id": 27, "tasks": ["5.7"] },
    { "id": 28, "tasks": ["6"] },
    { "id": 29, "tasks": ["7"] },
    { "id": 30, "tasks": ["8.1"] },
    { "id": 31, "tasks": ["8.2"] },
    { "id": 32, "tasks": ["9.1"] },
    { "id": 33, "tasks": ["9.2"] },
    { "id": 34, "tasks": ["9.3"] },
    { "id": 35, "tasks": ["9.4"] },
    { "id": 36, "tasks": ["10.1"] },
    { "id": 37, "tasks": ["10.2"] },
    { "id": 38, "tasks": ["10.3"] },
    { "id": 39, "tasks": ["10.4"] },
    { "id": 40, "tasks": ["11.1"] },
    { "id": 41, "tasks": ["11.2"] },
    { "id": 42, "tasks": ["12.1"] },
    { "id": 43, "tasks": ["12.2"] },
    { "id": 44, "tasks": ["12.3"] },
    { "id": 45, "tasks": ["13"] },
    { "id": 46, "tasks": ["14.1", "14.2"] },
    { "id": 47, "tasks": ["14.3"] },
    { "id": 48, "tasks": ["14.4"] },
    { "id": 49, "tasks": ["14.5"] },
    { "id": 50, "tasks": ["15.1", "15.2", "15.3", "15.4"] },
    { "id": 51, "tasks": ["16.1"] },
    { "id": 52, "tasks": ["16.2"] },
    { "id": 53, "tasks": ["17"] },
    { "id": 54, "tasks": ["18"] }
  ]
}
```

## Review findings

Checked after task 10. This section records gaps that are not already covered by a
numbered task, so a later review does not have to rediscover them.

| Item | Status | Action |
|---|---|---|
| `FrameCommand`, crate-root re-exports, `Place` module placement, `TOOLBAR_SEPARATOR_WIDTH`, stronger properties 9/10/11/13, and out-of-range year tests | Closed | Fixed before task 10 |
| `count` trims the noun's surrounding whitespace | Closed | Requirement 10.2/10.3 and the design's count rule now say the trimmed noun; the implementation already matches |
| `crates/view-model/proptest-regressions/format.txt` | Closed | Kept as a regression seed; the case now passes |
| Iced Linux system package | Closed | `libxkbcommon-dev` is installed in both Linux jobs; task 18 is no longer conditional |
| Headless tests on a GPU-less Linux runner | Closed | The CI test steps set `ICED_TEST_BACKEND=tiny-skia`, which `iced_test` 0.14 reads; the first CI result needs a pushed commit |
| Manual Linux window and Windows theme checks | Pending developer | Not observed in this pass: the host is Windows with no Linux desktop session, and the GUI was not opened. Recorded in "Manual verification (developer)" |
| Layout decisions that need the real window width | Closed | `frame::ui` wraps the toolbar and the path bar in `iced::widget::Responsive`, so `label_mode` and the breadcrumb `collapse` receive the actual available width at layout. The pure functions and their 900/1200 tests are unchanged |
| Ctrl+L left the focused region unchanged | Closed (final review) | `enter_path_edit` now sets `FocusRegion::PathBar` (Requirement 22.8); `edit_path_command_focuses_the_path_bar` regression test added |
| Pressing a popover card's own background closes it | Open (follow-up) | Iced 0.14 has no event-opaque wrapper and `mouse_area` captures only when it emits a message, and the design's `FrameMessage` has no no-op variant, so the full-window dismiss layer also sees presses on the card's padding or title. Buttons inside the card are unaffected. MOR-24's overlay work can close this |
