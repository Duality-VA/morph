# Requirements Document

Feature: view-frame, Jira MOR-22 "View: view model, design tokens and window frame".

## Introduction

MOR-22 delivers `docs/specs/view.md` slices V1, V2 and V7 and requirements V-001 to
V-006, V-009 and V-015 to V-017: a new `view-model` crate of plain view data, the
design tokens, palettes, font and icons, the fixed window frame drawn from a plain
state struct, the keyboard map, the display settings, and an example that opens the
frame on fake data.

These requirements are derived from the design (`design.md` in this directory). They
adopt the design's recommended defaults in "Decisions to confirm" (D1–D27), including
every contract-gap resolution (G1–G15, G17 and G22–G24; the other G numbers are not
used). If a decision is vetoed, the requirements that cite it change with it.

Out of scope: templates (MOR-23); primitive rendering, view-area states, dialogs,
notifications and the diagnostics panel (MOR-24); real data, navigation, launching
files, file operations and storing settings (MOR-25); Lua conversion and `fmt.*`
bindings (MOR-21); theme packages, context menu, thumbnails, column resizing (Should
items); tabs and split panes.

## Glossary

- **Repository**: the Morph git repository at its root.
- **Workspace_Manifest**: the root `Cargo.toml`.
- **View_Model**: the new crate `crates/view-model`.
- **View_Host**: the crate `crates/view-host`.
- **Plugin_Host**: the crate `crates/plugin-host`.
- **Engine_Core**: the crate `crates/engine-core`.
- **Dependency_Test**: the integration test `crates/view-model/tests/dependency_direction.rs`.
- **Closure**: the set of packages reachable from a crate over normal and build dependency edges in `cargo metadata` output filtered to the host platform, excluding dev edges.
- **Token**: a named design value of view.md §3.1 (`ColorToken`, `Tone`, `SurfaceTone`, `TextSize`, `Weight`, `Space`, `Radius`, `Density`).
- **Lua_Spelling**: the string a plugin uses for a Token, icon or small enum value, for example `"text_muted"`, `"md"`, `"folder-open"`.
- **Font_Scale**: the display setting holding a percentage of 90, 100, 110, 120 or 130.
- **Palette**: the thirteen colour values of one theme.
- **Theme_File**: `assets/themes/light.toml` or `assets/themes/dark.toml`.
- **Palette_Parser**: `view_model::Palette::from_toml`.
- **Palette_Printer**: `view_model::Palette::to_toml`.
- **Asset_Loader**: `view_host::Assets::load`, which parses the embedded Theme_Files.
- **Icon_Name**: a value of `view_model::IconName`.
- **View_Schema**: the `view_model` types `ViewNode`, `TableSpec`, `GridSpec`, `ColumnSpec`, `SortSpec`, `Group`, `FieldRef`, `FieldName`, `ElementId`, `Fraction`.
- **Field_Ref_Parser**: `FieldRef::from_str`.
- **Field_Ref_Printer**: `FieldRef`'s `Display` implementation.
- **Action**: `view_model::Action`, a plain action table with a string `type`.
- **Selection**: `view_model::Selection`.
- **Size_Formatter**, **Count_Formatter**, **Date_Formatter**, **Relative_Formatter**: the functions `size`, `count` (with `group_digits`), `date` and `relative` in `view_model::format`.
- **Name_Filter**: `view_model::filter::name_matches`.
- **Frame**: the window frame drawn by `view_host::frame`: Toolbar, Path_Bar, Sidebar, View_Area and Status_Bar.
- **Frame_State**: `view_host::FrameState`, the plain struct the Frame is drawn from.
- **Pane_State**: `view_host::PaneState`, the per-pane part of Frame_State.
- **Reducer**: `view_host::reduce`, which applies one `FrameMessage` to Frame_State and returns effects.
- **Host_Request**: a `view_host::HostRequest` the Frame asks the application to perform.
- **Host_Update**: a `view_host::HostUpdate` the application sends to the Frame.
- **Location**: the folder currently shown in the pane, as a `LocationPath`.
- **Toolbar**, **Path_Bar**, **Sidebar**, **Status_Bar**, **View_Area**: the five regions of view.md §4.
- **Breadcrumb_Builder**: `view_host::frame::breadcrumbs::breadcrumbs`.
- **Collapser**: `view_host::frame::breadcrumbs::collapse`.
- **Path_Editor**: the Path_Bar text field shown in edit mode.
- **Filter_Field**: the Path_Bar text field for the name filter.
- **Text_Field**: the Path_Editor or the Filter_Field.
- **Keymap**: the `KEYMAP` table and `resolve` function in `view_host::frame::keymap`.
- **Settings_Popover**: the card opened by the Toolbar's Settings control.
- **View_Switcher**: the card opened by the Toolbar's View switcher control.
- **Divider**: the draggable line between the Sidebar and the View_Area.
- **Simulator_Tests**: View_Host tests that use `iced_test` 0.14.0's headless `Simulator`.
- **Example**: `crates/view-host/examples/frame.rs`, run with `cargo run -p view-host --example frame`.
- **Quality_Gates**: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
- **Windows_VM**: the provisioned Windows test VM driven by `tests/vm/windows/vm.sh`.
- **Windows_Runner**: `tests/windows/windows-test.mjs`, which runs the suite on the developer's Windows machine from a Linux host; the Windows_VM is its fallback.

## Requirements

### Requirement 1: view-model crate and dependency direction

**User Story:** As a developer of `plugin-host` and `view-host`, I want the view schema in a crate that depends on neither Iced nor Lua, so that each host builds and tests without the other (view.md §8, D9).

#### Acceptance Criteria

