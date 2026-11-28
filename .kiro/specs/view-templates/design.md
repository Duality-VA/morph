# Design Document

Feature: view-templates, Jira MOR-23 "View: templates (table, tree, grid)".

| Relation | Story | What crosses |
|---|---|---|
| Builds on | MOR-22 (view-frame) | `ViewNode`, `Selection`, tokens, `Palette`, `Assets`, `FrameState`, `FocusRegion`, `FrameMessage`, `view_model::filter::name_matches`, the formatters, the keymap |
| Builds on | MOR-24 (view-primitives) | `ViewArea`, the `TemplateSlot` type, `RenderNote`, `FrameState::captures_input()`, the headless test setup |
| Builds on | MOR-21 (Lua → `ViewNode`), merged at 6a03fee | `view_model::value` (`FieldValue`, `FieldSet`), used as merged and not changed (Decision Q1, Requirement 1.5); the template schema types it builds; nothing in `plugin-host` changes (Requirement 1.1) |
| Blocks | MOR-25 (integration) | `StoreEntry`, `EntryStore`, `TemplateState` with its create/keep/discard API, `TemplateOutput`, the Selection_Model, `select_all` (the answer to `HostRequest::SelectAll`) and `prune` |
| Blocks | MOR-26 (`default-explorer`, `notes`) | Working table, tree and grid a plugin configures |

## Overview

MOR-23 turns a `ViewNode::Table`, `ViewNode::Tree` or `ViewNode::Grid` into a working
file list: native selection, keyboard navigation, natural sorting, grouping, tree
expansion and smooth scrolling over 10,000 entries. The plugin passes configuration
only; every row comes from host state (view.md §6.1, D3).

The work splits across the two existing view crates along the line decision Q9 drew:

1. **`view-model`** gains three pure rule sets, each defined over names or Session_Ids
   and free of Iced, entries and geometry: **Natural_Order** (`view_model::natural`),
   **Group_Resolution** (`view_model::group`) and the **Selection_Model**
   (`view_model::selection`, extending the existing `Selection` with gestures,
   `select_all` and `prune`). Templates format and sort scraped values with the
   `view_model::value` module merged with MOR-21, which this story does not change
   (Q1, Requirement 1.5).
2. **`view-host`** gains a `template` module: the `StoreEntry`/`EntryStore` the
   Application fills (with an id index over location entries and expanded children),
   the entry comparator and sort, the Icon_Table with the Link_Overlay rule, the Band
   layout with the Visible_Range and hit-test functions, type-ahead search, the
   per-View_Instance `TemplateState` type with its create/keep/discard API, and the
   `TemplateView` Iced widget that draws a template and turns pointer and key input
   into `TemplateOutput`s. It is reached through the MOR-24 `TemplateSlot`.

Every decision (order, groups, selection, prune, Band layout, visible range, hit
test, type-ahead, icons, kind label) is a pure function without an Iced type, so its
tests run without a window (Requirement 1.8). `view-host` lists no folder: expanding a tree folder emits a
request the Application (MOR-25) answers. The goal is correct behaviour at any folder
size and the right elements in the right places, styled only through tokens; pixel
polish is the integration story's, not this one's.

## Goals and non-goals

**Goals**

- A table, tree and grid draw from an `EntryStore` with no per-entry data taken from
  the Definition, no plugin, no Lua and no filesystem (Requirement 2).
- Natural, case-insensitive, deterministic sorting with folders first, and a
  descending sort that is the exact reverse of the ascending one within each
  partition; header-click sorting that survives re-renders (Requirements 5, 6).
- Every desktop selection gesture and keyboard move, plus type-ahead, as a pure
  selection model the template reports to the Application, which owns the selection
  (Requirements 7, 8, 9, 10).
- A Band model (rows, Group_Headers, Tile_Rows, each of fixed height) that builds only
  the visible Bands plus Overscan and hit-tests by Band, so a 10,000-entry folder,
  grouped or not, scrolls within the 16 ms budget (Requirements 11, 19).
- The kept scroll offset shown again after every rebuild of the template's widget
  tree (Requirement 12.8).
- Groups with the trailing `Other` catch-all that cannot lose an entry (Requirement 16).
- Cut entries drawn dimmed, including on a selected row (Requirement 17).
- The frame example shows each template, switchable, with groups and a 10,000-entry
  store, driven by a `FixtureStore` (Requirement 21).

**Non-goals**

- Listing a folder, applying the selection to the plugin, select-all wiring and showing
  templates in the real app (MOR-25).
- Converting Lua into `ViewNode`, and any change to `view_model::value` (MOR-21,
  merged; Requirement 1.5).
- Thumbnails and the `image` primitive (V-019); column resizing, watching expanded
  folders and the roots refresh (V-021); the context menu (V-018).
- Visual fine-tuning: exact spacing, hover, animation (integration story).
- Any change to `plugin-host`, the `ViewNode`/template schema, or
  `dependency_direction.rs` (Requirement 1.1, 1.2).

## Architecture

```mermaid
flowchart LR
    subgraph App["Application (MOR-25 / Example)"]
        AS[EntryStore<br/>entries, children, cut,<br/>id index]
        ASel[Selection<br/>host-owned]
        AHold["Option&lt;TemplateState&gt;<br/>one per View_Instance"]
    end
    subgraph VH["view-host :: template"]
        TS[TemplateState<br/>create / keep / set_metrics / discard<br/>owned config + metrics,<br/>sort, offset, scroll epoch,<br/>expanded, type-ahead, emitted notes,<br/>cached DisplayOrder + BandLayout]
        DO[display::build<br/>pure]
        CMP[sort comparator<br/>pure]
        BL[band::BandLayout<br/>visible_range, band_at<br/>pure]
        TV[TemplateView widget<br/>pointer-down, keyboard,<br/>scroll restore]
        BB[BandBody widget<br/>inside the scrollable:<br/>hit-test, modifiers,<br/>virtualised Bands]
    end
    subgraph VM["view-model"]
        NAT[natural::cmp]
        GRP[group::resolve]
        SEL[selection::apply /<br/>select_all / prune]
        VAL[value::FieldValue]
    end
    AHold --- TS
    AS --> DO
    TS --> DO
    DO --> CMP --> NAT
    DO --> GRP
    DO --> BL
    DO --> TS
    TS --> TV
    AS --> TV
    ASel --> TV
    TV --> BB
    BL --> BB
    TV -- "TemplateMessage" --> TS
    BB -- "TemplateMessage" --> TS
    TS -- "apply gesture / prune" --> SEL
    TS -- "Vec&lt;TemplateOutput&gt;" --> App
    CMP --> VAL
```

`view-host` defines `TemplateState` and its create, keep and discard API; the
Application holds the `EntryStore`, the `Selection` and an `Option<TemplateState>` for
the current View_Instance in its own model, and calls `TemplateState::discard` when it
starts a new location or view (decision Q14, Requirement 12.1, 12.3). Its `view`
builds the `TemplateSlot` closure as a borrow of the store, the Selection and the
state plus the `Assets` and palette, and hands it to `ViewArea::view` (MOR-24). When
the slot is called with the first Template_Node of the Definition, it draws a
`TemplateView`. Pointer and key events reach the widget, which publishes
`TemplateMessage`s mapped into the Application's message type. The Application feeds
each message to `TemplateState::update`, which applies the pure Selection_Model and
returns `TemplateOutput`s the Application acts on.

### Main flow: a click changes the selection

```text
user clicks the row for id "e7" with Shift held
  → TemplateView::update: button pressed inside its bounds
      → publishes TemplateMessage::PointerDown (before any child sees the event)
  → scrollable translates the cursor into content space → BandBody::update
      → BandLayout::band_at(content_y) → Band 6 = Entry_Row "e7"
      → publishes TemplateMessage::Press { row: RowHit::Entry("e7"), mods: SHIFT, double: false }
App::update(PointerDown) → template_state.update
  → clears the Type_Ahead_Buffer
  → TemplateOutput::Frame(RegionPressed(ViewArea))
App::update(Press) → template_state.update(msg, &store, &selection, captures_input)
  → gesture = Select { id: "e7", mode: Range }
  → selection::apply(&selection, &display_order_ids, gesture) = new Selection
  → TemplateOutput::Selection(new)
App: sets its Selection to `new`, forwards a SelectionSummary to the frame status bar
next render: the closure reads the new Selection; the row draws with the `selection` fill
```

### Main flow: expanding a tree folder

```text
user presses → on collapsed folder "d3" (above Max_Depth)
  → TemplateView::update: Key { ArrowRight } → TemplateMessage::Key
App::update → template_state.update
  → folder collapsed in Expanded_Set → insert "d3", recompute DisplayOrder
  → TemplateOutput::Expand("d3")                 (list request)
App: fs.list("d3") → later store.set_children("d3", …)
App → template_state.refresh(&store, &selection) → rebuilds DisplayOrder and BandLayout,
      prunes the Selection, emits TemplateOutput::Selection only when prune changed it
next render: "d3"'s children appear at Depth+1
```

### Main flow: a new Definition moves the template

```text
plugin re-renders with a toolbar above the table: column[table] → column[toolbar, table]
App → view_area.set_definition(…) → template_state.keep(&cfg, &store, &selection, metrics)
  → rebuilds the owned config, same Template_Kind: state kept, sort rule 6.9 applied,
    scroll epoch bumped; notes reset and re-filed for the new Definition
next render: Iced diffs the tree positionally; the TemplateView now sits at a new
  position, so Iced builds fresh widget state for it and its scrollable (offset 0)
first event the new TemplateView sees (before its children):
  → its own tree state has applied no epoch → runs scroll_to(TEMPLATE_SCROLL_ID, kept
    offset) on its child subtree, records the epoch, then delegates the event
  → the scrollable's first viewport report carries the kept offset, never 0
```

## Components and Interfaces

### Module layout

```text
crates/view-model/src/
  lib.rs            + pub mod natural; pub mod group;   (`pub mod value;` is already there)
  value.rs          UNCHANGED  merged with MOR-21 (Q1, Requirement 1.5)
  natural.rs        NEW  natural order over names (Requirement 5)
  group.rs          NEW  Group_Resolution (Requirement 16)
  selection.rs      + Gesture, SelectMode (KeyRange and FocusOnly included, R13, R17), apply(),
                      select_all(), prune(); narrowed invariant (7.8)
  palette.rs        UNCHANGED  the 17.2 contrast test lives in view-host (R14)

crates/view-host/src/
  lib.rs            + pub mod template;
  frame/ui.rs       FILTER_ID, PATH_EDITOR_ID, NO_FOCUS_ID, CANCEL_OPERATION_ID widened
                      from private to pub(crate) for the 18.7 id test (R16, T19); values unchanged
  template/
    mod.rs          NEW  TemplateKind, TemplateConfig, TemplateSpec, TemplateMetrics,
                         TemplateMessage, TemplateOutput, render(), TEMPLATE_SCROLL_ID
    state.rs        NEW  TemplateState: create / keep / set_metrics / refresh / update / discard;
                         owned config + metrics cache, emitted-note keys (T22, T23)
    store.rs        NEW  StoreEntry, EntryStore (with id index), FixtureStore helpers
    sort.rs         NEW  entry comparator, sort(), field-value ordering
    icons.rs        NEW  Icon_Table, icon_for() → EntryIcon (base + Link_Overlay)
    display.rs      NEW  Row, DisplayOrder (rows, entry ids, normalised columns), build()
    band.rs         NEW  Band, BandLayout (prefix offsets), visible_range(), band_at(),
                         tile dimensions (Requirement 11)
    typeahead.rs    NEW  TypeAhead buffer and search over the Display_Order (Requirement 9)
    kind.rs         NEW  KindLabel (Q4), field cell formatting (Requirement 3)
    geometry.rs     NEW  page counts, grid columns, move targets (pure)
    widget.rs       NEW  TemplateView (pointer-down, keyboard, scroll restore) and
                         BandBody (in-scrollable hit-test, modifiers, virtual Bands, Row and
                         tile drawing with the cut-entry style); its tests hold the cut-entry
                         drawing tests and the text_muted on selection contrast test (17.1,
                         17.2, R14)
crates/view-host/tests/
  templates.rs      NEW  Simulator + UserInterface tests (Requirement 20)
crates/view-host/examples/frame.rs   + FixtureStore, template switch, groups, 10k load
```

Unit and property tests live inline in each module's `#[cfg(test)] mod tests`; no file
is added under `crates/view-model/tests/`, whose `dependency_direction.rs` stays
unchanged (Requirement 1.2).

No manifest changes: `view-model` keeps `thiserror` + `toml`; `view-host` keeps
`iced` (with the `advanced` feature MOR-24 already enabled for custom widgets) and
`view-model` (Requirement 1.3, 1.4). `proptest` is already a dev-dependency of both.

### Component: `view_model::value` (Requirement 1.5, Q1)

The module merged with MOR-21 at 6a03fee. MOR-23 reads it and changes neither
`crates/view-model/src/value.rs` nor its `pub mod value;` line in `lib.rs`
(Requirement 1.5, decision Q1). The shapes the templates rely on, as merged:

```rust
pub enum FieldValue { Text(String), Number(f64), Bool(bool), Time(i64), List(Vec<String>) }
pub enum FieldType  { Text, Number, Bool, Time, List }
pub type FieldSet = std::collections::BTreeMap<FieldName, FieldValue>;
```

Templates use `FieldValue` to format a `fields.<name>` cell (Requirement 3.6) and to
sort a scraped field (Requirement 6.5). MOR-21 documents `Number` as finite; the
comparator still orders numbers with `f64::total_cmp`, so a value built in Rust
without that check cannot break the total order.

### Component: `view_model::natural` — Natural_Order (Requirement 5)

```rust
/// Compares two names in natural, case-insensitive order (view.md §6.1, D11).
pub fn cmp(a: &str, b: &str) -> std::cmp::Ordering;

/// The same order over two character sequences, so a caller can compare text it
/// produces lazily (the `kind` label, decision T12) without building a `String`.
pub fn cmp_chars(
    a: impl Iterator<Item = char>,
    b: impl Iterator<Item = char>,
) -> std::cmp::Ordering;
```

`cmp(a, b)` is `cmp_chars(a.chars(), b.chars())`. Each name is read as a sequence of
Natural_Tokens: a maximal run of ASCII digits, or one character that is not an ASCII
digit (Requirement 5.1). The two sequences are compared token by token:

- **Two digit runs** compare by numeric value, for runs of any length. Leading zeros
  are skipped on both sides, then the runs are walked in step, remembering the first
  differing digit: the run that ends first is the smaller number, and runs that end
  together are ordered by that first difference. Nothing is parsed into an integer, so
  a run of any length neither overflows nor panics (Requirement 5.6). Runs of equal
  value are **equal** for the Natural_Order, whatever their leading zeros: `02` and
  `2` tie here, and the sort's byte tie-break then puts `02` first (Requirement 5.3).
  The Natural_Order has no length tie-break of its own.
- **Two non-digit characters** compare by their per-character lowercase sequences
  (`char::to_lowercase(a).cmp(char::to_lowercase(b))`, an iterator comparison that
  allocates nothing), the same per-character folding `view_model::filter::name_matches`
  uses, so `a` sorts before `B` and `Apple` sits next to `apple` (Requirement 5.2).
- **A digit run against a non-digit character**: the digit run is smaller, so `2fast`
  sorts before `alpha`, `file2` before `filea` and `1` before `_` (Requirement 5.7,
  decision R11).
- **One sequence ends**: a sequence that is a proper prefix of the other is smaller,
  so `file` sorts before `file2` (Requirement 5.8).

Each token comparison is a total preorder and the sequence comparison is
lexicographic over them, so `cmp` is a total preorder on names: transitive, with
`Equal` meaning "same tokens up to case and leading zeros". The sort turns it into a
total order with the byte and Session_Id tie-breaks (Requirement 5.3, 5.4). The
function folds one character at a time and never allocates.

`cmp` is only part of the entry order. The full entry order (folders first, the
missing-value partition, the sort field, then the ties) lives in `view-host`'s
comparator (Q9), which calls `natural::cmp` for names and texts and
`natural::cmp_chars` for the `kind` label.

### Component: `view_model::group` — Group_Resolution (Requirement 16)

```rust
pub struct ResolvedGroup { pub title: String, pub ids: Vec<SessionId> }

/// Resolves a template's groups against the displayed ids, already sorted.
///
/// `displayed` is the sorted Session_Ids of the entries the template shows.
/// `groups` is the Template_Node's groups in order. Returns the groups to draw,
/// each non-empty, with a trailing `Other` group for unnamed ids, and the ids
/// that appeared in more than one place (for one Render_Note each).
pub fn resolve(
    displayed: &[SessionId],
    groups: &[Group],
) -> (Vec<ResolvedGroup>, Vec<SessionId>);
```

- `displayed` arrives already in sorted order, so the sort applies within each group
  (Requirement 16.2). `resolve` keeps the given group order and, within a group, the
  sorted order of its members.
- An id that names no displayed entry is ignored (16.3). An id in more than one group,
  or twice in one group, is placed only at its first occurrence; every later occurrence
  is reported in the returned duplicate list, which the View_Host turns into one
  Render_Note per id per Definition (16.4).
- Every displayed id a group did not place goes into a trailing `Other` group titled
  `Other` (16.5). Empty groups, including `Other`, are omitted (16.6).
- Absent groups (`None` on the Template_Node) mean no Group_Header at all; this is a
  View_Host choice made before calling `resolve`. An empty groups list means every
  entry lands in `Other` (16.7, 16.8).

Group_Resolution is defined over Session_Ids only, so it stays in `view-model`
(Q9). It is the function view.md §10 lists as a `view-model` test.

### Component: `view_model::selection` — Selection_Model (Requirements 7, 8, 10.7–10.9)

The existing `Selection` keeps its fields and read accessors. Its invariant is narrowed
so the anchor and focus may name ids that are not selected (Requirement 7.8, R2); the
view-frame Property 9 test is updated to the narrowed rule. Three private setters, the
gesture function, `select_all` and `prune` are added:

```rust
pub enum SelectMode {
    Replace,   // plain click / plain move: select only id; anchor = focus = id
    Toggle,    // Ctrl+click: flip id's membership; anchor = focus = id
    Range,     // Shift+click: anchor..=id in order; focus = id; anchor kept;
               //   no anchor in order → Replace (7.4)
    AddRange,  // Ctrl+Shift+click: add anchor..=id; focus = id; anchor kept;
               //   no anchor in order → add only id; anchor = focus = id (7.12, R18)
    KeyRange,  // Shift+move, with or without Ctrl (R17), decided by the PREVIOUS focus:
               //   focus and anchor in order → anchor..=id, anchor kept;
               //   focus in order, no anchor in order → the previous focus becomes the anchor,
               //     focus..=id;
               //   no focus in order, whatever the anchor → Replace (8.7, 8.11, R13, R17)
    FocusOnly, // Ctrl+move without Shift: focus in order → move focus, ids and anchor
               //   unchanged; no focus in order → Replace (8.8, 8.11, R17)
}

pub enum Gesture {
    /// Act on one row already resolved to its id.
    Select { id: SessionId, mode: SelectMode },
    /// Click empty space: clear ids, anchor and focus.
    Clear,
    /// Ctrl+Space: toggle the focused id's membership, set it as the anchor.
    ToggleFocus,
}

/// Applies one gesture against the Display_Order's Entry_Row ids.
///
/// `order` is the Entry_Rows of the Display_Order in order, Group_Headers removed.
/// The result keeps every selected id, the anchor and the focus among `order`
/// (Requirement 7.9). A gesture naming an id absent from `order` is ignored.
pub fn apply(current: &Selection, order: &[SessionId], gesture: Gesture) -> Selection;

/// The Selection holding every Entry_Row, anchored on the first, focus kept
/// when it is still in `order` (Requirement 10.7, answers HostRequest::SelectAll).
pub fn select_all(current: &Selection, order: &[SessionId]) -> Selection;

/// Removes what left the Display_Order (Requirement 10.8, decision Q16).
///
/// Drops every selected id not in `order`, clears an anchor or a focus not in
/// `order`, and keeps an anchor or a focus that is still in `order` even when it is
/// not selected (Requirement 7.8). Pure; `order` membership is checked through a
/// `HashSet` built once per call, so the cost is O(|order| + |ids|).
pub fn prune(current: &Selection, order: &[SessionId]) -> Selection;
```

