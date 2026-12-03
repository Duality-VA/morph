# Design Document — view-frame (view model, design tokens, window frame)

Jira: **MOR-22** "View: view model, design tokens and window frame" (5 points, High).
Covers `docs/specs/view.md` slices **V1, V2, V7** and requirements **V-001 to V-006,
V-009, V-015 to V-017**.

| Relation | Story | What it needs from this one |
|---|---|---|
| Depends on | MOR-19 (plugin runtime foundation, on `feature/MOR-19-plugin-runtime-foundation`) | `plugin-host` exists; this story must not make it depend on `view-host` |
| Blocks | MOR-21 (render/update, `fmt.*`, definition → `ViewNode`) | `view-model` types, `FieldRef` grammar, `Action`, formatters |
| Blocks | MOR-23 (templates) | `TableSpec`, `GridSpec`, `Group`, `Selection`, tokens, frame view-area slot |
| Blocks | MOR-24 (primitives, view-area states, dialogs) | `ViewNode` primitives, tokens, popover pattern, Esc cascade |
| Blocks | MOR-25 (real data, navigation, storing settings) | `FrameState`, `HostRequest`, `HostUpdate`, `DisplaySettings` |

Contract: [`docs/specs/view.md`](../../../docs/specs/view.md) §3, §4.1–§4.4, §4.7, §8,
§9, §10, §11, §12 (D1, D2, D5, D9), and [`docs/specs/plugin.md`](../../../docs/specs/plugin.md)
§11 (`fmt`). Where this design fills a hole in the contract, the paragraph is marked
**Contract gap Gn** and the resolution is listed under
[Decisions to confirm](#decisions-to-confirm) and [view.md write-back](#viewmd-write-back).

## Overview

MOR-22 builds the part of the window that never changes, and the vocabulary that
everything inside it is described with.

1. **`view-model`**, a new crate of plain data: the `ViewNode` schema, template specs,
   field references, design tokens and palettes, `Action`, selection types, the name
   filter, and the shared formatters `size`, `date`, `relative`, `count`. It depends on
   no workspace crate, no Iced and no Lua, so `plugin-host` can build view definitions
   and `view-host` can render them without either knowing the other.
2. **`view-host` frame**: the toolbar, path bar, places sidebar, status bar and an empty
   view-area slot, drawn from a plain `FrameState`. Every rule (toolbar enablement,
   breadcrumbs, place highlight, status text, keyboard map, Esc cascade, sidebar clamp)
   is a pure function with no Iced types, tested without a window. The Iced layer only
   turns `FrameState` into widgets and widget events into `FrameMessage`s.
3. **Assets**: two palettes (`assets/themes/light.toml`, `dark.toml`), the Inter font,
   and a subset of Tabler Icons, with their licences, all embedded at compile time.
4. **Display settings**: theme (system, light, dark), font scale, density, sidebar
   width and show-hidden, applied by the next `view()` call without touching any other
   state.
5. **`cargo run -p view-host --example frame`** opens the frame on fake folder data.

Nothing in this story reads the filesystem, runs Lua, or navigates for real. The frame
emits `HostRequest`s ("go back", "copy", "navigate to this typed path") that MOR-25
will execute; the example answers them from an in-memory tree.

## Goals and non-goals

**Goals**

- `view-model` types stable enough for MOR-21, MOR-23, MOR-24 and MOR-25 to build on
  without reshaping them.
- Every §4.1, §4.2, §4.3, §4.4 and §4.7 rule is a pure function with tests that name
  the rule they cover.
- The dependency direction is checked by a test, not by convention.
- Theme and font-scale changes cost one `view()` call and change no state except the
  setting.
- Exact, testable definitions for everything `view.md` leaves open (formatters,
  breadcrumb collapse, root labels, text-field key precedence, sizes, theme loading,
  the splitter).

**Non-goals** (owner in brackets)

- Templates, sorting, selection gestures, virtualisation (MOR-23).
- Primitives rendering, view-area states (loading, empty, failed, no views), dialogs,
  notifications, the diagnostics panel (MOR-24).
- Real data: `roots()`, listing, watching, navigation, launching files, file
  operations, storing settings, roots refresh on focus (MOR-25).
- Lua conversion into `ViewNode`, `fmt.*` bindings, action size budget (MOR-21).
- Theme packages (V-020), context menu (V-018), thumbnails and the `image` primitive
  (V-019), column resizing (V-021). All are Should items.
- Tabs or split panes. The state is shaped so they can be added (decision D6), but none
  is built.

## Architecture

```mermaid
flowchart TD
    app["app (morph) — MOR-25"] --> vh[view-host]
    app --> ph[plugin-host]
    vh --> vm[view-model]
    ph -.->|MOR-21 builds ViewNode| vm
    vh --> core[engine-core]
    ph --> core
    vh --> iced["iced 0.14 (+ svg, tokio)"]
    ph --> mlua["mlua 0.12"]
    vm --> toml["toml 1.2"]
    vm --> te["thiserror 2"]
    ex["view-host/examples/frame.rs"] --> vh
    subgraph forbidden["Checked absent by dependency_direction.rs"]
        x1["view-model → iced / mlua / any workspace crate"]
        x2["view-host ↔ plugin-host"]
        x3["plugin-host → iced"]
        x4["engine-core → view-* / plugin-host / iced / mlua"]
    end
```

The dashed edge is added by MOR-21, not here; this story only guarantees that it is
allowed.

Inside `view-host`, the frame is split into a pure core and an Iced shell:

```mermaid
flowchart LR
    subgraph pure["frame (no Iced types)"]
        st[FrameState / PaneState]
        red["reduce(state, msg) → Vec&lt;Effect&gt;"]
        rules["toolbar · breadcrumbs · places · status · keymap · settings"]
    end
    subgraph shell["frame::ui (Iced)"]
        view["view(&FrameState, &Assets, view_area) → Element"]
        sub["subscription: keys, divider drag, system theme"]
        eff["run(effects) → Task"]
    end
    view -->|reads| st
    view -->|calls| rules
    sub -->|FrameMessage| red
    view -->|FrameMessage| red
    red --> st
    red --> eff
    red -->|HostRequest| host[app / example]
    host -->|HostUpdate| red
```

### Main flow: a key press

```mermaid
sequenceDiagram
    participant W as winit / Iced runtime
    participant S as frame::ui::subscription
    participant R as frame::reduce
    participant K as frame::keymap
    participant A as app (example)
    W->>S: keyboard::Event::KeyPressed{key, modifiers, repeat}, Status
    S->>R: FrameMessage::Key{chord, repeat, captured}
    R->>K: lookup(chord)
    alt row fires in text fields
        R->>R: apply command (e.g. Back → Effect::Request(Navigate(Back)))
    else row yields to text fields, event captured by a widget
        R-->>R: nothing (the field handled it)
    else row yields to text fields, not captured
        R->>W: Effect::QueryTextFocus → is_focused(filter), plus is_focused(path editor) in edit mode
        W->>R: FrameMessage::TextFocusResolved{chord, focused}
        R->>R: apply command only if !focused
    end
    R->>A: HostRequest (via Effect::Request)
    A->>R: HostUpdate (e.g. Navigated)
```

## Components and Interfaces

### Module layout

`crates/view-model` (new):

| Module | Visibility | Responsibility |
|---|---|---|
| `tokens` | public | `ColorToken`, `Tone`, `SurfaceTone`, `TextSize`, `Weight`, `Space`, `Radius`, `Density`, `FontScale`, scale functions, `LINE_HEIGHT`, `Rgb`, `contrast_ratio` |
| `palette` | public | `Palette`, `ThemeMode`, `ThemeChoice`, `SystemMode`, `Palette::from_toml` / `to_toml`, `ThemeError` |
| `icon` | public | `IconName` — the closed set of icon names plugins and the frame may use |
| `field` | public | `FieldRef`, `FieldName`, parser and printer, `FieldRefError` |
| `node` | public | `ViewNode` and every primitive's props, `ElementId`, `Fraction` |
| `template` | public | `TableSpec`, `ColumnSpec`, `GridSpec`, `SortSpec`, `Group`, small enums |
| `action` | public | `Action`, `ActionKey`, `ActionValue`, `ActionRoute`, `HostAction`, `ActionError` |
| `selection` | public | `SessionId`, `Selection` |
| `format` | public | `size`, `count`, `date`, `relative`, `ZoneOffsets`, `FixedOffset`, `group_digits` |
| `filter` | public | `name_matches` — the host-owned name filter predicate (V-004) |

`crates/view-host` (exists, empty today):

| Module | Iced? | Responsibility |
|---|---|---|
| `assets` | no | `include_bytes!`/`include_str!` of fonts, icons, palettes; `Assets::load() -> Result<Assets, ThemeError>` |
| `frame::metrics` | no | Region sizes, icon sizes, clamps (binding values from §4) |
| `frame::state` | no | `FrameState`, `PaneState`, `DisplaySettings`, `History`, `Location`, `LocationPath`, `root_label`, `Place`, `PlaceKind`, summaries |
| `frame::message` | no | `FrameMessage`, `HostRequest`, `HostUpdate`, `Effect`, `FrameCommand` |
| `frame::reduce` | no | `reduce`, `resolve_escape` |
| `frame::toolbar` | no | `ToolbarControl`, `is_enabled`, `is_active`, `tooltip`, `label_mode` |
| `frame::breadcrumbs` | no | `breadcrumbs`, `collapse`, `estimate_crumb_width` |
| `frame::places` | no | `Place::from_parts`, `Place::from_root`, `sections`, `current_place` |
| `frame::status` | no | `left_text`, `operation_text`, `scrape_text`, `issues_text`, `watch_indicator` |
| `frame::keymap` | no | `KeyChord`, `KeyName`, `Mods`, `KEYMAP`, `lookup`, `resolve` |
| `frame::settings` | no | `sidebar_width_for_cursor`, font-scale steps, popover model |
| `frame::ui` | **yes** | `view`, `subscription`, `run_effects`, Iced key conversion, style functions |
| `theme` | **yes** | `Palette` → `iced::Theme`, `iced::Color`; per-component style functions |

The rule "no Iced types outside `frame::ui` and `theme`" keeps the pure modules
testable without a renderer. `lib.rs` re-exports `frame::*` and `theme`.

### Manifests

Root `Cargo.toml` additions (versions checked on crates.io on 2026-11-25: `iced`
0.14.0 is the newest and only 0.14.x release, `iced_test` 0.14.0, `serde_json`
1.0.154; recheck before adding):

```toml
[workspace.dependencies]
view-model = { path = "crates/view-model" }
# Default features stay on: wgpu with the tiny-skia software fallback, x11, wayland,
# linux-theme-detection. `tokio` makes tokio Iced's executor for MOR-25; `svg` draws
# the icon set. `image` (thumbnails, V-019) is deferred — decision D3.
iced = { version = "0.14.0", features = ["tokio", "svg"] }
iced_test = "0.14.0"
serde_json = "1.0.154"
```

`crates/view-model/Cargo.toml`:

```toml
[dependencies]
thiserror.workspace = true
toml.workspace = true

[dev-dependencies]
proptest.workspace = true
serde_json.workspace = true   # dependency_direction.rs parses `cargo metadata`

[lints]
workspace = true
```

`crates/view-host/Cargo.toml`:

```toml
[dependencies]
engine-core.workspace = true
iced.workspace = true
view-model.workspace = true

[dev-dependencies]
iced_test.workspace = true
proptest.workspace = true
toml.workspace = true        # the icon manifest test reads assets/icons/manifest.toml

[lints]
workspace = true
```

Both crate roots carry `#![forbid(unsafe_code)]` and `#![warn(missing_docs)]`. The
comments in the root `Cargo.toml` and in `crates/engine-core/tests/unsafe_policy.rs`
that say "three crates additionally forbid it" are updated to five.

`view-host` keeps its existing `engine-core` dependency: `Place::from_root` reads
`engine_core::Root`, `RootKind` and `VfsPath`, and `SelectionSummary::from_entries`
reads `EntryKind`. That is the only engine contact, and it uses no filesystem call.

### Component: `view-model::tokens`

**Purpose**: the named design values of view.md §3.1, so plugins name a token and the
host owns the number.

```rust
/// The thirteen semantic colours of view.md §3.1, in that order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ColorToken { Background, Surface, SurfaceAlt, Border, Text, TextMuted,
    Accent, OnAccent, Selection, OnSelection, Danger, Warning, Success }

/// Plugin-facing text and icon tones; each maps to one ColorToken.
pub enum Tone { Default, Muted, Accent, Danger, Warning, Success }
/// Container fill for the `container` primitive (rendered by MOR-24).
pub enum SurfaceTone { Surface, Raised, None }
pub enum TextSize { Xs, Sm, Md, Lg, Xl }      // 11, 12, 13, 15, 18 px at 100 %
pub enum Weight { Regular, Bold }
pub enum Space { Xs, Sm, Md, Lg, Xl }         // 4, 8, 12, 16, 24 px
pub enum Radius { Sm, Md }                    // 4, 6 px
pub enum Density { Compact, Comfortable }     // row height 24, 32 px

/// A font-scale percentage, one of 90, 100, 110, 120, 130.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FontScale(u8);

impl FontScale {
    pub const STEPS: [u8; 5] = [90, 100, 110, 120, 130];
    pub const DEFAULT: FontScale = FontScale(100);
    /// `None` unless `percent` is one of `STEPS`.
    pub fn new(percent: u8) -> Option<FontScale>;
    pub fn percent(self) -> u8;
    /// The next larger / smaller step, saturating at 130 / 90.
    pub fn step_up(self) -> FontScale;
    pub fn step_down(self) -> FontScale;
}

/// Text height in logical pixels: round-half-up(base × percent / 100).
pub fn text_px(size: TextSize, scale: FontScale) -> u16;
pub fn space_px(space: Space) -> u16;
pub fn radius_px(radius: Radius) -> u16;
pub fn row_height_px(density: Density) -> u16;
/// Line height as a multiple of the text size, for every text token.
pub const LINE_HEIGHT: f32 = 1.3;

/// Every token enum has `ALL`, `as_str() -> &'static str` (the Lua spelling, for
/// example "text_muted", "md") and `from_name(&str) -> Option<Self>`.
impl Tone { pub fn color(self) -> ColorToken; }

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb { pub r: u8, pub g: u8, pub b: u8 }
impl Rgb {
    /// Accepts exactly `#RRGGBB`, either letter case.
    pub fn from_hex(text: &str) -> Option<Rgb>;
    /// Uppercase `#RRGGBB`.
    pub fn to_hex(self) -> String;
}
/// WCAG 2.x contrast ratio, in 1.0 ..= 21.0.
pub fn contrast_ratio(a: Rgb, b: Rgb) -> f64;
```

**Contract gap G7 — points versus pixels.** view.md §3.1 gives text sizes "in points";
Iced measures logical pixels. The design treats the §3.1 numbers as **logical pixels**
(13 px is the usual desktop UI base; 13 pt would be 17.3 px at 96 DPI and too large).
Scaling is integer arithmetic, `(base × percent + 50) / 100`:

| Token | 90 % | 100 % | 110 % | 120 % | 130 % |
|---|---|---|---|---|---|
| `xs` (11) | 10 | 11 | 12 | 13 | 14 |
| `sm` (12) | 11 | 12 | 13 | 14 | 16 |
| `md` (13) | 12 | 13 | 14 | 16 | 17 |
| `lg` (15) | 14 | 15 | 17 | 18 | 20 |
| `xl` (18) | 16 | 18 | 20 | 22 | 23 |

Spacing, radius, row heights, region heights and icon sizes do **not** scale. The
check that matters: `md` at 130 % is 17 px × 1.3 = 22.1 px, which fits a 24 px compact
row, and `sm` at 130 % (20.8 px) fits the 28 px status bar.

### Component: `view-model::palette`

```rust
/// One complete set of the thirteen colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette { colors: [Rgb; 13] }

impl Palette {
    pub fn get(&self, token: ColorToken) -> Rgb;
    /// Parses the theme file format below. Strict: every colour present, no unknown
    /// key, `schema = 1`, values `#RRGGBB`. Parses into `toml::Table` and walks it, so
    /// `view-model` needs no `serde` derive (Requirement 1.2).
    pub fn from_toml(text: &str) -> Result<Palette, ThemeError>;
    /// Prints the same format, keys in `ColorToken::ALL` order. `from_toml(to_toml(p)) == p`.
    pub fn to_toml(&self, mode: ThemeMode) -> String;
}

pub enum ThemeMode { Light, Dark }
/// The user's setting (view.md §3.2).
pub enum ThemeChoice { System, Light, Dark }
/// What the platform reported; `Unknown` covers "no preference" and "not detectable".
pub enum SystemMode { Light, Dark, Unknown }

impl ThemeChoice {
    /// System + Dark → Dark; System + Light/Unknown → Light; explicit choices win.
    pub fn resolve(self, system: SystemMode) -> ThemeMode;
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ThemeError {
    #[error("theme file is not valid TOML: {message}")]
    Syntax { message: String },
    #[error("theme file has schema {found}, expected 1")]
    Schema { found: String },
    #[error("theme file declares mode {found:?}, expected \"light\" or \"dark\"")]
    Mode { found: String },
    #[error("theme file is missing colour `{key}`")]
    MissingColor { key: &'static str },
    #[error("theme file has unknown key `{key}`")]
    UnknownKey { key: String },
    #[error("colour `{key}` must be \"#RRGGBB\", found {found:?}")]
    InvalidColor { key: String, found: String },
}
```

Theme file format (`assets/themes/light.toml`):

```toml
# Morph light palette. Every key is required; values are #RRGGBB.
schema = 1
mode = "light"

[colors]
background = "#FFFFFF"
surface = "#F5F6F8"
# ... all thirteen keys, spelled as ColorToken::as_str
```

### Component: `view-model::field`, `node`, `template`

**Purpose**: the `ViewNode` schema of view.md §6–§7 that MOR-21 builds from Lua and
MOR-23/MOR-24 render. MOR-22 defines and tests the types; it renders none of them.

```rust
/// A field reference: a built-in entry field or a scraped one (view.md §6.1).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FieldRef { Name, Size, Modified, Created, Kind, Ext, Scraped(FieldName) }

/// A scraped field's name: `[a-z][a-z0-9_]*`, at most 64 bytes (contract gap G13).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldName(String);

impl FieldName { pub fn new(name: &str) -> Result<FieldName, FieldRefError>; pub fn as_str(&self) -> &str; }
impl std::str::FromStr for FieldRef { type Err = FieldRefError; }  // "name", "fields.title"
impl std::fmt::Display for FieldRef {}                               // inverse of FromStr

/// One node of a view definition. `#[non_exhaustive]` so Should primitives
/// (`image`, `tooltip`) are additive. PartialEq only: actions carry f64.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum ViewNode {
    Column(Layout), Row(Layout),
    Container { padding: Option<Space>, tone: SurfaceTone, border: bool, child: Box<ViewNode> },
    Scrollable { id: Option<ElementId>, direction: ScrollDirection, child: Box<ViewNode> },
    Spacer { grow: bool },
    Divider,
    Text { value: String, size: TextSize, tone: Tone, weight: Weight, wrap: bool },
    Icon { name: IconName, tone: Tone, size: TextSize },
    Badge { label: String, tone: Tone },
    Progress { value: Fraction, tone: Tone },
    Button { label: Option<String>, icon: Option<IconName>, style: ButtonStyle, on_press: Option<Action> },
    Input { id: ElementId, value: String, placeholder: Option<String>, on_change: Option<Action>, on_submit: Option<Action> },
    Toggle { id: ElementId, label: String, value: bool, on_toggle: Option<Action> },
    Select { id: ElementId, options: Vec<SelectOption>, value: Option<String>, on_select: Option<Action> },
    Table(TableSpec), Tree(TableSpec), Grid(GridSpec),
}

pub struct Layout { pub gap: Option<Space>, pub align: Align, pub padding: Option<Space>, pub children: Vec<ViewNode> }
pub enum Align { Start, Center, End }
pub enum ScrollDirection { Vertical, Horizontal }
pub enum ButtonStyle { Primary, Secondary, Ghost }
pub struct SelectOption { pub value: String, pub label: String }
/// Non-empty, at most 64 bytes. Uniqueness within a definition is MOR-21's check.
pub struct ElementId(String);
/// 0.0 ..= 1.0 stored as per-mille, so it is Eq and never NaN.
pub struct Fraction(u16);
impl Fraction { pub fn from_f64(value: f64) -> Option<Fraction>; /* NaN → None, else clamped */ pub fn as_f64(self) -> f64; }

pub struct TableSpec { pub columns: Vec<ColumnSpec>, pub sort: Option<SortSpec>, pub groups: Option<Vec<Group>>, pub folders_first: bool }
impl TableSpec { /// name (weight 3), size, kind, modified — view.md §6.2
    pub fn default_columns() -> Vec<ColumnSpec>; }
pub struct ColumnSpec { pub field: FieldRef, pub label: Option<String>, pub width: NonZeroU16, pub align: ColumnAlign }
pub enum ColumnAlign { Start, Center, End }
pub struct SortSpec { pub by: FieldRef, pub dir: SortDir }
pub enum SortDir { Asc, Desc }
pub struct GridSpec { pub title: FieldRef, pub subtitle: Option<FieldRef>, pub badges: Option<FieldRef>,
    pub tile: TileSize, pub sort: Option<SortSpec>, pub groups: Option<Vec<Group>>, pub folders_first: bool }
pub enum TileSize { Sm, Md, Lg }
pub struct Group { pub id: String, pub title: String, pub ids: Vec<SessionId> }
```

All small enums (`Align`, `ButtonStyle`, `SortDir`, `TileSize`, …) have `as_str` /
`from_name` with their Lua spelling, like the tokens.

### Component: `view-model::icon`

```rust
/// Every icon a plugin or the frame may name (view.md §5.3 plus the frame's UI icons).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum IconName {
    // Entries
    Folder, FolderOpen, File, Link, Image, Video, Audio, Archive, Code, Document,
    Spreadsheet, Presentation, Pdf, Note, Text,
    // Places
    Drive, Removable, Network, Home,
    // UI
    Back, Forward, Up, Refresh, NewFolder, Cut, Copy, Paste, Rename, Trash,
    Eye, EyeOff, Settings, Views, Search, Star, Tag, Calendar,
    ChevronDown, ChevronRight, ChevronLeft, ChevronUp, Close, More, Warning, Check,
}
impl IconName { pub const ALL: [IconName; 45]; pub fn as_str(self) -> &'static str; pub fn from_name(&str) -> Option<Self>; }
```

Lua spellings are kebab-case (`"folder-open"`, `"chevron-down"`), matching view.md
§5.3. The mapping to Tabler files is asset knowledge and lives in `view-host::assets`
and `assets/icons/manifest.toml` (see [Assets](#assets-font-icons-themes)).

### Component: `view-model::action`, `selection`

```rust
/// Host-issued session id of an entry (plugin.md §7.1). Opaque; never a path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionId(String);
impl SessionId { pub fn new(id: impl Into<String>) -> SessionId; pub fn as_str(&self) -> &str; }

/// A Lua table key: an integer or a string.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ActionKey { Index(i64), Name(String) }

/// A Lua value allowed in an action (plugin.md §10.2).
#[derive(Debug, Clone, PartialEq)]
pub enum ActionValue { Bool(bool), Integer(i64), Number(f64), String(String), Table(BTreeMap<ActionKey, ActionValue>) }

/// A plain action table with a non-empty string `type`.
#[derive(Debug, Clone, PartialEq)]
pub struct Action { fields: BTreeMap<ActionKey, ActionValue> }

impl Action {
    /// `ActionError::MissingType` unless `fields["type"]` is a non-empty string.
    pub fn new(fields: BTreeMap<ActionKey, ActionValue>) -> Result<Action, ActionError>;
    pub fn action_type(&self) -> &str;
    pub fn fields(&self) -> &BTreeMap<ActionKey, ActionValue>;
    /// A copy with `value` set, for `input`, `toggle`, `select` (view.md §7).
    pub fn with_value(&self, value: ActionValue) -> Action;
    /// `{ type = "host.open", id = ... }` — what `action.open(id)` builds.
    pub fn open(id: SessionId) -> Action;
    /// `{ type = "host.select", ids = { ... } }` — what `action.select(ids)` builds.
    pub fn select(ids: impl IntoIterator<Item = SessionId>) -> Action;
    /// Where the action goes (plugin.md §10.2).
    pub fn route(&self) -> ActionRoute;
}

pub enum ActionRoute {
    Host(HostAction),
    /// Delivered to the plugin's `update`.
    Plugin,
    /// `host.` prefix with an unknown name, or a known name with malformed fields:
    /// dropped with a diagnostic by the caller.
    Rejected { reason: String },
}
pub enum HostAction { Open { id: SessionId }, Select { ids: Vec<SessionId> } }

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ActionError { #[error("an action needs a non-empty string `type`")] MissingType }

/// Host-owned selection (view.md §6.1). Gesture and range logic belongs to MOR-23.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Selection { ids: BTreeSet<SessionId>, anchor: Option<SessionId>, focus: Option<SessionId> }
impl Selection {
    pub fn ids(&self) -> &BTreeSet<SessionId>;
    pub fn anchor(&self) -> Option<&SessionId>;
    pub fn focus(&self) -> Option<&SessionId>;
    pub fn len(&self) -> usize; pub fn is_empty(&self) -> bool; pub fn contains(&self, id: &SessionId) -> bool;
    /// Replace the set; anchor and focus become the first id given, or None.
    pub fn replace(&mut self, ids: impl IntoIterator<Item = SessionId>);
    pub fn clear(&mut self);
    /// Keep only ids for which `keep` is true; anchor/focus are dropped when removed.
    pub fn retain(&mut self, keep: impl FnMut(&SessionId) -> bool);
}
```

The 4 KiB action-size measure is MOR-21's (it owns the budget); `Action` imposes no
size limit itself.

### Component: `view-model::format` (contract gap G1)

`plugin.md` §11 names `fmt.size(bytes)`, `fmt.date(ms)`, `fmt.relative(ms, now)`,
`fmt.count(n, noun)` and says the frame uses the same formatting. It does not say what
they print. These are the definitions; MOR-21 binds them to Lua unchanged.

```rust
/// File size in decimal (SI) units: "0 B", "999 B", "1.0 kB", "12.4 MB", "123 MB", "18.4 EB".
pub fn size(bytes: u64) -> String;
/// "0 items", "1 item", "1,234 items". English plural rules below.
pub fn count(n: u64, noun: &str) -> String;
/// ISO-style local date and time: "2026-11-23 14:05".
pub fn date(ms: i64, zone: &dyn ZoneOffsets) -> String;
/// "just now", "5 minutes ago", "in 3 days".
pub fn relative(ms: i64, now: i64) -> String;
/// "1,234,567" — ASCII comma every three digits.
pub fn group_digits(n: u64) -> String;

/// The UTC offset in effect at an instant, so DST is handled per timestamp.
pub trait ZoneOffsets { fn offset_minutes_at(&self, utc_ms: i64) -> i32; }
/// A constant offset, clamped to ±18 h. UTC is `FixedOffset::UTC`.
pub struct FixedOffset(i32);
```

| Function | Rule |
|---|---|
| `size` | `bytes < 1000` → `"{bytes} B"`. Otherwise pick the largest unit `k` (kB, MB, GB, TB, PB, EB; 1000-based) with `bytes ≥ 1000^k`, compute tenths = round-half-up(bytes × 10 / 1000^k) in `u128`. Tenths < 1000 → one decimal (`"12.4 MB"`); tenths ≥ 1000 → whole number = round-half-up(bytes / 1000^k), computed from the byte count, never from the rounded tenths (`"123 MB"`; `999_499` B → `"999 kB"`). If rounding reaches 1000 whole units, promote to the next unit (`999_950` B → `"1.0 MB"`). Decimal point is `.` |
| `count` | `group_digits(n)` + `" "` + the trimmed noun, singular when `n == 1`. Plural: noun ending in consonant + `y` → `ies`; ending in `s`, `x`, `z`, `ch`, `sh` → `es`; otherwise `s`. ASCII rules only; irregular nouns are not supported. Empty noun after trimming → just the number |
| `date` | local = ms + offset (saturating); proleptic Gregorian civil date from `local.div_euclid(86_400_000)`; `YYYY-MM-DD HH:MM`, 24-hour, no seconds. Years outside 0..=9999 print with at least four digits and a leading `-` when negative. Total for every `i64` |
| `relative` | `d = now − ms` (saturating). `|d| < 45 s` → `"just now"`. Otherwise with `a = |d|`: `< 90 s` → 1 minute; `< 45 min` → round(a / 1 min) minutes; `< 90 min` → 1 hour; `< 22 h` → round(a / 1 h) hours; `< 36 h` → 1 day; `< 26 d` → round(a / 1 d) days; `< 46 d` → 1 month; `< 320 d` → round(a / 30.4375 d) months; else max(1, round(a / 365.25 d)) years. Past: `"{count} ago"`; future: `"in {count}"`, with `count` from the `count` rules. Integer millisecond arithmetic, round-half-up |

Locale is fixed to English in v1, so the same text appears on every machine. Obtaining
the system zone (`ZoneOffsets` for the user's time zone) needs a time-zone crate and a
read of the OS zone database, so it belongs to the app shell (MOR-25) and is passed in;
`view-model` stays free of I/O. Decision D8.

`date` turns `local.div_euclid(86_400_000)` into a civil date with integer arithmetic
(Howard Hinnant's `civil_from_days`), so `view-model` needs no date crate; Requirement
1.2 allows only `thiserror` and `toml`.

### Component: `view-model::filter` (V-004, contract gap G12)

```rust
/// Whether `name` passes the path-bar filter `query`: case-insensitive substring match.
/// The query is trimmed; an empty trimmed query matches everything. Case folding is
/// per character (`char::to_lowercase`), not `str::to_lowercase`, so that the result
/// does not depend on context (Greek final sigma) and extending a query never adds matches.
pub fn name_matches(name: &str, query: &str) -> bool;
```

The frame owns the filter text. `plugin-host` already filters entries (MOR-20,
plugin.md §7.3), but its matcher follows a different rule: it does not trim the query,
and it lowercases whole strings with `str::to_lowercase`, so the query `Σ` misses the
name `ΑΣ`, whose final sigma lowercases to `ς`. There must be one rule, and this
function is it (decision D27): MOR-21, which adds the `plugin-host` → `view-model`
edge, switches that matcher to `name_matches`. The example applies `name_matches` to
its fake folder.

### Component: `view-host::frame::state`

```rust
/// Everything the frame draws. One window, exactly one pane (decision D6).
#[derive(Debug, Clone, PartialEq)]
pub struct FrameState {
    pub settings: DisplaySettings,
    pub system_mode: SystemMode,
    pub places: Vec<Place>,
    pub home: Option<LocationPath>,
    pub pane: PaneState,
    pub focus: FocusRegion,
    pub popover: Option<Popover>,
    pub sidebar_dragging: bool,
    pub clipboard: ClipboardState,
    pub operation: Option<OperationStatus>,
    pub queued_operations: u32,
    pub plugin_issues: u32,
    pub scrape: Option<ScrapeStatus>,
}

/// Per-pane state: what tabs or split panes would duplicate.
#[derive(Debug, Clone, PartialEq)]
pub struct PaneState {
    pub location: Option<Location>,
    pub history: History,
    pub listing: ListingSummary,
    pub selection: SelectionSummary,
    pub views: Vec<ViewChoice>,
    pub filter: String,
    pub path_edit: Option<PathEdit>,
    pub watch: WatchState,
}

pub struct DisplaySettings {
    pub theme: ThemeChoice,          // default System
    pub font_scale: FontScale,       // default 100
    pub density: Density,            // default Comfortable
    pub sidebar_width: SidebarWidth, // default 220
    pub show_hidden: bool,           // default false
}
/// 160 ..= 360 logical pixels.
pub struct SidebarWidth(u16);
impl SidebarWidth { pub const MIN: u16 = 160; pub const MAX: u16 = 360; pub const DEFAULT: u16 = 220;
    pub fn clamped(px: u16) -> SidebarWidth; pub fn px(self) -> u16; }

pub struct Location { pub path: LocationPath, pub writability: Writability }
pub enum Writability { Unknown, Writable, ReadOnly }

/// A location as the frame shows it: a root label and display segments.
/// Display only; navigation goes through depths that the app maps back to a VfsPath.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocationPath { pub style: PathStyle, pub root: String, pub segments: Vec<String> }
pub enum PathStyle { Unix, Windows }

impl LocationPath {
    /// Walks `parent()` and `display_name()` of an engine path, passes the top ancestor's
    /// `display()` through `root_label`, and never calls `as_path()`.
    pub fn from_vfs(path: &VfsPath, style: PathStyle) -> LocationPath;
    /// The root label rule (G3) applied to a root's display string, for example `C:\` →
    /// `C:`. Pure, so its tests run on every host.
    pub fn root_label(top_display: &str) -> String;
    /// The host's style: `Windows` when `cfg!(windows)`, else `Unix`.
    pub fn host_style() -> PathStyle;
    /// Root plus segments, joined with the style's separator, for the path editor.
    pub fn display_string(&self) -> String;
    /// Same root and `self.segments` starts with `prefix.segments`; Windows compares
    /// per character case-insensitively, Unix exactly.
    pub fn starts_with(&self, prefix: &LocationPath) -> bool;
    pub fn depth(&self) -> usize;   // segments.len()
}

pub struct History { back: Vec<LocationPath>, forward: Vec<LocationPath> }   // capped at 256 each
impl History {
    pub fn can_go_back(&self) -> bool; pub fn can_go_forward(&self) -> bool;
    /// A new location: `from` goes on the back stack, forward is cleared.
    pub fn visit(&mut self, from: LocationPath);
    /// Pop the back stack, pushing `current` on forward; `None` when empty.
    pub fn back(&mut self, current: LocationPath) -> Option<LocationPath>;
    pub fn forward(&mut self, current: LocationPath) -> Option<LocationPath>;
}

pub struct ListingSummary { pub item_count: u64 }   // after hidden and filter rules
pub struct SelectionSummary { pub count: u64, pub files: u64, pub folders: u64, pub file_bytes: u64 }
impl SelectionSummary {
    /// Folders are counted, files are sized (unknown sizes add 0), links and others
    /// count toward `count` only (view.md §4.4).
    pub fn from_entries(entries: impl IntoIterator<Item = (EntryKind, Option<u64>)>) -> SelectionSummary;
}

pub struct ViewChoice { pub id: ViewChoiceId, pub title: String, pub icon: IconName, pub active: bool }
pub struct ViewChoiceId(String);    // "<plugin-id>.<view-id>", opaque here
pub struct PathEdit { pub text: String, pub error: Option<String> }
pub enum WatchState { Inactive, Live, NotLive { reason: String } }
pub enum ClipboardState { Empty, Holds { count: u64, mode: ClipboardMode } }
pub enum ClipboardMode { Copy, Cut }
pub struct OperationStatus { pub kind: OperationLabel, pub items_total: u64, pub items_done: u64, pub bytes_total: u64, pub bytes_done: u64 }
pub enum OperationLabel { Copy, Move, Trash, DeletePermanently }
pub struct ScrapeStatus { pub view_title: String, pub done: u64, pub total: u64 }
pub enum FocusRegion { Sidebar, PathBar, ViewArea }
pub enum Popover { ViewSwitcher, Settings }

pub struct Place { pub kind: PlaceKind, pub path: LocationPath, pub primary: String, pub secondary: Option<String> }
pub enum PlaceKind { Home, Filesystem, Drive, Removable, Network }
impl PlaceKind {
    /// `RootKind` is `#[non_exhaustive]`: a kind the engine adds later maps to `Drive`,
    /// so it is listed under Devices with the `drive` icon.
    pub fn from_root_kind(kind: RootKind) -> PlaceKind;
}
```

`FrameState::new(settings)` builds the startup state (no location, empty places).
Tests and the example build fuller states with ordinary struct literals; no test-only
constructor is exported.

### Component: `view-host::frame::message` and `reduce`

```rust
/// Everything that can change the frame.
#[derive(Debug, Clone, PartialEq)]
pub enum FrameMessage {
    Toolbar(ToolbarControl),
    CrumbPressed { depth: usize },
    PathBarBlankPressed,
    PathEditChanged(String),
    PathEditSubmitted,
    FilterChanged(String),
    PlacePressed { index: usize },
    RegionPressed(FocusRegion),     // uncaptured press in the sidebar or view area; templates (MOR-23) send it too
    ViewChosen(ViewChoiceId),
    SetTheme(ThemeChoice), SetFontScale(FontScale), SetDensity(Density),
    SystemModeChanged(SystemMode),
    DividerPressed, CursorMoved { x: f32 }, DragEnded,
    Key { chord: KeyChord, repeat: bool, captured: bool },
    TextFocusResolved { chord: KeyChord, focused: bool },
    ClosePopover,
    CancelOperation,
    OpenDiagnostics,
    Host(HostUpdate),
}

/// What the frame asks the app (MOR-25) to do. The frame never does it itself.
#[derive(Debug, Clone, PartialEq)]
pub enum HostRequest {
    Navigate(NavTarget), Refresh,
    NewFolder, Cut, Copy, Paste, Rename, Trash, DeletePermanently,
    SelectAll, ClearSelection,
    SwitchView(ViewChoiceId),
    FilterChanged(String), ShowHiddenChanged(bool),
    CancelOperation, OpenDiagnostics,
}
pub enum NavTarget { Back, Forward, Up, Crumb { depth: usize }, Place { index: usize }, Typed(String) }

/// What the app tells the frame.
#[derive(Debug, Clone, PartialEq)]
pub enum HostUpdate {
    Navigated { location: Location, how: NavKind },   // updates history by `how`, then the location; clears filter, path edit, selection summary
    PathRejected { reason: String },                  // keeps the typed text
    Places { places: Vec<Place>, home: Option<LocationPath> },
    Listing(ListingSummary), Selection(SelectionSummary), Views(Vec<ViewChoice>),
    Watch(WatchState), Clipboard(ClipboardState),
    Operation { status: Option<OperationStatus>, queued: u32 },
    Issues(u32), Scrape(Option<ScrapeStatus>),
}
pub enum NavKind { New, Back, Forward }

/// Side effects the Iced shell performs after `reduce`.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Request(HostRequest),
    FocusField(FieldSlot),       // text_input focus Task
    SelectAllInField(FieldSlot),
    BlurFields,                  // focus an id no widget has, which unfocuses every field
    QueryTextFocus { chord: KeyChord, path_editor: bool }, // filter always; path editor only in edit mode
}
pub enum FieldSlot { PathEditor, Filter }

/// Applies one message. Total: never panics, for every state and message.
pub fn reduce(state: &mut FrameState, message: FrameMessage) -> Vec<Effect>;

/// The Esc cascade (view.md §4.7, contract gap G4).
pub fn resolve_escape(state: &FrameState) -> EscapeAction;
pub enum EscapeAction { ClosePopover, CancelPathEdit, ClearFilter, ClearSelection, Nothing }
```

Display-setting messages (`SetTheme`, `SetFontScale`, `SetDensity`,
`SystemModeChanged`, the divider drag, `Toolbar(ShowHidden)` except for its one
`ShowHiddenChanged` request) change only `state.settings` / `state.system_mode` /
`state.sidebar_dragging` and return no `FocusField`/`QueryTextFocus` effects. That is
the mechanism behind "re-renders without rebuilding the app state": Iced calls `view()`
after every `update`, and `view()` reads the new setting.

### Component: `view-host::frame::toolbar` (V-002)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolbarControl { Back, Forward, Up, Refresh, NewFolder, Cut, Copy, Paste,
    Rename, Delete, ViewSwitcher, ShowHidden, Settings }
pub enum ToolbarGroup { Navigation, Create, Clipboard, Organise, View }

impl ToolbarControl {
    pub const ALL: [ToolbarControl; 13];          // display order
    pub fn group(self) -> ToolbarGroup;
    pub fn icon(self) -> IconName;
    pub fn label(self) -> Option<&'static str>;   // None for icon-only controls
}
/// §4.1 enablement. Pure.
pub fn is_enabled(control: ToolbarControl, state: &FrameState) -> bool;
/// Pressed look: ShowHidden when hidden files are shown; ViewSwitcher/Settings when their popover is open.
pub fn is_active(control: ToolbarControl, state: &FrameState) -> bool;
/// "Back (Alt+Left)". The shortcut text is generated from `KEYMAP`, so the two cannot drift.
pub fn tooltip(control: ToolbarControl) -> String;
/// Labels are dropped (icons and tooltips stay) when they would not fit (contract gap G10).
pub fn label_mode(available_width: f32, scale: FontScale) -> LabelMode;
pub enum LabelMode { IconAndLabel, IconOnly }
```

| Control | Icon | Label | Enabled when (§4.1) |
|---|---|---|---|
| Back | `back` | — | `pane.history.can_go_back()` |
| Forward | `forward` | — | `pane.history.can_go_forward()` |
| Up | `up` | — | a location exists and has `depth() > 0` (not a root) |
| Refresh | `refresh` | — | a location exists |
| New folder | `new-folder` | New folder | a location exists and `writability != ReadOnly` |
| Cut, Copy | `cut`, `copy` | Cut, Copy | `pane.selection.count ≥ 1` |
| Paste | `paste` | Paste | `clipboard != Empty` |
| Rename | `rename` | Rename | `pane.selection.count == 1` |
| Delete | `trash` | Delete | `pane.selection.count ≥ 1` |
| View switcher | `views` + `chevron-down` | active view title, else "View" | always |
| Show hidden | `eye` / `eye-off` | — | always |
| Settings | `settings` | — | always |

**Contract gap G15.** §4.1 does not cover "no location yet" (startup, or after the
current folder vanished). Up, Refresh and New folder are disabled then.

**Contract gap G10.** At the 900 px minimum width and 130 % font scale, the labelled
toolbar does not fit. `label_mode` estimates the labelled width with the breadcrumb
width model below and returns `IconOnly` when it exceeds the available width. Labels
switch together, never one by one, so the toolbar does not jitter.

### Component: `view-host::frame::breadcrumbs` (V-003, contract gaps G2, G3)

```rust
pub struct Crumb { pub label: String, pub kind: CrumbKind, pub depth: usize }
pub enum CrumbKind { Home, Root, Folder }

/// Home-relative crumbs from root to the location itself.
pub fn breadcrumbs(location: &LocationPath, home: Option<&LocationPath>) -> Vec<Crumb>;

/// Which crumbs to hide behind "…" for the width available.
pub fn collapse(widths: &[f32], available: f32, metrics: CrumbMetrics) -> Collapse;
pub struct CrumbMetrics { pub separator: f32, pub ellipsis: f32 }
/// `hidden` is a contiguous range inside 1 .. n-2, empty when everything fits.
pub struct Collapse { pub hidden: std::ops::Range<usize> }

/// Conservative width estimate: chars × 0.58 × text_px + 2 × 8 px padding (+ 20 for an icon).
pub fn estimate_crumb_width(crumb: &Crumb, text_px: u16) -> f32;
```

**Labels (G3).**

| Location | Crumbs |
|---|---|
| `/home/ana/projects/morph` with home `/home/ana` | `Home › projects › morph` |
| `/home/ana` (the home itself) | `Home` |
| `/etc/ssh` | `/ › etc › ssh` |
| `C:\Users\ana\docs` with home `C:\Users\ana` | `Home › docs` |
| `c:\users\ANA\docs` with home `C:\Users\ana` | `Home › docs` (Windows compares case-insensitively) |
| `D:\photos` | `D: › photos` |
| `C:\` | `C:` |
| `\\nas\media\films` | `\\nas\media › films` |
| `\\?\C:\long\path` | `C: › long › path` |

Root label rule (`LocationPath::from_vfs`): the top ancestor's `display()` with
trailing separators removed, except a lone `/`; a leading `\\?\UNC\` becomes `\\` and a
leading `\\?\` is dropped. This is presentation only; `VfsPath` keeps the real path.
The volume label ("Data") is shown in the sidebar, not in the path bar, so the first
crumb is short and matches what the user would type. The Home crumb shows the `home`
icon; a root crumb shows `drive`. `depth` is the number of segments of the crumb's
target, so `NavTarget::Crumb { depth }` maps back to a `VfsPath` by calling `parent()`
`location.depth() − depth` times.

**Collapse (G2).** "When segments do not fit" depends on layout, so the pure function
takes widths, not widgets:

```text
collapse(widths w[0..n], available A, separator s, ellipsis e):
    full = Σ w + s × (n − 1)
    if n ≤ 3 or full ≤ A:            return hidden = 0..0
    for k in 1 ..= n − 3:            // hide w[1 .. 1+k], leftmost middle crumbs first
        shown = full − Σ w[1 .. 1+k] − s × k + e + s
        if shown ≤ A:                return hidden = 1 .. 1+k
    return hidden = 1 .. n − 2       // nothing else can go; the bar clips
```

The first crumb and the last two always stay visible. Middle crumbs nearest the root
go first, because the folders nearest the location matter most. The Iced layer gets
`available` from `responsive` and widths from `estimate_crumb_width`, which
overestimates Inter's average advance (≈ 0.52 em), so the bar collapses slightly early
rather than clipping. MOR-25 may swap in measured widths without touching `collapse`.
The `…` control is a `pick_list` whose options are the hidden crumbs and whose
placeholder is `…`; choosing one sends `CrumbPressed { depth }`.

**Edit mode.** `Ctrl+L` or `PathBarBlankPressed` sets `path_edit = Some(PathEdit {
text: location.display_string(), error: None })` and emits `FocusField(PathEditor)` and
`SelectAllInField(PathEditor)`. Enter emits `Request(Navigate(Typed(text)))`. A
`HostUpdate::PathRejected { reason }` sets `error` and keeps the text; `Navigated`
clears `path_edit`. Esc cancels (see the Esc cascade). The blank-space click is a
`mouse_area` around the crumb row; Iced delivers a press to the crumb button first
and the `mouse_area` ignores captured events, so a crumb click never enters edit mode.

**Filter.** A 200 px `text_input` at the right of the path bar, placeholder `Filter…`.
`FilterChanged(text)` stores the text and emits `Request(FilterChanged(text))`;
`Navigated` clears it (§4.2).

### Component: `view-host::frame::places` (V-005)

```rust
impl Place {
    /// Label rule: Home → "Home"; a root with no segments → its root label ("C:", "/");
    /// otherwise the root's display name. `secondary` is the display name when it is a
    /// real volume label (differs from both `primary` and the path's display string).
    /// Pure and host-independent, so the place label table is tested on every host.
    pub fn from_parts(kind: PlaceKind, path: LocationPath, display_name: &str) -> Place;
    /// `from_parts(PlaceKind::from_root_kind(root.kind), LocationPath::from_vfs(&root.path, style), &root.display_name)`.
    pub fn from_root(root: &Root, style: PathStyle) -> Place;
}
/// Places section: kind Home. Devices section: every other root, in engine order.
pub fn sections(places: &[Place]) -> (Vec<usize>, Vec<usize>);
/// Index of the place whose path is the longest prefix of the location (§4.3).
pub fn current_place(location: &LocationPath, places: &[Place]) -> Option<usize>;
```

| Root (from `roots()`) | Row |
|---|---|
| Home `/home/ana` | `⌂ Home` |
| Filesystem `/` | `drive /` |
| Drive `C:\`, label "Data" | `drive C:  Data` (secondary in `text_muted`) |
| Drive `E:\`, no label (display name `E:\`) | `drive E:` |
| Removable `F:\`, label "USB" | `removable F:  USB` |
| Network `Z:\` | `network Z:` |

Ties in `current_place` cannot occur between distinct paths of equal depth, because a
location has one prefix of each depth; equal paths (Home and a Drive at the same path)
resolve to the first in `places` order, which is Home first by engine order.

### Component: `view-host::frame::status` (V-006, contract gap G11)

```rust
/// "42 items" or "42 items · 3 selected · 12.4 MB · 2 folders".
pub fn left_text(listing: &ListingSummary, selection: &SelectionSummary) -> String;
/// "Copying 3 items 45 %" or "Moving to Trash 2 items · +1 queued".
pub fn operation_text(op: &OperationStatus, queued: u32) -> String;
/// "Reading Notes 120 / 400"; None once done ≥ total.
pub fn scrape_text(scrape: &ScrapeStatus) -> Option<String>;
/// "2 issues"; None at 0.
pub fn issues_text(count: u32) -> Option<String>;
/// Live → ("Live", None); NotLive → ("Not live", Some(tooltip)); Inactive → None.
pub fn watch_indicator(watch: &WatchState) -> Option<(String, Option<String>)>;
```

Composition rules:

1. Left: `count(item_count, "item")`. With a selection, append
   `" · {group_digits(count)} selected"`, then `" · {size(file_bytes)}"` when
   `files > 0`, then `" · {count(folders, "folder")}"` when `folders > 0`. The
   separator is ` · ` (U+00B7 with spaces), as in the §4 sketch.
2. Operation verb: Copying, Moving, Moving to Trash, Deleting. Percentage =
   ⌊bytes_done × 100 / bytes_total⌋ when `bytes_total > 0`, else ⌊items_done × 100 /
   items_total⌋ when `items_total > 0`, else omitted; clamped to 0..=100, floored so 100 %
   appears only when the work is done. `" · +{queued} queued"` when `queued > 0`.
3. Not live tooltip: `"Changes to this folder are not shown until you refresh (F5): {reason}"`.

### Component: `view-host::frame::keymap` (V-009, contract gap G4)

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct KeyChord { pub key: KeyName, pub mods: Mods }
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyName { ArrowLeft, ArrowRight, ArrowUp, ArrowDown, Backspace, Delete,
    Escape, Tab, Enter, F2, F5, Char(char) }            // Char is lowercase ASCII
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Mods { pub ctrl: bool, pub alt: bool, pub shift: bool, pub logo: bool }

pub enum FrameCommand { Back, Forward, Up, Refresh, EditPath, FocusFilter, ToggleHidden,
    SelectAll, Copy, Cut, Paste, Rename, Trash, DeletePermanently, NewFolder,
    Escape, FocusNext, FocusPrevious }
pub enum InTextField { Fires, TextWins }

pub struct KeyBinding { pub chord: KeyChord, pub command: FrameCommand,
    pub in_text_field: InTextField, pub repeats: bool, pub label: &'static str }

/// The whole map, one row per binding, in view.md §4.7 order.
pub static KEYMAP: [KeyBinding; 19];
/// Exact match on key and all four modifiers.
pub fn lookup(chord: KeyChord) -> Option<&'static KeyBinding>;
/// The command to run, or None. Pure.
pub fn resolve(chord: KeyChord, repeat: bool, text_field_focused: bool) -> Option<FrameCommand>;
```

| # | Keys | Command | Inside a text field | Repeats |
|---|---|---|---|---|
| 1 | Alt+Left | Back | Fires | yes |
| 2 | Alt+Right | Forward | Fires | yes |
| 3 | Alt+Up | Up | Fires | yes |
| 4 | Backspace | Up | **Text wins** (deletes a character) | yes |
| 5 | F5 | Refresh | Fires | no |
| 6 | Ctrl+L | Edit path | Fires (moves focus to the path editor) | no |
| 7 | Ctrl+F | Focus filter | Fires | no |
| 8 | Ctrl+H | Show / hide hidden | Fires | no |
| 9 | Ctrl+A | Select all entries | **Text wins** (selects the text) | no |
| 10 | Ctrl+C | Copy | **Text wins** | no |
| 11 | Ctrl+X | Cut | **Text wins** | no |
| 12 | Ctrl+V | Paste | **Text wins** | no |
| 13 | F2 | Rename | **Text wins** | no |
| 14 | Delete | Trash | **Text wins** (deletes forward) | no |
| 15 | Shift+Delete | Delete permanently | **Text wins** | no |
| 16 | Ctrl+Shift+N | New folder | Fires | no |
| 17 | Esc | Esc cascade | Fires | no |
| 18 | Tab | Focus next region | Fires (leaves the field) | yes |
| 19 | Shift+Tab | Focus previous region | Fires | yes |

The rule behind the column: **commands that act on the selection or the clipboard
never fire while a text field has focus; navigation and frame-wide commands always
do.** "Text editing keys win" (§4.7) is rows 4 and 9–15. F2 has no text meaning, but a
person typing in the filter is not looking at the selection, so renaming from there
would surprise them.

Matching is exact on all four modifiers, so `Ctrl+Shift+C` is not `Ctrl+C`, a chord
with the logo (Super / Windows) key never matches, and AltGr (reported as Ctrl+Alt on
Windows) cannot trigger a Ctrl chord. Character keys use Iced's logical `key`
lowercased, so `Ctrl+Shift+N` matches whether the layout reports `n` or `N`.
Non-repeating rows ignore auto-repeat (`repeat: true`), so holding Delete trashes once.

**How "text field focused" is known.** Iced 0.14's `text_input` has no focus
callback. The adapter works like this:

1. Every key event arrives through `iced::event::listen_with` with an
   `event::Status`. A focused field captures the keys it edits.
2. For a `TextWins` row that no widget captured (F2, for example), the reducer emits
   `Effect::QueryTextFocus { chord, path_editor }` with
   `path_editor = state.pane.path_edit.is_some()`. The shell runs
   `iced::widget::operation::is_focused(FILTER)` and, only when `path_editor` is true,
   `is_focused(PATH_EDITOR)`, joins the answers with `Task::then`, and replies with one
   `TextFocusResolved { chord, focused }`. The command runs only when no asked field
   is focused.
3. **Only fields that are drawn are asked.** For an id that is not in the widget tree,
   `is_focused` produces no message (`focusable::is_focused` finishes with
   `Outcome::None`; checked in the iced 0.14.0 source). The path editor exists only in
   edit mode. Asking about it outside edit mode would leave every `TextWins` shortcut
   (Backspace, Ctrl+A, Ctrl+C, Ctrl+X, Ctrl+V, F2, Delete, Shift+Delete) without an
   answer, so none of them would ever fire. The filter is always drawn, so the query
   always gets an answer, and "no answer means focused" is only a safety net. MOR-24
   adds the view area's `input` primitives to the same query.

`Fires` rows run even when a field captured the event (a text field moves its cursor on
Alt+Left, then the navigation clears the field anyway). `resolve` is the pure decision;
the two-step dance is the adapter's.

**Esc cascade** (`resolve_escape`), first match wins: popover open → close it; path edit
active → cancel it and restore the breadcrumbs; filter non-empty → clear it (and send
`FilterChanged("")`); selection non-empty → `ClearSelection`; else nothing. MOR-24 puts
"dialog open → close it" in front.

**Tab** cycles `Sidebar → PathBar → ViewArea → Sidebar` (§4.7 lists exactly these
three) and emits `BlurFields`, so a focused text field gives up focus. The focused
region shows a focus ring. Keys inside the sidebar and path bar regions are not
defined by view.md; this story adds none (follow-up).

### Component: `view-host::frame::settings` (V-016, contract gaps G8, G9)

```rust
/// The divider follows the pointer: width = clamp(round(x), 160, 360). The sidebar
/// starts at x = 0, so the pointer's x is the width. Non-finite x keeps `current`.
pub fn sidebar_width_for_cursor(x: f32, current: SidebarWidth) -> SidebarWidth;
```

**Splitter (G8).** Iced has no splitter and `pane_grid` models user-created panes
(with its own drag, maximise and close semantics), which collides with future split
panes. The divider is a 1 px `border` rule inside a 6 px `mouse_area` with
`mouse::Interaction::ResizingHorizontally`. `on_press` sends `DividerPressed`; while
`sidebar_dragging` is true, the subscription listens to window mouse events and sends
`CursorMoved { x }` for `CursorMoved` and `DragEnded` for a left-button release or
`CursorLeft`. The mouse subscription exists only during a drag, so the frame receives
no per-move messages otherwise.

**Where settings are edited (G9).** view.md §3.2 lists the settings but no surface
for changing them, and dialogs belong to MOR-24. The toolbar's Settings button opens a
**popover**: a card anchored under the right end of the toolbar, drawn with `stack`
above the frame, containing

| Row | Control | Message |
|---|---|---|
| Theme | three segment buttons: System, Light, Dark | `SetTheme` |
| Text size | `−` button, "110 %", `+` button | `SetFontScale(step_down / step_up)` |
| Density | two segment buttons: Compact, Comfortable | `SetDensity` |
| Hidden files | toggle | same as the Show hidden toolbar button |

Sidebar width is set by dragging only. A full-window transparent layer under the card
sends `ClosePopover` on click; Esc closes it first in the cascade. The view switcher
uses the same popover pattern: one row per `ViewChoice` with icon, title and the `check`
icon on the active view.

**System theme.** At boot, the app runs `iced::system::theme()` and subscribes to
`iced::system::theme_changes()`, mapping the result to `SystemMode`
(`SystemModeChanged`). Evidence for the open question "can Iced 0.14 detect the theme
on Windows": `iced_winit` 0.14.0 reads `ActiveEventLoop::system_theme()` from winit on
every platform except Linux, where the `linux-theme-detection` feature uses `mundy`
(`iced_winit/src/lib.rs`, `run_instance`). winit implements `system_theme` on Windows,
so `System` follows the Windows app theme. A `None`/no-preference answer maps to
`SystemMode::Unknown`, which resolves to light (contract gap G14). This is evidence from
reading the source, not a runtime observation. In `iced_winit` 0.14.0, `run_instance`
also reads the window's own theme when the window is created (`Event::WindowCreated`)
and handles `WindowEvent::ThemeChanged`; both broadcast `SystemThemeChanged`, which
`theme_changes()` delivers. A `system::theme()` query at boot can be answered before the
window exists, with a default value, so a Windows user in dark mode may see one light
frame before the subscription corrects it. The developer confirms the behaviour by hand
("Manual verification (developer)" in tasks.md).

### Component: `view-host::frame::ui` and `theme` (V-001, V-015)

```rust
/// Builds the whole window. `view_area` is the content MOR-23/24 will supply; MOR-22
/// passes a placeholder. Generic so the app's own message type can wrap FrameMessage.
pub fn view<'a, M: Clone + 'a>(
    state: &'a FrameState,
    assets: &'a Assets,
    view_area: iced::Element<'a, M>,
    map: impl Fn(FrameMessage) -> M + Clone + 'a,
) -> iced::Element<'a, M>;

/// Key events always; window mouse events only while dragging the divider.
pub fn subscription(state: &FrameState) -> iced::Subscription<FrameMessage>;
/// Turns effects into Iced tasks (focus, select all, focus queries).
pub fn run_effects(effects: Vec<Effect>) -> iced::Task<FrameMessage>;
/// Iced keyboard event → KeyChord; None for keys the map does not know.
pub fn chord_from_iced(key: &iced::keyboard::Key, modifiers: iced::keyboard::Modifiers) -> Option<KeyChord>;

/// view-host::theme
pub fn color(rgb: Rgb) -> iced::Color;
/// Base Iced theme (scrollbars, pick_list menus, text_input caret) from a palette.
pub fn iced_theme(palette: &Palette, mode: ThemeMode) -> iced::Theme;
/// One function per component and state; closures capture a copied Palette.
pub fn toolbar_button(palette: Palette, active: bool) -> impl Fn(&iced::Theme, button::Status) -> button::Style;
// … sidebar_row, crumb, text_field, popover, tooltip, status_bar, region_focus_ring
```

The app's `theme()` callback returns `iced_theme(resolved palette)`; every frame
component also gets explicit style closures, so the frame does not depend on how Iced
maps its built-in palette.

Layout, top to bottom (binding sizes from §4):

```text
┌──────────────────────────── window ≥ 900 × 560, default 1200 × 760 ───────────────────────────┐
│ toolbar 44: [←][→][↑][⟳] | [＋ New folder] | [✂ Cut][⧉ Copy][📋 Paste] | [✎ Rename][🗑 Delete] ⟷ [View ▾][👁][⚙] │
├─────────────────────────────────────────────────────────────────────────────────────────────┤
│ path bar 36: [⌂ Home] › [projects] › [morph] › [docs]   ⟷ (blank: click to edit)   [Filter… 200] │
├──────────────┬┬─────────────────────────────────────────────────────────────────────────────┤
│ sidebar 220  ││ view area (placeholder in MOR-22)                                            │
│ (160–360)    ││                                                                              │
├──────────────┴┴─────────────────────────────────────────────────────────────────────────────┤
│ status bar 28: 42 items · 3 selected · 12.4 MB      ⟷      Copying 3 items 45 % ▬▬ ✕ · 2 issues · ● Live │
└─────────────────────────────────────────────────────────────────────────────────────────────┘
```

`frame::metrics`:

| Constant | Value |
|---|---|
| `TOOLBAR_HEIGHT` / `PATH_BAR_HEIGHT` / `STATUS_BAR_HEIGHT` | 44 / 36 / 28 |
| `MIN_WINDOW` / `DEFAULT_WINDOW` | 900 × 560 / 1200 × 760 (default size is contract gap G22) |
| `TOOLBAR_BUTTON` (square, icon-only) | 32 × 32; labelled buttons 32 high |
| `FILTER_WIDTH` / `FIELD_HEIGHT` | 200 / 28 |
| `DIVIDER_HIT` / divider line | 6 / 1 |
| Section header height | 24 |
| Sidebar row height | `row_height_px(density)` (24 or 32) |
| Icon size: toolbar / path bar / crumb separator / sidebar / status bar / popover rows | 18 / 16 / 12 / 16 / 14 / 16 |
| Toolbar group separator | 1 px `border` rule, 20 px tall, `sm` margin each side |
| Focus ring | 2 px `accent`, radius `sm`, drawn inside the region |

### Visual states

Every frame component and state, with tokens. Pressed and hover never change size.

| Component | Normal | Hover | Pressed | Focused | Disabled | Active / current |
|---|---|---|---|---|---|---|
| Toolbar button | transparent, icon + label `text` | fill `surface_alt` | fill `border` | — (Iced buttons take no keyboard focus) | icon + label `text_muted` at 50 % alpha, no hover | fill `selection`, icon `on_selection` |
| Breadcrumb | transparent, `text`, last crumb **bold** | fill `surface_alt` | fill `border` | region ring | — | last crumb is current |
| Crumb separator | `chevron-right` 12 px, `text_muted` | — | — | — | — | — |
| `…` crumb menu | as breadcrumb, label `…` | as breadcrumb | as breadcrumb | — | — | menu uses the Iced base theme |
| Text field (path editor, filter) | fill `background`, 1 px `text_muted` border, radius `sm`, placeholder `text_muted` | border `text` | — | 2 px `accent` border | — | error: 1 px `danger` border, message `sm` `danger` to its right |
| Sidebar section header | `xs` **bold** `text_muted`, uppercase ("PLACES", "DEVICES"), `md` left padding | — | — | — | — | — |
| Sidebar row | transparent, icon + primary `text`, secondary `text_muted` | fill `surface_alt` | fill `border` | region ring | — | current place: fill `selection`, icon + text `on_selection`, primary **bold** |
| Divider | 1 px `border` | pointer `ResizingHorizontally` | line `accent` while dragging | — | — | — |
| Status bar | fill `surface`, 1 px `border` top, text `sm` `text_muted` | — | — | — | — | — |
| Status: Live | 8 px circle `success` + "Live" | — | — | — | — | Not live: "Not live" `text_muted` + `warning` icon 14 px, tooltip |
| Status: issues badge | label `warning`, fill `surface_alt`, radius `md` | fill `border` | — | — | — | — |
| Status: operation | text + 80 × 4 progress bar (`accent` on `surface_alt`) + `close` 14 px button | — | — | — | — | — |
| Popover card | fill `surface`, 1 px `border`, radius `md`, shadow 0 2 8 rgba(0,0,0,0.18), padding `md` | — | — | — | — | segment selected: fill `selection`, text `on_selection` |
| Tooltip | fill `text`, text `background` `sm`, radius `sm`, padding `xs`/`sm`, below the control, 4 px gap | — | — | — | — | — |
| Region (sidebar, path bar, view area) | — | — | — | 2 px `accent` ring | — | — |

Toolbar, path bar and sidebar fill `surface`; the view area fills `background`.

### Palettes and contrast

Values for `assets/themes/light.toml` and `dark.toml`:

| Token | Light | Dark |
|---|---|---|
| `background` | `#FFFFFF` | `#17191C` |
| `surface` | `#F5F6F8` | `#1F2226` |
| `surface_alt` | `#E8EBEF` | `#2B2F35` |
| `border` | `#D0D4DB` | `#3A3F46` |
| `text` | `#1B1F24` | `#E6E8EB` |
| `text_muted` | `#596170` | `#A3AAB5` |
| `accent` | `#1F5FBF` | `#6EA8FE` |
| `on_accent` | `#FFFFFF` | `#0B1220` |
| `selection` | `#D3E3FA` | `#1E3A5F` |
| `on_selection` | `#0B1F3F` | `#E6EEF9` |
| `danger` | `#B42318` | `#F97066` |
| `warning` | `#8A5300` | `#F5B83D` |
| `success` | `#1A7431` | `#47CD89` |

Contrast target (contract gap G17, view.md §2 "token-level contrast"): **WCAG 2.x AA**,
4.5:1 for text tokens on every fill they are drawn on, 3:1 for the focus ring and the
text-field border against their surroundings. Dividers (`border` on `surface`, 1.38:1
light, 1.51:1 dark) are decorative and exempt, as are disabled controls. Computed
ratios (WCAG relative-luminance formula; the test recomputes them):

| Pair | Light | Dark |
|---|---|---|
| `text` on `background` / `surface` / `surface_alt` | 16.56 / 15.31 / 13.85 | 14.35 / 13.01 / 10.96 |
| `text_muted` on `background` / `surface` / `surface_alt` | 6.23 / 5.77 / 5.21 | 7.53 / 6.82 / 5.75 |
| `accent` on `background` / `surface` / `surface_alt` | 6.09 / 5.63 / 5.09 | 7.29 / 6.61 / 5.57 |
| `danger` on `background` / `surface` / `surface_alt` | 6.57 / 6.08 / 5.50 | 6.32 / 5.73 / 4.83 |
| `warning` on `background` / `surface` / `surface_alt` | 6.33 / 5.85 / 5.29 | 9.90 / 8.98 / 7.56 |
| `success` on `background` / `surface` / `surface_alt` | 5.86 / 5.41 / 4.90 | 8.69 / 7.88 / 6.64 |
| `on_accent` on `accent` | 6.09 | 7.75 |
| `on_selection` on `selection` | 12.59 | 9.84 |
| `text_muted` on `selection` (secondary label of a current place) | 4.79 | 4.92 |
| `accent` ring vs `surface` / vs `selection` | 5.63 / 4.68 | 6.61 / 4.76 |
| `text_muted` field border vs `background` | 6.23 | 7.53 |

The current place's secondary label uses `on_selection` rather than `text_muted`
anyway; the row above shows the fallback still passes.

### Assets: font, icons, themes

| Asset | Choice | Licence | Source | Files committed |
|---|---|---|---|---|
| Font | **Inter 4.1** (2024-11-16), static TTF, Regular and Bold | SIL Open Font License 1.1, no Reserved Font Name | `https://github.com/rsms/inter/releases/tag/v4.1` (`Inter-4.1.zip`, `extras/ttf/`) | `assets/fonts/Inter/Inter-Regular.ttf`, `Inter-Bold.ttf`, `OFL.txt` (the release's `LICENSE.txt`) |
| Icons | **Tabler Icons 3.53.0** (2026-11-24), outline style, 24 × 24, `stroke="currentColor"` | MIT, © 2020-2026 Paweł Kuna | `https://github.com/tabler/tabler-icons/tree/v3.53.0/icons/outline` | `assets/icons/<morph-name>.svg` (45 files), `assets/icons/LICENSE`, `assets/icons/manifest.toml` |
| Themes | Morph's own | MIT (project) | this design | `assets/themes/light.toml`, `dark.toml` |

`assets/README.md` records each source URL, version, date and licence.

Why these (decision D1, D2):

- **Inter** is designed for screen UI at 11–16 px, has tabular figures and wide Latin,
  Greek and Cyrillic coverage, and OFL 1.1 allows bundling in an MIT application as long
  as the licence travels with the font. Static instances avoid relying on Iced's
  variable-font weight handling. Candidates considered: IBM Plex Sans (OFL, larger
  files), Noto Sans (OFL, very large), Fira Sans (OFL, Iced's own optional font; less
  suited to small UI text).
- **Tabler** is plain MIT, the same licence as Morph, and it has a dedicated icon for
  every view.md §5.3 name, including `file-type-pdf`, `file-spreadsheet` and
  `presentation`. Lucide (ISC, also compatible) lacks a PDF icon.

Morph name → Tabler file (all 45 files confirmed to exist in `icons/outline` at the v3.53.0 tag):

| Morph | Tabler | Morph | Tabler | Morph | Tabler |
|---|---|---|---|---|---|
| folder | folder | drive | server | rename | pencil |
| folder-open | folder-open | removable | usb | trash | trash |
| file | file | network | network | eye / eye-off | eye / eye-off |
| link | link | home | home | settings | settings |
| image | photo | back / forward / up | arrow-left / arrow-right / arrow-up | views | layout-grid |
| video | movie | refresh | refresh | search, star, tag, calendar | same names |
| audio | music | new-folder | folder-plus | chevron-down / chevron-right | same names |
| archive | file-zip | cut | scissors | chevron-left / chevron-up | same names |
| code | file-code | copy | copy | close | x |
| document | file-text | paste | clipboard | more | dots |
| spreadsheet | file-spreadsheet | pdf | file-type-pdf | warning | alert-triangle |
| presentation | presentation | note | notes | text | file-description |
| | | | | check | check |

Loading (contract gap G6): every asset is embedded with `include_bytes!` /
`include_str!` in `view-host::assets`, with paths built from the crate root,
`concat!(env!("CARGO_MANIFEST_DIR"), "/../../assets/...")`, because a bare relative path
in these macros is resolved from the source file, not the crate. `Assets::load()` parses
the two palettes once at startup and returns `Result<Assets, ThemeError>`; the fonts go
to Iced through `application(..).font(INTER_REGULAR).font(INTER_BOLD)` and
`default_font(Font::with_name("Inter"))`. The UI thread therefore makes no filesystem
call for any asset (tech.md). A bundled-asset error is a build defect, caught by the
`bundled_palettes_parse` test; at runtime the example prints the `ThemeError` and exits
with status 1 rather than panicking. Iced loads system fonts for fallback glyphs
(cosmic-text's `FontSystem`) inside its renderer setup; that is Iced's own startup work,
not a frame call.

## Data Models

| Type | Crate | Crosses to | Notes |
|---|---|---|---|
| `ViewNode`, `TableSpec`, `GridSpec`, `FieldRef`, `Action`, `Selection`, `SessionId` | view-model | plugin-host (MOR-21), view-host (MOR-23/24) | Schema of view.md §6–§7 |
| Tokens, `Palette`, `FontScale`, `ThemeChoice`, `SystemMode` | view-model | view-host, app | Pure values |
| Formatters, `ZoneOffsets` | view-model | plugin-host (`fmt.*`), view-host | Pure functions |
| `FrameState`, `PaneState`, `DisplaySettings` | view-host | app (MOR-25) | Plain data, `Clone + PartialEq` |
| `FrameMessage`, `HostRequest`, `HostUpdate` | view-host | app (MOR-25) | The frame's whole API surface |
| `LocationPath`, `Place` | view-host | app | Display models built from engine `VfsPath` / `Root` |

**Validation rules**

- `FontScale` ∈ {90, 100, 110, 120, 130}; `SidebarWidth` ∈ 160..=360; both enforced by
  constructors, so invalid values are unrepresentable.
- `FieldName` matches `[a-z][a-z0-9_]*`, at most 64 bytes; `ElementId` is non-empty, at
  most 64 bytes; `Fraction` is 0..=1000 per-mille.
- `Action` always has a non-empty string `type`.
- `Palette` always has all thirteen colours.
- `History` stacks hold at most 256 entries; the oldest is dropped.

## Algorithmic Pseudocode

### Breadcrumbs

```text
ALGORITHM breadcrumbs(location, home)
  IF home IS SOME h AND location.starts_with(h) THEN
      crumbs ← [Crumb("Home", Home, depth = h.depth())]
      FOR i IN h.depth() .. location.depth() DO
          crumbs.push(Crumb(location.segments[i], Folder, depth = i + 1))
  ELSE
      crumbs ← [Crumb(location.root, Root, depth = 0)]
      FOR i IN 0 .. location.depth() DO
          crumbs.push(Crumb(location.segments[i], Folder, depth = i + 1))
  RETURN crumbs
```

Postconditions: `crumbs` is non-empty; depths strictly increase; the last crumb's depth
equals `location.depth()`; only the first crumb can be Home or Root.

### Reduce (excerpt)

```text
reduce(state, Key { chord, repeat, captured }):
    binding ← lookup(chord)                     ; none → []
    IF repeat AND NOT binding.repeats → []
    IF binding.in_text_field = Fires → apply(binding.command)
    IF captured → []                            ; a widget consumed a text-editing key
    → [QueryTextFocus { chord, path_editor: state.pane.path_edit.is_some() }]

reduce(state, TextFocusResolved { chord, focused }):
    command ← resolve(chord, repeat = false, focused)
    IF command IS SOME c → apply(c) ELSE []

apply(Escape) → match resolve_escape(state) { … }
apply(EditPath) → state.pane.path_edit ← Some(PathEdit(display_string)); [FocusField(PathEditor), SelectAllInField(PathEditor)]
apply(ToggleHidden) → flip settings.show_hidden; [Request(ShowHiddenChanged(new))]
apply(FocusNext) → state.focus ← next(state.focus); [BlurFields]
apply(Back | Forward | Up | Refresh | NewFolder | …) → [Request(…)] only if the matching toolbar control is enabled

reduce(state, Host(Navigated { location, how })):
    IF state.pane.location IS SOME old THEN
        MATCH how: New → history.visit(old.path); Back → history.back(old.path); Forward → history.forward(old.path)
    state.pane.location ← Some(location); clear filter, path_edit and selection summary → []

reduce(state, RegionPressed(region)) → state.focus ← region; []
reduce(state, CrumbPressed | PathBarBlankPressed | PathEditChanged | FilterChanged) → also state.focus ← PathBar
```

The `apply(Back | Forward | …)` line keeps keyboard and toolbar consistent: `Ctrl+V`
with an empty clipboard does nothing, exactly like the disabled Paste button.

**History ownership (contract gap G23).** `LocationPath` is display-only, so the frame
cannot navigate its own history. `History` drives the Back and Forward buttons only,
and `Navigated.how` keeps it in step. The host keeps the navigable history and applies
the same rules: `VfsPath`s in MOR-25, fake-tree paths in the example. On `Back` and
`Forward`, the entry the frame pops is discarded, because the host's location wins.

**Focus region (contract gap G24).** The focus ring has to follow the mouse as well as
Tab. Crumb presses, blank path-bar presses and typing in either path-bar field move it
to the path bar; place presses move it to the sidebar (Requirement 19.6). A press in the
sidebar or view area that no child widget captured sends `RegionPressed`, because Iced's
`mouse_area` ignores presses a child has captured (checked in the iced 0.14.0 source).
Templates (MOR-23) send `RegionPressed(ViewArea)` when they handle a press. Clicking
into the filter without typing leaves the ring where it was: Iced 0.14's `text_input`
has `on_input`, `on_submit` and `on_paste`, but no focus callback.

## Example Usage

```rust
// crates/view-host/examples/frame.rs (shape, not final code)
fn main() -> iced::Result {
    let assets = match view_host::Assets::load() {
        Ok(assets) => assets,
        Err(error) => { eprintln!("morph frame example: {error}"); std::process::exit(1) }
    };
    iced::application(move || Example::new(assets.clone()), Example::update, Example::view)
        .title("Morph — frame example")
        .theme(Example::theme)
        .subscription(Example::subscription)
        .font(view_host::assets::INTER_REGULAR)
        .font(view_host::assets::INTER_BOLD)
        .default_font(iced::Font::with_name("Inter"))
        .window(iced::window::Settings { size: (1200.0, 760.0).into(), min_size: Some((900.0, 560.0).into()), ..Default::default() })
        .run()
}

impl Example {
    fn update(&mut self, message: FrameMessage) -> iced::Task<FrameMessage> {
        let effects = view_host::reduce(&mut self.frame, message);
        let mut follow_up = Vec::new();
        for effect in &effects {
            if let Effect::Request(request) = effect {
                // The fake tree answers navigation and logs everything else.
                follow_up.extend(self.fake.handle(request, &self.frame));
            }
        }
        for update in follow_up { view_host::reduce(&mut self.frame, FrameMessage::Host(update)); }
        view_host::run_effects(effects)
    }
}
```

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid
executions of a system — essentially, a formal statement about what the system should
do. Properties serve as the bridge between human-readable specifications and
machine-verifiable correctness guarantees.*

Each is a `proptest` in `view-model` or `view-host`, at least 100 cases, tagged
`Feature: view-frame, Property N: <title>`. Pure functions with large or infinite input
domains earn a property; manifest, asset-presence and Iced-runtime checks are examples
or integration tests instead (see Testing Strategy).

### Property 1: Named enums round-trip

*For any* value of a Token enum (`Tone`, `SurfaceTone`, `TextSize`, `Weight`, `Space`,
`Radius`, `Density`, `SortDir`, `TileSize`, `Align`, `ButtonStyle`, `ScrollDirection`,
`ColumnAlign`) or of `IconName`, `from_name(as_str(v))` is `Some(v)`; and *for any*
string the parser accepts, printing the parsed value reproduces that string.

**Validates: Requirements 3.3, 6.6, 7.9**

### Property 2: Font-scale domain

*For any* `u8` percentage, `FontScale::new` returns `Some` exactly when the percentage
is one of 90, 100, 110, 120, 130; and `text_px` is non-decreasing in both the size token
and the scale, equals the base size at 100 %, and equals `(base × percent + 50) / 100`.

**Validates: Requirements 3.6, 3.8**

### Property 3: Palette round-trip

*For any* `Palette` and `ThemeMode`, parsing the Palette_Printer's output reproduces the
same `Palette`.

**Validates: Requirements 4.8, 4.9**

### Property 4: Palette error reporting

*For any* valid theme text, removing one colour key yields `ThemeError::MissingColor`
naming that key, adding one unknown key yields `ThemeError::UnknownKey` naming it, and
replacing one colour value with a non-`#RRGGBB` string yields `ThemeError::InvalidColor`
naming that key.

**Validates: Requirements 4.4, 4.5, 4.6**

### Property 5: Contrast ratio is a well-formed metric

*For any* two colours, `contrast_ratio` is symmetric and lies in 1.0 through 21.0; it is
21.0 for black against white and 1.0 for a colour against itself.

**Validates: Requirements 4.10**

### Property 6: Field references round-trip and never panic

*For any* valid `FieldRef`, parsing its printed form returns the same value; *for any*
string, the parser returns a value or a `FieldRefError` containing the input and never
panics; and every accepted string equals the printed form of its parse.

**Validates: Requirements 7.3, 7.4, 7.5, 7.6**

### Property 7: Validated newtypes accept exactly their domain

*For any* string, `ElementId::new` and `FieldName::new` succeed exactly when the string
is non-empty, at most 64 bytes, and (for `FieldName`) matches `[a-z][a-z0-9_]*`; *for
any* `f64`, `Fraction::from_f64` is `None` exactly for NaN and otherwise holds a value in
0.0 through 1.0 equal to the clamp of the input within one per-mille.

**Validates: Requirements 7.7, 7.8**

### Property 8: Action construction and routing

*For any* field map, `Action::new` succeeds exactly when `type` is a non-empty string;
*for any* `Action`, `route` returns `Plugin` exactly when `type` has no `host.` prefix,
never returns `Plugin` for a `host.` type, and returns `Host` only for a well-formed
`host.open` or `host.select`; `with_value(v)` changes only the `value` field; and
`Action::open(id)` and `Action::select(ids)` route to the matching `HostAction` with the
same ids.

**Validates: Requirements 8.2, 8.3, 8.4, 8.5, 8.6, 8.7, 8.8**

### Property 9: Selection invariants

*For any* sequence of `replace`, `clear` and `retain` operations, the anchor and the
focus are each either `None` or a member of the current id set, and `replace` sets both
to the first id supplied or to `None`.

**Validates: Requirements 8.10, 8.11**

### Property 10: Size formatter is faithful and ordered

*For any* `u64`, `size` never panics; below 1000 it prints the exact count; from 1000
up, its printed number equals the byte count divided by the printed unit, rounded half
up to the printed precision (tenths below 100, whole units from 100) and computed from
the byte count itself; and `size` is non-decreasing in the byte count under the (unit,
value) order.

**Validates: Requirements 9.1, 9.2, 9.3, 9.4, 9.5, 9.6**

### Property 11: Count formatter

*For any* `u64` and noun, `count` begins with `group_digits(n)` whose comma-free form
parses back to `n`, uses the noun unchanged when `n == 1`, and uses the pluralised noun
otherwise.

**Validates: Requirements 10.1, 10.2, 10.3, 10.4**

### Property 12: Date formatter round-trips the civil date

*For any* instant whose local year is 0 through 9999 and any offset within ±18 h, parsing
the `YYYY-MM-DD HH:MM` output back to a minute count equals the instant plus the offset
floored to the minute; and `date` never panics for any `i64` and any offset.

**Validates: Requirements 11.1, 11.2, 11.5**

### Property 13: Relative formatter is monotone and total

*For a* fixed `now` and *for any* two instants, the further one in the past is never
described as more recent (the (unit rank, count) pair does not decrease as the gap
grows), a past gap uses `… ago` and a future gap uses `in …`, and `relative` never panics
for any pair of `i64` values.

**Validates: Requirements 12.1, 12.2, 12.3, 12.5**

### Property 14: Name filter is empty-inclusive, narrowing and context-free

*For any* name and query, an empty trimmed query matches; extending a trimmed query by
one or more characters never turns a non-match into a match; and the result depends only
on the per-character lowercase forms, so surrounding a matching region with more text
keeps the match.

**Validates: Requirements 13.1, 13.2, 13.3**

### Property 15: Breadcrumb collapse keeps the ends and loses nothing

*For any* crumb-width list of length n and any available width, the hidden range lies
within indices 1 through n−3 (the first crumb and the last two are always shown), the
shown crumbs keep their original left-to-right order, and no index appears both shown and
hidden.

**Validates: Requirements 16.7, 16.8, 16.9**

### Property 16: Reduce is total

*For any* `FrameState` reachable from `FrameState::new` and any `FrameMessage`, `reduce`
returns without panicking, leaves `font_scale` a valid step and `sidebar_width` within
160 through 360, and a single theme, font-scale, density or system-mode message changes
only its own field and returns no effect.

**Validates: Requirements 23.3, 23.4, 23.7, 23.10**

### Property 17: Keymap text-field precedence

*For any* key chord, `resolve(chord, repeat, focused)` returns a command for a text-wins
row only when `focused` is false; returns the same command for a fires row whether or not
a field is focused; respects the repeat rule; and matches a row only on an exact match of
the key and all four modifiers.

**Validates: Requirements 21.2, 21.3, 21.4, 21.5, 21.6**

## Error Handling

| Scenario | Condition | Response | Recovery |
|---|---|---|---|
| Bundled palette invalid | `Palette::from_toml` fails on an embedded file | `Assets::load` returns `ThemeError`; the example prints it and exits 1 | Fix the file; `bundled_palettes_parse` catches it in CI first |
| Invalid token / field / icon name | `from_name`, `FieldRef::from_str`, `FieldName::new` get unknown input (from Lua in MOR-21) | `None` or `FieldRefError` naming the input | MOR-21 turns it into a `Protocol` diagnostic |
| Action without `type` | `Action::new` | `ActionError::MissingType` | Caller drops the action with a diagnostic |
| Unknown `host.*` action | `route()` | `ActionRoute::Rejected { reason }` | Dropped with a diagnostic (plugin.md §10.2) |
| Non-finite pointer position | `CursorMoved { x: NaN }` | width unchanged | — |
| Typed path rejected | `HostUpdate::PathRejected` | inline `danger` message, text kept | User edits or presses Esc |
| Crumb depth out of range | `CrumbPressed { depth > location.depth() }` (stale message) | ignored | — |
| Place index out of range | stale `PlacePressed` | ignored | — |
| Focus query gets no answer | A queried field is not in the widget tree. The filter is always drawn and the path editor is asked only in edit mode, so this is a safety net | treated as "focused", so a `TextWins` command does not fire | The user presses the key again |

No function in `view-model` or the pure frame modules panics on any input; `reduce` is
total. `view-model` errors are its own (`ThemeError`, `FieldRefError`, `ActionError`)
because none of them is a filesystem error; they do not convert into `EngineError`.

## Testing Strategy

### Unit tests (pure, no window)

- **Tokens and scales**: every token round-trips through its name; the G7 table; step
  saturation.
- **Palettes**: both bundled files parse; every contrast pair in the table meets its
  target; missing / unknown / malformed keys give the matching `ThemeError`.
- **Formatters**: the G1 table rows, including 0, 999, 1000, 999 950, `u64::MAX` bytes;
  dates at the epoch, before it, `i64::MIN`, `i64::MAX`, with offsets ±18 h; relative
  at each threshold edge, in the past and the future; `count` plural rules.
- **Toolbar**: one test per row of the §4.1 table, plus G15.
- **Breadcrumbs**: Home-relative display, home itself, outside home, Windows drive root,
  other drive, case-insensitive home match on Windows style, UNC, verbatim prefix;
  collapse keeps the first and last two.
- **Places**: label rules table; sections; current place with nested places.
- **Status**: no selection, files only, mixed files and folders, folders only, an
  operation by bytes and by items, queued, Live, Not live, Inactive.
- **Keymap**: one test per row of the table (19), inside and outside a text field,
  including Backspace inside a text field; repeat rules; exact modifier matching.
- **Reduce**: Esc cascade order; edit mode enter / reject / cancel; navigation clears
  filter and path edit; settings messages leave everything else unchanged.

**Paths from the other OS.** `VfsPath::new` accepts only absolute paths, and what counts
as absolute depends on the host: `C:\Users` is relative on Linux and `/home/ana` is
relative on Windows. Tests therefore:

- call `root_label` and `Place::from_parts` with display strings and `LocationPath`
  values built directly, so the Unix, drive, UNC and verbatim cases run on every host;
- build `LocationPath` values directly for `breadcrumbs`, `collapse`, `starts_with` and
  `current_place`;
- gate every test that builds a `VfsPath` or a `Root` with `#[cfg(unix)]` or
  `#[cfg(windows)]`, using that host's own paths.

Otherwise a test passes on the developer's Windows machine and fails in the Linux CI
job, or the other way round.

### Property-based tests

`proptest` 1.12, at least 100 cases each, tagged
`Feature: view-frame, Property N: <title>`. See Correctness Properties.

### Iced headless tests

`iced_test` 0.14.0 provides a `Simulator` that builds an `Element`, finds widgets by
text, clicks, types and taps keys without a window (`iced_test` docs, 0.14.0). The
frame uses it for a few smoke tests: the frame builds at 900 × 560 in both themes and
all font scales; "Home" and the status text are found; clicking an enabled toolbar
button yields its `FrameMessage` and clicking a disabled one yields nothing. The rule
logic is proven by the pure tests, so if the simulator turns out not to run in CI
(renderer or font setup), these smoke tests are dropped and the pure tests remain the
evidence (view.md §10 fallback). The task records which happened. Iced's own CI
(`.github/workflows/test.yml` at 0.14.0) sets `ICED_TEST_BACKEND=tiny-skia`; if the
simulator needs a GPU in CI, the smoke-test task sets the same variable.

### Dependency and policy tests

`crates/view-model/tests/dependency_direction.rs` runs
`cargo metadata --format-version 1 --locked --offline --filter-platform <host>` with
the `CARGO` binary from `env!("CARGO")` (Cargo sets `CARGO` for every crate it
compiles) against the workspace manifest, walks `resolve.nodes` over normal and build
edges only (dev edges ignored), and asserts the rules below.

`<host>` is the `host:` line of `rustc -vV`, run with the `rustc` in the same directory
as that `cargo` binary so both come from one toolchain, or with `rustc` on `PATH` when
there is none. The filter is required. Without it, `cargo metadata` resolves every
platform in the lock file, and under `--offline` it fails on any crate the host never
downloaded. On the Windows development machine the unfiltered command stops with
"failed to download `inotify v0.11.5`" (a Linux-only crate), and the same command with
`--filter-platform x86_64-pc-windows-msvc` succeeds. The closures therefore describe
the host platform only. The Linux and Windows CI jobs each check their own platform,
so together they cover both.

The rules:

1. `view-model`'s direct normal dependencies are exactly `thiserror` and `toml`.
2. `view-model`'s closure contains no `iced*`, `mlua*`, `tokio`, and no workspace crate.
3. `view-host`'s closure contains neither `plugin-host` nor `mlua*`.
4. `plugin-host`'s closure contains neither `view-host` nor `iced*`.
5. `engine-core`'s closure contains no `view-*`, `plugin-host`, `iced*`, `mlua*`.
6. No `.rs` file under `crates/view-model/src` or `crates/view-host/src` names
   `std::fs` (the UI thread makes no filesystem call; assets are embedded).

Each failure names the crate and the path of packages that pulled the forbidden one.

### Integration

The example is run by hand on Linux and on Windows ("Manual verification (developer)" in
tasks.md); agents never launch it, because it opens a window. The quality gates run on
the developer's host (plain `cargo` on a Windows host; from a Linux host,
`node tests/windows/windows-test.mjs test`, with `tests/vm/windows/vm.sh test` as the
fallback) and on Linux through the `Test and lint (Linux)` job in
`.github/workflows/ci.yml`. Both Linux CI definitions install `libxkbcommon-dev`,
which Iced needs; `libgtk-3-dev` is only for Iced's `rfd` examples and is not
installed. Results are recorded in the tasks file.

## Performance Considerations

- §8.1 "theme or font-scale change within one frame": a setting message mutates one
  field and returns no task; Iced runs `view()` after `update` before the next redraw,
  so the change is drawn in the frame after the click. Nothing is re-read or re-parsed:
  both palettes are parsed once at startup.
- `view()` builds about 60 widgets for the frame; breadcrumb width estimates are
  O(segments). The view area's cost is MOR-23's.
- The divider subscription exists only while dragging.

## Security Considerations

- No network, no filesystem access, no process spawning in `view-model` or `view-host`.
- Bundled assets are fixed at compile time; there is no user-supplied theme file in
  this story (theme packages, V-020, will reuse the strict parser).
- Plugin-facing types validate their inputs (`FieldName`, `ElementId`, `Action`), so
  MOR-21's conversion cannot construct an invalid node.
- Licences: OFL 1.1 requires the licence to accompany the font in every copy, and MIT
  requires the notice to accompany the icons. Both files are committed; shipping them
  in release archives is a packaging follow-up.

## Dependencies

| Dependency | Version | Used by | Why |
|---|---|---|---|
| `iced` | 0.14.0, default features + `tokio`, `svg` | view-host, app | Window, widgets, SVG icons, tokio executor |
| `iced_test` | 0.14.0 (dev) | view-host | Headless smoke tests |
| `toml` | 1.2 (workspace) | view-model | Palette files |
| `thiserror` | 2.0 (workspace) | view-model | Error derives |
| `proptest` | 1.12 (dev, workspace) | view-model, view-host | Properties |
| `serde_json` | 1.0.154 (dev) | view-model | Parse `cargo metadata` |
| `engine-core` | workspace | view-host | `Root`, `RootKind`, `VfsPath`, `EntryKind` for display models |

## Acceptance criteria traceability

| MOR-22 acceptance criterion | Design element | Evidence |
|---|---|---|
| The spec is merged | this directory | PR review |
| `view-model` depends on neither `iced` nor `mlua`; `plugin-host` and `view-host` do not depend on each other | Manifests; dependency rule | `dependency_direction.rs` rules 1–4 |
| `structure.md` and `tech.md` list the new crate | Steering updates | Tasks 15.1 and 15.2; review |
| Toolbar enablement tests cover every rule in §4.1 | `toolbar::is_enabled` | One unit test per row (task 11.2) |
| Breadcrumb tests: Home-relative, collapse keeps first and last two, Windows drive root | `breadcrumbs`, `collapse`, `LocationPath` | Unit tests (task 9.3); Property 15 |
| Status bar text: no selection, mixed selection, operation running, Live / Not live | `frame::status` | Unit tests (task 10.3) |
| Keyboard map tests cover every §4.7 row, including Backspace in a text field | `KEYMAP`, `resolve` | 19 row tests (task 10.3); Property 17 |
| Theme or font-scale switch re-renders without rebuilding app state | `reduce` settings branch; `view()` reads settings | Settings unit tests (task 12.2); Property 16; simulator smoke test in both themes (task 16.2) |
| The example opens on Linux | `examples/frame.rs` | Checked by hand: "Manual verification (developer)" in tasks.md |
| Workspace builds and tests in the Windows VM | — | Task 18: plain `cargo` on a Windows host (AGENTS.md), or from a Linux host `node tests/windows/windows-test.mjs test` with `tests/vm/windows/vm.sh test` as the fallback; record which route ran |
| Font and icon licences committed under `assets/` | Assets table | `assets/fonts/Inter/OFL.txt`, `assets/icons/LICENSE`; the asset test (task 14.4) asserts both exist |
| fmt, clippy, test pass on Linux and in the VM | — | Task 18: Windows on the developer's host, Linux from the `Test and lint (Linux)` CI job; record real output |

## Decisions to confirm

Recommended defaults. Veto or change any before implementation starts.

| # | Question | Recommended default | Why |
|---|---|---|---|
| D1 | Font family | Inter 4.1, Regular + Bold static TTF, OFL 1.1 | Screen-UI design, small size, OFL compatible with MIT bundling |
| D2 | Icon set | Tabler Icons 3.53.0 outline, MIT, 45 icons renamed to Morph names | Same licence as Morph; has every §5.3 icon including PDF |
| D3 | Iced features | default features + `tokio`, `svg`; **no `image`** yet | `image` is only for thumbnails (V-019, Should) and adds codec build time; add it with V-019 |
| D4 | Headless tests | `iced_test` 0.14.0 for smoke tests only; pure tests are the evidence | Simulator exists in 0.14; CI renderer setup is unproven, so nothing load-bearing depends on it |
| D5 | `view-model` dependencies (G5) | Standalone: `thiserror` + `toml` only, no `engine-core` | Plugin data uses session ids, epoch ms and byte counts, not engine types; keeping the schema engine-free means MOR-21 cannot leak `VfsPath` into Lua by construction |
| D6 | Pane model | Location, history, selection summary, view choices, filter, path edit and watch state live in `PaneState`; `FrameState` holds exactly one `pane` field | Tabs or split panes later become `Vec<PaneState>` plus an index, without touching per-pane logic. Nothing else is built |
| D7 | Points vs pixels (G7) | §3.1 sizes are logical pixels; `(base × percent + 50) / 100`; nothing else scales | Iced works in logical pixels; 13 pt would be oversized |
| D8 | Formatters (G1) | Decimal SI sizes (`kB`, `MB`), ISO `YYYY-MM-DD HH:MM` dates, English plurals, ASCII comma grouping, thresholds in the G1 table; time zone passed in through `ZoneOffsets` | Unambiguous on every machine; no locale data, no I/O in `view-model`; DST handled per timestamp once MOR-25 supplies the system zone |
| D9 | Breadcrumb collapse input (G2) | Estimated widths + available width; hide leftmost middle crumbs first; `pick_list` for the `…` menu | Pure and testable; MOR-25 can supply measured widths later |
| D10 | Root crumb labels (G3) | `/`, `C:`, `\\server\share`; verbatim prefixes stripped; volume labels only in the sidebar | Short first crumb that matches what the user types |
| D11 | Text-field key precedence (G4) | The 19-row table: selection and clipboard commands yield to text fields; navigation and frame commands fire | One rule explains every row |
| D12 | Theme loading (G6) | `include_str!` in view-host, parsed once at startup by `view-model`; failure exits the example with status 1 | No filesystem call on the UI thread; the strict parser is reused by V-020 |
| D13 | Splitter (G8) | 6 px `mouse_area` + window mouse subscription during the drag; width = clamp(x, 160, 360) | `pane_grid` brings pane semantics that would collide with future split panes |
| D14 | Settings surface (G9) | Settings popover from the toolbar button; view switcher uses the same popover pattern | view.md names no surface; dialogs are MOR-24 |
| D15 | Toolbar overflow (G10) | All labels drop together to icon-only when the estimate exceeds the width | 900 px at 130 % does not fit labels; tooltips keep names discoverable |
| D16 | Status text composition (G11) | §4 sketch form `42 items · 3 selected · 12.4 MB · 2 folders`; floored percentage | Matches the sketch; 100 % never shows early |
| D17 | Filter matching (G12) | Trimmed query, per-character lowercase, substring | Predictable; extending a query never adds matches |
| D18 | Scraped field names (G13) | `[a-z][a-z0-9_]*`, ≤ 64 bytes | snake_case per structure.md; also binds MOR-21's `scrape.fields` validation |
| D19 | System theme "no preference" (G14) | `Unknown` → light, on every platform | view.md §3.2 default when undetectable |
| D20 | No location (G15) | Up, Refresh, New folder disabled | Nothing to act on |
| D21 | Contrast target (G17) | WCAG AA: 4.5:1 text, 3:1 focus ring and field border; dividers and disabled exempt | view.md §2 "token-level contrast"; palettes above meet it |
| D22 | Default window size (G22) | 1200 × 760 | view.md gives only the minimum |
| D23 | Key repeat | Only navigation and Tab rows repeat | Holding Delete must trash once |
| D24 | Toolbar Delete button | Trash (the Delete key); permanent delete only by Shift+Delete | Matches §4.5: the destructive path always asks (dialog in MOR-24) |
| D25 | History ownership (G23) | The host keeps the navigable history; the frame's `History` drives Back and Forward enablement only and follows `Navigated.how` | `LocationPath` is display-only, so only the host can turn a history entry back into a `VfsPath` |
| D26 | Focus region (G24) | Path-bar interactions move the ring to the path bar; `RegionPressed` covers uncaptured presses in the sidebar and view area and presses handled by templates (MOR-23); clicking into the filter without typing does not move it | Keeps the ring truthful for mouse users without a custom widget; Iced 0.14's `text_input` has no focus callback |
| D27 | One name-filter rule (G12) | `view_model::filter::name_matches` is the rule for both hosts; MOR-21 switches `plugin-host`'s matcher, merged in MOR-20 with no trim and `str::to_lowercase`, to it | Two implementations give different results; the per-character rule also finds `Σ` in `ΑΣ` |

## view.md write-back

These resolutions belong in the long-term contract. Task 15.3 writes them, except the
§10 row, which task 16.2 writes once the simulator outcome is known; until then this
design is the record.

| view.md section | Write back |
|---|---|
| §3.1 Tokens | Sizes are logical pixels (G7) with the rounding rule and table; line height 1.3; the palettes' hex values; font = Inter 4.1, icons = Tabler 3.53.0 (closes "chosen in V1") |
| §2 / §3.1 | Contrast target (G17) |
| §3.2 | Where settings are edited (G9); `system` with no preference → light (G14); show hidden is held and toggled by the frame (toolbar button, Ctrl+H), which sends `ShowHiddenChanged`, and the host applies it to listings and stores it (MOR-25) |
| §4 | Region heights (toolbar 44, path bar 36, status bar 28 px) and the 900 × 560 minimum window are fixed frame metrics, which font scale and density do not change; density changes row heights only. Default window size 1200 × 760 (G22) |
| §4.1 | No-location rule (G15); icon-only overflow (G10); Delete button = Trash; the host owns the navigable history, and Back and Forward follow it (G23) |
| §4.2 | Collapse algorithm (G2); root labels and UNC (G3); filter matching (G12) |
| §4.4 | Status text composition and percentage rule (G11); the diagnostics panel's Retry cites plugin.md §15 (diagnostics) alongside §13 (Reload) |
| §4.7 | The 19-row text-field table (G4), exact modifier matching, repeat rule, Esc cascade including popovers and path edit; Tab moves between the sidebar, path bar and view area and skips the toolbar on purpose, because every toolbar command except View switcher and Settings has a shortcut. Those two have no keyboard path yet, a known gap against §2's full keyboard operation (see Follow-ups); the focused region also follows mouse presses (G24) |
| §5.3 | The icon name list as `IconName` |
| §6.1 | Field-name grammar (G13) |
| §7 | A container's `tone` (`surface`, `raised`, `none`) selects its fill, a different list from the text and icon tones of §3.1 (`SurfaceTone` and `Tone` in `view-model`) |
| §8 | `view-model` dependency rule (G5); Iced features `tokio` and `svg`, with `image` deferred to V-019 (D3); theme loading (G6); add the shared formatters (`size`, `count`, `date`, `relative`) and the name filter to `view-model`'s contents list |
| §10 | Headless-test outcome (D4), written by task 16.2 once it is known |
| §13 | Close "font family and icon set" and "Windows theme detection" with the evidence above |
| plugin.md §7.3 | The name-filter sentence points to `view-model`'s `name_matches` (G12, D27), and notes that `plugin-host` adopts it in MOR-21 |
| plugin.md §11 | Formatter definitions (G1) — a pointer from `fmt` to `view-model::format` |

## Follow-ups (not in this story)

- MOR-21: bind `fmt.*` to `view-model::format`; define the 4 KiB action-size measure;
  enforce `FieldName` in `scrape.fields`.
- MOR-21: switch `plugin-host`'s name-filter matcher to `name_matches` (D27), with
  tests for the query `Σ` against `ΑΣ` and for a query with surrounding spaces. Give a
  view whose `icon` is not an `IconName` the `views` icon and a diagnostic, because
  `ViewChoice.icon` is an `IconName`.
- MOR-25: system time zone (`ZoneOffsets` implementation), roots refresh on focus,
  measured breadcrumb widths if estimates prove poor, storing `DisplaySettings`.
- Keyboard operation inside the sidebar and path bar regions (arrow keys, Enter), and a
  keyboard path to the view switcher and settings popover; view.md §4.7 defines none.
- Release archives must include `assets/fonts/Inter/OFL.txt` and
  `assets/icons/LICENSE` (`Makefile` `package-*` targets).
- `tech.md` says CI is Linux only, but `.github/workflows/ci.yml` also has a Windows
  job; reconcile the steering text separately.

## Related documents

- [View specification](../../../docs/specs/view.md)
- [Plugin specification](../../../docs/specs/plugin.md)
- [Engine specification](../../../docs/specs/engine.md)
- [Plugin runtime design](../plugin-runtime/design.md)
- [engine-fs-local design](../engine-fs-local/design.md) — format this document follows