1. THE Repository SHALL contain the View_Model as a workspace member at `crates/view-model`, declared in the Workspace_Manifest's `[workspace.dependencies]` as `view-model`.
2. THE View_Model SHALL have exactly `thiserror` and `toml` as direct normal dependencies.
3. THE View_Model Closure SHALL contain no package whose name is `iced` or starts with `iced_`, no package whose name starts with `mlua`, no `tokio`, and no other workspace member.
4. THE View_Host Closure SHALL contain neither `plugin-host` nor any package whose name starts with `mlua`.
5. THE Plugin_Host Closure SHALL contain neither `view-host` nor any package whose name is `iced` or starts with `iced_`.
6. THE Engine_Core Closure SHALL contain none of `view-model`, `view-host`, `plugin-host`, and no package whose name is `iced`, starts with `iced_`, or starts with `mlua`.
7. THE Dependency_Test SHALL compute every Closure from the output of `cargo metadata --format-version 1 --locked --offline --filter-platform <host>`, where `<host>` is the host triple reported by `rustc -vV`, run with the `cargo` binary that built the test, considering normal and build edges and ignoring dev edges.
8. IF the Dependency_Test finds a package that criteria 2 to 6 forbid, THEN THE Dependency_Test SHALL fail with a message naming the crate and the chain of packages that introduced the forbidden package.
9. IF any `.rs` file under `crates/view-model/src` or `crates/view-host/src` contains the text `std::fs`, THEN THE Dependency_Test SHALL fail naming that file.
10. THE View_Model and View_Host crate roots SHALL declare `#![forbid(unsafe_code)]` and `#![warn(missing_docs)]`, and their manifests SHALL declare `[lints] workspace = true`.

### Requirement 2: Iced dependency

**User Story:** As the maintainer, I want one pinned Iced version with a fixed feature set, so that every crate renders with the same toolkit (view.md §8).

#### Acceptance Criteria

1. THE Workspace_Manifest SHALL declare `iced` version `0.14.0` with Iced's default features plus the `tokio` and `svg` features, and without the `image` feature.
2. THE Workspace_Manifest SHALL declare `iced_test` version `0.14.0` and `serde_json` version `1.0.154` for use as dev-dependencies.
3. THE View_Host SHALL depend on `iced`, `view-model` and `engine-core`, and SHALL declare `iced_test`, `proptest` and `toml` as dev-dependencies.
4. THE `Cargo.lock` file SHALL resolve `iced` to version 0.14.0.

### Requirement 3: Design tokens and scales

**User Story:** As a plugin author, I want to style views by naming tokens, so that every view keeps Morph's design language (view.md §3.1, D2).

#### Acceptance Criteria

1. THE View_Model SHALL define `ColorToken` with exactly the thirteen values `background`, `surface`, `surface_alt`, `border`, `text`, `text_muted`, `accent`, `on_accent`, `selection`, `on_selection`, `danger`, `warning`, `success`.
2. THE View_Model SHALL define `Tone` (`default`, `muted`, `accent`, `danger`, `warning`, `success`), `SurfaceTone` (`surface`, `raised`, `none`), `TextSize` (`xs`, `sm`, `md`, `lg`, `xl`), `Weight` (`regular`, `bold`), `Space` (`xs`, `sm`, `md`, `lg`, `xl`), `Radius` (`sm`, `md`) and `Density` (`compact`, `comfortable`), each with an `ALL` list, an `as_str` returning its Lua_Spelling, and a `from_name` parser.
3. FOR ALL Token values `v`, THE View_Model SHALL return `Some(v)` from `from_name(as_str(v))`, and FOR ALL strings `s` for which `from_name(s)` returns `Some(v)`, `as_str(v)` SHALL equal `s` (round-trip property).
4. THE View_Model SHALL map `Tone` values to `ColorToken` values as `default`→`text`, `muted`→`text_muted`, `accent`→`accent`, `danger`→`danger`, `warning`→`warning`, `success`→`success`.
5. THE View_Model SHALL give `TextSize` base sizes of 11, 12, 13, 15 and 18 logical pixels, `Space` sizes of 4, 8, 12, 16 and 24 pixels, `Radius` sizes of 4 and 6 pixels, and `Density` row heights of 24 (`compact`) and 32 (`comfortable`) pixels.
6. THE View_Model SHALL construct a Font_Scale only from the percentages 90, 100, 110, 120 and 130, returning `None` for every other value.
7. WHEN `step_up` or `step_down` is applied to a Font_Scale, THE View_Model SHALL return the adjacent percentage, saturating at 130 and 90.
8. THE View_Model SHALL compute `text_px(size, scale)` as `(base × percent + 50) / 100` in integer arithmetic.
9. THE View_Model SHALL leave spacing, radius and row-height values unchanged by the Font_Scale.
10. THE View_Model SHALL define a single line height of 1.3 times the text size for every `TextSize`.

### Requirement 4: Palettes and theme files

**User Story:** As a user, I want light and dark palettes with readable contrast, so that the frame is legible in either theme (view.md §3.1, V-015).

#### Acceptance Criteria

1. THE Repository SHALL contain the Theme_Files `assets/themes/light.toml` and `assets/themes/dark.toml`, each with `schema = 1`, `mode` set to `"light"` or `"dark"`, and a `[colors]` table holding all thirteen ColorToken keys with the hex values listed in the design's palette table.
2. WHEN the Palette_Parser receives text with `schema = 1`, a `mode` of `"light"` or `"dark"`, and a `[colors]` table holding every ColorToken key as a `#RRGGBB` string, THE Palette_Parser SHALL return the corresponding Palette.
3. IF the text given to the Palette_Parser is not valid TOML, THEN THE Palette_Parser SHALL return `ThemeError::Syntax`.
4. IF the text given to the Palette_Parser lacks a ColorToken key, THEN THE Palette_Parser SHALL return `ThemeError::MissingColor` naming the key.
5. IF the text given to the Palette_Parser contains a key that the theme file format does not define, THEN THE Palette_Parser SHALL return `ThemeError::UnknownKey` naming the key.
6. IF a colour value is not a string of the form `#RRGGBB`, THEN THE Palette_Parser SHALL return `ThemeError::InvalidColor` naming the key and the value.
7. IF `schema` is not `1` or `mode` is neither `"light"` nor `"dark"`, THEN THE Palette_Parser SHALL return `ThemeError::Schema` or `ThemeError::Mode` respectively.
8. THE Palette_Printer SHALL format a Palette and a theme mode in the Theme_File format, with colour keys in `ColorToken::ALL` order and values as uppercase `#RRGGBB`.
9. FOR ALL Palettes `p` and modes `m`, THE Palette_Parser SHALL return `p` for the output of the Palette_Printer given `p` and `m` (round-trip property).
10. THE View_Model SHALL provide `contrast_ratio(a, b)` computing the WCAG 2.x contrast ratio from relative luminance.
11. THE bundled Palettes SHALL give a contrast ratio of at least 4.5:1 for `text`, `text_muted`, `accent`, `danger`, `warning` and `success` on each of `background`, `surface` and `surface_alt`, for `on_accent` on `accent`, and for `on_selection` on `selection`, in both themes.
12. THE bundled Palettes SHALL give a contrast ratio of at least 3:1 for `accent` against `surface` and against `selection`, and for `text_muted` against `background`, in both themes.