`prune` is new rather than a use of the MOR-22 `Selection::retain(keep)`. `retain`
filters the ids with `keep` and then drops the anchor and the focus whenever they are
no longer **selected**, so it would discard an unselected anchor or focus that is
still on screen, which Requirement 7.8 now allows and Q16 keeps. `retain` stays as it
is (Requirement 1.3 allows only additive changes besides 7.8), with its existing test;
the template code never calls it. `prune` is idempotent, and `prune(s, order) == s`
whenever `s` already satisfies Requirement 7.9 for `order`, so the View_Host emits a
`TemplateOutput::Selection` only when `prune` changed something (Requirement 10.9).

The geometry of a move — which id is "up" in a grid, how far a Page key jumps, the
parent of a tree row — is resolved by `view-host` into the target id before `apply`
is called, so `view-model` holds no viewport or tree knowledge (Q9). `Range`,
`AddRange` and `KeyRange` compute the inclusive slice of `order` between the anchor's
index and the id's index (`KeyRange` from the previous focus when it takes the focus
as the anchor). The pointer modes read only the anchor; the keyboard modes read the
previous focus first (decisions R13, R17, T20):

- `Range` with no anchor in `order` degrades to `Replace` (Requirement 7.4), and
  `AddRange` with no anchor in `order` adds only the clicked id to the selection, keeps
  every other selected id and makes the clicked id the anchor and the focus
  (Requirement 7.12, decision R18).
- `KeyRange` has three cases, by the previous focus (Requirement 8.7): the previous
  focus and the anchor both in `order` select anchor..=id and keep the anchor; the
  previous focus in `order` with the anchor absent or not in `order` makes the previous
  focus the anchor and selects focus..=id; no previous focus in `order`, whatever the
  anchor, selects only the id and anchors it, as Requirement 8.11 does.
- `FocusOnly` moves only the focus when a focus is in `order` (Requirement 8.8), and
  with no focus in `order` selects only the id and anchors it (Requirement 8.11, R17).

With no focus in `order`, `geometry::move_target` returns the 8.11 target (the last
Entry_Row for End, the first for every other key), so every movement key, plain, Ctrl,
Shift or Ctrl+Shift, focuses that target, selects only it and makes it the anchor,
whatever the previous selected ids and anchor (R17). `KeyRange` and `Range` give the
same Selection whenever the previous focus and the anchor are both in `order`. The
"selection::apply" pseudocode below gives every branch. The **Reference_Model** of
Requirement 7.10 is a second, deliberately naïve implementation in the test module
(rebuilding the id set from scratch each click) that the property test checks `apply`
against for pointer gestures only; the keyboard modes are checked by the example tests
of Requirement 8.17 (decision R13).

### Component: `view_host::template::store` — Store_Entry and Entry_Store (Requirement 2)

```rust
/// One entry as a template sees it. No VfsPath, native path or handle (2.5).
pub struct StoreEntry {
    pub id: SessionId,
    pub name: String,
    pub kind: EntryKind,            // engine_core::dto::EntryKind: File | Directory | Symlink | Other
    pub ext: String,               // lowercased last extension, "" when none
    pub size: Option<u64>,
    pub modified: Option<i64>,     // Unix epoch ms
    pub created: Option<i64>,
    pub fields: FieldSet,          // view_model::value::FieldSet
}

/// The plain data the Application fills and the template reads (2.2–2.4, 2.8).
#[derive(Default)]
pub struct EntryStore {
    entries: Vec<StoreEntry>,                      // location entries, listing order
    children: HashMap<SessionId, Vec<StoreEntry>>, // visible children of expanded folders
    cut: HashSet<SessionId>,                       // ids marked cut
    index: HashMap<SessionId, Slot>,               // id → where the entry lives (2.8)
    revision: u64,                                 // bumped by every setter
}

/// Where an indexed entry lives.
enum Slot { Location(usize), Child { folder: SessionId, at: usize } }

impl EntryStore {
    pub fn entries(&self) -> &[StoreEntry];
    pub fn children(&self, folder: &SessionId) -> Option<&[StoreEntry]>;
    /// The entry with this id, whether a location entry or a child of an expanded
    /// folder; `None` for an id the store does not hold (Requirement 2.8). O(1).
    pub fn get(&self, id: &SessionId) -> Option<&StoreEntry>;
    pub fn contains(&self, id: &SessionId) -> bool;   // get(id).is_some()
    pub fn is_cut(&self, id: &SessionId) -> bool;
    pub fn revision(&self) -> u64;                    // lets TemplateState skip a rebuild
    pub fn set_entries(&mut self, entries: Vec<StoreEntry>);
    pub fn set_children(&mut self, folder: SessionId, children: Vec<StoreEntry>);
    pub fn drop_children(&mut self, folder: &SessionId);
    pub fn set_cut(&mut self, cut: HashSet<SessionId>);
}
```

The index covers the location entries and every stored children list. `set_entries`
rebuilds it from scratch (location entries first, then each children list in
Session_Id order of its folder, so the result does not depend on `HashMap` order);
`set_children` and `drop_children` update only the ids of the affected folder, and
re-resolve by the rule below any of those ids that another list also holds. An id held
twice (a faulty store) resolves to its location entry when it is one, and otherwise to
the children list of the smallest folder Session_Id holding it (decision T15). The
first-occurrence rule of every Template_Kind (Requirement 2.9, decision R22) decides
which Row shows the id;
the index decides which data that Row draws. Every lookup by id in the View_Host
(drawing a Row, type-ahead, the kind and cell text) goes through `get`.

`EntryStore.entries` holds the location's entries after the hidden and name-filter
rules, in listing order, exactly as `data.entries` holds them for the plugin
(Requirement 2.2, R1): the Application filters before the entries reach the store, so
template and plugin see the same entries. `kind` reuses `engine_core::EntryKind`
because the Application builds a `StoreEntry` straight from an engine `Entry`; the
file/dir/link/other labels of plugin.md §7.1 map to `File`/`Directory`/`Symlink`/`Other`.
A `FixtureStore` is just an `EntryStore` built in a test or the Example with plain
values, so every template renders with no Plugin_Host, no Lua and no filesystem
(Requirement 2.6).

### Component: `view_host::template::kind` — field cells and the kind label (Requirements 3, Q4)

```rust
/// The `kind` field's text (decision Q4), borrowed from the entry, never allocated.
#[derive(Clone, Copy)]
pub enum KindLabel<'a> {
    Folder,                    // "Folder"
    ExtFile(&'a str),          // "<EXT> file", the extension uppercased per character
    File,                      // "File"
    Link,                      // "Link"
    Other,                     // "Other" (also every future engine EntryKind variant)
}

impl<'a> KindLabel<'a> {
    pub fn of(entry: &'a StoreEntry) -> Self;
    /// The fixed text of every variant but `ExtFile`: `Some("Folder")`, `Some("File")`,
    /// `Some("Link")`, `Some("Other")`; `None` for `ExtFile`.
    pub fn as_static(self) -> Option<&'static str>;
    /// The label's characters, produced lazily: a `&'static str`'s chars for the fixed
    /// variants; for `ExtFile`, the extension's characters through `char::to_uppercase`
    /// (a `FlatMap` over `ToUppercase`), then " file". A concrete iterator on the
    /// stack (`KindChars<'a>`), no heap allocation.
    pub fn chars(self) -> KindChars<'a>;
}
impl std::fmt::Display for KindLabel<'_> { /* writes chars() */ }

/// The display text of a field reference for one entry; `None` means an empty cell.
pub fn cell_text(entry: &StoreEntry, field: &FieldRef, zone: &dyn ZoneOffsets) -> CellContent;

pub enum CellContent {
    Empty,                 // a missing value: no Render_Note (3.7)
    Text(String),          // name, kind, ext, formatted size/date/number/text/time
    Check,                 // a true bool (3.6)
    Badges(Vec<String>),   // a list value, one badge per item in order (3.6)
}
```

`cell_text` routes by `FieldRef`: `name` → the display name; `size` →
`format::size`, empty without a size; `modified`/`created` → `format::date` with the
Zone, empty without the time; `kind` → `KindLabel::of(entry)`; `ext` → the stored extension,
empty when empty; `fields.<name>` → the `FieldValue` formatted by type (text as
itself; a number as an integer when integral and below 2^53, else Rust's shortest
round-trip decimal; a bool as `Check` when true and `Empty` when false; a time as
`format::date`; a list as `Badges`). Every size, date and count goes through
`view_model::format`, so a template and `fmt.*` print the same value the same way
(Requirement 3.8). `KindLabel::of` gives `Folder` for a directory, `<EXT> file` with the
extension uppercased for a file with an extension, `File` for a file without one,
`Link` for a link and `Other` otherwise (Q4): no MIME table, identical on Linux and
Windows, and a useful sort order. `engine_core::dto::EntryKind` is `#[non_exhaustive]`,
so the match has a wildcard arm that maps any future variant to `Other`.

Only a visible cell turns the label into a `String` (`to_string()` inside
`CellContent::Text`), which is per-frame work bounded by the Visible_Range. The
comparator never does: it compares two labels with
`natural::cmp_chars(a.chars(), b.chars())`, so sorting by `kind` follows the label's
Natural_Order exactly as Requirement 6.5 says and allocates nothing (decision T12).
A plain `&'static str` cannot hold `<EXT> file`, whose text depends on the entry, and an
`EntryKind` rank would sort `PDF file` and `ZIP file` together instead of by label as
6.5 requires; the borrowed `KindLabel` gives the exact label order with no allocation.

### Component: `view_host::template::icons` — Icon_Table and Link_Overlay (Requirement 4)

```rust
/// What to draw for an entry's icon (4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryIcon {
    pub base: IconName,
    /// Draw the `link` icon at reduced size over the base icon's corner (Q12).
    pub link_overlay: bool,
}

/// The icon for an entry, given whether it is an expanded tree folder (4.1, 4.6).
/// Reads only the entry's own kind and extension; resolves no link target.
pub fn icon_for(kind: EntryKind, ext: &str, expanded: bool) -> EntryIcon;

/// The extension → IconName table (4.2), looked up without allocating (4.3).
pub fn icon_for_extension(ext: &str) -> Option<IconName>;
```

`icon_for` returns, with `link_overlay: false` unless stated: `FolderOpen` for an
expanded tree folder, `Folder` for any other directory, `File` for an `Other` (and any
future `EntryKind` variant), and for a file the Icon_Table's icon for the lowercased
extension or `File` when the table has no row (4.1). For a link it looks up the
link's **own** lowercased extension: a row gives that row's icon with
`link_overlay: true`; no row gives the plain `Link` icon with `link_overlay: false`
(Requirement 4.6, decision Q12). The engine reports links unfollowed
(`EntryKind::Symlink`, "reported without being followed"), so the target's kind is
never known and `icon_for` never asks for it; a link to a folder named `photos` gets
the plain `Link` icon instead of a misleading file icon. The `expanded` flag only
matters for a directory: a link is never a tree folder, because the tree only expands
`dir` entries (Requirement 14.2). The extension is lowercased already in `StoreEntry`
(the Application stores it lowercased), and the lookup is a `match` on the `&str`, so
no heap allocation happens (Requirement 4.3). The table
maps only to `Image`, `Video`, `Audio`, `Archive`, `Code`, `Document`, `Spreadsheet`,
`Presentation`, `Pdf`, `Note`, `Text`, each reached by at least one extension (4.2):

| Icon | Extensions (lowercased, no dot) |
|---|---|
| `Image` | png, jpg, jpeg, gif, bmp, webp, svg, tiff, ico, heic |
| `Video` | mp4, mkv, mov, avi, webm, wmv, flv, m4v |
| `Audio` | mp3, wav, flac, ogg, m4a, aac, opus |
| `Archive` | zip, tar, gz, bz2, xz, 7z, rar, zst |
| `Code` | rs, lua, c, h, cpp, py, js, ts, go, java, rb, sh, toml, json, yaml, yml |
| `Document` | doc, docx, odt, rtf |
| `Spreadsheet` | xls, xlsx, ods, csv, tsv |
| `Presentation` | ppt, pptx, odp |
| `Pdf` | pdf |
| `Note` | md, markdown |
| `Text` | txt, log, text |

The template draws every entry's icon through `icon_for`, in the table's and tree's
name cell and on every grid tile (4.4). When `link_overlay` is set it draws the base
icon and then the `link` icon at half the base size anchored at the base icon's
bottom-left corner, both through the cached `Assets::icon_handle`, and a cut entry
dims both (Requirement 17.1). The View_Host tests check every Icon_Table row, every
Entry_Kind case of 4.1, and both link cases of 4.6 (a `link` named `a.pdf` → `Pdf` with
the overlay; a `link` named `a` or `a.xyz` → `Link` without it) (4.5).

### Component: `view_host::template::sort` — the entry comparator (Requirements 5, 6)

```rust
pub struct SortKey<'a> { spec: &'a SortSpec, folders_first: bool }

/// Sorts entry ids into ascending Display_Order within one level (6.1–6.5).
pub fn sort(entries: &[StoreEntry], key: SortKey<'_>) -> Vec<SessionId>;

/// The total order on two entries for one SortSpec and folders_first (5.4).
pub fn compare(a: &StoreEntry, b: &StoreEntry, key: SortKey<'_>) -> std::cmp::Ordering;
```

`compare` works in two steps.

1. **Partition.** Each entry gets a partition rank, compared ascending in **both**
   directions: with `folders_first`, rank 0 is a `dir` with a value for the sort field,
   1 a `dir` without one, 2 any other entry with a value, 3 any other entry without
   one; without `folders_first`, rank 0 is an entry with a value and 1 one without
   (Requirement 6.1, 6.3, 6.4, R3, R4). Different ranks decide the order and are never
   reversed.
2. **Within a partition**, the ascending order is: the field value ascending (skipped
   when both lack a value), then `natural::cmp` on the display names, then the byte
   order of the display names, then the Session_Id order (Requirement 6.2, 5.3). For a
   descending sort this **whole** within-partition ordering is reversed, tie-breaks
   included (`ord.reverse()`), so a descending result is exactly the ascending result
   with each partition reversed in place (Requirement 6.3, 6.11, decision R9).

Values compare as Requirement 6.5 says: sizes and times numerically, `kind` by its
label in Natural_Order (`natural::cmp_chars` over `KindLabel::chars`, no allocation),
`ext` and scraped texts in Natural_Order, scraped numbers numerically (by
`f64::total_cmp`, so a NaN a scraper produced still has a place), `false` before
`true`, lists item by item in Natural_Order with a prefix first, and across
`FieldValue` types the order text < number < bool < time < list. Because the final
tie-break is the Session_Id and reversing a total order gives a total order, `compare`
is antisymmetric, transitive and reports equality only for equal ids in both
directions, so `sort` gives the same order for every permutation of its input
(Requirement 5.4, 5.5) and never depends on OS enumeration order. `sort` accepts a
sort field that no column shows (6.10). `sort` uses `sort_unstable_by`: `compare`
returns `Equal` only when two entries share a Session_Id and every tie-break key, i.e.
when they are indistinguishable, so the unstable order among them cannot change the id
sequence `sort` produces. A faulty store that holds the same Session_Id twice is the
only way two entries can compare `Equal`, and `display::build` then keeps the first of
those ids in the sorted order (Requirement 2.9, decision T24), so the deduplicated
Display_Order is deterministic whatever the input order. `compare` allocates nothing.

### Component: `view_host::template::display` — Display_Order (Requirements 6, 13, 14, 16)

```rust
pub enum Row {
    Entry { id: SessionId, depth: u8, chevron: Chevron },
    Group { title: String, count: u64 },
}
pub enum Chevron { None, Collapsed, Expanded }   // tree only

pub struct DisplayOrder {
    pub rows: Vec<Row>,                 // table/tree rows or grid group headers + entry ids
    pub entry_ids: Vec<SessionId>,      // Entry_Rows only, in order (for the Selection_Model)
    pub columns: Vec<ColumnSpec>,       // normalised columns, table/tree only (13.2–13.4, 13.12)
    pub notes: Vec<RenderNote>,         // duplicate-id and column-normalisation notes
}

/// Builds the Display_Order from the store and the Template_State's cached config
/// (`state.config`, `state.sort`, `state.expanded`), so a rebuild needs no borrow of
/// the Definition (Requirement 12.10, decision T22).
pub fn build(store: &EntryStore, state: &TemplateState) -> DisplayOrder;
```

`columns` is the column list after the rules of Requirement 13.2–13.4 (see "Column
rules" below). The header labels, the sort marks, the column widths, the cell
alignment and the cells of every Row are drawn from `display.columns`, never from
`TemplateConfig::columns`, so the header and the Rows always show the same columns in
the same order (Requirement 13.12). It is empty for a grid.

`build` sorts the location's entries (`sort`), resolves groups (`group::resolve`) when
the config has them, and for a tree walks the Expanded_Set to splice each expanded
folder's sorted children directly after it at the next Depth (Requirements 14.3, 16.2,
16.10). A tree applies groups to Depth 1 only, with each folder's children following it
inside its group (16.10). Every Template_Kind carries one `HashSet` of Session_Ids
already emitted, seeded empty and consulted for every candidate Row — the table's and
the grid's location entries, the grid's group members, and the tree's walk across
levels — so a Session_Id that the Entry_Store holds more than once shows only its first
occurrence in the Display_Order, in every kind, and a faulty store can neither loop nor
duplicate an Entry_Row (Requirement 2.9, 14.13, decision R22, T24). The `seen` set is
applied to the **sorted** id list (`sort` already returns ids in Display_Order), so the
occurrence that survives is the first in sorted order, deterministically (see the
comparator note below). For the table and the grid alike the dedup of the sorted
location ids runs before `group::resolve`, so each id reaches at most one group; every
Template_Kind uses the one `seen` set of the build (2.9, R22, T24). Depth is 1-based; the tree walk stops descending at
Max_Depth = 16, and a directory at Depth 16 gets `Chevron::None` and does not expand
(Requirements 14.2, 14.4, R6). `entry_ids` is the flat list of Entry_Row ids the
Selection_Model and type-ahead use. `build` runs only when an input changes, never per
frame (Requirement 19.1); `TemplateState` caches its result (below).

### Component: `view_host::template::band` — Band layout, Visible_Range and hit test (Requirement 11)

A template is a sequence of fixed-height Bands (decision Q15). A table or tree has one
Band per Row (Entry_Row or Group_Header), every one at the Row_Height. A grid has one
Band per Group_Header at the Row_Height and one Band per Tile_Row at the Tile_Height.
Every placement question (which Bands to build, how tall the spacers are, what a press
hits, how far to scroll to show the focus) goes through one `BandLayout`, so tables,
trees, ungrouped grids and grouped grids follow the same rules (Requirement 11.4).
(`virtual` is a reserved word in Rust, so the module is `band`.)