### Requirement 5: Asset loading and theme resolution

**User Story:** As the application shell, I want every asset embedded and the active palette resolved from the user's choice, so that the UI thread never reads files and the theme follows the system when asked (tech.md, view.md §3.2).

#### Acceptance Criteria

1. THE View_Host SHALL embed both Theme_Files, both font files and every icon file at compile time with `include_str!` or `include_bytes!`.
2. WHEN the Asset_Loader runs, THE Asset_Loader SHALL parse each embedded Theme_File exactly once and return both Palettes, or the first `ThemeError` encountered.
3. IF the Asset_Loader returns a `ThemeError`, THEN THE Example SHALL print the error to standard error and exit with status 1.
4. THE View_Model SHALL resolve a `ThemeChoice` against a `SystemMode` as: `Light` → light, `Dark` → dark, `System` with `Dark` → dark, `System` with `Light` or `Unknown` → light.
5. WHEN the Frame application starts, THE View_Host SHALL request the platform theme through `iced::system::theme` and deliver it to the Reducer as `FrameMessage::SystemModeChanged`.
6. WHILE the Frame application runs, THE View_Host SHALL subscribe to `iced::system::theme_changes` and deliver each change as `FrameMessage::SystemModeChanged`.
7. WHEN the platform reports no theme preference, THE View_Host SHALL deliver `SystemMode::Unknown`.
8. THE View_Host SHALL build the Iced base theme from the resolved Palette, so that Iced's built-in widget parts (scrollbars, menus, carets) use Palette colours.

### Requirement 6: Bundled font and icon set

**User Story:** As a user on Linux or Windows, I want the same font and icons on every machine, so that Morph looks identical whatever is installed (view.md §3.1).

#### Acceptance Criteria

1. THE Repository SHALL contain `assets/fonts/Inter/Inter-Regular.ttf` and `assets/fonts/Inter/Inter-Bold.ttf` from the Inter 4.1 release, and `assets/fonts/Inter/OFL.txt` holding that release's SIL Open Font License 1.1 text.
2. THE Repository SHALL contain one SVG file per Icon_Name at `assets/icons/<Lua_Spelling>.svg`, copied from the Tabler Icons 3.53.0 `icons/outline` directory, together with `assets/icons/LICENSE` holding Tabler's MIT licence text.
3. THE Repository SHALL contain `assets/icons/manifest.toml` mapping each Icon_Name's Lua_Spelling to its Tabler source file name and recording the Tabler version.
4. THE Repository SHALL contain `assets/README.md` recording, for the font and the icon set, the source URL, the version, the release date and the licence.
5. THE View_Model SHALL define `IconName` with the 45 values listed in the design, each with an `as_str` returning its kebab-case Lua_Spelling and a `from_name` parser.
6. FOR ALL Icon_Names `n`, THE View_Model SHALL return `Some(n)` from `from_name(as_str(n))` (round-trip property).
7. IF `assets/icons/manifest.toml` lists a different set of names than `IconName::ALL`, or either licence file is missing, THEN a View_Host test SHALL fail naming the difference or the missing file.
8. WHEN the Frame application starts, THE View_Host SHALL register both Inter font files with Iced and set Inter as the default font.

### Requirement 7: View schema types

**User Story:** As the developer of MOR-21, MOR-23 and MOR-24, I want a complete typed schema for view definitions, so that Lua conversion and rendering share one model (view.md §6–§8).

#### Acceptance Criteria

1. THE View_Model SHALL define `ViewNode` as a non-exhaustive enum with the variants `Column`, `Row`, `Container`, `Scrollable`, `Spacer`, `Divider`, `Text`, `Icon`, `Badge`, `Progress`, `Button`, `Input`, `Toggle`, `Select`, `Table`, `Tree` and `Grid`, carrying the properties listed for them in view.md §7 and the design.
2. THE View_Model SHALL define `TableSpec`, `ColumnSpec`, `SortSpec`, `GridSpec` and `Group` with the fields of view.md §6.2 and §6.4, and `TableSpec::default_columns` SHALL return the columns `name` (weight 3), `size`, `kind` and `modified` (weight 1 each).
3. THE Field_Ref_Parser SHALL accept `name`, `size`, `modified`, `created`, `kind` and `ext` as built-in field references, and `fields.<name>` as a scraped field reference where `<name>` matches `[a-z][a-z0-9_]*` and is at most 64 bytes long.
4. IF the Field_Ref_Parser receives any other string, THEN THE Field_Ref_Parser SHALL return a `FieldRefError` containing the input.
5. THE Field_Ref_Printer SHALL format a `FieldRef` as the string the Field_Ref_Parser accepts for it.
6. FOR ALL valid `FieldRef` values `r`, THE Field_Ref_Parser SHALL return `r` for the output of the Field_Ref_Printer given `r`, and FOR ALL strings `s` the Field_Ref_Parser accepts, the printed result SHALL equal `s` (round-trip property).
7. THE View_Model SHALL construct an `ElementId` only from a non-empty string of at most 64 bytes.
8. WHEN `Fraction::from_f64` receives any value other than NaN, including positive and negative infinity, THE View_Model SHALL clamp the value to 0.0 through 1.0 and store it in per-mille; IF the value is NaN, THEN THE View_Model SHALL return `None`.
9. THE View_Model SHALL give every enum used by the View_Schema an `as_str` returning its Lua_Spelling and a `from_name` parser that round-trips with it.

### Requirement 8: Actions and selection types

**User Story:** As the host, I want actions and selection modelled as typed data, so that routing and selection never depend on string parsing in several places (plugin.md §10.2, view.md §6.1).

#### Acceptance Criteria

1. THE View_Model SHALL define `ActionValue` with the variants boolean, integer, number, string and table, and `ActionKey` with the variants integer index and string name.
2. IF `Action::new` receives fields without a non-empty string value under the key `type`, THEN THE View_Model SHALL return `ActionError::MissingType`.
3. WHEN an Action's `type` is `host.open` and its `id` field is a string, THE View_Model SHALL route it as `ActionRoute::Host(HostAction::Open)` with that id.
4. WHEN an Action's `type` is `host.select` and its `ids` field is a table whose values are all strings, THE View_Model SHALL route it as `ActionRoute::Host(HostAction::Select)` with those ids in table order.
5. IF an Action's `type` starts with `host.` and the Action matches neither criterion 3 nor criterion 4, THEN THE View_Model SHALL route it as `ActionRoute::Rejected` with a reason naming the type.
6. WHEN an Action's `type` does not start with `host.`, THE View_Model SHALL route it as `ActionRoute::Plugin`.
7. WHEN `with_value(v)` is called on an Action, THE View_Model SHALL return a copy whose `value` field is `v` and whose other fields are unchanged.
8. THE View_Model SHALL build `Action::open(id)` and `Action::select(ids)` so that they route to `HostAction::Open` and `HostAction::Select` with the same ids.
9. THE View_Model SHALL define `SessionId` as an opaque newtype over a string and `Selection` holding a set of SessionIds, an optional anchor and an optional focus.
10. WHEN `Selection::replace` receives ids, THE View_Model SHALL hold exactly those ids and set both anchor and focus to the first id given, or to `None` when none is given.
11. WHEN `Selection::retain` removes the anchor or the focus id, THE View_Model SHALL set that field to `None`.

### Requirement 9: Size formatter

**User Story:** As a user, I want file sizes shown the same way in the frame and in every view, so that numbers are comparable at a glance (plugin.md §11, contract gap G1).

#### Acceptance Criteria

1. WHEN the Size_Formatter receives a byte count below 1000, THE Size_Formatter SHALL return the count followed by ` B`, for example `0 B` and `999 B`.
2. WHEN the Size_Formatter receives a byte count of 1000 or more, THE Size_Formatter SHALL select the largest decimal unit among `kB`, `MB`, `GB`, `TB`, `PB` and `EB` whose value (1000, 1000², …) does not exceed the count.
3. WHEN the value in the selected unit, rounded half up to tenths, is below 100, THE Size_Formatter SHALL print it with exactly one decimal digit and a `.` separator, for example `1.0 kB` and `12.4 MB`.
4. WHEN the value in the selected unit, rounded half up to tenths, is 100 or more, THE Size_Formatter SHALL print the byte count divided by the unit, rounded half up to a whole number from the byte count itself rather than from the rounded tenths, for example `123 MB`, and 999,499 bytes as `999 kB`.
5. WHEN rounding produces 1000 in the selected unit, THE Size_Formatter SHALL print the value in the next larger unit instead, so that 999,950 bytes print as `1.0 MB`.
6. THE Size_Formatter SHALL return a result for every `u64` value, including `u64::MAX` (`18.4 EB`), using integer arithmetic.

### Requirement 10: Count formatter

**User Story:** As a user, I want counts with correct singular and plural forms, so that status text reads naturally (plugin.md §11, G1).

#### Acceptance Criteria

1. THE Count_Formatter SHALL format a number with an ASCII comma between every group of three digits counted from the right, for example `1,234,567`, and without a separator below 1000.
2. WHEN `count(n, noun)` is called with `n` equal to 1, THE Count_Formatter SHALL return the grouped number, a space and the noun with surrounding whitespace trimmed, for example `1 item`.
3. WHEN `count(n, noun)` is called with `n` other than 1, THE Count_Formatter SHALL return the grouped number, a space and the plural of the noun with surrounding whitespace trimmed.
4. THE Count_Formatter SHALL form the plural by replacing a final `y` preceded by an ASCII consonant with `ies`, by appending `es` to a noun ending in `s`, `x`, `z`, `ch` or `sh`, and by appending `s` otherwise.
5. WHEN the noun is empty after trimming whitespace, THE Count_Formatter SHALL return the grouped number alone.

### Requirement 11: Date formatter

**User Story:** As a user, I want dates in one unambiguous format, so that a date reads the same to everyone (plugin.md §11, G1).

#### Acceptance Criteria

1. THE Date_Formatter SHALL format an instant given as Unix epoch milliseconds as `YYYY-MM-DD HH:MM` in the proleptic Gregorian calendar with a 24-hour clock and no seconds.
2. THE Date_Formatter SHALL apply the offset returned by the given `ZoneOffsets` for that instant before formatting, with saturating addition.
3. THE View_Model SHALL provide `FixedOffset`, a `ZoneOffsets` implementation returning one constant offset clamped to plus or minus 18 hours, and `FixedOffset::UTC`.
4. WHEN the local year is outside 0 through 9999, THE Date_Formatter SHALL print the year with at least four digits, preceded by `-` when the year is negative.
5. THE Date_Formatter SHALL return a result for every `i64` instant and every offset within plus or minus 18 hours.

### Requirement 12: Relative time formatter