```rust
/// One unit the template virtualises and hit-tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Band {
    /// A table or tree Row: `DisplayOrder::rows[row]`, an Entry_Row or a Group_Header.
    Row { row: usize },
    /// A grid Group_Header: `DisplayOrder::rows[row]`.
    Header { row: usize },
    /// A grid Tile_Row: tiles for `entry_ids[first..first + len]`, `len >= 1`.
    Tiles { first: usize, len: usize },
}

/// The Band sequence with prefix offsets, in whole logical pixels.
pub struct BandLayout {
    bands: Vec<Band>,
    tops: Vec<u32>,        // tops[i] = sum of Band_Heights before Band i; tops[len] = content height
    entry_band: Vec<u32>,  // entry_ids index → index of the Band that shows it
    min_height: u32,       // the smallest Band_Height, for the 11.7 bound
}

impl BandLayout {
    /// A table or tree layout: one Band per Row at `row_height` (11.1).
    pub fn rows(order: &DisplayOrder, row_height: u32) -> Self;
    /// A grid layout: Group_Header Bands at `row_height`; each group's entries chunked
    /// into Tile_Rows of `columns` tiles at `tile_height`, a group starting on a new
    /// Tile_Row (11.1, 15.8).
    pub fn grid(order: &DisplayOrder, columns: usize, row_height: u32, tile_height: u32) -> Self;

    pub fn len(&self) -> usize;
    pub fn band(&self, index: usize) -> Option<Band>;
    pub fn top(&self, index: usize) -> Option<u32>;
    pub fn height(&self, index: usize) -> Option<u32>;
    pub fn content_height(&self) -> u32;
    /// The Band showing the Entry_Row at `entry_index` of `entry_ids`.
    pub fn band_of_entry(&self, entry_index: usize) -> Option<usize>;
    /// The Band whose half-open span `[top, top + height)` holds content offset `y`;
    /// `None` for a negative, non-finite or ≥ content-height `y` (11.9, 11.10).
    pub fn band_at(&self, y: f32) -> Option<usize>;
    /// The spacer heights above and below a built range (11.3).
    pub fn spacers(&self, range: std::ops::Range<usize>) -> (u32, u32);
}

/// The Bands to build for a scroll offset and viewport height (11.2, 11.5–11.7).
/// Total: clamps offsets beyond the content, negative and non-finite offsets, and
/// treats a negative or non-finite viewport as 0.
pub fn visible_range(offset: f32, viewport: f32, layout: &BandLayout) -> std::ops::Range<usize>;

/// What a press at a content-space point hits (11.9).
pub fn hit(layout: &BandLayout, order: &DisplayOrder, x: f32, y: f32, tile_width: u32) -> RowHit;

/// The new offset that shows Band `index` completely by the smallest move, or `None`
/// when it is already fully visible (8.14).
pub fn scroll_into_view(layout: &BandLayout, index: usize, offset: f32, viewport: f32) -> Option<f32>;

/// Tile width and Tile_Height in logical pixels for a tile size and density (R10).
pub const fn tile_px(size: TileSize, density: Density) -> (u32, u32);

pub const OVERSCAN: usize = 10;
```

Band_Heights are whole logical pixels (`row_height_px` is a `u16`; tile dimensions are
the integers below) and every height is at least 1, so the prefix sums in `u32` are
exact; 10,000 Bands at the largest height need about 2 million pixels, far below
`u32::MAX`. Offsets from Iced arrive as `f32` and are compared against the prefix sums
as `f64`, so no rounding moves a boundary.

**Cost.** `BandLayout::rows` and `BandLayout::grid` are O(n) and run only when the
Display_Order changes and, for a grid, when the number of tiles per Tile_Row changes
(Requirement 11.8, 19.1); they never run while drawing a frame. `band_at` is one
`tops.partition_point` (binary search), `visible_range` two, `spacers` two array reads
and `band_of_entry` one, so every per-frame and per-press query is O(log n) or O(1).
For 10,000 Bands that is at most 14 comparisons per query, which keeps the per-frame
work tied to the Visible_Range as Requirement 19.4 and view.md §8.1 require. A
uniform-height fast path (division) is not added: the binary search is already well
under a microsecond and one code path keeps mixed and uniform layouts identical.

**`visible_range`.** With `n` Bands and content height `H`: `v` is the viewport,
non-finite or negative treated as 0; `o` is the offset, non-finite treated as 0, then
clamped to `[0, max(H − v, 0)]`. `start` is the number of Bands whose bottom
(`tops[i + 1]`) is ≤ `o`; `end` is the number of Bands whose top is < `o + v`. Bands
`start..end` are exactly those that intersect `[o, o + v)`. The result is
`start.saturating_sub(OVERSCAN)..min(end + OVERSCAN, n)`. It is one contiguous range;
the Bands before, in and after it add up to `n`; the spacers are `tops[start']` and
`H − tops[end']`, so spacers plus built heights equal `H` (Requirement 11.3, 11.5);
and it holds at most `ceil(v / min_height) + 1 + 2 × OVERSCAN` Bands (Requirement
11.7).

**Hit test.** The press reaches `BandBody`, the widget inside the scrollable (see
TemplateView below), already translated into content space by the Iced scrollable
(`iced_widget` 0.14.2 `scrollable.rs`, the content `update` receives
`cursor_position + translation`). The content offset is therefore
`cursor.y − body_bounds.y`, where `body_bounds` is the top of the scrolled content
(the top spacer included). The table's sticky column-header row is outside the
scrollable, so its height never enters the Band math and cannot shift a hit by one
Row. `hit` maps `band_at(y)`:

| Band at `y` | Result |
|---|---|
| `Row` showing an Entry_Row | `RowHit::Entry(id)` |
| `Row` showing a Group_Header, or `Header` | `RowHit::GroupHeader` (7.11) |
| `Tiles { first, len }`, `col = floor(x / tile_width) < len` | `RowHit::Entry(entry_ids[first + col])` |
| `Tiles` with `col ≥ len` (beside the last tile), or `x < 0` | `RowHit::Void` (7.6) |
| `None` (below the last Band) | `RowHit::Void` (7.6) |

A press on the scrollbar is not passed to the content as a press over it: `iced_widget`
0.14.2 `Scrollable::update` either captures the press to grab the scroller, or passes
the content `cursor.levitate()`, and a levitating cursor has no `position()`. `BandBody`
reads the cursor only through `position_over` / `position_in` (never `land()`), so a
scrollbar press yields no `Press` and leaves the Selection unchanged. `TemplateView`,
which sits outside the scrollable, still publishes `PointerDown` for it, which reports
`RegionPressed(ViewArea)` and clears the Type_Ahead_Buffer (Requirement 7.11, 9.7,
10.3, decision R15).

**Tile dimensions** (decision R10, logical pixels, width × Tile_Height). The density
values are the two `view_model::tokens::Density` variants; the Row_Height column is
`row_height_px`, which also sizes every Group_Header Band (Q15).

| Tile size | `Compact` (Row_Height 24) | `Comfortable` (Row_Height 32) |
|---|---|---|
| `sm` | 112 × 88 | 120 × 104 |
| `md` | 152 × 120 | 160 × 140 |
| `lg` | 208 × 168 | 220 × 192 |

Each step keeps the icon, a title line, a subtitle line and a badge line inside the
tile; the comfortable values add the padding the denser rows remove (decision T5).

### Component: `view_host::template::typeahead` — type-ahead (Requirement 9)

```rust
pub struct TypeAhead { buffer: String, last: Option<Instant> }

impl TypeAhead {
    /// Appends `c` when the last key was < 1 s ago, else restarts with `c` (9.1, 9.2).
    pub fn push(&mut self, c: char, now: Instant) -> &str;
    pub fn clear(&mut self);                                  // the events of 9.7
    pub fn is_active(&self, now: Instant) -> bool;            // non-empty and < 1 s old (9.6)
}

/// The first Entry_Row of the current Display_Order whose name starts with `buffer`
/// under per-character lowercasing, beginning after `focus` for a one-character
/// buffer and at `focus` for a longer one, wrapping once (9.3). Names are resolved
/// through `store.get`, so a shown child of an expanded tree folder is found.
pub fn search(store: &EntryStore, order: &[SessionId], focus: Option<&SessionId>, buffer: &str)
    -> Option<SessionId>;
```

`order` is `DisplayOrder::entry_ids`, the Entry_Rows the template shows, in order,
including tree children at every Depth and excluding Group_Headers. Each id is
resolved with `EntryStore::get` (Requirement 2.8), so the search covers exactly what
is on screen, children included (Requirement 9.3); an id the store no longer holds is
skipped. When `focus` is absent from `order`, the search starts at the first
Entry_Row. The search is O(n) over the Display_Order and runs once per typed
character, never per frame.

The 1-second reset is decided by comparing `Instant`s (Requirement 9.8); the template
subscribes to no timer for type-ahead. A match moves the focus and selects only that
entry as decision Q2 records (Requirement 9.4); no match leaves the Selection unchanged
and keeps the buffer (9.5). Space counts as a type-ahead character only while the buffer
is active (9.6). The prefix test lowercases per character, the same folding as
`name_matches`.

`TemplateState::update` clears the buffer (Requirement 9.7) on: every
`TemplateMessage::PointerDown` (the widget publishes one for every press inside the
template: an Entry_Row, a Group_Header, empty space, a column header, a tree chevron
or the scrollbar, R15); every movement key of Requirement 8.2–8.6 (↑ ↓ in a table or tree,
← → ↑ ↓ in a grid, Home, End, PgUp, PgDn), with or without Shift or Ctrl; and ← or →
in a tree. ← and → in a table do nothing (Requirement 8.16) and therefore leave the
buffer alone; Enter and Ctrl+Space leave it alone too.

### Component: `view_host::template::geometry` — hit and move math (Requirements 7, 8, 11)

```rust
/// The page count of 8.6: Rows (table/tree, at the Row_Height) or Tile_Rows (grid, at
/// the Tile_Height) that fit completely in the viewport, at least one.
pub fn page_count(viewport: f32, band_height: u32) -> usize;

/// Tiles per Tile_Row for a tile width and viewport width, at least one (15.6).
pub fn grid_columns(width: f32, tile_width: u32) -> usize;

/// The target Entry_Row (an index into `DisplayOrder::entry_ids`) of a keyboard move
/// (8.2–8.6, 8.11–8.13). `focus` is the focused entry's index, `None` when the focus
/// is absent from the Display_Order.
pub fn move_target(layout: &BandLayout, kind: TemplateKind, entry_count: usize,
                   focus: Option<usize>, mv: Move, page: usize) -> Option<usize>;

/// The parent folder's entry index of a tree Row at Depth ≥ 2 (14.8).
pub fn parent_of(order: &DisplayOrder, entry_index: usize) -> Option<usize>;

pub enum Move { Up, Down, Left, Right, Home, End, PageUp, PageDown }
```

`move_target` works on entry indices, so Group_Headers are never a target
(Requirement 8.13). With no focus it returns the last Entry_Row for `End` and the first
for every other move, whatever the modifiers (8.11, R17); with no Entry_Row it returns
`None`. Otherwise:

| Move | Table, tree | Grid |
|---|---|---|
| `Up` / `Down` | previous / next entry, clamped (8.2, 8.12) | the Tile_Row before / after the focus's Tile_Row, same column (or that Tile_Row's last tile when it is shorter); clamped to the first / last Tile_Row, so a move past it lands on that Tile_Row in the kept column and a focus already on it stays put (8.4, 8.18, R19) |
| `Left` / `Right` | not called: nothing in a table (8.16); expand, collapse or parent in a tree (14.5–14.8) | previous / next entry in Display_Order, clamped (8.3, 8.12) |
| `Home` / `End` | first / last entry (8.5) | first / last entry (8.5) |
| `PageUp` / `PageDown` | back / forward by `page` entries, clamped (8.6) | back / forward by `page` **Tile_Rows**, clamped to the first / last Tile_Row, keeping the column by the `Up`/`Down` rule; a focus already on that Tile_Row stays put (8.6, 8.18, R12, R19) |