**User Story:** As a user, I want recent times shown as "5 minutes ago", so that I can judge recency without reading a date (plugin.md §11, G1).

#### Acceptance Criteria

1. WHEN the absolute difference between `now` and the instant is below 45 seconds, THE Relative_Formatter SHALL return `just now`.
2. WHEN the instant is in the past by 45 seconds or more, THE Relative_Formatter SHALL return the counted unit followed by ` ago`, and WHEN the instant is in the future by 45 seconds or more, THE Relative_Formatter SHALL return `in ` followed by the counted unit.
3. THE Relative_Formatter SHALL choose the counted unit from the absolute difference `a` as: below 90 s → 1 minute; below 45 min → minutes; below 90 min → 1 hour; below 22 h → hours; below 36 h → 1 day; below 26 days → days; below 46 days → 1 month; below 320 days → months of 30.4375 days; otherwise years of 365.25 days with a minimum of 1.
4. THE Relative_Formatter SHALL round each count half up in integer millisecond arithmetic and format it with the Count_Formatter rules (`1 minute`, `2 minutes`).
5. THE Relative_Formatter SHALL compute the difference with saturating subtraction and return a result for every pair of `i64` values.

### Requirement 13: Name filter

**User Story:** As a user, I want to type part of a name and see only matching entries in every view, so that I find a file without knowing how the view is arranged (view.md §4.2, V-004).

#### Acceptance Criteria

1. WHEN the Name_Filter receives a query that is empty after trimming leading and trailing whitespace, THE Name_Filter SHALL report a match for every name.
2. WHEN the Name_Filter receives a non-empty trimmed query, THE Name_Filter SHALL report a match exactly when the per-character lowercase form of the name contains the per-character lowercase form of the trimmed query.
3. THE Name_Filter SHALL lowercase per character with `char::to_lowercase`, so that the result does not depend on the surrounding characters.

### Requirement 14: Frame layout and pane state

**User Story:** As a user, I want a recognisable file-explorer window around every view, so that I can navigate and work whatever the active plugin does (view.md §4, V-001, D1).

#### Acceptance Criteria

1. THE Frame SHALL draw, from top to bottom, a Toolbar 44 logical pixels high, a Path_Bar 36 pixels high, a row holding the Sidebar, the Divider and the View_Area, and a Status_Bar 28 pixels high.
2. THE Frame application SHALL open with a window size of 1200 × 760 and SHALL set a minimum window size of 900 × 560.
3. THE Frame SHALL fill the Toolbar, Path_Bar, Sidebar and Status_Bar with the `surface` colour and the View_Area with the `background` colour.
4. THE Frame SHALL draw the View_Area content as an element supplied by the caller of `view`, and the Example SHALL supply a placeholder showing the item count and the Location's name in `text_muted`.
5. THE Frame_State SHALL hold the display settings, the places, the home location, the focused region, the open popover, the divider drag flag, the clipboard state, the operation status, the queued-operation count, the plugin-issue count, the scrape status, and exactly one Pane_State.
6. THE Pane_State SHALL hold the Location, the navigation history, the listing summary, the selection summary, the offered views, the filter text, the path-edit state and the watch state.
7. THE View_Host SHALL draw the Frame only from Frame_State, the loaded assets and the caller's View_Area element, without reading any other state.
8. THE View_Host `view` function SHALL be generic over the caller's message type and SHALL map every Frame message through a caller-supplied function.
9. WHEN a `HostUpdate::Navigated` arrives while a Location exists, THE Reducer SHALL first update the navigation history: for `NavKind::New`, push the previous Location onto the back history and clear the forward history; for `NavKind::Back`, pop the back history and push the previous Location onto the forward history; for `NavKind::Forward`, pop the forward history and push the previous Location onto the back history.
10. WHEN a `HostUpdate::Navigated` arrives, THE Reducer SHALL set the Location to the reported location and clear the selection summary.

### Requirement 15: Toolbar

**User Story:** As a user, I want toolbar buttons that are enabled exactly when they can act, so that the toolbar tells me what I can do (view.md §4.1, V-002).

#### Acceptance Criteria

1. THE Toolbar SHALL show, left to right, the groups Navigation (Back, Forward, Up, Refresh), Create (New folder), Clipboard (Cut, Copy, Paste) and Organise (Rename, Delete), separated by vertical rules, followed by flexible space and the View group (View switcher, Show hidden, Settings).
2. THE Toolbar SHALL enable Back exactly when the pane history can go back, and Forward exactly when it can go forward.
3. THE Toolbar SHALL enable Up exactly when a Location exists and the Location is not a root.
4. THE Toolbar SHALL enable Refresh exactly when a Location exists.
5. THE Toolbar SHALL enable New folder exactly when a Location exists and its writability is not `ReadOnly`.
6. THE Toolbar SHALL enable Cut, Copy and Delete exactly when at least one entry is selected, and Rename exactly when exactly one entry is selected.
7. THE Toolbar SHALL enable Paste exactly when the clipboard state is not `Empty`.
8. THE Toolbar SHALL always enable the View switcher, Show hidden and Settings controls.
9. WHILE a control is disabled, THE Toolbar SHALL keep the control visible in its position, draw it with the disabled style, and send no message when it is pressed.
10. WHEN an enabled Back, Forward, Up, Refresh, New folder, Cut, Copy, Paste, Rename or Delete control is pressed, THE Reducer SHALL emit the matching Host_Request, with Delete emitting `HostRequest::Trash`.
11. THE Toolbar SHALL give every control a tooltip with the control's name and, where the Keymap binds the control's command, the key label taken from the Keymap.
12. THE Toolbar SHALL draw Show hidden as active while hidden files are shown, and the View switcher or Settings control as active while its card is open.
13. WHEN the estimated width of the labelled Toolbar exceeds the available width, THE Toolbar SHALL draw every control without its label, keeping icons and tooltips.

### Requirement 16: Breadcrumbs

**User Story:** As a user, I want breadcrumbs relative to my home folder, so that the path bar shows where I am in the words I use (view.md §4.2, V-003).