The grid's Tile_Rows are the `Band::Tiles` entries of the `BandLayout`, in order,
skipping `Band::Header`, so a vertical move or a Page key crosses group boundaries as
the user sees them; the focus's column is its offset within its Tile_Row
(`entry_index − first`). When ↑, ↓, PgUp or PgDn would pass the first or last Tile_Row,
`move_target` clamps to that first or last Tile_Row, keeping the column by the
criterion 8.4 rule (landing on the row's last tile when it is shorter), and returns the
current index unchanged only when the focus is already on that edge Tile_Row
(Requirement 8.18, decision R19, T16); the caller then applies the selection result of
8.4, 8.6, 8.7 or 8.8 to that focus. These functions and `band::hit` are the only places
that know geometry; they turn an event into a target index, which the Selection_Model
then interprets.

### Component: `view_host::template::TemplateState` (Requirement 12)

```rust
pub enum TemplateKind { Table, Tree, Grid }

/// The config a renderer reads, borrowed from the active Template_Node. It borrows
/// from the Definition, so it lives only as long as a `view`/`create`/`keep` call and
/// is never stored; `TemplateState` keeps an owned `TemplateSpec` instead (decision T22).
pub struct TemplateConfig<'a> {
    pub kind: TemplateKind,
    pub columns: &'a [ColumnSpec],     // table/tree
    pub grid: Option<&'a GridSpec>,
    pub sort: Option<&'a SortSpec>,
    pub groups: Option<&'a [Group]>,
    pub folders_first: bool,
}

/// An owned copy of the active Template_Node's configuration, cached in the
/// `TemplateState` so a rebuild (`refresh`, `keep`, `set_metrics`, a `HeaderClicked`
/// re-sort) needs no borrow of the Definition (Requirement 12.10, decision T22). It is
/// rebuilt from the new `TemplateConfig` in `create` and in `keep`.
pub struct TemplateSpec {
    pub kind: TemplateKind,
    pub columns: Vec<ColumnSpec>,      // table/tree
    pub grid: Option<GridSpec>,
    pub sort: Option<SortSpec>,        // the node's declared sort, for the 6.9 rule
    pub groups: Option<Vec<Group>>,
    pub folders_first: bool,
}

impl TemplateSpec {
    /// Clone the borrowed config into an owned spec (called by `create` and `keep`).
    pub fn from_config(cfg: &TemplateConfig<'_>) -> Self;
    /// The grid's tile size, `None` for a table or tree.
    pub fn tile_size(&self) -> Option<TileSize>;
}

/// The frame-derived measurements a Band rebuild needs, captured from the frame
/// settings and the owned spec (decision T22). `density` is the row density the Frame
/// holds (`view_host::frame::state::DisplaySettings::density`, a
/// `view_model::tokens::Density`), surfaced to the renderer in `RenderCtx::density`;
/// `tile_size` is the grid node's `GridSpec::tile` (`view_model::template::TileSize`),
/// `None` for a table or tree. `row_height` and `tile_px` are derived once so the
/// Band layout never recomputes them per frame. The tile size always comes from the
/// current Definition's `GridSpec`: `create` and `keep` receive it with the node, and
/// `set_metrics` (a density change only) receives the cached one from
/// `TemplateState::tile_size()`. A tile-size change is a new `GridSpec` in a new
/// Definition and goes through `keep`, never `set_metrics` (12.2, 12.4, 12.9).
pub struct TemplateMetrics {
    pub density: Density,              // view_model::tokens::Density (frame settings)
    pub tile_size: Option<TileSize>,   // the current Definition's grid tile size; None for table/tree
    pub row_height: u32,               // view_model::tokens::row_height_px(density)
    pub tile_px: Option<(u32, u32)>,   // band::tile_px(tile_size, density); None for table/tree
}

impl TemplateMetrics {
    /// Row and tile dimensions for a density and an optional tile size. `row_height`
    /// is `row_height_px(density)`; `tile_px` is `band::tile_px(size, density)` when a
    /// tile size is given. The Application builds this from `frame.settings.density`
    /// and the node's tile size before calling `create` or `keep`, and from
    /// `frame.settings.density` and `TemplateState::tile_size()` before calling
    /// `set_metrics` on a density change.
    pub fn new(density: Density, tile_size: Option<TileSize>) -> Self;
}

/// The per-View_Instance template state (12.1). Defined here; held by the
/// Application in its own model, one per View_Instance (decision Q14).
pub struct TemplateState {
    config: TemplateSpec,              // owned copy of the current Template_Node's config (12.10, T22)
    metrics: TemplateMetrics,          // density, tile size, row height, tile pixels (12.9, T22)
    sort: SortSpec,
    plugin_sort: Option<SortSpec>,     // the previous Definition's sort, for 6.9
    offset: f32,                       // kept vertical scroll offset (12.1, 12.8)
    viewport: f32,                     // last reported viewport height, for 12.7 and 8.14
    width: f32,                        // last reported body width, for grid columns
    scroll_epoch: u64,                 // bumped by every scroll request (T14)
    expanded: BTreeSet<SessionId>,     // Expanded_Set (14.12)
    type_ahead: TypeAhead,
    display: DisplayOrder,             // cached, normalised columns included; rebuilt on change (19.1)
    bands: BandLayout,                 // cached; rebuilt with display or on a metrics/column change (11.8)
    built_from: u64,                   // EntryStore::revision the cache was built from
    emitted_notes: HashSet<NoteKey>,   // notes already filed for this Definition (18.5, 18.8, T23)
}

/// The identity of a Render_Note for the once-per-Definition rule: its kind and its
/// message (decision T23). A `RenderNote` carries no id, so the pair is its key.
type NoteKey = (RenderNoteKind, String);

impl TemplateState {
    /// Create: the state for a View_Instance's first Template_Node. Stores the owned
    /// `TemplateSpec` and `TemplateMetrics`, takes the sort from the node or `name`
    /// ascending (6.6), sets `plugin_sort` to the node's sort (`None` when the node has
    /// none), offset 0, empty Expanded_Set and empty `emitted_notes`, then builds the
    /// Display_Order and Band layout and sets `built_from = store.revision()`. Returns
    /// the Definition's Render_Notes and records their keys in `emitted_notes` (18.5,
    /// T22, T23).
    pub fn create(node: &TemplateConfig<'_>, store: &EntryStore, metrics: TemplateMetrics)
        -> (Self, Vec<RenderNote>);
    /// Keep: carry the state into a new Definition of the same View_Instance (12.2,
    /// 12.4, 6.9). Rebuilds the owned `TemplateSpec` from `node`, refreshes `metrics`
    /// (this is the path a tile-size change takes: a new `GridSpec` arrives in a new
    /// Definition), applies the 6.9 sort rule (the node's `sort`, or `name` ascending
    /// when it has none) and then sets `plugin_sort = node.sort.cloned()`, rebuilds
    /// the Display_Order and Band layout and sets
    /// `built_from = store.revision()`, resets `emitted_notes` for the new Definition,
    /// and replaces `self` with a fresh state when the Template_Kind changed.
    pub fn keep(&mut self, node: &TemplateConfig<'_>, store: &EntryStore, selection: &Selection,
        metrics: TemplateMetrics) -> Vec<TemplateOutput>;
    /// Discard: end the View_Instance's state (12.3). Consumes the state, so a
    /// discarded state cannot be used again.
    pub fn discard(self);

    /// Rebuild the Band layout after a density change, keeping the Display_Order, the
    /// Expanded_Set and the Sort_State, leaving the Selection unchanged and clamping
    /// the offset by 12.7 (Requirement 12.9, 11.8, decision R20). Density only: the
    /// `metrics` carry the cached tile size from `tile_size()`, and a tile-size change
    /// goes through `keep` with the new Definition instead (12.2, 12.4). Stores the new
    /// `metrics`, rebuilds the Band layout from the cached Display_Order at the new
    /// Band_Heights, and bumps the scroll epoch when the clamp moved the offset. `selection` is read only to keep the signature uniform
    /// with `refresh`/`keep`; it is returned unchanged, so the result is empty unless
    /// a future rule adds an output.
    pub fn set_metrics(&mut self, metrics: TemplateMetrics, selection: &Selection)
        -> Vec<TemplateOutput>;

    /// Rebuild after an Entry_Store change from the cached `config` (2.7, 12.6, 12.7,
    /// 10.9, 12.10). Takes no node: it reads `self.config`, so a store change needs no
    /// Definition and makes no plugin call (R20). Does nothing when
    /// `store.revision() == built_from`; after a rebuild it sets
    /// `built_from = store.revision()`.
    pub fn refresh(&mut self, store: &EntryStore, selection: &Selection) -> Vec<TemplateOutput>;
    pub fn update(
        &mut self,
        message: TemplateMessage,
        store: &EntryStore,
        selection: &Selection,
        captures_input: bool,
    ) -> Vec<TemplateOutput>;

    pub fn expanded(&self) -> &BTreeSet<SessionId>;   // for Refresh re-listing (14.12)
    pub fn display(&self) -> &DisplayOrder;          // rows, entry ids, normalised columns
    pub fn bands(&self) -> &BandLayout;
    pub fn scroll_request(&self) -> (u64, f32);      // (scroll_epoch, offset) for the widget (T14)
    /// The current Definition's grid tile size (`None` for a table or tree). It exists
    /// only so the Application can build the `TemplateMetrics` for the next density
    /// change (`set_metrics`); a tile-size change goes through `keep`.
    pub fn tile_size(&self) -> Option<TileSize>;
}
```

**Lifetime (decision Q14).** The Application holds an `Option<TemplateState>` per
View_Instance in its model, next to its `ViewArea`:

| Event | Application call | View_Host rule |
|---|---|---|
| The View_Instance's first Definition with a Template_Node | `state = Some(TemplateState::create(…))` | Sort from the node or `name` asc (6.6) |
| A later Definition in the same View_Instance, plugin reload included | `state.keep(…)` | Same Template_Kind: everything kept apart from the sort rule 6.9 (12.2); different Template_Kind: replaced by a fresh state (12.4) |
| A Definition with no Template_Node | none; the state stays held | The next Template_Node of the same kind continues it |
| A new location or view starts (the View_Instance ends) | `state.take().map(TemplateState::discard)` | The next View_Instance's first Template_Node calls `create` (12.3) |
| The Entry_Store changes | `state.refresh(…)` | Rebuild from the cached config, prune, clamp, emit only new notes (below) |
| The density changes | `state.set_metrics(TemplateMetrics::new(density, state.tile_size()), &selection)` | Rebuild the Band offsets and content height at the new Band_Heights, keep the Expanded_Set and Sort_State, leave the Selection unchanged, clamp the offset (12.9, 11.8, R20) |
| The tile size changes (a new `GridSpec` in a new Definition) | `state.keep(…)` with the new Definition's node and metrics | The same-kind `keep` of 12.2: Band offsets and content height rebuilt at the new Tile_Height; Expanded_Set kept subject to 12.6, Sort_State rule 6.9 applied, Selection pruned by 10.9, offset clamped; a pure tile-size change leaves all three unchanged (12.2, 12.4, 12.9, 11.8, R20) |

`view-host` therefore owns the rules and the Application owns the lifetime, as the
MOR-24 `ViewArea` session already works. `discard` does no work today beyond dropping
the state; it exists so the end of a View_Instance is one named call that MOR-25 wires
where it starts a new location or view, and so a later change (for example cancelling
outstanding list requests) has one place to go.

**`keep`** applies, in order: the Template_Kind check (12.4); rebuilding the owned
`TemplateSpec` from the new node and refreshing `metrics` (T22); the sort rule (the
node's `sort`, or `name` ascending when it has none, replaces the Sort_State when it
differs from `plugin_sort`, else the user's choice stays, Requirement 6.9, Q5), after
which `plugin_sort = node.sort.cloned()`, so the next `keep` compares against this
Definition's sort, or its absence, and a sort the plugin repeats unchanged never
re-applies over the user's choice; the column
normalisation of the new node (13.2–13.4); a rebuild of the Display_Order and the Band
layout, after which `built_from = store.revision()`; the Expanded_Set
clean-up of 12.6; the offset clamp of 12.7; `prune` of the Selection (10.9); and a new
scroll epoch, so the widget shows the kept offset again if Iced rebuilt its state
(12.8, T14). Because the new node is a new Definition, `keep` resets `emitted_notes` to
empty and records the new Definition's note keys as it files them. It returns one
`TemplateOutput::Note` per Render_Note of the Definition, plus `TemplateOutput::Selection`
when `prune` changed the Selection. A Template_Kind change replaces `self` with a fresh
state (its `emitted_notes` empty, its `config`/`metrics` from the new node). A tile-size
change reaches the View_Host only this way: the plugin returns a new Definition whose
`GridSpec` names another tile size, and the same-kind `keep` rebuilds the Band offsets
and content height at the new Tile_Height from the new `metrics`, keeps the Expanded_Set
subject to 12.6, applies the Sort_State rule of 6.9, prunes the Selection by 10.9 and
clamps the offset; a Definition that changes only the tile size leaves the Expanded_Set,
Sort_State and Selection unchanged (12.2, 12.4, 12.9, 11.8, R20).

**`refresh`** runs when the Entry_Store changed (`store.revision() != built_from`;
with an unchanged revision it returns no outputs and rebuilds nothing):
rebuild the Display_Order and the Band layout from the cached `self.config`, with no
node and no plugin call (2.7, 12.10, R20), then set `built_from = store.revision()`;
remove from the Expanded_Set every folder
that left the store together with every folder below it (12.6); clamp the offset to
`max(content_height − viewport, 0)` and bump the scroll epoch when the clamp moved it
(12.7); emit `TemplateOutput::Selection(prune(selection, entry_ids))` when the pruned
Selection differs from `selection` (10.8, 10.9, Q16); and, because the rebuilt
Display_Order carries the same `notes` on every store change, emit a
`TemplateOutput::Note` only for each note whose `NoteKey` is not already in
`emitted_notes`, adding it to the set, so a note is filed at most once per Definition
even across store changes, while a note a store change first reveals (a duplicate group
id whose entry has just become displayed) is filed the first time it appears
(Requirement 18.5, 18.8, decision R21, T23). The same `emitted_notes` gate covers the
`HeaderClicked` re-sort path of `update`, whose rebuilt Display_Order repeats the
column-normalisation notes.

**`set_metrics`** handles a density change only; a tile-size change is a new
`GridSpec` in a new Definition and goes through `keep` (above). It stores the new
`TemplateMetrics` (built from the new density and the cached `tile_size()`), rebuilds
only the Band layout, that is its Band offsets and content height (`BandLayout::rows`
or `BandLayout::grid`), from the already-cached Display_Order at the new
`row_height`/`tile_px`, clamps the offset by 12.7 and bumps the scroll epoch when the
clamp moved it, and leaves the Display_Order, the Expanded_Set, the Sort_State and the
Selection untouched (Requirement 12.9, 11.8, R20). It makes no plugin call. The
Display_Order's row sequence does not depend on the density, so no re-sort, no group
resolution and no prune are needed; only the Band_Heights change.

The Selection, anchor and focus stay with the Application, which keeps them per
View_Instance (12.5); `TemplateState` holds none of them and reads the Application's
Selection only as an argument.

### Component: `view_host::template` messages and outputs (Requirement 10)

```rust
/// What a press in the template's body hit (7.6, 7.11, 11.9).
pub enum RowHit {
    Entry(SessionId),   // an Entry_Row or a tile
    GroupHeader,        // a Group_Header: the Selection stays unchanged (7.11)
    Void,               // empty space: clears the Selection (7.6)
}

/// The scroll-offset report of Requirement 10.6, with the body's size.
pub struct ViewportReport {
    pub epoch: u64,     // the scroll epoch the widget was built with (T14)
    pub y: f32,         // absolute vertical offset
    pub width: f32,     // body width, for the grid's tiles per Tile_Row
    pub height: f32,    // viewport height, for 8.6, 8.14 and 12.7
}

pub enum TemplateMessage {
    PointerDown,                        // any press inside the template, scrollbar included (10.3, 9.7, R15)
    Press { row: RowHit, mods: Mods, double: bool },
    HeaderClicked(FieldRef),            // a table/tree column header button
    ChevronToggled(SessionId),          // a tree chevron button
    Key { chord: KeyChord, repeat: bool, now: Instant },
    Char { c: char, now: Instant },     // a printable key for type-ahead
    Viewport(ViewportReport),
}

pub enum TemplateOutput {
    Selection(Selection),               // apply this complete new Selection (10.1, 10.9)
    Action(Action),                     // route with Action::route (host.open) (10.4)
    Expand(SessionId),                  // ask the Application to list the folder (14.5, 14.11)
    Collapse(SessionId),                // tell it the folder collapsed (14.7)
    Frame(FrameMessage),                // RegionPressed(ViewArea) (10.3)
    Note(RenderNote),
}
```

**Contingency, not a current variant.** `TemplateOutput::ScrollTo(f32)` is added only
if Task 17.1's compile check shows that the in-widget `operate` scroll-restore path
cannot work (see "Scroll restore" below, decision T14). Otherwise the default path is
unchanged and the variant does not exist; the enum above is the complete list.

`update` turns a message into a gesture and a list of outputs.

- **Viewport reports first.** `update` handles `Viewport` **before** it looks at
  `captures_input`, so the kept offset follows the scrollable even while a dialog is
  open (Requirement 10.6). A report whose `epoch` equals the current scroll epoch sets
  the offset; a report from an older epoch is stale (built before a scroll request) and
  only updates the width and height. A width change that changes the number of tiles
  per Tile_Row rebuilds the grid's `BandLayout` (11.8). Only then, while
  `captures_input` is true, every other message is dropped with no output.
- **Every press** inside the template, wherever it lands, reaches `update` first as
  `PointerDown`, which yields
  `TemplateOutput::Frame(FrameMessage::RegionPressed(FocusRegion::ViewArea))` and clears
  the Type_Ahead_Buffer (Requirement 10.3, 9.7). The `Press`, `HeaderClicked` or
  `ChevronToggled` message that follows carries only the press's own effect, so a
  header click or a chevron toggle reports the region press exactly once too. A
  scrollbar press is followed by no message at all, so it reports the region press,
  clears the buffer and leaves the Selection unchanged (7.11, R15).
- **Ids, not indices.** `update` identifies entries by Session_Id, never by Row index,
  and ignores a message whose id is no longer in the Display_Order (Requirement 10.5).
- `Press { row: GroupHeader }` changes nothing (7.11); `Press { row: Void }` applies
  `Gesture::Clear` (7.6).
- A gesture that changes the Selection yields exactly one `TemplateOutput::Selection`
  holding the complete new Selection (10.1); a collapse yields the Selection after the
  14.9 rule and `prune` (10.9).
- `host.open` is emitted as an `Action` the Application routes the same way primitive
  actions are routed (10.4); the Selection_Model's `select_all` answers
  `HostRequest::SelectAll` (10.7).

### Component: `view_host::template::TemplateView` — the Iced widget (Requirements 2, 11, 13–18)

`render` builds the element the `TemplateSlot` returns, so the MOR-24 slot signature is
unchanged (Q8, Requirement 18.1, 18.6):

```rust
/// Draws the active Template_Node. The closure the Application passes to
/// `ViewArea::view` as the TemplateSlot calls this for the first Template_Node.
pub fn render<'a, M: Clone + 'a>(
    store: &'a EntryStore,
    state: &'a TemplateState,
    selection: &'a Selection,
    node: &'a TemplateConfig<'a>,
    ctx: &RenderCtx<'a>,                 // Assets, palette, density, font scale, focus region, captures_input
    map: &'a dyn Fn(TemplateMessage) -> M,
) -> Element<'a, M>;
```

The element is a `TemplateView` custom `Widget` (the `advanced` feature MOR-24 already
enabled) wrapping an inner element it builds, with a second custom widget, `BandBody`,
as the scrollable's content:

```text
TemplateView                         pointer-down, keyboard, scroll restore, size report
└─ column
   ├─ sticky header (table/tree)     row of column-header buttons → HeaderClicked
   └─ scrollable  id = TEMPLATE_SCROLL_ID, on_scroll → Viewport report
      └─ BandBody                    hit test, modifiers, double-click
         └─ column[top spacer, visible Bands…, bottom spacer]
```

```rust
/// The Template_Scroll_Id (Requirement 18.7, decision Q13, T13).
pub const TEMPLATE_SCROLL_ID: &str = "morph.template-body";
```

- **Table/tree.** The header is a row of column-header `button`s built from
  `state.display().columns` (each emits `HeaderClicked(field)`), which stays above the
  scroll (Requirement 13.7, 13.12); the sorted column shows a
  `chevron-up`/`chevron-down` (13.8). The body builds the Bands of
  `band::visible_range(state.offset, viewport, state.bands())` between two spacers whose
  heights are `BandLayout::spacers`, so the scrollable's content height equals the sum
  of all Band_Heights (Requirement 11.3). Each visible Entry_Row is drawn at the
  Row_Height from `store.get(id)` (icon via `icon_for`, cells via `cell_text` over
  `display.columns`, selection fill and focus outline per 13.11); tree rows add a Depth
  indent and a chevron `button` emitting `ChevronToggled` (14.1, 14.2). A Group_Header
  Row is drawn at the Row_Height with its title and `format::group_digits` count (16.9).
- **Grid.** The same scrollable and `BandBody` with no header. A `Band::Header` is
  drawn at the Row_Height, a `Band::Tiles` at the Tile_Height as one row of tiles of
  the fixed `band::tile_px(size, density)` width, each with the icon, title, optional
  subtitle and badges, selection fill and focus outline (11.1, 15.1–15.8).
- **`TemplateView::update`** does, for each event, in this order:
  1. **Scroll restore.** When its own tree state's `applied_epoch` differs from
     `state.scroll_request().0` (always true for freshly created widget state), it runs
     `iced::advanced::widget::operation::scrollable::scroll_to(Id::new(TEMPLATE_SCROLL_ID),
     AbsoluteOffset { x: None, y: Some(offset) })` through `operate` on its own child
     subtree and records the epoch (Requirement 12.8, decision T14; see "Scroll restore" below).
  2. **Pointer down.** A mouse button press or a touch press inside its bounds,
     the scrollbar included, publishes `PointerDown` before any child sees the event
     (10.3, 9.7, R15).
  3. **Delegate** the event to the inner element: header and chevron buttons, the
     scrollable and `BandBody` handle it.
  4. **Keys.** If no child captured a key event, it publishes `Key`/`Char` only while
     the focus region is `ViewArea`, `captures_input` is false, and the chord is not a
     frame shortcut (`keymap::lookup(chord).is_none()`), satisfying Requirement 8.1;
     auto-repeated movement keys pass, auto-repeated Enter and Ctrl+Space do not
     (8.15). The scrollable consumes no key (`iced_widget` 0.14.2 `scrollable.rs`
     handles only `ModifiersChanged` among keyboard events).
  5. **Size.** When the scrollable's bounds differ from the width and height it last
     reported (kept in its tree state), it publishes a `Viewport` report with the
     current epoch and the kept offset. Iced's `on_scroll` reports a viewport only
     while the content overflows (`notify_viewport` returns early otherwise), so a
     short grid still learns its width this way.
- **`BandBody::update`** receives the cursor already translated into content space by
  the scrollable. It tracks `ModifiersChanged` and keeps the latest `Mods`, tracks
  double-clicks with `mouse::Click` (as `mouse_area` does), and on a left press over
  its bounds publishes `Press { row: band::hit(…), mods, double }` and captures the
  event. Header and chevron buttons are ordinary child widgets that capture their own
  presses first, so `BandBody` reports only Row bodies, tiles, Group_Headers and empty
  space (7.6, 7.11). A scrollbar press reaches `BandBody` only with a levitating cursor
  or not at all, so it is never reported as an empty-space press (R15, see the `band`
  component).
- **`operate`** on both widgets delegates to the children, so the frame's focus
  operations and the scroll restore traverse them.

#### Scroll restore (Requirement 12.8)

What the Iced 0.14 source says (checked in the cargo registry, `iced_core` 0.14.0,
`iced_widget` 0.14.2, `iced_runtime` 0.14.0):

- Widget state lives in `iced_core::widget::Tree` and is matched **positionally** and
  by `Tag` (the state's `TypeId`): `Tree::diff` keeps the state when the tags match and
  rebuilds the subtree otherwise (`widget/tree.rs`, `Tree::diff`). A widget `Id` plays
  no part in diffing; it only addresses operations (`widget/id.rs`, an `Id` is a
  `Cow<str>` or a unique counter).
- `Scrollable::diff` keeps its `State` (offset, `last_notified`) whenever its tree node
  survives. A fresh `State` starts at offset 0 with `last_notified: None`, and on its
  first `RedrawRequested` it publishes a `Viewport` at offset 0 through `on_scroll`
  when the content overflows (`notify_viewport`).
- `keyed::Column::diff` uses `diff_children_custom_with_search`, which only splices
  children when the **count** changes; equal-length children are diffed in place. A
  "revision key" on the body would therefore **not** reset the scrollable's state, and
  would not be needed for row reuse either, because Rows are stateless. The former
  decision T8 is withdrawn.
- `iced::widget::operation::scroll_to(id, offset)` (`iced_runtime` 0.14.0
  `widget/operation.rs`) is a `Task` running
  `iced_core::widget::operation::scrollable::scroll_to`, which sets an absolute offset
  on every scrollable with that id; `State::scroll_to` stores `y.max(0.0)` and the
  translation clamps it to the content.

So the kept offset is lost whenever Iced rebuilds the template's subtree: a new
Definition that moves the Template_Node in the tree (a toolbar added above it), a change
of the Template_Node's identity, the View_Area showing another state (loading, empty)
and then the template again, or the Example switching templates. In each case the
fresh scrollable would also overwrite `TemplateState::offset` with its offset-0 report.

The design restores from inside the widget, not through an application `Task`:
`TemplateView` holds `applied_epoch: Option<u64>` in its own tree state, created as
`None`. Because `TemplateView` sits above the scrollable, a rebuild that recreates the
scrollable also recreates `TemplateView`'s state, so `applied_epoch` is `None` exactly
when the scrollable is fresh. On the first event the new widget sees, before delegating
it, `TemplateView` applies `scroll_to` to its own subtree, so the scrollable's first
report already carries the kept offset. The same path serves every deliberate scroll:
scroll-into-view (8.14), the 12.7 clamp and `keep` bump `scroll_epoch`, and the next
event applies it. Reports carry the epoch they were built with, and `update` ignores the
offset of a report from an older epoch, so a report queued before a request cannot undo
it. An application `Task` (as MOR-24's `restore_task` uses for plugin scrollables)
cannot be timed against Iced's tree rebuild from the application side, which is why
the widget does it (decision T14).

**Compile-check before building this path.** The registry versions give
`AbsoluteOffset<T = f32>` (so `AbsoluteOffset { x: None, y: Some(offset) }` is a valid
`AbsoluteOffset<Option<f32>>`) and
`iced_core::widget::operation::scrollable::scroll_to(Id, AbsoluteOffset<Option<f32>>)`,
which this design relies on. The one part still to be proven is running `operate` from
a custom widget's `update` on its own child subtree — reaching the inner scrollable's
`Operation` from inside the wrapping widget. Task 17.1 MUST compile-check that call
first, before the rest of the widget is built on it. If it cannot be made to compile,
the fallback needs no redesign of the epoch scheme: the widget reports the kept offset
as a new `TemplateOutput::ScrollTo(f32)` output, and the Application turns it into an
`iced::widget::operation::scroll_to(Id::new(TEMPLATE_SCROLL_ID), offset)` `Task`
returned from `update`. The epoch still gates stale reports; only the actor that issues
the scroll moves from the widget to the Application. The in-widget path stays the
default because it alone is ordered before the fresh scrollable's first report.

Two rules keep "fresh scrollable" and "fresh `TemplateView` state" together. First,
the element `TemplateView` wraps has one fixed shape per Template_Kind
(`column[header, scrollable]` for a table or tree, `column[scrollable]` for a grid), so
within a kind no Definition can rebuild the scrollable while keeping `TemplateView`'s
state; the varying parts (header buttons, built Bands) sit in sibling or child lists
whose length changes do not touch the scrollable's tree node. Second, the scroll epoch
never repeats within a View_Instance: `keep` always bumps it, and when it replaces the
state for a new Template_Kind (12.4) the fresh state starts at the old epoch plus one.
A `TemplateView` whose state survived a kind change therefore still sees a new epoch
and applies the new state's offset (0) to the rebuilt scrollable.

The first frame after a rebuild is right as well: Iced passes `RedrawRequested` through
`update` before it draws, so the restore runs before the first draw, and the Bands the
body builds were chosen at `view` time from `TemplateState::offset`, the kept value.

Every element is styled only through tokens and the resolved palette, with no colour
literal outside `view_host::theme` (Requirement 1.7): selected rows and tiles use the
`selection` fill and `on_selection` text, the focused row/tile a one-pixel `accent`
outline (13.11, 15.7), a cut entry's icon and text draw in `text_muted` in every kind,
on selected and unselected rows alike (Requirement 17.1, Q11), and the cut mark changes
neither the Display_Order nor the Selection (17.3). The `template/widget.rs` tests that
check this cut-entry drawing also hold the 17.2 contrast test: it reads `text_muted`
and `selection` from both bundled themes through the public
`view_model::palette::Palette::get` (the palettes `view-host` already parses in
`assets.rs`) and asserts `view_model::tokens::contrast_ratio` ≥ 4.5, so `view-model`
gains no code for it (decision R14).

### Component: templates inside a Definition (Requirement 18)

The MOR-24 analysis already walks each Definition once and records every node's depth,
scrollable context and pre-order index. MOR-23 extends that single walk to find the
Template_Nodes, their depth-first order and whether each lies inside a `scrollable`
(Requirement 18.6), so the `TemplateSlot` signature stays `Fn(&ViewNode) -> Element`
(Q8). The Application's slot closure recognises the first Template_Node in depth-first
order by its identity and draws it with `render`; every other Template_Node is drawn as
the MOR-24 placeholder box, and one Render_Note is filed, so a single template owns
focus, selection and type-ahead (Requirement 18.4, view.md D4). A Template_Node inside
a `scrollable` is drawn at the fixed size along that scrollable's axis named in the
substitution table below, with one Render_Note, because a virtualised template needs a
bounded viewport (Requirement 18.3). Each of the Render_Notes of Requirements 13.2,
13.3, 16.4, 18.3 and 18.4 is produced at most once per Definition (Requirement 18.5);
the per-Definition ones are computed in the analysis walk, the per-build ones
(duplicate group ids, inserted name column) in `display::build` for the Definition's
first build.

The template's own scrollable uses `TEMPLATE_SCROLL_ID = "morph.template-body"`
(Requirement 18.7, decision Q13). The View_Host maps every plugin `ElementId` to
`morph.view.<id>` (`view_area/analysis.rs` and `view_area/ui.rs`), and every such id
starts with `morph.view.`, which `morph.template-body` does not, so no plugin id (any
non-empty string of at most 64 bytes) can name or scroll it, and MOR-24's
`restore_task` cannot reach it. It also differs from every Frame widget id in
`view-host` today: `morph.filter`, `morph.path-editor`, `morph.no-focus`,
`morph.cancel-operation` (`frame/ui.rs`) and `morph.dialog-name`
(`frame/overlay_ui.rs`). A unit test asserts both facts against those constants
(Requirement 18.7, decision R16). The four `frame/ui.rs` constants `FILTER_ID`,
`PATH_EDITOR_ID`, `NO_FOCUS_ID` and `CANCEL_OPERATION_ID` are private today; MOR-23
widens them to `pub(crate)` with their values unchanged, as `DIALOG_NAME_ID` already
is, so the test compares against the ids the Frame actually uses and fails if one of
them changes to `morph.template-body` (decision T19). `pub(crate)` adds nothing to the
crate's public API.

Template substitution table (into view.md §7):

| Situation | Drawn | Render_Note |
|---|---|---|
| Template inside a vertical `scrollable` | Fixed height of 24 × Row_Height | "a template inside a vertical scrollable is drawn at a fixed height" |
| Template inside a horizontal `scrollable` | Fixed width of 640 px | "a template inside a horizontal scrollable is drawn at a fixed width" |
| A second or later Template_Node | The MOR-24 placeholder box | "only the first template is drawn; later templates show a placeholder" |

### Column rules (Requirement 13.1–13.4)

`display::build` normalises the columns once per Definition: it inserts a `name` column
with weight 3 at the front when a non-empty list has none (13.2); moves the first `name`
column to the front and drops the others when a `name` column is misplaced or repeated
(13.3); and uses `TableSpec::default_columns()` for an empty list (13.4). The first two
each file one Render_Note, at the Definition's first build only.

MOR-21's converter already does part of this for Lua Definitions:
`plugin-host/src/convert/elements.rs` `ensure_name_first` moves the first `name`
column to the front or inserts a weight-3 `name` column, with a conversion warning.
It does not drop a second `name` column, and Definitions built in Rust (the Example,
fixtures, tests, a future non-Lua view) never pass through it. The View_Host therefore
keeps the full rule set of 13.2–13.4 (decision T17). On a Lua Definition the converter
has usually fixed the order already, so the View_Host's move and insert are no-ops and
file no Render_Note; only a repeated `name` column still produces the 13.3 note. The
rules are idempotent, so applying them after the converter changes nothing it did. The result is stored
in `DisplayOrder::columns`, and the header, the sort marks, the widths, the alignment
and every Row's cells read that list, never the plugin's raw list (13.12). Column widths share the body width in proportion to their
`width` weight, and each cell aligns to the column's `align` (13.5). A header label is
the column's `label`, or `Name`, `Size`, `Modified`, `Created`, `Kind`, `Ext` for the
built-in fields and the field name for `fields.<name>` (13.6). Cell text is drawn on one
line, cut at the column width (13.10).

## Data Models

| Type | Module | Crosses to | Notes |
|---|---|---|---|
| `FieldValue`, `FieldType`, `FieldSet` | `view_model::value` | both hosts | Merged with MOR-21; unchanged by this story (Q1, 1.5) |
| `Gesture`, `SelectMode` | `view_model::selection` | View_Host → View_Model | Resolved to ids by View_Host |
| `ResolvedGroup` | `view_model::group` | internal to the build | |
| `StoreEntry`, `EntryStore` | `view_host::template::store` | Application → View_Host | No path, handle or `VfsPath` (2.5); id index for `get` (2.8) |
| `CellContent`, `KindLabel`, `KindChars` | `view_host::template::kind` | internal | `KindLabel` borrows and `KindChars` iterates on the stack; neither allocates (T12) |
| `EntryIcon` | `view_host::template::icons` | internal | Base icon plus Link_Overlay flag (Q12) |
| `Row`, `DisplayOrder`, `Chevron` | `view_host::template::display` | internal, cached in state | `DisplayOrder::columns` holds the normalised columns (13.12) |
| `Band`, `BandLayout` | `view_host::template::band` | internal, cached in state | Prefix offsets in whole pixels (T9) |
| `TemplateKind`, `TemplateConfig` | `view_host::template` | View_Host ↔ Application | `TemplateConfig<'a>` borrows the Definition; never stored (T22) |
| `TemplateSpec`, `TemplateMetrics` | `view_host::template` | internal, cached in state | Owned config + density/tile-size metrics a rebuild needs (12.9, 12.10, T22) |
| `TemplateState` | `view_host::template::state` | defined by View_Host, held by the Application | One per View_Instance; create / keep / set_metrics / refresh / discard; caches config, metrics and emitted-note keys (Q14, T22, T23) |
| `RowHit` | `view_host::template` | widget → state | `Entry`, `GroupHeader`, `Void` (7.6, 7.11) |
| `ViewportReport` | `view_host::template` | widget → state | Scroll offset, epoch and body size (10.6, T14) |
| `TemplateMessage` | `view_host::template` | widget → Application | Ids, never row indices (10.5) |
| `TemplateOutput` | `view_host::template` | View_Host → Application | The host owns the selection (10.2) |
| `Move` | `view_host::template::geometry` | internal | |
| `TEMPLATE_SCROLL_ID` | `view_host::template` | internal | `"morph.template-body"`, outside `morph.view.` and distinct from every Frame id (Q13, T13) |

The Selection stays a `view_model::selection::Selection`, held by the Application, read
by the template and never copied between renders (Requirement 10.2).

### Requirement traceability

| Requirement | Components | Properties and tests |
|---|---|---|
| 1 Scope and boundaries | Module layout; `view_model::value` unchanged (1.5); no manifest change | Review; `dependency_direction.rs` unchanged; gates |
| 2 Data binding | `store` (`EntryStore::get`, index, T15), `render`, `TemplateState::refresh`, `display::build` dedup across kinds (2.9, R22, T24) | Properties 13 (2.9), 14 (2.8); Simulator render from a Fixture_Store (2.6); `display` duplicate-id test |
| 3 Field formatting | `kind` (`cell_text`, `KindLabel`) | `kind`/`cell` unit tests |
| 4 Icons | `icons` (`icon_for`, `EntryIcon`, Icon_Table) | `icons` unit tests (4.5) |
| 5 Natural order | `view_model::natural`, `sort::compare` tie-breaks | Properties 1, 2, 3; `natural` and `sort` unit tests |
| 6 Sorting | `sort`, `TemplateState` (6.6–6.9), header buttons | Properties 1, 4; `sort` and `state` unit tests; Simulator header click |
| 7 Pointer selection | `view_model::selection` (`apply`, `AddRange` no-anchor 7.12/R18), `band::hit`, `BandBody`, `RowHit` | Properties 5, 6 (7.12 included); `selection` unit tests (AddRange no-anchor); Simulator clicks |
| 8 Keyboard | `geometry::move_target` (grid edge clamp 8.18/R19), `page_count`, `band::scroll_into_view`, `TemplateView` key gate, `SelectMode::KeyRange` and `FocusOnly` (R13, R17, T20) | Property 5 (7.9 over key gestures); `state` keyboard tests per template through `update` (8.17, grid edge 8.18); `selection` `KeyRange`/`FocusOnly` branch examples |
| 9 Type-ahead | `typeahead`, `TemplateState::update` clearing rules | Property 9; `typeahead` unit tests (9.9) |
| 10 Reporting | `TemplateMessage`, `TemplateOutput`, `PointerDown` (T11), `select_all`, `prune` (T18), `Viewport` first (10.6) | Properties 5, 7, 8; `state` unit tests; Simulator `RegionPressed` checks, scrollbar press included (R15) |
| 11 Virtualisation | `band` (`BandLayout`, `visible_range`, `band_at`, `hit`, `spacers`, `tile_px`), `BandBody` | Properties 10, 11; `band` unit tests; performance tests |
| 12 Template state | `TemplateState` create/keep/set_metrics/refresh/discard, owned config + metrics cache (12.9, 12.10, T22), scroll epoch and `TemplateView` restore (T14) | `state` unit tests (set_metrics rebuild 12.9, refresh from cached config 12.10); Simulator scroll-restore test (12.8) |
| 13 Table | `display` column rules (T17), `DisplayOrder::columns`, `render` | `display` unit tests; Simulator headers |
| 14 Tree | `display::build` tree walk, `TemplateState` expand/collapse, `geometry::parent_of` | Property 13; `display` and `state` unit tests; Simulator chevron |
| 15 Grid | `band::grid`, `tile_px`, `render` tiles | Property 11 (15.8); `band` unit tests; Simulator grid render |
| 16 Groups | `view_model::group::resolve`, `display::build` | Property 12; `group` unit tests |
| 17 Cut entries | Row and tile drawing in `template/widget.rs` (cut-entry style) | `widget.rs` cut-entry drawing tests and, beside them, the `text_muted` on `selection` contrast test through `Palette::get` and `contrast_ratio` (17.1, 17.2, R14); Simulator render |
| 18 Templates in a Definition | MOR-24 analysis walk, slot closure, `TEMPLATE_SCROLL_ID` (T13), `pub(crate)` Frame id constants (T19), `emitted_notes` once-per-Definition gate (18.5, 18.8, R21, T23) | Simulator substitution tests; id unit test against the Frame constants (18.7, R16, T19); `state` test that a store change re-emits only new notes (18.8) |
| 19 Performance | Caches in `TemplateState` (T7), `BandLayout` (T9) | Ignored release tests (19.2, 19.3) |
| 20 Tests | Testing Strategy | All of the above |
| 21 Example | `examples/frame.rs` | Manual run |
| 22 Write-back | view.md write-back table below | Review |
| 23 Gates | Testing Strategy, "Manual and gate verification" | Observed results in `tasks.md` |

## Algorithmic Pseudocode

### natural::cmp

```text
fn cmp_chars(a, b):                                    # a, b: peekable char iterators
    loop:
        match (a.peek(), b.peek()):
            (None, None)       => return Equal
            (None, Some)       => return Less          # proper prefix first (5.8)
            (Some, None)       => return Greater
            (Some(x), Some(y)) =>
                dx, dy = x.is_ascii_digit(), y.is_ascii_digit()
                if dx and not dy: return Less          # digit run before a non-digit (5.7, R11)
                if dy and not dx: return Greater
                if dx and dy:                          # two digit runs (5.1, 5.6)
                    skip '0's on a; skip '0's on b     # leading zeros carry no value
                    first_diff = Equal
                    loop:
                        ca, cb = a.next_if(ascii_digit), b.next_if(ascii_digit)
                        match (ca, cb):
                            (None, None)       => break                 # same length
                            (None, Some)       => return Less       # fewer significant digits = smaller
                            (Some, None)       => return Greater
                            (Some(p), Some(q)) => if first_diff == Equal: first_diff = p.cmp(q)
                    if first_diff != Equal: return first_diff
                    continue                           # equal value: "02" == "2" here (5.3)
                else:                                  # two non-digit characters (5.1, 5.2)
                    ord = x.to_lowercase().cmp(y.to_lowercase())   # iterator comparison
                    a.next(); b.next()
                    if ord != Equal: return ord

fn cmp(a, b) = cmp_chars(a.chars().peekable(), b.chars().peekable())
```

The digit-run walk never builds a number, so a run of any length is compared in O(run
length) without overflow (5.6). `02` and `2` are equal here by design; the sort's byte
tie-break orders them (5.3).

### sort::compare

```text
fn partition(x, key) -> u8:
    has = value(x, key.spec.by).is_some()
    if key.folders_first:
        return match (is_dir(x), has) { (true, true) => 0, (true, false) => 1,
                                        (false, true) => 2, (false, false) => 3 }
    return if has { 0 } else { 1 }

fn compare(x, y, key):
    p = partition(x, key).cmp(partition(y, key))
    if p != Equal: return p                            # partitions: ascending in both directions (R3, R4)
    vx, vy = value(x, key.spec.by), value(y, key.spec.by)
    ord = match (vx, vy):
        (Some(a), Some(b)) => value_cmp(a, b)          # same partition: both have a value...
        _                  => Equal                    # ...or neither has one
    ord = ord
        .then(natural::cmp(x.name, y.name))
        .then(x.name.as_bytes().cmp(y.name.as_bytes()))
        .then(x.id.cmp(y.id))                          # Equal only for equal ids (5.4)
    return if key.spec.dir == Asc { ord } else { ord.reverse() }   # whole within-partition order (6.3, R9)
```

The partition rank is compared before the direction is applied and is never reversed;
everything after it, tie-breaks included, is reversed for a descending sort. A
descending result is therefore the ascending result with each partition reversed in
place, which is exactly Requirement 6.11 (Property 4). Reversal keeps a total order
total, so the order is deterministic in both directions (Requirements 5.4, 5.5).
`value_cmp` for `kind` is `natural::cmp_chars(KindLabel::of(x).chars(),
KindLabel::of(y).chars())`.

### display::build (tree)

```text
fn build_tree(store, state):                           # cfg = state.config, key from state.sort + cfg
    seen = {}                                          # one dedup set for the whole build (2.9, R22)
    rows, ids = [], []
    fn walk(entries, depth):
        for id in sort(entries, key):                  # sort() returns ids in Display_Order
            if id in seen or depth > 16: continue      # first occurrence in sorted order wins (T24)
            seen.insert(id)
            e = store.get(id)                          # the entry's data (T15 for a dup id)
            chev = if is_dir(e) and depth < 16 {
                       if id in state.expanded { Expanded } else { Collapsed }
                   } else { None }
            rows.push(Entry { id, depth, chevron: chev }); ids.push(id)
            if id in state.expanded and depth < 16:
                if let Some(children) = store.children(id): walk(children, depth + 1)
    if cfg.groups is Some: resolve groups over the deduped sort(store.entries) at depth 1,
        emitting a Group header then walk(group.ids-as-entries, 1) per group
    else: walk(store.entries, 1)

# A table or grid build uses the same `seen` set over the sorted location ids: it
# dedups the sorted id list first (first in sorted order kept), then the table and the
# grid alike resolve groups over the deduped ids when the config has them, so every
# Template_Kind uses one `seen` set and yields each Session_Id once (2.9, R22, T24).
```

### BandLayout, visible_range and band_at

```text
fn BandLayout::from(bands_with_heights):              # heights are whole pixels, each ≥ 1
    tops = [0]
    for (band, h) in bands_with_heights: tops.push(tops.last + h)
    # tops.len == n + 1; tops[n] == content height (11.8)

fn band_at(layout, y):                                 # O(log n)
    if not y.is_finite() or y < 0 or y >= tops[n]: return None
    i = tops[1..=n].partition_point(|bottom| bottom <= y)   # first Band whose bottom > y
    return Some(i)                                     # tops[i] <= y < tops[i + 1] (11.10)

fn visible_range(offset, viewport, layout):            # O(log n)
    n = layout.len(); if n == 0: return 0..0
    H = tops[n]
    v = if viewport.is_finite() { max(viewport, 0) } else { 0 }
    o = if offset.is_finite() { clamp(offset, 0, max(H - v, 0)) } else { 0 }   # total (11.6)
    start = tops[1..=n].partition_point(|bottom| bottom <= o)   # Bands wholly above
    end   = tops[0..n].partition_point(|top| top < o + v)       # Bands starting above the bottom edge
    return start.saturating_sub(OVERSCAN) .. min(end + OVERSCAN, n)

fn spacers(layout, r):  return (tops[r.start], tops[n] - tops[r.end])          # 11.3

fn scroll_into_view(layout, i, o, v):                  # 8.14, smallest move
    top, bottom = tops[i], tops[i + 1]
    if top < o or bottom - top > v:                  # above, or taller than the viewport:
        return if top != o { Some(top) } else { None }    # show its top
    if bottom > o + v:     return Some(bottom - v)
    return None
```

`start ≤ end` always holds, because every Band is at least 1 pixel tall: a Band whose
bottom is ≤ `o` also has its top < `o + v`.

### selection::apply

```text
fn apply(cur, order, gesture) -> Selection:
    ix(x) = index of x in order, None when x is None or absent
    slice(a, b) = order[min(a, b) ..= max(a, b)]
    match gesture:
        Clear: return empty Selection                                     # 7.6
        ToggleFocus:
            if ix(cur.focus) is None: return cur
            f = cur.focus
            return Selection{ ids: cur.ids xor {f}, anchor: f, focus: f } # 8.9
        Select { id, mode }:
            if ix(id) is None: return cur                                 # 7.9, 10.5
            replace = Selection{ ids: {id}, anchor: id, focus: id }
            a = ix(cur.anchor)
            match mode:
                Replace:   return replace                                 # 7.1, 8.2–8.6
                Toggle:    return Selection{ ids: cur.ids xor {id}, anchor: id, focus: id }  # 7.2
                Range:                                                    # pointer Shift+click
                    if a is None: return replace                          # 7.4
                    return Selection{ ids: slice(a, ix(id)), anchor: cur.anchor, focus: id }  # 7.3
                AddRange:                                             # Ctrl+Shift+click
                    if a is None: return Selection{ ids: cur.ids ∪ {id}, anchor: id, focus: id }  # 7.12, R18
                    return Selection{ ids: cur.ids ∪ slice(a, ix(id)), anchor: cur.anchor, focus: id }  # 7.5
                KeyRange:                                                 # Shift(+Ctrl)+move (R13, R17)
                    f = ix(cur.focus)                                     # the PREVIOUS focus decides
                    if f is None: return replace                          # no focus, any anchor (8.7, 8.11)
                    if a is not None:                                     # focus and anchor in order
                        return Selection{ ids: slice(a, ix(id)), anchor: cur.anchor, focus: id }  # 8.7
                    return Selection{ ids: slice(f, ix(id)), anchor: cur.focus, focus: id }       # 8.7: previous focus becomes the anchor
                FocusOnly:                                                # Ctrl+move without Shift
                    if ix(cur.focus) is None: return replace              # no focus (8.11, R17)
                    return Selection{ ids: cur.ids, anchor: cur.anchor, focus: id }               # 8.8
```

`apply` assumes `cur` already satisfies Requirement 7.9 for `order`: the template
prunes the Selection whenever the Display_Order changes (10.9), and Property 5 starts
every gesture sequence from such a Selection. Every branch then returns ids, an anchor
and a focus drawn from `order` or kept from `cur`. `AddRange` with no anchor in `order`
adds the id and anchors it (Requirement 7.12, decision R18), so a following
Ctrl+Shift+click has a range start. The two
range modes agree when the previous focus and the anchor are both in `order`, and
differ in two cases: with no anchor in `order`, the pointer's `Range` replaces (7.4)
while `KeyRange` ranges from the previous focus (8.7); with no focus in `order`,
`Range` still ranges from an anchor in `order` (7.3) while `KeyRange` selects only the
target and anchors it (8.7, 8.11) (decisions R13, R17).

### TemplateState::update (gesture dispatch)

```text
fn update(msg, store, selection, captures_input):
    # 1. Viewport reports first: delivered even while a dialog is open (10.6).
    if let Viewport(r) = msg:
        width_changed = grid and grid_columns(r.width, tile_w) != current_columns
        self.width, self.viewport = r.width, r.height
        if r.epoch == self.scroll_epoch: self.offset = r.y        # stale epochs keep the offset (T14)
        if width_changed: rebuild grid BandLayout (11.8)
        return []
    # 2. Everything else is dropped while Captures_Input is true (10.6).
    if captures_input: return []
    outs = []
    ids = display.entry_ids
    match msg:
        PointerDown:                                   # every press, any target, scrollbar too (10.3, 9.7, R15)
            type_ahead.clear()                         # the Selection is not touched here
            outs.push(Frame(RegionPressed(ViewArea)))
        Press { row: Entry(id), mods, double } if id in ids:
            gesture = if double { Select{id, Replace} } else { Select{id, mode_from(mods)} }
            push_if_changed(outs, apply(selection, ids, gesture))          # 7.1–7.5, 10.1
            if double: outs.push(Action(Action::open(id)))                 # 7.7, 10.4
        Press { row: GroupHeader, .. }: ()                                 # unchanged (7.11)
        Press { row: Void, .. }: push_if_changed(outs, apply(selection, ids, Clear))   # 7.6
        Press { row: Entry(_), .. }: ()                                    # id gone (10.5)
        HeaderClicked(field): set_or_reverse_sort(field); rebuild()        # 6.7, 6.8
        ChevronToggled(id) if id in ids:
            if expanded(id): collapse(id, selection, outs)                  # 14.7, 14.9, 10.9
            else if expandable(id): expand(id); outs.push(Expand(id))       # 14.5, 14.11
        Key { chord, repeat, now }:
            if is_movement(chord, kind) or (kind == Tree and chord is ← or →):
                type_ahead.clear()                                          # 9.7
            if is_movement(chord, kind):                                    # 8.2–8.6, 8.11–8.13
                focus_ix = index of selection.focus() in ids               # None when absent
                t = move_target(bands, kind, len(ids), focus_ix, mv(chord), page_count(…))
                if t is None: return outs                                   # no Entry_Row
                # with focus_ix None, t is the 8.11 target (last for End, else first)
                mode = if chord.mods.shift { KeyRange }                     # Shift, with or without Ctrl (8.7, R17)
                       else if chord.mods.ctrl { FocusOnly }                # Ctrl without Shift (8.8)
                       else { Replace }                                     # 8.2–8.6
                # no focus in ids: every mode selects only ids[t] and anchors it (8.11, R17)
                push_if_changed(outs, apply(selection, ids, Select{ids[t], mode}))
                scroll_into_view(band_of(ids[t]))                           # bumps scroll_epoch (8.14)
            else:
                dispatch_other_key(chord, repeat, selection, outs)
                    # Enter → open the focus (8.10); Ctrl+Space → ToggleFocus (8.9);
                    # both ignored when repeat (8.15); table ←/→ nothing (8.16);
                    # tree ←/→ expand, collapse, first child or parent (14.5–14.8, Q3)
        Char { c, now }:
            if c == ' ' and not type_ahead.is_active(now): return outs      # 9.6
            buffer = type_ahead.push(c, now)                                # 9.1, 9.2
            if let Some(id) = search(store, ids, selection.focus(), buffer):   # 9.3
                push_if_changed(outs, apply(selection, ids, Select{id, Replace}))   # 9.4, Q2
                scroll_into_view(band_of(id))                                # 9.4, 8.14
    return outs

fn collapse(id, selection, outs):
    hidden = descendants of id in the Display_Order
    remove id and every expanded folder below it from Expanded_Set; rebuild()
    s = selection without the hidden ids; a hidden anchor or focus becomes id   # 14.9 first
    s = prune(s, display.entry_ids)                                             # then 10.8 / Q16
    if s != selection: outs.push(Selection(s))                                  # 10.9
    outs.push(Collapse(id))
```

`rebuild()` recomputes the Display_Order and the `BandLayout` from the cached inputs
(`self.config`, `self.sort`, `self.expanded`); it runs only from `update`, `keep` and
`refresh`, never from `view` (19.1). `set_metrics` rebuilds only the `BandLayout` from
the unchanged Display_Order at the new Band_Heights (12.9). After a rebuild that a store
change caused, `refresh` applies `prune` the same way (10.9).

## Example Usage

```rust
// Application::view (MOR-25 shape; the Example does the same with a FixtureStore)
let store = &self.store;
let selection = &self.selection;
let state = self.template_state.as_ref();           // Option<TemplateState>, held by the app (Q14)
let ctx = template::RenderCtx { assets: &self.assets, palette, density, scale,
                                focus: self.frame.focus, captures_input: self.frame.captures_input() };
let slot = move |node: &ViewNode| match (template::config_from(node), state) {
    (Some(cfg), Some(state)) => template::render(store, state, selection, &cfg, &ctx, &Message::Template),
    _ => template::placeholder(),                    // not the first Template_Node, or no state yet
};
let area = self.view_area.view(&self.frame, &self.assets, &Message::View, Some(&slot));
frame::ui::view(&self.frame, &self.assets, area, Message::Frame)

// Application::update
Message::Template(msg) => {
    let Some(state) = self.template_state.as_mut() else { return Task::none() };
    let outs = state.update(msg, &self.store, &self.selection, self.frame.captures_input());
    let tasks = outs.into_iter().map(|out| match out {
        TemplateOutput::Selection(s) => { self.selection = s; self.push_selection_summary(); Task::none() }
        TemplateOutput::Action(a)    => self.route(a),
        TemplateOutput::Expand(id)   => self.list_folder(id),
        TemplateOutput::Collapse(_)  => Task::none(),
        TemplateOutput::Frame(m)     => self.frame_update(m),
        TemplateOutput::Note(n)      => { self.file_note(n); Task::none() }
    });
    Task::batch(tasks.collect::<Vec<_>>())
}
Message::Rendered(definition) => {                   // a new Definition for this View_Instance
    if let Some(cfg) = template::first_template(&definition) {
        // metrics from the frame's density and the node's tile size (T22); a tile-size
        // change arrives here as a new GridSpec and goes through keep (12.2, 12.4, 12.9)
        let metrics = TemplateMetrics::new(self.frame.settings.density, cfg.grid.map(|g| g.tile));
        match self.template_state.as_mut() {
            None => {
                let (state, notes) = TemplateState::create(&cfg, &self.store, metrics);   // 6.6
                self.template_state = Some(state);
                notes.into_iter().for_each(|n| self.file_note(n));
            }
            Some(state) => {                                                 // 6.9, 12.2, 12.4, 12.8
                for out in state.keep(&cfg, &self.store, &self.selection, metrics) { self.apply(out) }
            }
        }
    }
}
Message::Listed { .. } => {                          // the Entry_Store changed
    /* store.set_entries / set_children … */
    if let Some(state) = self.template_state.as_mut() {
        for out in state.refresh(&self.store, &self.selection) { self.apply(out) }   // 2.7, 10.9, 12.6, 12.7
    }
}
Message::Frame(FrameMessage::SetDensity(_)) => {     // the density changed (12.9, R20)
    self.frame_update(msg);                           // apply the frame change first
    if let Some(state) = self.template_state.as_mut() {
        // density only: the tile size is the cached one of the current Definition
        let metrics = TemplateMetrics::new(self.frame.settings.density, state.tile_size());
        for out in state.set_metrics(metrics, &self.selection) { self.apply(out) }
    }
}
Message::LocationStarted(..) | Message::ViewChosen(..) => {   // the View_Instance ends (12.3)
    if let Some(state) = self.template_state.take() { state.discard(); }
    /* the Application starts the next View_Instance's Selection by its own rules (12.5) */
}
```

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid
executions of a system — essentially, a formal statement about what the system should
do. Properties serve as the bridge between human-readable specifications and
machine-verifiable correctness guarantees.*

Each property below is one `proptest`, at least 100 cases, tagged
`Feature: view-templates, Property N: <title>`. The pure natural-order, sort,
selection, prune, group, type-ahead, Band layout, hit-test and store-lookup functions
carry these; the concrete gestures, keyboard rules, layout and timing boundaries are
example and Simulator tests (see Testing Strategy). The properties Requirement 20.3
names are Properties 1 (5.4), 2 (5.5), 3 (5.9), 4 (6.11), 6 (7.10), 10 (11.5), 11
(11.10) and 12 (16.11). After the prework reflection the redundant criteria were
folded in: the token, tie-break and field-value rules of 5.1, 5.3, 6.2 and 6.5 live
inside the total-order property; folders first (6.1), missing values last (6.4) and the
descending rule (6.3) live inside the partition property; the Band-count bound of 11.7
and the grid Band rule of 11.4 live inside the visible-range property.

### Property 1: Entry order is a total order

*For all* triples of Store_Entries and *for all* `SortSpec`s (every field, both
directions) and `folders_first` flags, `sort::compare` is a total order: it is
antisymmetric (`compare(x, y)` is the reverse of `compare(y, x)`), transitive, and
reports two entries equal only when their Session_Ids are equal. Generated names
include multi-digit runs, runs longer than 20 digits, leading zeros (`02` and `2`) and
mixed Unicode case, and generated entries include every `FieldValue` kind and missing
values, so the token rules, the byte and id tie-breaks, the partitions and the
cross-type order are all exercised through the one law.

**Validates: Requirements 5.1, 5.3, 5.4, 5.6, 6.2, 6.5**

### Property 2: Sorting does not depend on input order

*For all* lists of Store_Entries and *for all* permutations of such a list, `sort`
produces the same sequence of Session_Ids, so the Display_Order never depends on the
order the OS listed the entries in.

**Validates: Requirements 5.5**

### Property 3: A digit-led name sorts before a letter-led one

*For all* pairs of names where the first Natural_Token of one is a digit run and the
first Natural_Token of the other is a non-digit character, `natural::cmp` orders the
digit-led name first, whatever follows in either name.

**Validates: Requirements 5.7, 5.9**

### Property 4: Partitions keep their place and descending reverses each one

*For all* lists of Store_Entries, *for all* sort fields and *for all* values of
`folders_first`: the ascending and the descending `sort` output both consist of the
partitions of Requirement 6.3 in their ascending placement (with `folders_first`, every
`dir` before every other entry; within that, entries with a value for the sort field
before entries without one); and the descending output equals the ascending output with
each partition reversed in place, tie-breaks included. The expected partition
boundaries are computed from the entries, never from the input order.

**Validates: Requirements 6.1, 6.3, 6.4, 6.11**

### Property 5: The selection stays within the Display_Order

*For all* Display_Orders and *for all* sequences of gestures, after each gesture the
Selection `apply` returns has every selected id, its anchor and its focus among the
Entry_Row ids of the Display_Order (or `None`), and a gesture naming an id absent from
the Display_Order leaves the Selection unchanged.

**Validates: Requirements 7.9, 10.5**

### Property 6: The Selection_Model matches the reference model

*For all* Display_Orders and *for all* sequences of plain, Ctrl, Shift and Ctrl+Shift
clicks (`Select` with `Replace`, `Toggle`, `Range` or `AddRange`, including clicks on
the anchor, and `Clear` for clicks on empty space), starting from Selections with and
without an anchor and a focus, the Selection produced by folding `apply` equals the
Selection produced by the naïve Reference_Model after every click. The Reference_Model
covers pointer gestures only, including the two no-anchor cases: a Shift+click with no
anchor in the Display_Order selects only the clicked entry and anchors it (7.4), and a
Ctrl+Shift+click with no anchor adds only the clicked entry to the selection, keeps the
rest and anchors and focuses it (7.12, R18), whatever the focus. The keyboard modes
`KeyRange` and `FocusOnly` and Ctrl+Space are not part of this property; the example
tests of Requirement 8.17 check them (decision R13).

**Validates: Requirements 7.1, 7.2, 7.3, 7.4, 7.5, 7.6, 7.8, 7.10, 7.12**

### Property 7: Select-all covers the Display_Order

*For all* Display_Orders and *for all* prior Selections, `select_all` returns a
Selection whose ids are exactly the Entry_Row ids, whose anchor is the first Entry_Row,
and whose focus is the prior focus when it is still an Entry_Row and otherwise the first
Entry_Row.

**Validates: Requirements 10.7**

### Property 8: Prune keeps exactly what is still shown

*For all* Selections (including an anchor or a focus that is not selected) and *for
all* Display_Orders, `prune` returns a Selection whose ids are exactly the prior ids
that are Entry_Rows of the Display_Order, whose anchor is the prior anchor when it is an
Entry_Row and `None` otherwise, and whose focus is the prior focus when it is an
Entry_Row and `None` otherwise, selected or not; `prune` is idempotent, and it returns
its input unchanged whenever the input already lies within the Display_Order.

**Validates: Requirements 7.8, 10.8**

### Property 9: Type-ahead finds the next match and wraps once

*For all* Entry_Stores (location entries plus children of expanded folders), *for all*
Display_Order id lists drawn from them, *for all* focused ids (present, absent or none)
and *for all* non-empty buffers, `search` returns the same id as a naïve model that
resolves each id through `EntryStore::get` and scans the Display_Order from the start
position of Requirement 9.3 (after the focus for a one-character buffer, at the focus
for a longer one, the first Entry_Row when the focus is absent), wrapping exactly once,
for the first name that starts with the buffer under per-character lowercasing; and it
returns `None` exactly when no shown name matches.

**Validates: Requirements 9.3, 9.5**

### Property 10: The Visible_Range never skips or duplicates a Band

*For all* scroll offsets (including negative, non-finite and past-the-end values),
*for all* viewport heights, and *for all* Band sequences, uniform (one height, as in an
ungrouped or grouped table or tree and an ungrouped grid) and mixed (Row_Height
Group_Header Bands interleaved with Tile_Height Tile_Row Bands, as in a grouped grid),
`visible_range` returns one contiguous half-open range that contains every Band
intersecting the clamped viewport and is clamped to the Bands that exist; the Bands
before it, in it and after it add up to the Band count; the two `spacers` heights plus
the heights of the built Bands equal `content_height`; and the range holds at most
`ceil(viewport / smallest Band_Height) + 1 + 2 × Overscan` Bands.

**Validates: Requirements 11.2, 11.3, 11.4, 11.5, 11.6, 11.7**

### Property 11: The hit test selects the one Band under the offset

*For all* Band sequences, uniform and mixed as in Property 10, and *for all* content
offsets `y` with `0 ≤ y < content_height`, `band_at(y)` returns the one index `i` with
`top(i) ≤ y < top(i) + height(i)`, the same index a linear scan over the Band_Heights
finds; for `y` outside that range, negative or non-finite it returns `None`. The grid
generator builds layouts with `BandLayout::grid` from generated groups, and the test
also checks that every Tile_Row Band holds entries of one group only, so each group
starts on a new Tile_Row.

**Validates: Requirements 11.9, 11.10, 15.8**

### Property 12: Groups place every entry exactly once

*For all* displayed Session_Id lists and *for all* `groups` inputs, `group::resolve`
places every displayed entry exactly once across the resolved groups, places exactly the
entries that no group named into a trailing `Other` group, keeps the given group order,
keeps the displayed (sorted) order within each group, omits every empty group, and
reports every id that appeared in more than one place.

**Validates: Requirements 16.2, 16.3, 16.4, 16.5, 16.6, 16.11**

### Property 13: Every build is finite and duplicate-free

*For all* Entry_Stores, including `entries` lists that repeat a Session_Id and
`children` maps that make a folder its own ancestor, *for all* Expanded_Sets and *for
all* Template_Kinds, `display::build` terminates and yields each Session_Id in at most
one Entry_Row, keeping the first occurrence in the sorted Display_Order; for a tree it
also yields no Row deeper than Max_Depth. The table and the grid exercise the same
`seen` dedup over the sorted location ids as the tree walk.

**Validates: Requirements 2.9, 14.4, 14.13**

### Property 14: Store lookup finds exactly the held entries

*For all* sequences of `set_entries`, `set_children` and `drop_children` calls over a
small id alphabet (so ids repeat across lists), and *for all* ids, `EntryStore::get(id)`
returns an entry whose id is `id` exactly when a linear scan over the location entries
and every stored children list finds that id, returns `None` otherwise, and, for an id
held more than once, returns the entry the T15 rule picks.

**Validates: Requirements 2.8**

## Error Handling

| Situation | Handling |
|---|---|
| A sort field, group id or expanded id names no displayed entry | Ignored: `sort` accepts any field (6.10), `group::resolve` drops unknown ids (16.3), the tree walk skips an expanded id with no entry |
| A folder expanded but its children not yet in the store | The row draws with a `chevron-down` and no child rows (14.10); expanding still emits the list request so a re-expand refreshes (14.11) |
| A `Session_Id` that cycles or repeats in the `children` map, or repeats in a table's or grid's location `entries` | The one `seen` set per build shows only the first occurrence in the sorted Display_Order, in every Template_Kind, so no build can loop or duplicate an Entry_Row (2.9, 14.13, R22, T24) |
| A Template_Node inside a `scrollable` | Drawn at the fixed size of the substitution table, with one Render_Note (18.3) |
| A second or later Template_Node | Drawn as the MOR-24 placeholder box, with one Render_Note (18.4) |
| A `Press`/`Key` for an id no longer in the Display_Order | Dropped: `apply` ignores an absent id and `update` emits no Selection (10.5) |
| A non-finite or out-of-range scroll offset | `visible_range` clamps it; `TemplateState` clamps the stored offset to the content (11.6, 12.7) |
| A digit run longer than any integer type | Leading zeros skipped, then the runs walked digit by digit in step, the shorter significant run smaller and equal lengths decided by the first differing digit; never parsed into an integer, so it cannot overflow or panic (5.6) |
| A missing scraped value in a cell | `CellContent::Empty`, no Render_Note (3.7) |
| `captures_input` true (a dialog is open) | `update` handles a `Viewport` report first, so the kept offset follows the scrollable, and drops every other message with no output (10.6) |
| A viewport report from before a scroll request | Its epoch is older than the current scroll epoch, so only its width and height are used and the requested offset stands (T14) |
| Iced rebuilds the template's widget subtree | The fresh `TemplateView` state has no applied epoch, so the first event restores the kept offset before the scrollable reports (12.8, T14) |
| A Session_Id held by more than one list in the store | `get` resolves its data by the T15 rule; `display::build` shows only its first occurrence in the sorted Display_Order, in every Template_Kind (2.8, 2.9, 14.13, R22) |
| An Entry_Store change reveals or repeats a Render_Note within the same Definition | `refresh` files a note only when its `NoteKey` is not already in `emitted_notes`, so a newly revealed note is filed once and an already-filed one is not repeated (18.5, 18.8, R21, T23) |
| A press on a Group_Header | `RowHit::GroupHeader`: the Selection stays unchanged; the press still reports `RegionPressed(ViewArea)` and clears type-ahead (7.11, 10.3, 9.7) |
| A press on empty space or beside the last tile of a Tile_Row | `RowHit::Void`: the Selection is cleared (7.6) |
| A press on the scrollbar | `PointerDown` only, with no `Press`: `RegionPressed(ViewArea)` is reported, type-ahead is cleared and the Selection stays unchanged (7.11, 9.7, 10.3, R15) |
| A collapse or store change leaves ids, the anchor or the focus outside the Display_Order | The 14.9 rule (collapse only), then `prune`; a changed Selection is emitted (10.8, 10.9) |

No template code calls `unwrap`, `expect` or unchecked indexing on store or Definition
data; row lookups go through `get`, and `std::path` is never touched because a template
sees no paths (structure.md, Requirement 2.5).

## Testing Strategy

PBT applies: the order, selection, prune, group, Band layout, hit-test, type-ahead and
store-lookup rules are pure functions with large input spaces and universal laws. The widget rendering, keyboard
gating, timing boundaries and performance are covered by example, Simulator and ignored
release tests.

### Unit tests (pure, no window)

- `natural`: `file2 < file10`, `a < B`, `Apple`/`apple` adjacency (5.2); `02` and `2`
  equal under `cmp` (5.3); `2fast < alpha`, `file2 < filea`, `1 < _` (5.7);
  `file < file2` (5.8); a 50-digit run, an empty string, a name that is all digits
  (5.6).
- `sort`: `02` before `2` and `Apple` before `apple` through the byte tie-break (5.3);
  folders first in both directions (R3); missing values last (6.4); the cross-type
  order text < number < bool < time < list; `kind` ordered by label (`Folder` <
  `PDF file` < `ZIP file`) (6.5); a sort field no column shows (6.10).
- `state`: the initial sort (6.6); header-click set and reverse (6.7, 6.8); the
  re-render keep/replace rule of 6.9 on `keep`; `keep` with the same kind keeping offset,
  Expanded_Set and type-ahead (12.2); `keep` with a new kind giving a fresh state whose
  epoch is the old one plus one (12.4, T14); `discard` then `create` (12.3); the
  Expanded_Set clean-up (12.6); the offset clamp (12.7); a density change through
  `set_metrics` rebuilding the Band offsets and content height at the new Row_Height and
  Tile_Height, keeping the Display_Order, Expanded_Set and Sort_State, leaving the
  Selection unchanged and clamping the offset (12.9, 11.8, R20, T22); a grid tile-size
  change through `keep` with a new Definition whose `GridSpec` names another tile size,
  rebuilding the Band offsets and content height at the new Tile_Height; Expanded_Set
  kept subject to 12.6, Sort_State rule 6.9 applied, Selection pruned by 10.9, offset
  clamped; for a pure tile-size change all three stay the same (12.2, 12.4, 12.9, 11.8,
  R20); two consecutive Definitions after `create` with sort
  X, the first `keep` with sort Y ≠ X applying Y, a header click then choosing Z, and
  the second `keep` with sort Y again keeping Z rather than re-applying Y over the
  user's choice (6.9; `plugin_sort` set to the node's sort by each `keep`); a Definition
  with sort Y followed by one with no `sort` falls back to `name` ascending and records
  no plugin sort, and a second no-sort Definition then keeps the user's choice;
  `refresh` rebuilding the
  Display_Order from the cached `config` after a store change with no node argument
  (12.10, R20); a second `refresh` with an unchanged store revision doing no rebuild and
  returning no outputs (`built_from` set by `create`, `keep` and `refresh`); a
  `Viewport` report delivered
  and every other message dropped while `captures_input` is true (10.6); a stale-epoch
  report not overwriting the offset (T14); a pointer press on each target, the scrollbar
  included, emitting `RegionPressed(ViewArea)` exactly once (10.3); a scrollbar press
  (`PointerDown` with no following `Press`) clearing an active Type_Ahead_Buffer and
  emitting no `TemplateOutput::Selection` (7.11, 9.7, 10.3, R15); a store change and a
  collapse emitting the pruned Selection only when it changed (10.9, 14.9); a collapse
  that hides selected entries, the anchor or the focus dropping the hidden entries and
  moving a hidden anchor or focus to the collapsed folder before `prune` runs (14.9),
  the rule `TemplateState::update`'s `collapse` applies; a store change within the same
  Definition filing a `TemplateOutput::Note` only for a note not already in
  `emitted_notes` (a duplicate group id whose entry the change first made displayed) and
  never repeating one, with `keep` resetting `emitted_notes` for a new Definition (18.5,
  18.8, R21, T23).
- `state` keyboard and gesture tests (Requirement 8.17, decisions R13, R17), each
  driving `TemplateState::update` with `Key` or `Press` messages, so `move_target`, the
  modifier-to-mode mapping and `apply` run together, for the table, the tree and the
  grid:
  - every gesture of the view.md §6.1 selection table and every key of 8.2–8.16 and
    8.18, including grid PgUp/PgDn by whole Tile_Rows keeping the column and landing on
    a shorter Tile_Row's last tile (8.6, R12), the clamps at the first and last
    Entry_Row (8.12), the grid ↑/↓/PgUp/PgDn clamp to the first/last Tile_Row keeping
    the column, and the focus unchanged when it is already on that edge Tile_Row, the
    selection result still applying (8.18, R19), Group_Headers skipped (8.13), Ctrl+Space
    (8.9), Enter (8.10), auto-repeat (8.15) and ← → in a table (8.16);
  - the mode mapping: Shift → `KeyRange`, Ctrl+Shift → `KeyRange`, Ctrl without Shift →
    `FocusOnly`, no modifier → `Replace` (8.7, 8.8, R17);
  - the three Shift cases of 8.7, decided by the previous focus: previous focus and
    anchor in the Display_Order (anchor..=target, anchor kept); previous focus with the
    anchor absent (the previous focus becomes the anchor, focus..=target); no previous
    focus, once with and once without an anchor in the Display_Order (only the 8.11
    target selected and anchored);
  - the same three cases with Ctrl+Shift, each giving the same Selection as Shift (R17);
  - Ctrl with a movement key and no focus, once with and once without selected ids and
    an anchor in the Display_Order, selecting only the 8.11 target (the last Entry_Row
    for End, the first otherwise) and making it the anchor (8.8, 8.11, R17);
  - a plain movement key with no focus doing the same (8.11);
  - a Shift+click (`Press` with Shift) with no anchor in the Display_Order and a focus,
    selecting only the clicked entry and anchoring it, by Requirement 7.4 and not 8.7
    (R13).
- `selection`: one example per gesture of Requirement 7.1–7.7, the `AddRange` no-anchor
  case adding only the clicked id, keeping the rest and anchoring and focusing it (7.12,
  R18), Ctrl+click on the anchor keeping it as an unselected anchor (7.8),
  `Press { GroupHeader }` leaving the Selection unchanged and `Press { Void }` clearing
  it (7.11, 7.6), `prune` keeping an
  unselected in-order focus and clearing an out-of-order anchor (10.8), `ToggleFocus`
  with and without a focus (8.9), and one example per branch of the keyboard modes on
  resolved target ids (R13, R17): `KeyRange` with focus and anchor in `order`, with a
  focus and no anchor, and with no focus both with and without an anchor; `FocusOnly`
  with a focus (ids and anchor unchanged) and with no focus (only the id, anchored);
  `KeyRange` with focus and anchor in `order` giving the same Selection as `Range` on the
  same id. The per-template key tests of 8.17 run in `view-host`'s `state` tests above,
  where `move_target` lives.
- `group`: the first-occurrence rule and its Render_Note (16.4), the empty-list → all
  `Other` case (16.8), the absent-groups → no header case (16.7).
- `icons`: every Icon_Table row and every Entry_Kind case of 4.1, including an expanded
  tree folder → `FolderOpen`, and both link cases of 4.6 (`a.pdf` → `Pdf` with the
  overlay; `a` and `a.xyz` → `Link` without it) (Requirement 4.5).
- `kind`/`cell`: `KindLabel::of` and its `chars()` for each kind (Q4); `report.pdf` →
  `PDF file`; a `fields.*` integer, non-integral number, 2^53, true/false bool, time and
  list; a missing value → empty with no Render_Note (3.6, 3.7).
- `typeahead`: continues a buffer typed within 999 ms and restarts at exactly 1,000 ms;
  wraps around; finds a shown child of an expanded tree folder; Space handled only while
  active; the buffer cleared by a movement key, by ← and → in a tree and by a pointer
  press on each target, and kept by ← and → in a table (Requirement 9.6, 9.7, 9.9).
- `display`: column normalisation (13.2–13.4) with its Render_Notes, including a
  repeated `name` column after MOR-21's converter already moved the first one (T17);
  header, widths and cells read `DisplayOrder::columns` (13.12); chevron rules including
  Depth 16 showing no chevron and not expanding (14.2, 14.4, 14.14); a Session_Id
  repeated in a table's and a grid's location `entries` yielding one Entry_Row, the
  first in sorted order, with the grid's groups seeing the id once (2.9, R22, T24); a
  table with groups whose location `entries` repeat a Session_Id yielding one Entry_Row
  for it, the first in sorted order, inside exactly one group, the dedup running before
  `group::resolve` (2.9, R22, T24). The
  14.9 collapse rule is tested with `state`, where it runs.
- `band`/`geometry`: `tile_px` for all six size × density pairs (R10); `page_count` ≥ 1
  and `grid_columns` ≥ 1; `hit` for an Entry_Row, a table Group_Header, a grid
  `Header`, a tile, the space beside the last tile and below the last Band (11.9);
  `scroll_into_view` above, below, inside and taller than the viewport (8.14).
- `TEMPLATE_SCROLL_ID` (in `template/mod.rs` tests): does not start with `morph.view.`,
  and differs from each id the Frame uses, read from the constants themselves rather
  than from copied strings: `crate::frame::ui::{FILTER_ID, PATH_EDITOR_ID, NO_FOCUS_ID,
  CANCEL_OPERATION_ID}` and `crate::frame::overlay_ui::DIALOG_NAME_ID` (18.7, R16, T19).
- Cut entries and contrast (in `template/widget.rs` tests, `view-host`): a cut entry's
  icon, Link_Overlay and text use `text_muted` on a selected and an unselected Row in
  every Template_Kind, and the cut mark changes neither the Display_Order nor the
  Selection (17.1, 17.3); beside those tests, `text_muted` on `selection` reaches 4.5:1
  or more in the light and dark bundled themes, with the colours read through the public
  `view_model::palette::Palette::get` and the ratio computed by the public
  `view_model::tokens::contrast_ratio`. `crates/view-model/src/palette.rs` and its
  `bundled_palettes_meet_the_contrast_targets` test stay unchanged (Requirement 17.2,
  1.3, R14).

### Property-based tests

Properties 1–14 above, with `proptest` (already a dev-dependency of both crates).
Properties 3, 5–8 and 12 live in `view-model` beside `natural`, `selection` and
`group`; the others in `view-host` beside `sort`, `typeahead`, `band`, `display` and
`store`. All of them sit in each module's inline `#[cfg(test)] mod tests`, not in a
`tests/` directory. Generators: Store_Entries with a small id alphabet so duplicates and cycles
occur, names mixing Unicode case, leading zeros and multi-/long-digit runs, every
`FieldValue` kind and missing values; Display_Orders as id lists with interleaved
Group_Headers; Band sequences as lists of heights drawn from `{24, 32}` and the six
Tile_Heights, plus `BandLayout::grid` built from generated groups and column counts;
click and key sequences as enums; scroll offsets including `f32::NAN`,
`f32::INFINITY` and negatives. Property 1 asserts the three order laws over triples;
Property 6 folds `apply` and the Reference_Model in lockstep; Properties 9, 11 and 14
compare against a linear-scan model. Tests sort before asserting and build every expected
order from the rules, never from an input order (Requirement 20.4).

### Iced headless tests (`tests/templates.rs`)

- Render a table, a tree and a grid from a `FixtureStore` at 900 × 560 in both themes
  with the `Simulator`, and find the entry names, the column headers, a Group_Header and
  the `Other` header (Requirement 20.1).
- Click an Entry_Row, double-click an Entry_Row, click a column header, click a tree
  chevron and click a Group_Header, and observe the new Selection, the `host.open`
  action, the changed sort, the list request and the unchanged Selection through
  `into_messages`, with `RegionPressed(ViewArea)` observed once for each press
  (Requirement 20.2, 10.3).
- In a 10,000-entry table with a non-empty Selection and an active Type_Ahead_Buffer,
  click the vertical scrollbar at the right edge of the body, and observe exactly one
  `PointerDown` (and so one `RegionPressed(ViewArea)`), no `Press`, an unchanged
  Selection and a cleared buffer after `update` (Requirement 7.11, 9.7, 10.3, R15).
- Scroll a 10,000-entry table, then rebuild the template's subtree (wrap the
  Template_Node in a new `column` as a plugin adding a toolbar would), and observe that
  the first `Viewport` report after the rebuild carries the kept offset, not 0
  (Requirement 12.8, T14).
- A template fills the parent (18.2); a template inside a `scrollable` draws at the fixed
  size with its Render_Note (18.3); a second Template_Node shows the placeholder (18.4).
- Run with `ICED_TEST_BACKEND=tiny-skia` as CI sets it; if a Simulator test cannot run in
  an environment, the task record says so and the pure tests remain the evidence
  (Requirement 20.5).

### Property and unit test configuration

- Each property test runs at least 100 cases (`ProptestConfig::with_cases(100)`).
- Each is tagged `Feature: view-templates, Property N: <title>` referencing this section.
- Each correctness property is implemented by a single property-based test; the library
  is `proptest`, not a hand-rolled generator.

### Performance checks (ignored, release)

Two `#[ignore]` tests run with `cargo test -p view-host --release -- --ignored`, their
medians recorded in `tasks.md` (Requirements 19.2, 19.3, 22.2):

- `display_order_10000_under_budget`: build the Display_Order of a 10,000-entry
  `FixtureStore` in ≤ 8 ms (19.2).
- `scroll_frame_10000_under_budget`: build, lay out and draw one scroll frame of a
  10,000-entry table, tree and grid through the headless renderer at several offsets in
  ≤ 16 ms (19.3), the same `UserInterface` path the MOR-24 layout check uses.

### Manual and gate verification

The Example is the manual check of layout and keyboard (Requirement 21, 23.4). The
Quality_Gates (`cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --
-D warnings`, `cargo test --workspace`) run on Linux and, through the Windows_Runner or
a Windows host, on Windows; the observed results and the route go in `tasks.md`
(Requirement 23.1, 23.2). The Recycle Bin group is not run — this story changes no
Windows trash code (23.3).

## Performance Considerations

| Cost | Approach |
|---|---|
| Display_Order | Built only when the store, sort, groups, Expanded_Set or `folders_first` changes, cached in `TemplateState`; never during a frame (19.1, 19.4) |
| Sort | One `sort` per change, `O(n log n)`; the comparator allocates nothing (`natural::cmp` folds case one character at a time, `kind` compares `KindLabel::chars`, T12) |
| Band layout | `BandLayout` prefix offsets built in O(n) once per Display_Order and, in a grid, once per change of tiles per Tile_Row (11.8, T9) |
| Per-frame work | The widget builds only the Visible_Range of Bands (≤ `ceil(viewport / smallest Band_Height)` + 1 + 2 × Overscan), with two spacers; `visible_range` is two binary searches; cost depends on the viewport and column count, not the entry count (11.7, 19.4) |
| Scroll events | `on_scroll` reports a `Viewport`; `update` stores the offset, and the next `view` builds the new range. Rows are stateless, so Iced's positional diff of the Band list costs nothing per row (T8 withdrawn) |
| Type-ahead | No timer; the 1 s reset compares `Instant`s (9.8, 19.5); the search is O(n) once per typed character |
| Icons | `icon_for_extension` is a `match`, no allocation (4.3); handles come from the MOR-24 cached `Assets::icon_handle` |
| Hit-testing | `band_at` is one binary search over the prefix offsets, O(log n), plus one division for the tile column (11.9, T9) |
| Store lookup | `EntryStore::get` is one hash lookup (2.8) |

The 16 ms scroll-frame and 8 ms Display_Order budgets of view.md §8.1 are checked by the
ignored release tests and recorded on the Reference_Machine.

## Security Considerations

- A template sees only `StoreEntry` data the Application built; no `VfsPath`, native path
  or handle reaches it (Requirement 2.5), so a template cannot name a file outside the
  Application's scope.
- Entry text and field values are drawn as text only; nothing is interpreted as markup,
  and every cell is cut to one line at the column width (13.10), so a crafted name
  cannot break the layout.
- The tree walk is bounded by Max_Depth and the `seen` set, so a faulty or malicious
  `children` map cannot loop, recurse without bound or duplicate rows (14.13, Property
  13).
- Field-value numbers are formatted, never evaluated; a long digit run in a name is
  compared structurally, never parsed, so it cannot overflow (5.6).

## Decisions

These follow the maintainer's policy for this story: where the ticket and the specs are
silent, pick the option that unblocks MOR-23, serves MOR-25 and MOR-26 and avoids
rework. Decisions Q1–Q16 and R1–R22 are settled in `requirements.md`; the table below
records the design-level choices this document adds, each open to review. A withdrawn
decision keeps its number so earlier references stay readable.

| # | Decision | Choice | Reason | Alternative |
|---|---|---|---|---|
| T1 | Crate split of the rules | Natural_Order, Group_Resolution and the Selection_Model in `view-model` over names and ids; Store_Entry, Entry_Store, sort, Icon_Table, Visible_Range, type-ahead and Template_State in `view-host` | Decision Q9; keeps Iced, entries and geometry out of `view-model` and the gesture logic where `Selection` lives | A single `template` crate (a new workspace member Requirement 1.4 forbids) |
| T2 | The Template_Renderer is two custom `Widget`s | `TemplateView` (outside the scrollable) publishes `PointerDown`, handles keys with the 8.1 gate, restores the scroll offset and reports its size; `BandBody` (the scrollable's content) tracks modifiers and double-clicks and hit-tests in content space; headers, chevrons and the scrollable are ordinary child widgets | Custom widgets are the only way to read modifiers at click time and to handle keys with the Requirement 8.1 gate; `mouse_area` exposes neither. Hit-testing inside the scrollable uses the cursor the scrollable already translated into content space, so no header height or scroll offset enters the arithmetic; both reuse the MOR-24 `advanced` feature | One widget outside the scrollable that adds the offset and subtracts the header height itself (two error-prone corrections, and the scrollbar area must be excluded by hand) |
| T3 | Selection gestures carry a resolved id, not geometry | `view-host` turns a click or key into a target id with `geometry`, then calls `selection::apply`; `view-model` holds no viewport, grid or tree knowledge | Keeps the Selection_Model pure and testable without a window (1.8, Q9); grid up/down and Page need the viewport, which only `view-host` has | Pass the Display_Order geometry into `view-model` (pulls Iced-adjacent concerns in) |
| T4 | `StoreEntry.kind` reuses `engine_core::EntryKind` | The Application builds a `StoreEntry` straight from an engine `Entry`; `File`/`Directory`/`Symlink`/`Other` map to plugin.md's file/dir/link/other | `view-host` already depends on `engine-core`; a second kind enum would be converted twice and drift from the source | A `view-host`-local `EntryKind` (needless duplication) |
| T5 | Tile dimensions per tile size and density (revised for R10) | The six width × Tile_Height pairs of the `band` component's table: `sm` 112×88 / 120×104, `md` 152×120 / 160×140, `lg` 208×168 / 220×192 (compact / comfortable) | R10 makes size and density both fix a tile. view.md names the sizes but not their pixels; each pair holds an icon, a title, a subtitle and a badge line, and the compact values remove the padding the 24 px rows remove. Fixed integers keep the Band prefix sums exact | Scale one size table by the Row_Height ratio (gives fractional pixels and blurry icon placement) |
| T6 | Template-in-scrollable substitution sizes | Vertical: 24 × Row_Height; horizontal: 640 px, each with one Render_Note | A virtualised template needs a bounded viewport (18.3); a fixed height of ~24 rows shows a useful slice without unbounding the scroll | Refuse to draw the template (a blank area is worse than a bounded one) |
| T7 | `DisplayOrder` and `BandLayout` cached in `TemplateState` | `display::build` and the `BandLayout` constructors run in `create`, `keep`, `refresh` and the `update` arms that change an input (sort, Expanded_Set, tiles per Tile_Row), never in the slot closure or the widget | Requirement 19.1/19.4 forbid per-frame sorting and grouping; the slot closure borrows the cache | Rebuild per render (fails the frame budget on 10,000 entries) |
| T8 | ~~Re-key the virtual body by a `revision` counter~~ **Withdrawn** | No re-keying | `keyed::Column` splices children only when their count changes, so a key would neither reset the scrollable nor help stateless Rows (see "Scroll restore"); T14 replaces it | — |
| T9 | Band layout as prefix offsets in whole pixels | `BandLayout` stores `tops: Vec<u32>` with `tops[n]` the content height; `band_at` and `visible_range` are binary searches (`partition_point`); no uniform-height fast path | One code path for uniform and mixed Band sequences (Q15), O(log n) per query, exact integer sums with no float drift at 10,000 Bands | Per-kind arithmetic (`y / row_height`) with a special case for grouped grids (two paths, the mixed one untested by the uniform tests) |
| T10 | Viewport and size reporting | The scrollable's `on_scroll` reports offset and size while content overflows; `TemplateView` reports its size itself when the bounds change | Iced's `notify_viewport` returns early when content fits, so a short grid would otherwise never learn its width or tiles per Tile_Row | Measure in `view` (no layout bounds there) |
| T11 | Every press first becomes `PointerDown` | `TemplateView` publishes `PointerDown` for any button or touch press inside its bounds before children see it; `Press`, `HeaderClicked` and `ChevronToggled` carry only their own effect | One place satisfies 10.3 and 9.7 for every target, including header buttons, chevrons and the scrollbar, each exactly once | Emit `RegionPressed` from each handler (easy to miss one target or report one twice) |
| T12 | `kind` label without allocation | `KindLabel<'a>` borrows the extension; `chars()` returns a stack iterator (`KindChars`); `as_static()` gives the fixed labels as `&'static str`; the comparator uses `natural::cmp_chars` over two `chars()` | Sorting by `kind` must follow the label's Natural_Order (6.5) and allocate nothing; a `&'static str` cannot hold `PDF file`, and an `EntryKind` rank would not order `PDF file` before `ZIP file` | Allocate a `String` per comparison (10,000 × log n allocations per sort) |
| T13 | Template_Scroll_Id value | `TEMPLATE_SCROLL_ID = "morph.template-body"`, a `&'static str` for `iced::widget::Id::new` | Outside `morph.view.` and distinct from `morph.filter`, `morph.path-editor`, `morph.no-focus`, `morph.cancel-operation` and `morph.dialog-name` (Q13); a unit test checks both | `Id::unique()` (cannot be named by the scroll-restore operation across rebuilds) |
| T14 | Scroll restore inside the widget, by epoch | `TemplateState` keeps a monotonic `scroll_epoch`; every deliberate scroll (12.7 clamp, 8.14 scroll-into-view, `keep`) bumps it; `TemplateView` applies `scroll_to(TEMPLATE_SCROLL_ID, offset)` to its own subtree on the first event whose epoch it has not applied, before delegating; reports carry their epoch and stale offsets are ignored | Iced 0.14 rebuilds widget state whenever the subtree moves or changes type, and a fresh scrollable starts at 0 and reports 0; applying the offset before the scrollable's first `RedrawRequested` means no 0 ever reaches `TemplateState` and no frame shows offset 0 | An application `Task` after `keep` (cannot be ordered against Iced's rebuild, and misses rebuilds the Application does not cause) |
| T15 | Duplicate ids in the store index | An id held twice resolves to its location entry, otherwise to the children list of the smallest folder Session_Id holding it | Deterministic, independent of `HashMap` order and insertion order; a faulty store cannot make two renders disagree | Last write wins (depends on call order) |
| T16 | Vertical grid moves at the edges | ↑, ↓, PgUp and PgDn clamp to the first or last Tile_Row, keeping the column by the 8.4 rule; the focus is unchanged only when it is already on that edge Tile_Row, and the selection result of 8.4/8.6/8.7/8.8 then applies | Requirement 8.18 and decision R19 settle this: a move past the edge lands on the edge Tile_Row in the kept column, not sideways to the first or last tile, and a key pressed on the edge row is a no-op. `move_target` and its `state` tests match 8.18 exactly | Keep the focus where it is on any past-the-edge move (loses the page jump to the edge row that R19 requires); jump to the first or last entry (a surprising column change) |
| T17 | Column normalisation stays in the View_Host | `display::build` applies 13.2–13.4 to every Definition, after MOR-21's converter | `ensure_name_first` moves or inserts the `name` column but does not drop a repeated one, and Rust-built Definitions (Example, fixtures, tests) bypass the converter; the rules are idempotent, so a converted Definition files no duplicate note | Trust the converter (13.3's duplicate rule and Rust-built Definitions uncovered) |
| T18 | A new `prune`, not `Selection::retain` | `selection::prune(current, order)` keeps an unselected in-order anchor or focus; MOR-22's `retain` stays unchanged and unused by templates | `retain` drops an anchor or focus that is not selected, which 7.8 now allows and Q16 keeps; changing `retain` would break its MOR-22 contract and tests (1.3 allows only additive changes besides 7.8) | Change `retain` in place |
| T19 | How the 18.7 test reaches the Frame's widget ids | Widen `FILTER_ID`, `PATH_EDITOR_ID`, `NO_FOCUS_ID` and `CANCEL_OPERATION_ID` in `crates/view-host/src/frame/ui.rs` from private `const` to `pub(crate) const`, values unchanged; `DIALOG_NAME_ID` in `frame/overlay_ui.rs` is already `pub(crate)`; the test in `template/mod.rs` compares `TEMPLATE_SCROLL_ID` against all five (R16) | Comparing against the constants the Frame passes to `widget::Id::new` checks the ids actually in use, and a later rename of a Frame id cannot leave the test comparing stale copies. `pub(crate)` stays inside `view-host`, so the public API and Requirement 1.2 are untouched; both modules are already `pub mod` in `frame/mod.rs` | Copy the five strings into the test (passes even after a Frame id changes); a `pub(crate) const FRAME_WIDGET_IDS` list in `frame/ui.rs` (a second list that a new Frame id can be left out of) |
| T20 | Shape of the keyboard range rule | A separate `SelectMode::KeyRange` for Shift+movement, with or without Ctrl, decided by the previous focus; `FocusOnly` for Ctrl+movement selects only the target when no focus is in the Display_Order; `Range` stays the pointer's Shift+click mode and keeps its 7.4 fallback to `Replace` | R13 gives the pointer and the keyboard different no-anchor rules and R17 gives every movement key one no-focus rule, and the gesture already carries a mode, so one more variant states the difference where `apply` reads it; both modes share the slice code and agree whenever an anchor is in the Display_Order | A `from_keyboard: bool` on `Gesture::Select` (a boolean beside the mode, against rust-conventions' "enums for state"); have `view-host` pre-set the anchor before calling `Range` (splits one gesture into two Selection changes) |
| T21 | ~~Ctrl+Shift with a movement key~~ **Withdrawn: settled by R17** | Ctrl+Shift+movement acts as Shift+movement (`KeyRange`), as decision R17 and Requirement 8.7 state | requirements.md now decides the combination (R17, Requirements 8.7, 8.17), so the design no longer chooses it; the number is kept so earlier references stay readable | — |
| T22 | How a rebuild reaches the template configuration, given `TemplateConfig<'a>` borrows the Definition | `TemplateState` caches an owned `TemplateSpec` (kind, columns, grid spec, sort, groups, `folders_first`) and a `TemplateMetrics` (density, tile size, `row_height`, `tile_px`), both built in `create`/`keep` from the borrowed config and the frame's density; `display::build` reads `state.config`/`state.sort`/`state.expanded`, `refresh` takes no node, and a new `set_metrics(metrics, selection)` rebuilds the Band layout on a density change through `set_metrics`; tile-size change through `keep` with the new Definition | `TemplateConfig<'a>` cannot be stored (it borrows the Definition), yet `refresh`, `keep`, a `HeaderClicked` re-sort and a density change all rebuild the Display_Order or the Band layout outside a `view` call. Density comes from `frame.settings.density` (`view_model::tokens::Density`), tile size from the node's `GridSpec::tile` (`view_model::template::TileSize`), `row_height` from `row_height_px`, `tile_px` from `band::tile_px`. Caching an owned spec plus metrics lets every rebuild run with no borrow and no plugin call (Requirements 12.9, 12.10, R20) | Pass a fresh `TemplateConfig` into `refresh`/`set_metrics` (the Application has no borrow of the Definition then, and 12.10 forbids a plugin call); recompute metrics per frame in the widget (needs the density at rebuild time, which `update` does not carry) |
| T23 | Avoiding Render_Note re-emission across store changes in one Definition | `TemplateState` keeps `emitted_notes: HashSet<NoteKey>` (a note's kind and message), seeded empty by `create` and reset by `keep` for each new Definition; `refresh` and the `HeaderClicked` rebuild file a `TemplateOutput::Note` only for a note whose key is absent, then record it | `DisplayOrder::notes` is rebuilt on every `refresh`, so without a gate a duplicate-group-id or column note would be re-filed on every store change, flooding the plugin's diagnostics; Requirement 18.5/18.8 require at most once per Definition, while still filing a note a store change first reveals (R21) | File every note of every rebuild (floods diagnostics, breaks 18.5); track notes in the Application (splits the once-per-Definition rule across two owners) |
| T24 | Deduplicating Session_Ids across every Template_Kind | `display::build` applies one `seen` set to the sorted id list of every kind — the table's and grid's location entries and the grid's groups, not only the tree walk — keeping the first occurrence in sorted order; the table and the grid dedup their sorted location ids before `group::resolve`; `sort` keeps `sort_unstable_by` and its comment is corrected to note that two entries compare `Equal` only when indistinguishable | Requirement 2.9/R22 extends the tree's first-occurrence rule to every kind, since the Selection_Model identifies entries by Session_Id (10.5) and cannot tell two Rows with the same id apart. Deduping the sorted list keeps "first in sorted order" (item-5 intent) and makes the only `Equal`-comparing entries indistinguishable duplicates, so `sort_unstable_by` stays deterministic; deduping before the sort would instead keep the listing-first entry, contradicting "first in sorted order" | Dedupe before sorting (keeps the listing-first entry, not the sorted-first one); switch `sort` to `sort_by` (a stable sort's allocation for a benefit the dedup already gives) |

## view.md write-back (Requirement 22.1)

The design carries these resolutions into `docs/specs/view.md`; MOR-25, MOR-26 and
plugin authors then read one source of truth.

| Section | Write-back |
|---|---|
| §5.3 | The Icon_Table extension rows of Requirement 4.2; `icon_for`'s expanded-folder, `dir`, `other` and `file` rules (4.1); the Link_Overlay rule: a `link` whose own lowercased extension has a row gets that icon with a half-size `link` overlay at the bottom-left, any other `link` gets the plain `Link` icon, and no link target is resolved (Q12, 4.6) |
| §6.1 (data) | Templates read host state through the Entry_Store, which holds the entries after the hidden and name-filter rules exactly as `data.entries` (R1, 2.2) and resolves any held id, children of expanded folders included (2.8); each Session_Id shows in at most one Entry_Row, the first in Display_Order, in every Template_Kind, so a faulty store cannot duplicate a Row (2.9, R22) |
| §6.1 (order) | Natural order compares Natural_Tokens: digit runs by numeric value at any length, other characters by per-character lowercasing (5.1); a digit run sorts before a non-digit character (R11, 5.7) and a token prefix first (5.8); equal names break ties by name bytes then Session_Id, so `02` precedes `2` (5.3); entries with no value sort last (R4) and folders stay first (R3) in both directions; a descending sort reverses each partition exactly, tie-breaks included (R9); the `kind` label form (Q4); a later Definition's changed `sort` replaces the user's choice (Q5) |
| §6.1 (selection and keys) | The selection and keyboard table of Requirements 7 and 8, including Ctrl+Shift+click and the Page keys (R5); a pointer Shift+click with no anchor in the Display_Order selects only the clicked entry and anchors it (R13, 7.4); a Ctrl+Shift+click with no anchor in the Display_Order adds only the clicked entry to the selection, keeps the rest and anchors and focuses it (R18, 7.12); in a grid, ↑, ↓, PgUp and PgDn clamp to the first or last Tile_Row keeping the column and leave the focus unchanged when it is already on that edge row, the selection result still applying, while ←, →, Home and End keep the focus on the first or last Entry_Row (R19, 8.18, 8.12); Shift+movement, with or without Ctrl, is decided by the previous focus: with the previous focus and the anchor shown it selects anchor..=target, with the previous focus shown and no anchor it makes the previous focus the anchor, and with no previous focus it selects only the target and anchors it (R13, R17, 8.7); Ctrl+movement without Shift moves only the focus when a focus is shown (8.8); with no focus shown, every movement key, plain, Ctrl, Shift or Ctrl+Shift, focuses the first Entry_Row (the last for End), selects only it and anchors it, whatever the previous ids and anchor (R17, 8.11); anchor and focus may be unselected (R2, 7.8); Group_Header presses leave the Selection unchanged and empty-space presses clear it (7.6, 7.11); every press, a scrollbar press included, focuses the view area, and a scrollbar press clears type-ahead, leaves the Selection unchanged and is not an empty-space press (7.11, 10.3, 9.7, R15); ← and → do nothing in a table (Q10); grid PgUp/PgDn move by whole Tile_Rows keeping the column (R12); type-ahead focuses and selects, resets at 1 s and clears on movement keys and pointer presses (Q2, 9.7); `prune` removes what left the Display_Order and the pruned Selection is reported (Q16) |
| §6.1 (state) | The Band model: a template is a sequence of fixed-height Bands (Rows and Group_Headers at the Row_Height, Tile_Rows at the Tile_Height), built for the Visible_Range plus 10 Bands of Overscan and hit-tested by Band (Q15, Requirement 11); Template_State (sort, scroll offset, Expanded_Set, type-ahead) is defined by `view-host` with create/keep/discard and held by the Application per View_Instance (Q14, 12.1); the kept offset survives widget rebuilds (12.8); a density change (through `set_metrics`) and a tile-size change (a new `GridSpec` in a new Definition, through `keep`) each rebuild the Band offsets and content height and clamp the offset; the density path keeps the Expanded_Set, Sort_State and Selection unchanged, while the tile-size path keeps the Expanded_Set subject to 12.6, applies 6.9 and prunes by 10.9, and a pure tile-size change leaves all three unchanged; an Entry_Store change rebuilds the Display_Order from the current Definition's configuration with no plugin call (12.9, 12.10, R20) |
| §6.2 | The default columns and the name-column normalisation of 13.2–13.4, applied by the host to every Definition (T17); header and Rows draw from the normalised list (13.12) |
| §6.3 | Tree depth counted from 1 to 16, a Depth-16 folder showing no chevron (R6); → on an expanded folder moves to the first child (Q3); expanding always re-lists (14.11) |
| §6.4 | Tile width × height per tile size and density, the table of Decision T5 (R10); Group_Headers at the Row_Height, each group on a new Tile_Row (Q15); the grid title fallback to the display name (Q6) |
| §6.4 (groups) | `Other` holds every ungrouped entry; an empty `groups` list sends every entry to `Other` (16.8) |
| §7 | The template-in-scrollable and second-template substitutions of Requirement 18.3/18.4 and Decision T6, added to the substitution table; the template's own scrollable id `morph.template-body`, outside the `morph.view.` namespace plugin ids map into (Q13, T13); each Render_Note of 13.2, 13.3, 16.4, 18.3 and 18.4 is filed at most once per Definition, including across Entry_Store changes while that Definition is shown, with a note a store change first reveals filed once when it appears (18.5, 18.8, R21) |
| §8 | Display_Order and Band offsets computed only when an input changes; per-frame work bounded by the Visible_Range (19.1, 19.4) |
| §8.1 | The 8 ms Display_Order and 16 ms scroll-frame measurements recorded against the targets |
| §12 | The decision log gains Q1–Q16 and R1–R22 in one line each. R13 (pointer and keyboard no-anchor rules), R15 (scrollbar press), R17 (no-focus movement keys and Ctrl+Shift as Shift), R18 (Ctrl+Shift+click with no anchor), R19 (grid moves at the first/last Tile_Row), R20 (density/tile-size and store-change rebuilds) and R22 (one Entry_Row per Session_Id in every kind) are also written into §6.1 above, and R21 (Render_Notes at most once per Definition) into §7. Q1 (value module merged with MOR-21), Q7 (separate spec folder), Q8 (TemplateSlot unchanged), Q9 (crate split), R14 (the `text_muted` on `selection` contrast test lives in the View_Host tests beside the cut-entry drawing, through the public `Palette::get` and `contrast_ratio`) and R16 (the 18.7 test checks the Frame's own id constants) are recorded there only, since they change no view.md behaviour |

## Related documents

- `docs/specs/view.md` §3.1, §5.2, §5.3, §6, §7, §8.1, §10
- `docs/specs/plugin.md` §7.1, §7.3, §9.1, §10.2, §10.3
- `docs/specs/engine.md` §4.3 (`Entry`, `EntryKind`), D5 (deterministic order)
- The view-frame spec's `design.md` (MOR-22) and the view-primitives spec's `design.md`
  (MOR-24)