#### Acceptance Criteria

1. WHEN the Location starts with the home location, THE Breadcrumb_Builder SHALL return a first crumb labelled `Home` followed by one crumb per Location segment below the home location.
2. WHEN the Location does not start with the home location, or no home location is known, THE Breadcrumb_Builder SHALL return a first crumb holding the root label followed by one crumb per Location segment.
3. THE View_Host SHALL derive the root label from the top ancestor of the engine path: `/` for the Unix root, the drive letter and colon for a Windows drive root (for example `C:`), `\\server\share` for a UNC root, with a `\\?\` prefix removed and a `\\?\UNC\` prefix replaced by `\\`.
4. WHILE the path style is Windows, THE View_Host SHALL compare the Location with the home location per character case-insensitively; WHILE the path style is Unix, THE View_Host SHALL compare them exactly.
5. THE Breadcrumb_Builder SHALL give each crumb the depth of its target, strictly increasing from the first crumb to the last, with the last crumb's depth equal to the Location's depth.
6. WHEN a crumb is pressed, THE Reducer SHALL emit `HostRequest::Navigate(NavTarget::Crumb { depth })` with that crumb's depth.
7. WHEN the total estimated width of the crumbs and separators does not exceed the available width, or at most three crumbs exist, THE Collapser SHALL hide no crumb.
8. WHEN the crumbs do not fit, THE Collapser SHALL hide the smallest number of consecutive crumbs starting at the second crumb that makes the rest fit together with the `…` control, and SHALL hide at most all crumbs between the first and the last two.
9. THE Collapser SHALL keep the first crumb and the last two crumbs visible in every case.
10. WHEN a hidden crumb is chosen from the `…` control, THE Reducer SHALL emit the same request as pressing that crumb.
11. THE View_Host SHALL estimate a crumb's width as its character count × 0.58 × its text size plus 16 pixels of padding, plus 20 pixels when the crumb shows an icon.

### Requirement 17: Path editing

**User Story:** As a user, I want to type or paste a path, so that I can jump to any folder directly (view.md §4.2).

#### Acceptance Criteria

1. WHEN the Path_Bar's blank space is pressed or the Edit path command runs, THE Reducer SHALL enter edit mode with the Path_Editor text set to the Location's full display path, and SHALL emit effects that focus the Path_Editor and select its whole text.
2. WHEN the Path_Editor is submitted, THE Reducer SHALL emit `HostRequest::Navigate(NavTarget::Typed(text))` with the editor's text.
3. WHEN a `HostUpdate::PathRejected` arrives during edit mode, THE Frame SHALL keep the typed text and show the rejection reason next to the Path_Editor in the `danger` colour.
4. WHEN a `HostUpdate::Navigated` arrives, THE Reducer SHALL leave edit mode.
5. WHEN a crumb is pressed, THE Frame SHALL deliver the press to the crumb and SHALL NOT enter edit mode.

### Requirement 18: Filter field

**User Story:** As a user, I want a filter box in the path bar, so that I can narrow the current folder in any view (view.md §4.2, V-004, D5).

#### Acceptance Criteria

1. THE Path_Bar SHALL show the Filter_Field at its right end, 200 logical pixels wide, with the placeholder `Filter…`.
2. WHEN the Filter_Field text changes, THE Reducer SHALL store the text in the Pane_State and emit `HostRequest::FilterChanged` with the new text.
3. WHEN a `HostUpdate::Navigated` arrives, THE Reducer SHALL clear the filter text.

### Requirement 19: Places sidebar

**User Story:** As a user, I want my home folder and drives listed with the current one highlighted, so that I can see and change where I am (view.md §4.3, V-005).

#### Acceptance Criteria

1. THE Sidebar SHALL show a section headed `PLACES` holding every place of kind Home, followed by a section headed `DEVICES` holding every other place in the order the engine reported its roots.
2. THE View_Host SHALL label a place of kind Home `Home`; a place whose path is a root with its root label (for example `C:` or `/`); and any other place with the root's display name.
3. WHEN a root's display name differs from both the place label and the root path's display string, THE View_Host SHALL show the display name as a secondary label in `text_muted` beside the place label.
4. THE Sidebar SHALL show the icons `home` for Home, `drive` for Filesystem and Drive, `removable` for Removable and `network` for Network places, and SHALL show a root of any kind the engine adds later as a Drive place in the DEVICES section.
5. WHEN a Location exists, THE Sidebar SHALL highlight the place whose path is the longest prefix of the Location, using the comparison rule of Requirement 16 criterion 4, and SHALL highlight no place when none is a prefix.
6. WHEN a place is pressed, THE Reducer SHALL set the focused region to the Sidebar and emit `HostRequest::Navigate(NavTarget::Place { index })`.
7. THE Sidebar SHALL draw place rows at the row height of the current density.

### Requirement 20: Status bar

**User Story:** As a user, I want the status bar to say how many items there are, what is selected and what is happening, so that the frame stays truthful whatever the view shows (view.md §4.4, V-006).

#### Acceptance Criteria

1. WHILE nothing is selected, THE Status_Bar SHALL show the item count in the form produced by `count(item_count, "item")`.
2. WHILE at least one entry is selected, THE Status_Bar SHALL append ` · {n} selected` with the grouped selection count, then ` · {size}` with the Size_Formatter result for the selected files' total bytes when at least one file is selected, then ` · {count(folders, "folder")}` when at least one folder is selected.
3. WHILE an operation runs, THE Status_Bar SHALL show the operation verb (`Copying`, `Moving`, `Moving to Trash` or `Deleting`), the item count, and the percentage, followed by a progress bar and a Cancel control.
4. THE View_Host SHALL compute the operation percentage as the floor of bytes done × 100 / bytes total when bytes total is above 0, otherwise as the floor of items done × 100 / items total when items total is above 0, clamped to 0 through 100, and SHALL omit it when both totals are 0.
5. WHEN queued operations exist, THE Status_Bar SHALL append ` · +{n} queued` to the operation text.
6. WHILE a scrape is in progress with fewer entries done than its total, THE Status_Bar SHALL show `Reading {view title} {done} / {total}`.
7. WHILE the plugin-issue count is above 0, THE Status_Bar SHALL show the count in the form produced by `count(n, "issue")`, and WHEN that badge is pressed, THE Reducer SHALL emit `HostRequest::OpenDiagnostics`.
8. WHILE the watch state is Live, THE Status_Bar SHALL show a `success` dot and `Live`; WHILE it is Not live, THE Status_Bar SHALL show `Not live` with a tooltip naming the reason; WHILE it is Inactive, THE Status_Bar SHALL show no watch indicator.
9. WHEN the Cancel control is pressed, THE Reducer SHALL emit `HostRequest::CancelOperation`.

### Requirement 21: Keyboard map

**User Story:** As a keyboard user, I want every frame shortcut of view.md §4.7 to work, and text editing to win inside text fields, so that typing a path never trashes a file (view.md §4.7, V-009).

#### Acceptance Criteria

1. THE Keymap SHALL be a table with one row per binding holding the key chord, the command, the text-field rule, the repeat rule and the key label, containing exactly the nineteen rows of the design's keymap table.
2. THE Keymap SHALL match a key chord only when its key and all four modifiers (Ctrl, Alt, Shift, logo) equal a row's chord exactly.
3. WHILE a Text_Field has focus, THE Keymap SHALL return no command for the rows Backspace, Ctrl+A, Ctrl+C, Ctrl+X, Ctrl+V, F2, Delete and Shift+Delete.
4. WHILE a Text_Field has focus, THE Keymap SHALL return the row's command for the rows Alt+Left, Alt+Right, Alt+Up, F5, Ctrl+L, Ctrl+F, Ctrl+H, Ctrl+Shift+N, Esc, Tab and Shift+Tab.
5. WHILE no Text_Field has focus, THE Keymap SHALL return the row's command for every row.
6. WHEN a key press is an auto-repeat, THE Keymap SHALL return a command only for the rows Alt+Left, Alt+Right, Alt+Up, Backspace, Tab and Shift+Tab.
7. WHEN a key press matches a text-wins row and a widget captured the event, THE Reducer SHALL run no command.
8. WHEN a key press matches a text-wins row and no widget captured the event, THE Reducer SHALL query whether the Filter_Field has focus and, while edit mode is active, whether the Path_Editor has focus, and SHALL run the command only when neither queried field has focus.
9. IF the focus query returns no answer, THEN THE Reducer SHALL treat a Text_Field as focused.
10. WHEN a command maps to a Toolbar control that is disabled, THE Reducer SHALL emit no Host_Request for the command.
11. THE View_Host SHALL convert Iced key events into key chords using the logical key, lowercasing character keys.

### Requirement 22: Esc cascade and focus regions

**User Story:** As a keyboard user, I want Esc to undo the most recent transient state and Tab to move between regions, so that I can always get back to a calm frame (view.md §4.7).

#### Acceptance Criteria

1. WHEN the Esc command runs while a popover is open, THE Reducer SHALL close the popover.
2. WHEN the Esc command runs while no popover is open and edit mode is active, THE Reducer SHALL leave edit mode and show the breadcrumbs again.
3. WHEN the Esc command runs while no popover is open, edit mode is inactive and the filter text is not empty, THE Reducer SHALL clear the filter text and emit `HostRequest::FilterChanged` with an empty string.
4. WHEN the Esc command runs while no popover is open, edit mode is inactive, the filter is empty and at least one entry is selected, THE Reducer SHALL emit `HostRequest::ClearSelection`.
5. WHEN the Focus next command runs, THE Reducer SHALL move the focused region from Sidebar to Path_Bar, from Path_Bar to View_Area, and from View_Area to Sidebar, and SHALL emit an effect that removes focus from every Text_Field.
6. WHEN the Focus previous command runs, THE Reducer SHALL move the focused region in the reverse order and SHALL emit an effect that removes focus from every Text_Field.
7. THE Frame SHALL draw a 2-pixel `accent` focus ring inside the focused region.
8. WHEN the Edit path command runs, THE Reducer SHALL set the focused region to the Path_Bar; WHEN the Focus filter command runs, THE Reducer SHALL set the focused region to the Path_Bar and emit an effect that focuses the Filter_Field.
9. WHEN a crumb or the Path_Bar's blank space is pressed, or the text of the Path_Editor or the Filter_Field changes, THE Reducer SHALL set the focused region to the Path_Bar.
10. WHEN `FrameMessage::RegionPressed(region)` arrives, THE Reducer SHALL set the focused region to that region, and THE View_Host SHALL send `RegionPressed` for a press inside the Sidebar or the View_Area that no child widget captured.

### Requirement 23: Display settings

**User Story:** As a user, I want to change theme, text size, density, sidebar width and hidden files and see the change at once, so that Morph fits my eyes and screen (view.md §3.2, V-016).

#### Acceptance Criteria

1. THE Frame_State SHALL hold display settings with the defaults theme `System`, Font_Scale 100, density `comfortable`, sidebar width 220 pixels and hidden files not shown.
2. WHEN the Settings control is pressed, THE Reducer SHALL open the Settings_Popover, which holds a theme choice (System, Light, Dark), a text-size control with step-down and step-up buttons showing the current percentage, a density choice (Compact, Comfortable) and a hidden-files toggle.
3. WHEN a theme, Font_Scale or density message arrives, THE Reducer SHALL change only the matching display setting and SHALL return no effect.
4. WHEN a system theme message arrives, THE Reducer SHALL change only the stored system mode and SHALL return no effect.
5. WHEN the hidden-files setting changes, THE Reducer SHALL change only that setting and emit `HostRequest::ShowHiddenChanged` with the new value.
6. WHEN the Divider is pressed, THE Reducer SHALL start a drag; WHILE a drag is active, THE Reducer SHALL set the sidebar width to the pointer's horizontal position rounded to whole pixels and clamped to 160 through 360 pixels.
7. IF a pointer position is not a finite number, THEN THE Reducer SHALL keep the current sidebar width.
8. WHEN the left mouse button is released or the pointer leaves the window during a drag, THE Reducer SHALL end the drag.
9. WHILE no drag is active, THE View_Host SHALL not subscribe to window pointer-movement events.
10. WHEN a display setting changes, THE View_Host SHALL draw the next frame from the changed setting without rebuilding or reloading any other part of Frame_State or the loaded assets.
11. WHEN the View switcher control is pressed, THE Reducer SHALL open the View_Switcher, which lists each offered view with its icon and title and marks the active one with the `check` icon; WHEN a view is chosen, THE Reducer SHALL close the card and emit `HostRequest::SwitchView` with that view's id.
12. WHEN the area outside an open card is pressed, THE Reducer SHALL close the card.

### Requirement 24: Visual states

**User Story:** As a user, I want every control to show when it is hovered, pressed, focused, disabled or current, so that the frame responds visibly and predictably (view.md §3.1, §12 D2).

#### Acceptance Criteria

1. THE Frame SHALL style every Toolbar control, crumb, Text_Field, Sidebar row, Divider, Status_Bar item, popover card and tooltip with the tokens listed for each state in the design's visual-states table.
2. THE Frame SHALL keep every control's size unchanged across its normal, hover, pressed, focused, disabled and active states.
3. THE Frame SHALL draw the last crumb in bold, separate crumbs with a 12-pixel `chevron-right` icon in `text_muted`, and draw Sidebar section headers in the `xs` size, bold, uppercase, in `text_muted`.
4. THE Frame SHALL draw icons at 18 pixels in the Toolbar, 16 pixels in the Path_Bar, the Sidebar and popover rows, and 14 pixels in the Status_Bar.
5. THE Frame SHALL take every colour from the resolved Palette and every size from the Token scales or the frame metrics in the design.

### Requirement 25: Headless frame tests

**User Story:** As the maintainer, I want a few tests that build the real Iced frame without a window, so that a broken widget tree is caught in CI (view.md §10).

#### Acceptance Criteria

1. THE Simulator_Tests SHALL build the Frame at 900 × 560 for both themes and for every Font_Scale step, and SHALL find the text `Home` and the Status_Bar item-count text in each build.
2. WHEN the Simulator_Tests click an enabled Toolbar control, THE Simulator_Tests SHALL observe the control's Frame message, and WHEN they click a disabled control, THE Simulator_Tests SHALL observe no message.
3. IF the Simulator_Tests cannot run in the Linux CI environment, THEN the implementation task SHALL record the failure and its cause in `tasks.md`, and the pure tests SHALL remain the evidence for Requirements 15 to 23.

### Requirement 26: Frame example

**User Story:** As a judge or reviewer, I want to open the frame with one command, so that I can see the window without the rest of the application (MOR-22 scope item 10).

#### Acceptance Criteria

1. WHEN `cargo run -p view-host --example frame` runs, THE Example SHALL open a window showing the Frame with a fake folder tree, fake places for the host platform, and a View_Area placeholder.
2. WHEN the Frame emits a navigation Host_Request, THE Example SHALL answer it from the fake folder tree with `HostUpdate::Navigated`, or with `HostUpdate::PathRejected` for a typed path that is not a folder of the fake tree.
3. WHEN the Frame emits any other Host_Request, THE Example SHALL print the request to standard output.
4. THE Example SHALL apply the Name_Filter to the fake folder's names and report the resulting item count through `HostUpdate::Listing`.
5. THE Example SHALL keep its own history of fake-tree paths to answer Back and Forward requests, because `LocationPath` is display-only.

### Requirement 27: Documentation and contract write-back

**User Story:** As a maintainer of the long-term contract, I want steering and view.md to state what this story decided, so that the next story reads one source of truth.

#### Acceptance Criteria

1. THE `.kiro/steering/structure.md` file SHALL list `view-model` in the crate layout with its responsibility, and SHALL update the "Where things belong" table so that a new UI primitive is a `view-model` type, a `view-host` renderer and a plugin API spec entry.
2. THE `.kiro/steering/tech.md` file SHALL state that `view-host` depends on `view-model` and that `plugin-host` may depend on it (MOR-21 adds that edge), that `view-model` depends on no workspace crate, Iced, Lua or tokio, that `view-host` and `plugin-host` do not depend on each other, and that the Dependency_Test enforces these rules for the platform it runs on, and SHALL record the Iced feature set.
3. THE `docs/specs/view.md` and `docs/specs/plugin.md` files SHALL contain the resolutions listed in the design's "view.md write-back" table, each in the section its row names.
4. THE comments in the Workspace_Manifest and in `crates/engine-core/tests/unsafe_policy.rs` that count the crates forbidding unsafe code SHALL name every crate that forbids it after this story.

### Requirement 28: Quality gates and platform verification

**User Story:** As the maintainer, I want the real results of every gate on Linux and Windows recorded, so that no claim in the submission is unobserved (hackathon.md claims policy).

#### Acceptance Criteria

1. THE Quality_Gates SHALL pass on Linux, and the implementation tasks SHALL record the observed command output summary.
2. THE Quality_Gates SHALL pass on Windows, run with `cargo` directly on a Windows host, or from a Linux host through the Windows_Runner with the Windows_VM as its fallback, and the implementation tasks SHALL record the observed result and which route ran.
3. WHEN the Example is run on a Linux desktop session, THE Example SHALL open its window, and the developer SHALL record the observation, or that no Linux desktop session was available, in the "Manual verification (developer)" section of `tasks.md`.
4. THE developer SHALL record in the "Manual verification (developer)" section of `tasks.md` whether `System` theme followed the Windows app theme when the Example ran on Windows, including whether the first frame was drawn light in dark mode, or state that it was not observed.
