# Implementation Plan

Feature: view-templates, Jira MOR-23 "View: templates (table, tree, grid)".

## Overview

Build the pure `view-model` rule sets first (the narrowed Selection invariant,
Natural_Order, Group_Resolution, the Selection_Model with `select_all` and `prune`),
then the `view-host` template module (entry store with its id index, kind label,
icons, sort, Band layout, geometry, type-ahead, display order, `TemplateState`, and
the `TemplateView` and `BandBody` widgets), then the headless tests, performance
checks, Example, view.md write-back and the quality gates. Templates use the
`view_model::value` module merged with MOR-21 at 6a03fee as it is (Q1,
Requirement 1.5); no task copies or edits it.

The language is **Rust** (the design uses Rust signatures throughout; no language
choice is open). Each task leaves `cargo check --workspace --all-targets` green.
Sub-tasks marked `*` are optional tests; every task without `*` is implemented.

Property tasks reference a numbered property from the design's Correctness Properties
section. Each property test runs at least 100 cases and is tagged
`Feature: view-templates, Property N: <title>`.

Do not touch `crates/plugin-host/`, the View_Model schema types (`ViewNode`,
`TableSpec`, `GridSpec`, `ColumnSpec`, `ColumnAlign`, `SortSpec`, `SortDir`,
`TileSize`, `Group`, `FieldRef`, `Action`), `crates/view-model/src/value.rs` and its
`pub mod value;` line, or `crates/view-model/tests/dependency_direction.rs`
(Requirement 1.1, 1.2, 1.5). No manifest changes at all: the `iced` `advanced`
feature is already enabled in `crates/view-host/Cargo.toml` by MOR-24, and
`proptest` is already a dev-dependency of both crates (Requirement 1.4).

The task order follows the code's dependencies: the Band layout (Task 12) comes
before the geometry helpers (Task 13) because `move_target` walks a `BandLayout`,
and the types several modules exchange (`TemplateKind`, `TemplateConfig`, `RowHit`,
`Row`, `Chevron`, `DisplayOrder`) are declared in the skeleton (Task 7). The owned
`TemplateSpec` and `TemplateMetrics` (decision T22) go into `template/mod.rs` in
Task 15.1, the first task that needs them: `display::build` reads the cached spec,
and `TemplateMetrics::new` calls `band::tile_px` from Task 12.

## Tasks

- [x] 1. Narrow the `Selection` invariant (Requirement 7.8, R2)
  - In `crates/view-model/src/selection.rs`, narrow the documented invariant of
    `Selection` so the anchor and the focus may name ids that are not selected; keep
    its fields, read accessors and `retain` (with its existing test) unchanged (T18)
  - Update the MOR-22 property test in the same file (the
    `// Feature: view-frame, Property 9: Selection invariants` `proptest!` block) to
    the narrowed rule: selected ids stay unique, and the anchor and focus no longer
    have to be selected
  - `view_model::value` (`FieldValue`, `FieldType`, `FieldSet`, merged with MOR-21)
    is used as it is; this task and every later one leave `value.rs` and its
    `pub mod value;` line unchanged (Q1)
  - Confirm `cargo test -p view-model` passes
  - _Requirements: 7.8, 1.3, 1.5, R2_

- [x] 2. Natural_Order (`view_model::natural`) — Requirement 5
  - [x] 2.1 Implement `natural::cmp` and `natural::cmp_chars`
    - Read each name as Natural_Tokens: a maximal run of ASCII digits, or one
      character that is not an ASCII digit (5.1); compare token by token
    - Two digit runs: skip leading zeros on both sides, then walk the runs in step
      remembering the first differing digit; the run that ends first is smaller,
      runs that end together are ordered by that first difference; never parsed into
      an integer, so no overflow or panic for runs longer than 20 digits (5.6). Runs
      of equal value are equal (`02` and `2` tie here); the Natural_Order has no
      length tie-break, the sort's byte tie-break puts `02` first (5.3)
    - Two non-digit characters: compare `char::to_lowercase` sequences, an iterator
      comparison with no allocation, the same folding as `name_matches` (5.1, 5.2)
    - A digit run against a non-digit character: the digit run is smaller, so
      `2fast` < `alpha`, `file2` < `filea`, `1` < `_` (5.7, R11)
    - A proper token prefix is smaller, so `file` < `file2` (5.8)
    - `cmp(a, b)` is `cmp_chars(a.chars(), b.chars())`; `cmp_chars` takes two
      `char` iterators so the sort can compare the `kind` label lazily (T12)
    - Add `pub mod natural;` to `lib.rs`
    - _Requirements: 5.1, 5.2, 5.3, 5.6, 5.7, 5.8_
  - [x] 2.2 Unit tests for natural order
    - `file2 < file10`, `a < B`, `Apple` and `apple` adjacent (5.2); `02` and `2`
      equal under `cmp` (5.3); `2fast < alpha`, `file2 < filea`, `1 < _` (5.7);
      `file < file2` (5.8); a 50-digit run, empty strings, a name that is all digits,
      multi-byte characters (5.6); `cmp` and `cmp_chars` agree
    - _Requirements: 5.1, 5.2, 5.3, 5.6, 5.7, 5.8_
  - [x]* 2.3 Property test for digit-led names
    - **Property 3: A digit-led name sorts before a letter-led one**
    - **Validates: Requirements 5.7, 5.9**
    - At least 100 cases; generated tails mix digit runs, Unicode case and long
      digit runs; lives beside `natural` in `view-model`

- [x] 3. Group_Resolution (`view_model::group`) — Requirement 16
  - [x] 3.1 Implement `group::resolve`
    - `ResolvedGroup { title: String, ids: Vec<SessionId> }`
    - `resolve(displayed: &[SessionId], groups: &[Group]) -> (Vec<ResolvedGroup>, Vec<SessionId>)`
    - Takes displayed Session_Ids already in sorted order; keeps given group order and
      sorted order within each group; ignores ids naming no displayed entry; places an
      id only at its first occurrence when duplicated; produces a trailing `Other` group
      for unnamed ids; omits every empty group including `Other`; returns duplicate ids
    - Add `pub mod group;` to `lib.rs`
    - _Requirements: 16.2, 16.3, 16.4, 16.5, 16.6, 16.7, 16.8_
  - [x] 3.2 Unit tests for group resolution
    - First-occurrence rule and its Render_Note (16.4), empty-list → all `Other`
      (16.8), absent-groups → no header (16.7), groups with unnamed entries
    - _Requirements: 16.4, 16.7, 16.8_
  - [x]* 3.3 Property test for groups
    - **Property 12: Groups place every entry exactly once**
    - **Validates: Requirements 16.2, 16.3, 16.4, 16.5, 16.6, 16.11**

- [x] 4. Selection_Model (`view_model::selection`) — Requirements 7, 8, 10.7
  - [x] 4.1 Implement `SelectMode`, `Gesture`, `apply`, `select_all`
    - `SelectMode`: `Replace`, `Toggle`, `Range`, `AddRange` (pointer modes, which
      read only the anchor) and `KeyRange`, `FocusOnly` (keyboard modes, which read
      the previous focus first; R13, R17, T20)
    - `Gesture`: `Select { id, mode }`, `Clear`, `ToggleFocus`
    - `apply(current: &Selection, order: &[SessionId], gesture: Gesture) -> Selection`
    - `select_all(current: &Selection, order: &[SessionId]) -> Selection`: every
      Entry_Row, anchored on the first, focus kept when still in `order` (10.7)
    - Add the three private setters the design names; relies on the invariant
      narrowed in Task 1 (7.8)
    - `order` is Entry_Row ids in Display_Order, Group_Headers removed; gesture on id
      absent from `order` is ignored; result keeps every selected id, anchor, focus
      among `order`
    - `Range` and `AddRange` take the inclusive slice between the anchor's and the
      id's index (7.3, 7.5); with the anchor absent from `order`, `Range` degrades to
      `Replace` (7.4), and `AddRange` adds only the clicked id to the selection, keeps
      every other selected id and makes the clicked id the anchor and the focus (7.12,
      R18)
    - `KeyRange` (Shift+move, with or without Ctrl), three cases by the previous
      focus (8.7): previous focus and anchor in `order` → anchor..=id, anchor kept;
      previous focus in `order` with the anchor absent or not in `order` → the previous
      focus becomes the anchor, focus..=id; no previous focus in `order`, whatever the
      anchor → `Replace` (only the id, anchored, 8.11) (R13, R17)
    - `FocusOnly` (Ctrl+move without Shift): with a focus in `order`, moves only the
      focus, ids and anchor unchanged (8.8); with no focus in `order` → `Replace`
      (8.11, R17)
    - Group_Header presses never reach `apply` (the View_Host drops them, 7.11)
    - _Requirements: 7.1–7.10, 7.12, 8.2–8.14, 10.7, R13, R17, R18, T20_
  - [x] 4.2 Implement the Reference_Model for Property 6
    - A second, deliberately naïve implementation in the test module that rebuilds the
      id set from scratch each click; it covers pointer gestures only (`Replace`,
      `Toggle`, `Range`, `AddRange`, `Clear`), with the two no-anchor cases whatever
      the focus: a Shift+click with no anchor in `order` selects only the clicked id
      and anchors it (7.4, R13), and a Ctrl+Shift+click with no anchor in `order` adds
      the clicked id to the current ids, keeps the rest and makes the clicked id the
      anchor and the focus (7.12, R18)
    - _Requirements: 7.4, 7.10, 7.12, R13, R18_
  - [x] 4.3 Unit tests for selection gestures
    - One example per pointer gesture of 7.1–7.7; `AddRange` with no anchor in
      `order`, once with and once without other selected ids, adding only the clicked
      id, keeping the rest and anchoring and focusing it (7.12, R18);
      `Gesture::Clear` clearing ids, anchor and focus (7.6); Ctrl+click on the anchor keeping it as an unselected
      anchor (7.8); `ToggleFocus` with and without a focus (8.9); a gesture on an
      absent id leaving the Selection unchanged (7.9); `select_all`
    - One example per branch of the keyboard modes on resolved target ids (R13, R17,
      T20): `KeyRange` with focus and anchor in `order`, with a focus and no anchor
      (the previous focus becomes the anchor), and with no focus both with and without
      an anchor in `order` (only the id, anchored, 8.11); `FocusOnly` with a focus
      (ids and anchor unchanged, 8.8) and with no focus (only the id, anchored, 8.11);
      `KeyRange` with focus and anchor in `order` giving the same Selection as `Range`
      on the same id
    - The per-template keyboard moves need `move_target` and the modifier mapping, so
      they run through `TemplateState::update` in Task 16.3 (8.17)
    - _Requirements: 7.1–7.9, 7.12, 8.7, 8.8, 8.9, 8.11, 10.7, R13, R17, R18, T20_
  - [x]* 4.4 Property test for selection within Display_Order
    - **Property 5: The selection stays within the Display_Order**
    - **Validates: Requirements 7.9, 10.5**
  - [x]* 4.5 Property test for Selection_Model vs reference model
    - **Property 6: The Selection_Model matches the reference model**
    - **Validates: Requirements 7.1, 7.2, 7.3, 7.4, 7.5, 7.6, 7.8, 7.10, 7.12**
    - Pointer-only: sequences of plain, Ctrl, Shift and Ctrl+Shift clicks (including
      clicks on the anchor, and Shift and Ctrl+Shift clicks while the anchor is absent
      or not in the Display_Order) and empty-space clears, from Selections with and
      without an anchor and a focus, folded through `apply` and the Reference_Model in
      lockstep; `KeyRange`, `FocusOnly` and `ToggleFocus` are excluded and checked by
      the 8.17 tests (R13, R18)
  - [x]* 4.6 Property test for select-all
    - **Property 7: Select-all covers the Display_Order**
    - **Validates: Requirements 10.7**

- [x] 5. Selection prune (`view_model::selection::prune`) — Requirement 10.8, Q16
  - [x] 5.1 Implement `prune(current: &Selection, order: &[SessionId]) -> Selection`
    - Drops every selected id not in `order`; clears an anchor or a focus not in
      `order`; keeps an anchor or a focus still in `order` even when unselected (7.8)
    - Membership through one `HashSet` built per call, O(|order| + |ids|); pure,
      idempotent, and `prune(s, order) == s` when `s` already lies within `order`
    - A new function, not a use of `Selection::retain`, which drops an unselected
      anchor or focus; `retain` stays unchanged and unused by templates (T18)
    - _Requirements: 7.8, 10.8, Q16, T18_
  - [x] 5.2 Unit tests for prune
    - Keeps an unselected in-order focus; clears an out-of-order anchor; drops
      out-of-order ids; idempotent; unchanged input when already within `order`
    - _Requirements: 7.8, 10.8_
  - [x]* 5.3 Property test for prune
    - **Property 8: Prune keeps exactly what is still shown**
    - **Validates: Requirements 7.8, 10.8**

- [x] 6. Checkpoint — Ensure all view-model tests pass
  - Run `cargo test -p view-model`; ensure all tests pass, ask the user if questions arise

- [x] 7. Create the `view_host::template` module skeleton
  - Create `crates/view-host/src/template/mod.rs` with module declarations and a
    `//!` contract doc; the submodules are those of the design's module layout:
    `state`, `store`, `sort`, `icons`, `display`, `band`, `typeahead`, `kind`,
    `geometry`, `widget`
  - Declare the shared types later modules exchange: `TemplateKind`,
    `TemplateConfig<'a>`, `RowHit` (`Entry(SessionId)`, `GroupHeader`, `Void`) and
    `TEMPLATE_SCROLL_ID: &str = "morph.template-body"` in `mod.rs` (T13); `Row`,
    `Chevron` and `DisplayOrder` (`rows`, `entry_ids`, `columns`, `notes`) in
    `display.rs`
  - Add `pub mod template;` to `crates/view-host/src/lib.rs`
  - Confirm `cargo check -p view-host` passes
  - _Requirements: 1.8, 1.9, 18.7_

- [x] 8. Store_Entry and Entry_Store (`template::store`) — Requirement 2
  - [x] 8.1 Implement `StoreEntry`, `EntryStore`
    - `StoreEntry`: `id: SessionId`, `name: String`, `kind: EntryKind` (reuses
      `engine_core::EntryKind`), `ext: String`, `size: Option<u64>`,
      `modified: Option<i64>`, `created: Option<i64>`, `fields: FieldSet`
    - `EntryStore`: `entries: Vec<StoreEntry>`, `children: HashMap<SessionId,
      Vec<StoreEntry>>`, `cut: HashSet<SessionId>`, `index: HashMap<SessionId,
      Slot>` (`Slot::Location(usize)` or `Slot::Child { folder, at }`),
      `revision: u64` bumped by every setter
    - Methods: `entries()`, `children()`, `get()`, `contains()` (= `get().is_some()`),
      `is_cut()`, `revision()`, `set_entries()`, `set_children()`,
      `drop_children()`, `set_cut()`
    - `get(id)` returns the entry with that id, location entry or child of an
      expanded folder, in O(1), and `None` for an id the store does not hold (2.8)
    - Index maintenance: `set_entries` rebuilds it (location entries first, then each
      children list in Session_Id order of its folder, independent of `HashMap`
      order); `set_children` and `drop_children` update only the affected folder's
      ids and re-resolve any of them another list also holds
    - Duplicate ids (T15): an id held twice resolves to its location entry when it is
      one, otherwise to the children list of the smallest folder Session_Id
      holding it
    - No `VfsPath`, native path or platform handle (2.5)
    - _Requirements: 2.1, 2.2, 2.3, 2.4, 2.5, 2.8, T15_
  - [x] 8.2 Implement `FixtureStore` helpers for tests and the Example
    - Constructors for building an `EntryStore` with plain values, no plugin, no
      Lua, no filesystem
    - _Requirements: 2.6_
  - [x] 8.3 Unit tests for the store index
    - `get` finds a location entry and a child of an expanded folder; `None` for an
      unknown id and after `drop_children`; a duplicate id resolves by the T15 rule
      whatever the call order; `revision` changes on every setter
    - _Requirements: 2.8, T15_
  - [x]* 8.4 Property test for store lookup
    - **Property 14: Store lookup finds exactly the held entries**
    - **Validates: Requirements 2.8**
    - At least 100 cases of `set_entries` / `set_children` / `drop_children`
      sequences over a small id alphabet, checked against a linear-scan model

- [x] 9. Field cells and kind label (`template::kind`) — Requirement 3, Q4
  - [x] 9.1 Implement `KindLabel` and `cell_text`
    - `KindLabel<'a>`: `Folder`, `ExtFile(&'a str)`, `File`, `Link`, `Other`;
      `KindLabel::of(entry)` gives "Folder" for dir, "<EXT> file" with the extension
      uppercased per character for a file with an extension, "File" for a file
      without one, "Link", and "Other" for `Other` and, through a wildcard arm, every
      future `#[non_exhaustive]` `EntryKind` variant (Q4)
    - `as_static()` returns the fixed text of every variant but `ExtFile`;
      `chars()` returns `KindChars<'a>`, a stack iterator (the extension through
      `char::to_uppercase`, then " file"), so the comparator never allocates (T12);
      `Display` writes `chars()`
    - `cell_text(entry, field, zone) -> CellContent`: `Empty` for missing value
      (no Render_Note), `Text`, `Check` (true bool), `Badges` (list)
    - Field formatting: `name` → display name; `size` → `format::size`, empty without;
      `modified`/`created` → `format::date` with Zone, empty without; `kind` →
      `KindLabel::of(entry).to_string()` (only a visible cell allocates); `ext` →
      stored extension; `fields.<name>` → `FieldValue` formatted by type (text as-is;
      number as integer when integral < 2^53 else shortest round-trip decimal; bool as
      Check/Empty; time as date; list as Badges)
    - Every size, date, count goes through `view_model::format`
    - _Requirements: 3.1–3.8, Q4, T12_
  - [x] 9.2 Unit tests for field cells
    - `KindLabel::of`, `as_static()` and `chars()` for each kind; `report.pdf` →
      "PDF file"; integer, non-integral number, 2^53, true/false bool, time, list
      `FieldValue`s; missing value → empty with no Render_Note
    - _Requirements: 3.4, 3.6, 3.7, Q4_

- [x] 10. Icon_Table (`template::icons`) — Requirement 4
  - [x] 10.1 Implement `EntryIcon`, `icon_for` and `icon_for_extension`
    - `EntryIcon { base: IconName, link_overlay: bool }`
    - `icon_for(kind, ext, expanded) -> EntryIcon`, `link_overlay: false` unless
      stated: `FolderOpen` for expanded tree folder, `Folder` for any other dir,
      `File` for `Other` (and any future `EntryKind` variant), for a file the
      Icon_Table's icon for lowercased extension or `File` when no row
    - A link uses its **own** lowercased extension: a table row gives that icon with
      `link_overlay: true`; no row gives plain `Link` with `link_overlay: false`;
      no link target is resolved (4.6, Q12)
    - `icon_for_extension(ext) -> Option<IconName>`: lookup without allocation
      (`match` on `&str`)
    - Icon_Table maps extensions to `Image`, `Video`, `Audio`, `Archive`, `Code`,
      `Document`, `Spreadsheet`, `Presentation`, `Pdf`, `Note`, `Text`, using the
      design's extension rows
    - _Requirements: 4.1, 4.2, 4.3, 4.6, Q12_
  - [x] 10.2 Unit tests for icons
    - Every Icon_Table row and every Entry_Kind case of 4.1, including expanded tree
      folder → `FolderOpen`; both link cases of 4.6 (`a.pdf` → `Pdf` with the
      overlay; `a` and `a.xyz` → `Link` without it)
    - _Requirements: 4.5, 4.6_

- [x] 11. Entry comparator and sort (`template::sort`) — Requirements 5, 6
  - [x] 11.1 Implement `SortKey`, `compare`, `sort`
    - `SortKey<'a> { spec: &'a SortSpec, folders_first: bool }`
    - `compare(a, b, key) -> Ordering` in two steps:
      1. Partition rank, compared ascending in **both** directions and never
         reversed: with `folders_first`, 0 = dir with a value for the sort field,
         1 = dir without, 2 = other with, 3 = other without; without it, 0 = with a
         value, 1 = without (6.1, 6.3, 6.4, R3, R4)
      2. Within a partition: field value ascending (skipped when both lack one),
         then `natural::cmp` on display names, then byte order of display names,
         then Session_Id order (6.2, 5.3); for a descending sort this **whole**
         ordering, tie-breaks included, is reversed (`ord.reverse()`), so descending
         equals ascending with each partition reversed in place (6.3, 6.11, R9)
    - Field value comparison: sizes/times numerically; `kind` by its label in
      Natural_Order through `natural::cmp_chars(KindLabel::of(a).chars(),
      KindLabel::of(b).chars())` (T12); `ext` and text in natural order; numbers by
      `f64::total_cmp`; `false` before `true`; lists item-by-item in natural order
      with prefix first; cross-type order text < number < bool < time < list
    - `compare` allocates nothing
    - `sort(entries, key) -> Vec<SessionId>`: total, deterministic order via
      `sort_unstable_by`; accepts a sort field no column shows (6.10). Its comment
      states the T24 wording: `compare` returns `Equal` only when two entries share a
      Session_Id and every tie-break key, so they are indistinguishable and the
      unstable order among them cannot change the id sequence; a faulty store holding
      one Session_Id twice is the only way to get such a pair, and `display::build`
      then keeps the first in sorted order (2.9, T24)
    - _Requirements: 2.9, 5.3, 5.4, 5.5, 6.1–6.5, 6.10, 6.11, R9, T12, T24_
  - [x] 11.2 Unit tests for sorting
    - `02` before `2` and `Apple` before `apple` through the byte tie-break (5.3);
      folders first in both directions (R3); missing values last in both directions
      (6.4); descending reverses each partition exactly, tie-breaks included (6.3);
      cross-type order; `kind` ordered by label (`Folder` < `PDF file` <
      `ZIP file`) (6.5); a sort field no column shows (6.10)
    - Header-click and re-render sort rules (6.6–6.9) are `TemplateState` tests in
      Task 16.3
    - _Requirements: 5.3, 6.1–6.5, 6.10, R3, R4, R9_
  - [x]* 11.3 Property test for total order
    - **Property 1: Entry order is a total order** (full entry comparison)
    - **Validates: Requirements 5.1, 5.3, 5.4, 5.6, 6.2, 6.5**
  - [x]* 11.4 Property test for permutation invariance
    - **Property 2: Sorting does not depend on input order**
    - **Validates: Requirements 5.5**
  - [x]* 11.5 Property test for partitions and the descending sort
    - **Property 4: Partitions keep their place and descending reverses each one**
      (includes the missing-values-last rule)
    - **Validates: Requirements 6.1, 6.3, 6.4, 6.11**
    - Expected partition boundaries computed from the entries, never from the input
      order

- [x] 12. Band layout, Visible_Range and hit test (`template::band`) — Requirement 11
  - [x] 12.1 Implement `Band`, `BandLayout`, `visible_range`, `hit`,
    `scroll_into_view`, `tile_px`
    - Module `band` (`virtual` is a reserved word in Rust)
    - `Band`: `Row { row }` (table/tree Entry_Row or Group_Header), `Header { row }`
      (grid Group_Header), `Tiles { first, len }` (grid Tile_Row, `len >= 1`)
    - `BandLayout { bands, tops: Vec<u32>, entry_band, min_height }`: prefix offsets
      in whole logical pixels, `tops[n]` = content height (11.8, T9)
    - `BandLayout::rows(order, row_height)`: one Band per Row at the Row_Height,
      Group_Headers included (11.1); `BandLayout::grid(order, columns, row_height,
      tile_height)`: Group_Header Bands at the Row_Height, each group's entries
      chunked into Tile_Rows of `columns` tiles at the Tile_Height, each group on a
      new Tile_Row (11.1, 15.8, Q15). Both O(n), run only when the Display_Order or
      the tiles per Tile_Row change (11.8)
    - Accessors `len`, `band`, `top`, `height`, `content_height`,
      `band_of_entry`; `band_at(y)`: one `partition_point` binary search, the Band
      whose half-open span `[top, top + height)` holds `y`, `None` for negative,
      non-finite or ≥ content-height `y` (11.9, 11.10); `spacers(range)` (11.3)
    - `visible_range(offset, viewport, layout) -> Range<usize>`: Bands intersecting
      the clamped viewport plus `OVERSCAN = 10` on each side, clamped to the Bands
      that exist; non-finite or negative viewport treated as 0, non-finite offset as
      0, offset clamped to `[0, max(H − v, 0)]`; two binary searches (11.2, 11.5–11.7)
    - `hit(layout, order, x, y, tile_width) -> RowHit`: Entry_Row → `Entry(id)`;
      table Group_Header Row or grid `Header` → `GroupHeader` (7.11); tile under `x`
      → `Entry(id)`; beside the last tile, `x < 0` or below the last Band → `Void`
      (7.6, 11.9)
    - `scroll_into_view(layout, index, offset, viewport) -> Option<f32>`: smallest
      move that shows the Band completely, its top for a Band taller than the
      viewport, `None` when already visible (8.14)
    - `tile_px(size, density) -> (u32, u32)` for the six size × density pairs of the
      design: `sm` 112×88 / 120×104, `md` 152×120 / 160×140, `lg` 208×168 /
      220×192 (compact / comfortable) (T5, R10)
    - No uniform-height fast path; offsets compared as `f64` against the `u32` sums
    - _Requirements: 7.6, 7.11, 8.14, 11.1–11.10, 15.6, 15.8, Q15, R10, T5, T9_
  - [x] 12.2 Unit tests for the Band layout
    - `visible_range` with zero Bands, negative offset, `f32::NAN`,
      `f32::INFINITY`, offset past end, negative and non-finite viewport (11.6)
    - `tile_px` for all six size × density pairs (R10); `BandLayout::grid` starting
      each group on a new Tile_Row with its header at the Row_Height (15.8, Q15)
    - `hit` for an Entry_Row, a table Group_Header, a grid `Header`, a tile, the
      space beside the last tile and below the last Band (11.9)
    - `scroll_into_view` above, below, inside and taller than the viewport (8.14)
    - _Requirements: 8.14, 11.6, 11.9, 15.8, R10_
  - [x]* 12.3 Property test for the visible range
    - **Property 10: The Visible_Range never skips or duplicates a Band**
    - **Validates: Requirements 11.2, 11.3, 11.4, 11.5, 11.6, 11.7**
    - Uniform and mixed Band sequences (heights from `{24, 32}` and the six
      Tile_Heights), offsets including `f32::NAN`, `f32::INFINITY` and negatives
  - [x]* 12.4 Property test for the hit test
    - **Property 11: The hit test selects the one Band under the offset**
    - **Validates: Requirements 11.9, 11.10, 15.8**
    - Compares `band_at` with a linear scan; grid layouts built with
      `BandLayout::grid` from generated groups, checking every Tile_Row holds one
      group's entries only

- [x] 13. Geometry helpers (`template::geometry`) — Requirements 7, 8, 11
  - [x] 13.1 Implement `page_count`, `grid_columns`, `move_target`, `parent_of`
    - `page_count(viewport, band_height) -> usize`: Rows (table/tree, at the
      Row_Height) or Tile_Rows (grid, at the Tile_Height) that fit completely, at
      least one (8.6)
    - `grid_columns(width, tile_width) -> usize`: tiles per Tile_Row, at least one
      (15.6)
    - `Move` enum: `Up`, `Down`, `Left`, `Right`, `Home`, `End`, `PageUp`, `PageDown`
    - `move_target(layout, kind, entry_count, focus, mv, page) -> Option<usize>`
      over entry indices, so Group_Headers are never a target (8.13); with no focus,
      the last Entry_Row for `End` and the first for every other move (8.11); `None`
      with no Entry_Row; table/tree `Up`/`Down` and `PageUp`/`PageDown` by entries,
      clamped (8.2, 8.6, 8.12); grid `Left`/`Right`/`Home`/`End` by entry, clamped to
      the first/last Entry_Row (8.3, 8.5, 8.12); grid `Up`/`Down` to the same column
      of the previous/next Tile_Row or that Tile_Row's last tile (8.4); grid
      `PageUp`/`PageDown` by `page` **Tile_Rows** keeping the column by the same rule
      (8.6, R12); vertical grid moves walk the `Band::Tiles` of the `BandLayout`,
      skipping `Band::Header`, so they cross group boundaries
    - Grid edge clamp (8.18, R19, T16): when `Up`, `Down`, `PageUp` or `PageDown`
      would pass the first or last Tile_Row, the target is that first or last
      Tile_Row in the kept column (its last tile when it is shorter); the current
      index comes back unchanged only when the focus is already on that edge
      Tile_Row; the caller still applies the 8.4/8.6/8.7/8.8 selection result to it
    - `parent_of(order, entry_index) -> Option<usize>`: the parent folder of a tree
      Row at Depth ≥ 2 (14.8)
    - _Requirements: 8.2–8.6, 8.11–8.13, 8.18, 14.8, 15.6, R12, R19, T16_
  - [x] 13.2 Unit tests for geometry and keyboard moves
    - `page_count` ≥ 1, `grid_columns` ≥ 1, movement clamping (8.12), no-focus rule
      (8.11), Group_Headers skipped (8.13), grid column keep and fall-off (8.4)
    - Grid PgUp/PgDn by whole Tile_Rows keeping the column and landing on a shorter
      Tile_Row's last tile, and across a group boundary (8.6, R12)
    - Grid edge cases (8.12, 8.18, R19, T16): ← on the first tile and → on the last
      tile kept; Home and End; ↑ and PgUp past the first Tile_Row and ↓ and PgDn past
      the last Tile_Row landing on that edge Tile_Row in the kept column, or on a short
      last Tile_Row's last tile; each of the four returning the current index when the
      focus is already on that edge Tile_Row
    - `move_target` for each move of 8.2–8.6 in a table, a tree and a grid, and the
      8.11 target with no focus whatever the modifiers (R17); `parent_of` (14.8)
    - The 8.17 keyboard tests, which combine `move_target`, the modifier-to-mode
      mapping and `apply`, run through `TemplateState::update` in Task 16.3
    - _Requirements: 8.2–8.13, 8.18, 14.8, R12, R17, R19, T16_

- [x] 14. Type-ahead (`template::typeahead`) — Requirement 9
  - [x] 14.1 Implement `TypeAhead` and `search`
    - `TypeAhead { buffer: String, last: Option<Instant> }`: `push(c, now)` appends
      when < 1 s since last else restarts; `clear`; `is_active(now)`
    - `search(store, order, focus, buffer) -> Option<SessionId>`: `order` is
      `DisplayOrder::entry_ids` (tree children at every Depth included, Group_Headers
      excluded); each id resolved through `EntryStore::get`, so a shown child of an
      expanded tree folder is found and an id the store no longer holds is skipped
      (2.8, 9.3); first Entry_Row whose name starts with buffer under per-character
      lowercasing, beginning after focus for one-character buffer and at focus for
      longer, at the first Entry_Row when the focus is absent, wrapping once
    - No timer subscription; 1 s reset by comparing `Instant`s
    - _Requirements: 2.8, 9.1–9.5, 9.8_
  - [x] 14.2 Unit tests for type-ahead
    - Continues buffer typed within 999 ms, restarts at exactly 1,000 ms; wraps
      around; finds a shown child of an expanded tree folder; starts at the first
      Entry_Row when the focus is absent; `is_active` gates Space (9.6)
    - The clearing events of 9.7 are `TemplateState` tests in Task 16.3
    - _Requirements: 9.3, 9.6, 9.9_
  - [x]* 14.3 Property test for type-ahead next-match
    - **Property 9: Type-ahead finds the next match and wraps once**
    - **Validates: Requirements 9.3, 9.5**
    - Store generator covers location entries and children of expanded folders;
      compared against a naïve scan that resolves ids through `EntryStore::get`

- [x] 15. Display_Order (`template::display`) — Requirements 2, 6, 12, 13, 14, 16
  - [x] 15.1 Implement `TemplateSpec` and `TemplateMetrics` in `template/mod.rs`
    - Where the design's module layout puts them, beside `TemplateKind` and
      `TemplateConfig` (T22)
    - `pub struct TemplateSpec { kind: TemplateKind, columns: Vec<ColumnSpec>, grid:
      Option<GridSpec>, sort: Option<SortSpec>, groups: Option<Vec<Group>>,
      folders_first: bool }`: an owned copy of the active Template_Node's
      configuration, so a rebuild needs no borrow of the Definition (12.10, T22)
    - `fn from_config(cfg: &TemplateConfig<'_>) -> Self` clones the borrowed config;
      `fn tile_size(&self) -> Option<TileSize>` returns `GridSpec::tile`
      (`view_model::template::TileSize`) for a grid and `None` for a table or tree
    - `pub struct TemplateMetrics { density: Density, tile_size: Option<TileSize>,
      row_height: u32, tile_px: Option<(u32, u32)> }` with
      `fn new(density: Density, tile_size: Option<TileSize>) -> Self`: `density` is
      the Frame's `view_host::frame::state::DisplaySettings::density`
      (`view_model::tokens::Density`); `row_height` is `row_height_px(density)`;
      `tile_px` is `band::tile_px(size, density)` (Task 12) when a tile size is given,
      `None` otherwise, so the Band layout never recomputes them per frame (11.1,
      11.8, 12.9, R10, R20, T22)
    - _Requirements: 11.1, 11.8, 12.9, 12.10, R10, R20, T22_
  - [x] 15.2 Implement `display::build` and declare `TemplateState`
    - `Row`: `Entry { id, depth, chevron }` (tree only), `Group { title, count }`
    - `Chevron`: `None`, `Collapsed`, `Expanded`
    - `DisplayOrder { rows, entry_ids, columns, notes }` (declared in Task 7)
    - Declare the `TemplateState` struct in `state.rs` with the design's fields
      (`config: TemplateSpec`, `metrics: TemplateMetrics`, `sort`, `plugin_sort`,
      `offset`, `viewport`, `width`, `scroll_epoch`, `expanded`, `type_ahead`,
      `display`, `bands`, `built_from`, `emitted_notes: HashSet<NoteKey>`) and
      `type NoteKey = (RenderNoteKind, String)`, so `build` can read the cached
      config, Sort_State and Expanded_Set; Task 16.1 adds its API (T22, T23)
    - `display::build(store: &EntryStore, state: &TemplateState) -> DisplayOrder`, with
      no `node` parameter: reads `state.config`, `state.sort` and `state.expanded`
      (12.10, T22); sorts entries (`sort`); resolves groups (`group::resolve`) when
      `state.config.groups` is set; for tree walks Expanded_Set to splice each
      expanded folder's sorted children after it at next Depth; Depth 1-based, stops
      at Max_Depth = 16; applies groups to Depth 1 only in tree
    - Dedup in every Template_Kind (2.9, 14.13, R22, T24): one `seen` set of
      Session_Ids, seeded empty, consulted for every candidate Row: the table's and
      the grid's sorted location ids, the grid's group members, and the tree's walk
      across levels. It is applied to the **sorted** id list, so the occurrence kept
      is the first in sorted order; the table, like the grid, dedups its sorted
      location ids before `group::resolve`, so each id reaches at most one group; the
      same set stops a tree loop
    - Column normalisation in the View_Host for every Definition, Rust-built ones
      included (T17): inserts `name` column with weight 3 at front when a non-empty
      list has none (13.2); moves first `name` to front and drops the others when
      misplaced/repeated (13.3); uses `TableSpec::default_columns()` for empty list
      (13.4); one Render_Note each for 13.2 and 13.3; idempotent, so a Definition
      MOR-21's `ensure_name_first` already fixed files no note unless it repeats
      `name`
    - Stores the result in `DisplayOrder::columns` (empty for a grid); header,
      sort marks, widths, alignment and cells read only that list (13.12)
    - Duplicate group ids from `group::resolve` become one Render_Note per id (16.4)
    - `build` puts every note in `DisplayOrder::notes` on every build; the
      once-per-Definition rule is `TemplateState`'s `emitted_notes` gate (Task 16.1,
      18.5, 18.8, T23), not `build`'s
    - Runs only when an input changes, never per frame (19.1)
    - _Requirements: 2.9, 6.1–6.5, 12.10, 13.2–13.4, 13.12, 14.2–14.4, 14.10, 14.13,
      16.2, 16.4, 16.10, 19.1, R22, T17, T22, T23, T24_
  - [x] 15.3 Unit tests for Display_Order
    - Column normalisation (13.2–13.4) with Render_Notes, including a repeated `name`
      column after the first one is already in front (as MOR-21's converter leaves
      it): the duplicate is dropped with one Render_Note (T17); a list with `name`
      first and no repeat files no note; `DisplayOrder::columns` is what header and
      Rows read (13.12)
    - Chevron rules including Depth 16 showing no chevron and not expanding (14.2,
      14.4, 14.14); an expanded folder whose children are not in the store shows no
      child Rows (14.10); groups at Depth 1 only (16.10)
    - Duplicate Session_Ids (2.9, 14.13, R22, T24): a Session_Id repeated in a
      table's location `entries` (ungrouped, and grouped so the table's groups see the
      id once), in a grid's location `entries` (ungrouped, and grouped so the grid's
      groups see the id once) and in a tree's walk each yield one Entry_Row, the first
      in sorted order; in each grouped case that one Entry_Row sits in exactly one
      group; the expected order is built from the rules, not from the input order
    - `build` reads only the `TemplateState` (no node): changing `state.config`
      groups or columns and calling `build` again shows the change (12.10, T22)
    - In `template/mod.rs` tests: `TemplateSpec::from_config` copying every field and
      `tile_size()` for a grid and a table; `TemplateMetrics::new` giving
      `row_height_px(density)` and `band::tile_px` for each density, and `tile_px`
      `None` without a tile size (T22)
    - The 14.9 collapse rule runs in `TemplateState::update` and is tested in
      Task 16.3, not here
    - _Requirements: 2.9, 12.10, 13.2–13.4, 13.12, 14.2, 14.4, 14.10, 14.13, 14.14,
      16.10, R22, T17, T22, T24_
  - [x]* 15.4 Property test for Display_Order builds
    - **Property 13: Every build is finite and duplicate-free**
    - **Validates: Requirements 2.9, 14.4, 14.13**
    - For all Template_Kinds: `entries` lists that repeat a Session_Id and `children`
      maps that make a folder its own ancestor, with and without `groups` for the
      table and the grid; `build` terminates, yields each Session_Id in at most one
      Entry_Row, the first in sorted order, in exactly one group when groups are set,
      and for a tree no Row deeper than Max_Depth (R22, T24)

- [x] 16. Template state and messages (`template::state`, `template::mod`) — Requirements 10, 12
  - [x] 16.1 Implement the `TemplateState` API: `create`, `keep`, `set_metrics`,
    `refresh`, `discard`
    - `view-host` defines the type; the Application holds an
      `Option<TemplateState>` per View_Instance in its own model (Q14, 12.1)
    - `create(node: &TemplateConfig<'_>, store: &EntryStore, metrics:
      TemplateMetrics) -> (Self, Vec<RenderNote>)`: stores
      `TemplateSpec::from_config(node)` as `config` and `metrics`; sort from the node
      or `name` ascending (6.6); `plugin_sort` set to the node's sort (`None` when the
      node has none, 6.9); offset 0; empty Expanded_Set; empty `emitted_notes`;
      builds the cached `DisplayOrder` (`display::build(store, &state)`) and the
      `BandLayout` at `metrics.row_height` / `metrics.tile_px`, then sets
      `built_from = store.revision()` (T7, T22); returns the
      Definition's Render_Notes and records their `NoteKey`s in `emitted_notes` (18.5,
      T23)
    - `keep(&mut self, node: &TemplateConfig<'_>, store: &EntryStore, selection:
      &Selection, metrics: TemplateMetrics) -> Vec<TemplateOutput>`, in order:
      Template_Kind check, replacing `self` with a fresh state (empty
      `emitted_notes`, `config`/`metrics` from the new node) whose scroll epoch is
      the old one plus one when the kind changed (12.4, T14); rebuild the owned
      `config` with `TemplateSpec::from_config(node)` and store `metrics` (T22); reset
      `emitted_notes` to empty for the new Definition (T23); sort rule (the node's
      `sort`, or `name` ascending when it has none, replaces the Sort_State when it
      differs from `plugin_sort`, else the user's choice stays, 6.9, Q5), then
      `plugin_sort = node.sort.cloned()`, so the next `keep` compares against this
      Definition's sort, or its absence, and a sort the plugin repeats unchanged never
      re-applies over the user's choice; column
      normalisation (13.2–13.4); rebuild of Display_Order and Band layout, then
      `built_from = store.revision()`; Expanded_Set clean-up (12.6); offset clamp
      (12.7); `prune` of the Selection (10.9); a new scroll epoch (12.8, T14).
      Returns the Definition's Render_Notes as `Note` outputs, recording each key,
      plus `Selection` when `prune` changed it. Same kind keeps offset, Expanded_Set
      and type-ahead (12.2)
    - `keep` is also the tile-size path: a tile-size change is a new `GridSpec` in a
      new Definition, so the same-kind `keep` rebuilds the Band offsets and content
      height at the new Tile_Height from the new `metrics`, keeps the Expanded_Set
      subject to 12.6, applies the Sort_State rule of 6.9, prunes the Selection by
      10.9 and clamps the offset; a pure tile-size change leaves all three unchanged
      (12.2, 12.4, 12.9, 11.8, R20, T22)
    - `set_metrics(&mut self, metrics: TemplateMetrics, selection: &Selection) ->
      Vec<TemplateOutput>`, for a **density change only**: `metrics` carry the new
      density and the cached tile size from `tile_size()`; a tile-size change never
      comes this way, it goes through `keep` (above). Stores `metrics`; rebuilds
      **only** the Band layout, its Band offsets and content height
      (`BandLayout::rows` or `BandLayout::grid`), from the cached Display_Order at the
      new `row_height` / `tile_px`; keeps the Display_Order, the Expanded_Set and the
      Sort_State; leaves the Selection unchanged (no `prune`, no Selection output);
      clamps the offset by 12.7 and bumps the scroll epoch when the clamp moved it;
      no plugin call (11.8, 12.9, R20, T22)
    - `discard(self)`: consumes the state, ending the View_Instance (12.3)
    - `refresh(&mut self, store: &EntryStore, selection: &Selection) ->
      Vec<TemplateOutput>`, signature unchanged. With `store.revision() ==
      built_from` it rebuilds nothing and returns no outputs. Otherwise: rebuild the
      Display_Order and Band layout from the cached `self.config`, `self.metrics`,
      Sort_State and Expanded_Set, with no node and no plugin call (2.7, 12.10, R20,
      T22), then set `built_from = store.revision()`; remove every folder that left
      the store and every folder below it from the Expanded_Set (12.6); clamp the
      offset to
      `max(content_height − viewport, 0)` and bump the scroll epoch when the clamp
      moved it (12.7); emit `Selection(prune(selection, entry_ids))` only when it
      differs (10.8, 10.9, Q16); emit a `Note` only for each note of the rebuilt
      `DisplayOrder::notes` whose `NoteKey` is not yet in `emitted_notes`, then record
      it, so a note is filed at most once per Definition and a note a store change
      first reveals is filed when it appears (18.5, 18.8, R21, T23)
    - Accessors `expanded()` (14.12), `display()`, `bands()`, `scroll_request() ->
      (u64, f32)` for the widget (T14), `tile_size(&self) -> Option<TileSize>` (the
      cached `config.tile_size()`; it exists only to build the `TemplateMetrics` for
      the next density change through `set_metrics`, T22)
    - `TemplateState` holds no Selection, anchor or focus (12.5)
    - _Requirements: 2.7, 6.6, 6.9, 10.8, 10.9, 11.8, 12.1–12.10, 14.12, 18.5, 18.8,
      Q5, Q14, Q16, R20, R21, T7, T14, T22, T23_
  - [x] 16.2 Implement `TemplateMessage`, `TemplateOutput`, `update`
    - `ViewportReport { epoch, y, width, height }`
    - `TemplateMessage`: `PointerDown`, `Press { row: RowHit, mods, double }`,
      `HeaderClicked(FieldRef)`, `ChevronToggled(SessionId)`,
      `Key { chord, repeat, now }`, `Char { c, now }`, `Viewport(ViewportReport)`
    - `TemplateOutput`: `Selection(Selection)`, `Action(Action)`, `Expand(SessionId)`,
      `Collapse(SessionId)`, `Frame(FrameMessage)`, `Note(RenderNote)`
    - `update(msg, store, selection, captures_input) -> Vec<TemplateOutput>`:
      handles `Viewport` **before** the Captures_Input gate (10.6): a report of the
      current epoch sets the offset, a stale epoch only updates width and height
      (T14), and a width change that changes the tiles per Tile_Row rebuilds the
      grid's `BandLayout` at the cached `metrics.tile_px` (11.8, T22); then, while
      `captures_input` is true, drops every other message (10.6)
    - `PointerDown` (every press inside the template, the scrollbar included) yields
      exactly one `Frame(RegionPressed(ViewArea))` and clears the Type_Ahead_Buffer
      (10.3, 9.7, T11, R15); `Press`, `HeaderClicked` and `ChevronToggled` carry only
      their own effect; a scrollbar press is followed by no message, so it leaves the
      Selection unchanged (7.11, R15)
    - Identifies entries by Session_Id, never row index; ignores absent id (10.5);
      a gesture that changes the Selection yields exactly one `Selection` output
      (10.1)
    - Gesture dispatch: double-click → `Select { Replace }` + `Action::open` (7.7,
      10.4); click → `apply(selection, ids, mods_to_mode)`; `Press { GroupHeader }`
      → nothing (7.11); `Press { Void }` → `Gesture::Clear` (7.6); header click →
      set or reverse sort and rebuild from the cached `config` (6.7, 6.8, T22), filing
      a `Note` only for a note whose `NoteKey` is not yet in `emitted_notes`, so the
      re-sort repeats no column-normalisation note (18.5, T23); chevron toggle →
      expand with
      `Expand` (14.5, 14.11) or collapse; movement key → `move_target` + `apply`,
      then `scroll_into_view` bumping the scroll epoch (8.2–8.14), with the grid's
      ↑/↓/PgUp/PgDn edge clamp of `move_target` (8.18, R19, T16) and the modifier
      mapping Shift → `KeyRange`, Ctrl+Shift → `KeyRange`, Ctrl without Shift →
      `FocusOnly`, no modifier → `Replace` (8.7, 8.8, 8.11, R13, R17); a pointer
      Shift+click maps to `Range` and Ctrl+Shift+click to `AddRange`, whose no-anchor
      case adds only the clicked entry and anchors and focuses it (7.3–7.5, 7.12,
      R18); tree → / ← per
      14.5–14.8 and Q3 (`parent_of` for ←); ← / → in a table do nothing (8.16);
      Ctrl+Space → `ToggleFocus` (8.9); Enter → `Action::open` (8.10); auto-repeated
      Enter and Ctrl+Space ignored (8.15); type-ahead → `search` + `Select {
      Replace }` + scroll into view (9.4), Space only while active (9.6)
    - Type-ahead clearing (9.7): every `PointerDown`, every movement key of
      8.2–8.6 with or without Shift or Ctrl, and ← / → in a tree; ← / → in a table,
      Enter and Ctrl+Space leave the buffer alone
    - Collapse: remove the folder and every expanded folder below it, rebuild; apply
      the 14.9 rule (hidden ids dropped, a hidden anchor or focus moved to the folder),
      then `prune`; emit `Selection` only when it changed, then `Collapse` (14.7, 14.9,
      10.9)
    - _Requirements: 6.7, 6.8, 7.3–7.7, 7.11, 7.12, 8.2–8.16, 8.18, 9.4, 9.6, 9.7,
      10.1–10.6, 10.9, 11.8, 14.5–14.9, 14.11, 18.5, R13, R15, R17, R18, R19, T11, T14,
      T16, T22, T23_
  - [x] 16.3 Unit tests for `TemplateState`
    - Initial sort (6.6); header-click set and reverse (6.7, 6.8); `keep` applying the
      6.9 rule; `keep` with the same kind keeping offset, Expanded_Set and type-ahead
      (12.2); `keep` with a new kind giving a fresh state whose epoch is the old one
      plus one (12.4, T14); `discard` then `create` (12.3); Expanded_Set clean-up
      (12.6); offset clamp (12.7)
    - `refresh` after a store change rebuilding the Display_Order and Band layout
      from the cached `config` with no node argument: a new entry appears, the
      Definition's groups, columns and `folders_first` still apply, and no Definition
      is requested (2.7, 12.10, R20, T22); a second `refresh` with an unchanged store
      revision rebuilding nothing and returning no outputs (`built_from` set by
      `create`, `keep` and `refresh`)
    - The two-Definition sort test (6.9, Q5): `create` with sort X; `keep` with sort
      Y ≠ X applying Y; a header click choosing Z; a second `keep` with sort Y again
      keeping Z, so the second `keep` does not re-apply the old plugin sort
      (`plugin_sort` set to the node's sort by `create` and each `keep`); then a
      Definition with sort Y followed by one with no `sort`, which falls back to
      `name` ascending and records no plugin sort, and a second no-sort Definition
      keeps the user's choice
    - `set_metrics` for a density change (table, tree and grid): the Band layout is
      rebuilt at the new Row_Height / Tile_Height, while the Display_Order,
      Expanded_Set and Sort_State stay as they were, no `Selection` output is
      emitted, and the offset is clamped by 12.7 with the scroll epoch bumped only
      when the clamp moved it (11.8, 12.9, R20, T22)
    - A grid tile-size change through `keep` with a new node whose `GridSpec.tile`
      differs: the Band offsets and content height are rebuilt at the new
      Tile_Height; Expanded_Set kept subject to 12.6, Sort_State rule 6.9 applied,
      Selection pruned by 10.9 (no `Selection` output for a pure tile-size change)
      and the offset clamped by 12.7 (12.2, 12.4, 12.9, R20, T22); `tile_size()`
      returning the cached grid tile size and `None` for a table
    - The `emitted_notes` gate (18.5, 18.8, R21, T23): `create` files the
      Definition's notes once; a `refresh` after a store change that makes a
      duplicated group id's entry displayed files only that new note; further store
      changes and a `HeaderClicked` re-sort repeat no note; `keep` with a new
      Definition resets the gate, so that Definition's notes are filed again once
    - A `Viewport` report delivered and every other message dropped while
      `captures_input` is true (10.6); a stale-epoch report not overwriting the offset
      (T14)
    - `PointerDown` emitting `RegionPressed(ViewArea)` exactly once for each target,
      the scrollbar included, with `Press`/`HeaderClicked`/`ChevronToggled` adding
      none (10.3)
    - A scrollbar press (`PointerDown` with no following `Press`) emitting
      `RegionPressed(ViewArea)` once, clearing an active Type_Ahead_Buffer and
      emitting no `Selection` output (7.11, 9.7, 10.3, R15)
    - A store change and a collapse emitting the pruned Selection only when it changed
      (10.9); the 14.9 collapse rule: a collapse that hides selected entries, the
      anchor or the focus drops the hidden entries and moves a hidden anchor or focus
      to the collapsed folder before `prune` runs (14.9)
    - Tree → and ← expand, collapse and move to the parent; → on an expanded folder
      per Q3 (14.5–14.8, 14.14); ← / → in a table change nothing (8.16)
    - The 8.17 keyboard and gesture tests, each driving `TemplateState::update` with
      `Key` or `Press` messages for the table, the tree and the grid (R13, R17):
      - every key of 8.2–8.16 and 8.18, including grid PgUp/PgDn by whole Tile_Rows
        keeping the column (8.6, R12), the clamps (8.12), Group_Headers skipped (8.13),
        Ctrl+Space (8.9), Enter emitting `Action::open` for the focus (8.10),
        auto-repeated Enter and Ctrl+Space ignored and auto-repeated movement keys
        acted on (8.15), and a focus move bumping the scroll epoch when
        `scroll_into_view` moves the offset (8.14)
      - the modifier mapping: Shift → `KeyRange`, Ctrl+Shift → `KeyRange`, Ctrl
        without Shift → `FocusOnly`, no modifier → `Replace`
      - the three Shift cases of 8.7 by the previous focus: focus and anchor in the
        Display_Order (anchor..=target, anchor kept); focus with the anchor absent
        (the previous focus becomes the anchor, focus..=target); no focus, once with
        and once without an anchor (only the 8.11 target selected and anchored)
      - the same three cases with Ctrl+Shift, each giving the same Selection as Shift
      - Ctrl with a movement key and no focus, once with and once without selected
        ids and an anchor, selecting only the 8.11 target (the last Entry_Row for End,
        the first otherwise) and anchoring it (8.8, 8.11); a plain movement key with
        no focus doing the same (8.11)
      - the grid edge cases of 8.12 and 8.18 (R19, T16): ← on the first tile and → on
        the last tile, Home and End; ↑ and PgUp past the first Tile_Row and ↓ and PgDn
        past the last Tile_Row landing on that edge Tile_Row in the kept column or on
        a short Tile_Row's last tile; each of the four with the focus already on that
        edge Tile_Row keeping the focus where it is, with the selection result of 8.4,
        8.6, 8.7 or 8.8 still applied (plain, Shift and Ctrl)
      - a Shift+click (`Press` with Shift) with a focus and no anchor in the
        Display_Order selecting only the clicked entry and anchoring it, by 7.4 and
        not 8.7
      - a Ctrl+Shift+click (`Press` with Ctrl+Shift) with no anchor in the
        Display_Order, with other entries selected, adding only the clicked entry,
        keeping the rest and making it the anchor and the focus, by 7.12 (R18)
    - Type-ahead buffer cleared by a movement key, by ← and → in a tree and by
      `PointerDown`, and kept by ← and → in a table (9.7, 9.9)
    - _Requirements: 2.7, 6.6–6.9, 7.4, 7.11, 7.12, 8.2–8.18, 9.7, 9.9, 10.3, 10.6,
      10.9, 11.8, 12.2–12.7, 12.9, 12.10, 14.5–14.9, 14.14, 18.5, 18.8, Q5, R12, R13,
      R15, R17, R18, R19, R20, R21, T14, T16, T22, T23_

- [x] 17. TemplateView and BandBody widgets (`template::widget`) — Requirements 2, 11, 13–18
  - [x] 17.1 Implement the `TemplateView` and `BandBody` custom Widgets
    - **First step, before the rest of the widget is built on it:** a compile check
      that `TemplateView::update` can run `operate` on its own child subtree with
      `iced::advanced::widget::operation::scrollable::scroll_to(Id::new(TEMPLATE_SCROLL_ID),
      AbsoluteOffset { x: None, y: Some(offset) })` (an `AbsoluteOffset<Option<f32>>`)
      and reach the inner scrollable (12.8, T14)
      - It compiles: use the in-widget path below (step 1 of `update`);
        `TemplateOutput::ScrollTo` does not exist and Task 16.2's `TemplateOutput`
        stays as listed there
      - It cannot be made to compile: use the fallback, the only case in which
        `TemplateOutput::ScrollTo(f32)` is added (a contingency, not a current
        variant). The widget emits it with the kept offset when
        `applied_epoch` differs, and the Application turns it into an
        `iced::widget::operation::scroll_to(Id::new(TEMPLATE_SCROLL_ID), offset)`
        `Task` returned from `update`. The epoch scheme is unchanged: reports still
        carry their epoch and stale offsets are still ignored
      - Record in this task's record below which path was taken and why
    - Two widgets on the `advanced` feature MOR-24 already enabled (T2):
      `TemplateView` wraps `column[header, scrollable]` (table/tree) or
      `column[scrollable]` (grid), one fixed shape per Template_Kind; `BandBody` is
      the scrollable's content
    - `TemplateView::update`, per event, in order: (1) scroll restore — when its
      tree state's `applied_epoch` differs from `state.scroll_request().0` (always
      for fresh widget state), run `scroll_to(Id::new(TEMPLATE_SCROLL_ID),
      AbsoluteOffset { x: None, y: Some(offset) })` through `operate` on its own
      child subtree (or, only on the fallback path, publish `ScrollTo(offset)`) and record
      the epoch (12.8, T14);
      (2) a mouse button or touch press inside its bounds, the scrollbar included,
      publishes `PointerDown` before any child sees it (10.3, 9.7, T11, R15);
      (3) delegate to the inner element;
      (4) keys: publish `Key`/`Char` only when no child captured the event, the focus
      region is `ViewArea`, captures_input is false and `keymap::lookup(chord)` is
      None (8.1); auto-repeated movement keys pass, auto-repeated Enter and
      Ctrl+Space do not (8.15); (5) size: when the scrollable's bounds differ from
      the last reported ones, publish a `Viewport` report with the current epoch and
      the kept offset, so a short, non-overflowing grid still learns its width (T10)
    - `BandBody::update` receives the cursor already in content space; tracks
      `ModifiersChanged` and keeps the latest `Mods`; tracks double-clicks with
      `mouse::Click`; on a left press over its bounds publishes
      `Press { row: band::hit(…), mods, double }` and captures the event
    - `BandBody` reads the cursor only through `position_over` / `position_in`, never
      `land()`: the scrollable either captures a scrollbar press or passes the
      content a levitating cursor, so a scrollbar press yields no `Press`, is never
      an empty-space press and leaves the Selection unchanged (7.6, 7.11, R15)
    - Header buttons, chevron buttons, scrollable are ordinary child widgets, so
      clicks on them are captured before `BandBody`'s hit-testing (7.11)
    - `operate` on both widgets delegates to the children, so frame focus operations
      and the scroll restore traverse them
    - Task record — scroll-restore path: **in-widget `operate`**. The compile check
      passed: `TemplateView::update` runs
      `iced::advanced::widget::operation::scrollable::scroll_to::<()>(Id::new(TEMPLATE_SCROLL_ID),
      AbsoluteOffset { x: None, y: Some(offset) })` through `operate` on its child
      subtree and records the epoch, so `TemplateOutput::ScrollTo` does not exist and
      Task 16.2's `TemplateOutput` stays as listed.
    - _Requirements: 7.6, 7.11, 8.1, 8.15, 9.7, 10.3, 11.9, 12.8, R15, T2, T10, T11,
      T14_
  - [x] 17.2 Implement `render` for table/tree
    - `render(store, state, selection, node, ctx, map) -> Element` (the `TemplateSlot`
      closure calls it; Q8)
    - `column![sticky_header, scrollable(BandBody)]`; header is a row of column
      buttons built from `state.display().columns` (`HeaderClicked(field)`), sorted
      column showing `chevron-up`/`down` (13.8, 13.12); stays above scroll (13.7)
    - The scrollable has id `TEMPLATE_SCROLL_ID` (`morph.template-body`) and an
      `on_scroll` that maps to a `Viewport` report carrying the widget's epoch; the
      `BandBody` content is `column![top_spacer, visible Bands, bottom_spacer]` for
      `band::visible_range(offset, viewport, state.bands())`, spacer heights from
      `BandLayout::spacers` (11.3)
    - Each visible Entry_Row at Row_Height from `store.get(id)`: icon via
      `icon_for`, with the `link` overlay at half size at the base icon's bottom-left
      when `link_overlay` is set (4.4, Q12); cells via `cell_text` over
      `display.columns`; tree rows add Depth indent and chevron button emitting
      `ChevronToggled` (14.1–14.2)
    - A Group_Header Row at Row_Height with its title and `format::group_digits`
      count (16.9)
    - Selected rows use `selection` fill and `on_selection` text; focused row has
      one-pixel `accent` outline (13.11); a cut entry's icon, Link_Overlay and text
      in `text_muted` on selected and unselected rows (17.1, Q11)
    - Column widths share body width by weight; cells align to column `align`;
      cell text on one line cut at width (13.5, 13.10)
    - Header labels: column `label`, or `Name`/`Size`/`Modified`/`Created`/`Kind`/
      `Ext` for built-in fields, field name for `fields.<name>` (13.6)
    - _Requirements: 4.4, 11.3, 13.1–13.12, 14.1–14.2, 16.9, 17.1, 18.7, Q11, Q12_
  - [x] 17.3 Implement `render` for grid
    - The same `scrollable(BandBody)` with no header, virtualised by Band (11.4):
      a `Band::Header` at the Row_Height (Q15), a `Band::Tiles` at the Tile_Height
    - Each tile at the fixed width and Tile_Height of the cached
      `TemplateMetrics::tile_px`, which is `band::tile_px(size, density)` (T5, R10,
      T22); draws icon (with Link_Overlay, 4.4), title, optional subtitle
      (`text_muted`), optional badges; selection fill and focus outline (15.1–15.7);
      a cut entry dimmed as in 17.2 (17.1)
    - Group starts on new Tile_Row below its header (15.8)
    - Title fallback to display name when `title` field has no value (Q6)
    - _Requirements: 4.4, 11.1, 11.4, 15.1–15.8, 17.1, Q6, Q15, R10, T5_
  - [x] 17.4 Implement template-in-Definition handling
    - Analysis walk finds Template_Nodes, their depth-first order, `scrollable`
      context; first Template_Node in depth-first order draws via `render`; every
      other shows MOR-24 placeholder with Render_Note (18.4)
    - Template inside `scrollable` drawn at fixed size of substitution table with
      Render_Note: vertical → 24 × Row_Height, horizontal → 640 px (18.3, T6)
    - Application slot closure recognises first Template_Node by identity within
      Definition; `TemplateSlot` signature unchanged (`Fn(&ViewNode) -> Element`) (Q8)
    - Render_Notes of 13.2, 13.3, 16.4, 18.3, 18.4 produced at most once per
      Definition, including across Entry_Store changes while that Definition is
      shown: the 18.3 and 18.4 notes come from the once-per-Definition analysis walk,
      and the 13.2, 13.3 and 16.4 notes pass the `TemplateState` `emitted_notes` gate
      of Task 16.1, so a store change files only a note not yet filed (18.5, 18.8,
      R21, T23)
    - In `crates/view-host/src/frame/ui.rs`, widen `FILTER_ID`, `PATH_EDITOR_ID`,
      `NO_FOCUS_ID` and `CANCEL_OPERATION_ID` from private to `pub(crate)` with their
      values unchanged; nothing else in that file changes, and `pub(crate)` adds
      nothing to the crate's public API (T19)
    - Unit test in `template/mod.rs`: `TEMPLATE_SCROLL_ID` does not start with
      `morph.view.` and differs from each of
      `crate::frame::ui::{FILTER_ID, PATH_EDITOR_ID, NO_FOCUS_ID, CANCEL_OPERATION_ID}`
      and `crate::frame::overlay_ui::DIALOG_NAME_ID` (already `pub(crate)`), read from
      the constants themselves, never from copied literals (18.7, R16, T13, T19)
    - _Requirements: 18.1–18.8, Q8, Q13, R16, R21, T6, T13, T19, T23_

- [x] 18. Checkpoint — Ensure all view-host tests pass
  - Run `cargo test -p view-host`; ensure all tests pass, ask the user if questions arise

- [x] 19. Headless Simulator tests (`tests/templates.rs`) — Requirement 20
  - [x] 19.1 Render tests for table, tree, grid
    - Render a table, a tree and a grid from a `FixtureStore` at 900 × 560 in both
      themes with `iced_test::Simulator`; find entry names, column headers,
      Group_Header, `Other` header
    - _Requirements: 20.1_
  - [x] 19.2 Interaction tests for gestures
    - Click Entry_Row → observe new Selection; double-click Entry_Row → observe
      `Selection` + `Action::open`; click column header → observe changed sort;
      click tree chevron → observe `Expand`/`Collapse` output; click a Group_Header →
      observe the Selection unchanged (7.11)
    - Ctrl+Shift+click an Entry_Row while another entry is selected and no anchor is
      in the Display_Order → observe a Selection that adds only the clicked entry,
      keeps the other one and has the clicked entry as anchor and focus (7.12, R18)
    - For each of these presses observe `Frame(RegionPressed(ViewArea))` exactly once
      (10.3)
    - Use `into_messages` to drive messages through `TemplateState::update` and
      assert outputs
    - _Requirements: 7.7, 7.11, 7.12, 10.1, 10.3, 14.5, 14.7, 20.2, R18_
  - [x] 19.3 Template-in-Definition tests
    - A template fills the parent (18.2); a template inside `scrollable` draws at
      fixed size with Render_Note (18.3); a second Template_Node shows placeholder
      with Render_Note (18.4)
    - _Requirements: 18.2–18.4_
  - [x] 19.4 Run with `ICED_TEST_BACKEND=tiny-skia` as CI sets it; if Simulator
    tests cannot run in an environment, the task record says so and the pure tests
    remain the evidence (20.5)
    - Record: `ICED_TEST_BACKEND=tiny-skia cargo test -p view-host --test templates`
      passed, 13 tests, on 2026-11-28
    - _Requirements: 20.5_
  - [x] 19.5 Scroll-restore test
    - Scroll a 10,000-entry table, then rebuild the template's subtree (wrap the
      Template_Node in a new `column`, as a plugin adding a toolbar would, and call
      `keep`); observe that the first `Viewport` report after the rebuild carries the
      kept offset, not 0
    - Only if Task 17.1 recorded the fallback path (otherwise
      `TemplateOutput::ScrollTo` does not exist), the test also applies the
      `TemplateOutput::ScrollTo` output as the Application would, and checks that no
      stale-epoch report overwrites the kept offset (T14)
    - _Requirements: 12.8, T14_
  - [x] 19.6 Scrollbar-press test
    - In a 10,000-entry table with a non-empty Selection and an active
      Type_Ahead_Buffer, click the vertical scrollbar at the right edge of the body;
      observe exactly one `PointerDown` (so one `RegionPressed(ViewArea)`), no
      `Press`, an unchanged Selection and a cleared buffer after `update`
    - _Requirements: 7.11, 9.7, 10.3, R15_

- [x] 20. Contrast test for cut entries — Requirement 17.2
  - In the `#[cfg(test)]` module of `crates/view-host/src/template/widget.rs`, beside
    the cut-entry drawing tests, assert `text_muted` on `selection` at 4.5:1 or more
    in the light and the dark bundled themes: colours read through the public
    `view_model::palette::Palette::get` on the palettes `view-host` already parses,
    ratio computed by the public `view_model::tokens::contrast_ratio` (17.2, R14)
  - `crates/view-model/src/palette.rs` and its existing contrast test stay unchanged;
    `view-model` gains no code for this check (1.3, R14)
  - _Requirements: 1.3, 17.2, Q11, R14_

- [x] 21. Performance checks (ignored, release) — Requirements 19.2, 19.3
  - [x] 21.1 Add `display_order_10000_under_budget`
    - Build Display_Order of a 10,000-entry `FixtureStore` in ≤ 8 ms (19.2)
    - `#[ignore]`, run with `cargo test -p view-host --release -- --ignored`
    - Record median in `tasks.md`
    - _Requirements: 19.2_
  - [x] 21.2 Add `scroll_frame_10000_under_budget`
    - Build, lay out and draw one scroll frame of a 10,000-entry table, tree and
      grid through headless renderer at several offsets in ≤ 16 ms (19.3)
    - Use `UserInterface` path the MOR-24 layout check uses
    - `#[ignore]`, record median in `tasks.md`
    - _Requirements: 19.3_

- [x] 22. Example (`examples/frame.rs`) — Requirement 21
  - Extend the existing frame example:
    - Show a table, tree or grid from a `FixtureStore` in the View_Area
    - Keys to switch between templates, turn groups on/off, load 10,000-entry store;
      document keys in header comment
    - Hold the Selection and an `Option<TemplateState>` the way MOR-25 will:
      `TemplateState::create(node, store, metrics)` for the first Template_Node,
      `keep(node, store, selection, metrics)` for every later Definition (switching
      templates or groups), `refresh(store, selection)` after each store change,
      `discard` when the Example's fixture location is replaced (Q14)
    - Build the metrics as the design's Application sketch does:
      `TemplateMetrics::new(frame.settings.density, cfg.grid.map(|g| g.tile))` before
      `create` and `keep`; after a frame message that changes the density, apply the
      frame change first, then call
      `state.set_metrics(TemplateMetrics::new(frame.settings.density,
      state.tile_size()), &selection)` and apply its outputs (11.8, 12.9, R20, T22)
    - If Task 17.1 recorded the fallback scroll-restore path, turn each
      `TemplateOutput::ScrollTo(offset)` into an
      `iced::widget::operation::scroll_to(Id::new(TEMPLATE_SCROLL_ID), offset)` `Task`
      returned from `update` (T14)
    - Apply every Selection the template emits, pruned ones included, and update
      Frame's selection summary; file `Note` outputs
    - Answer tree's list request by putting folder's fake children into store
    - Answer Cut by marking selected entries as cut
    - Echo every `host.open` action and list request to stdout
  - Build with `cargo build -p view-host --example frame`. Do not run here: it opens
    a window
  - _Requirements: 12.9, 12.10, 21.1–21.4, R20, T14, T22_

- [x] 23. view.md write-back — Requirement 22.1
  - Edit `docs/specs/view.md` per the design's write-back table, each row in the
    section it names:
    - §5.3: Icon_Table rows (4.2); expanded-folder, `dir`, `other` and `file`
      rules (4.1); the Link_Overlay rule from the link's own extension, no target
      resolved (Q12, 4.6)
    - §6.1 (data): Entry_Store holds entries after the hidden and name-filter rules
      as `data.entries` does (R1, 2.2) and resolves any held id, expanded children
      included (2.8); each Session_Id shows in at most one Entry_Row, the first in
      Display_Order, in every Template_Kind (2.9, R22)
    - §6.1 (order): Natural_Tokens, digit runs by value at any length, per-character
      lowercasing (5.1); digit run before non-digit (R11, 5.7); prefix first (5.8);
      byte then Session_Id tie-break, `02` before `2` (5.3); missing values last
      (R4); folders first both directions (R3); descending reverses each partition
      exactly (R9); the `kind` label form (Q4); a changed plugin `sort` replaces the
      user's choice (Q5)
    - §6.1 (selection and keys): the selection and keyboard table of Requirements 7
      and 8 incl. Ctrl+Shift+click and Page keys (R5); a pointer Shift+click with no
      anchor shown selects only the clicked entry and anchors it (R13, 7.4); a
      Ctrl+Shift+click with no anchor shown adds only the clicked entry, keeps the
      rest and anchors and focuses it (R18, 7.12); in a grid, ↑, ↓, PgUp and PgDn
      clamp to the first or last Tile_Row keeping the column and leave the focus
      unchanged when it is already on that edge row, the selection result still
      applying, while ←, →, Home and End keep the focus on the first or last
      Entry_Row (R19, 8.18, 8.12);
      Shift+movement, with or without Ctrl, decided by the previous focus (R13, R17,
      8.7); Ctrl+movement without Shift moves only the focus when one is shown (8.8);
      with no focus shown every movement key focuses, selects and anchors the 8.11
      target (R17, 8.11); unselected anchor/focus (R2, 7.8); Group_Header presses
      unchanged, empty space clears (7.6, 7.11); every press, a scrollbar press
      included, focuses the view area, and a scrollbar press clears type-ahead,
      leaves the Selection unchanged and is not an empty-space press (7.11, 9.7,
      10.3, R15); ← / → do nothing in a table (Q10); grid
      PgUp/PgDn by whole Tile_Rows keeping the column (R12); type-ahead focuses and
      selects, resets at 1 s, clears on movement keys and pointer presses (Q2, 9.7);
      `prune` and the reported pruned Selection (Q16)
    - §6.1 (state): the Band model with 10 Bands of Overscan (Q15, Requirement 11);
      Template_State defined by `view-host` with create/keep/discard and held by the
      Application per View_Instance (Q14, 12.1); the kept offset survives widget
      rebuilds (12.8); a density change (through `set_metrics`) and a tile-size
      change (a new `GridSpec` in a new Definition, through `keep`) each rebuild the
      Band offsets and content height and clamp the offset; the density path keeps the
      Expanded_Set, Sort_State and Selection unchanged, while the tile-size path keeps
      the Expanded_Set subject to 12.6, applies 6.9 and prunes by 10.9, and a pure
      tile-size change leaves all three unchanged; an Entry_Store
      change rebuilds the Display_Order from the
      current Definition's configuration with no plugin call (12.9, 12.10, R20)
    - §6.2: default columns and the name-column normalisation of 13.2–13.4 applied by
      the host to every Definition (T17); header and Rows from the normalised list
      (13.12)
    - §6.3: tree depth 1–16, Depth-16 folder without chevron (R6); → on expanded
      folder (Q3); expanding always re-lists (14.11)
    - §6.4: tile width × height per tile size and density (T5, R10); Group_Headers at
      the Row_Height, each group on a new Tile_Row (Q15); grid title fallback (Q6)
    - §6.4 (groups): `Other` holds every ungrouped entry; an empty `groups` list
      sends every entry to `Other` (16.8)
    - §7: template-in-scrollable and second-template substitutions (18.3, 18.4, T6);
      the template's own scrollable id `morph.template-body` outside `morph.view.`
      (Q13, T13); each Render_Note of 13.2, 13.3, 16.4, 18.3 and 18.4 filed at most
      once per Definition, across Entry_Store changes too, with a note a store change
      first reveals filed once when it appears (18.5, 18.8, R21)
    - §8: Display_Order and Band offsets computed only when an input changes;
      per-frame work bounded by the Visible_Range (19.1, 19.4)
    - §8.1: the 8 ms Display_Order and 16 ms scroll-frame measurements recorded
      against the targets (from Task 21)
    - §12: decision log gains Q1–Q16 and R1–R22 in one line each; R13, R15, R17,
      R18, R19, R20 and R22 are also written into §6.1 above, and R21 into §7; Q1,
      Q7, Q8, Q9, R14 (contrast test in the View_Host beside the cut-entry drawing)
      and R16 (the 18.7 test checks the Frame's own id constants) are recorded there
      only
  - Bump "Last updated"; change no other section
  - _Requirements: 22.1, R18, R19, R20, R21, R22_

- [x] 24. Final checkpoint — quality gates — Requirement 23
  - Run `cargo fmt --all -- --check`,
    `cargo clippy --workspace --all-targets -- -D warnings` and
    `cargo test --workspace --locked` on this host, and record the observed result
  - On a Linux host, run Windows through `node tests/windows/windows-test.mjs test`
    (never with `--trash`). It tests the pushed commit, so commit and push only with
    the user's go-ahead. Fallback is `tests/vm/windows/vm.sh test`
  - On a Windows host, plain `cargo` is the Windows run (AGENTS.md)
  - Do not run the Recycle Bin group: this story changes no Windows trash code
  - Confirm `git diff --stat 6a03fee` shows no change under `crates/plugin-host/`,
    to `crates/view-model/tests/dependency_direction.rs`, to
    `crates/view-model/src/value.rs` or its `pub mod value;` line, or to any
    `Cargo.toml` (Iced `advanced` is already enabled, 1.4); that changes under
    `crates/view-model/` are limited to the new `natural.rs` and `group.rs`, the
    `selection.rs` additions with the narrowed invariant (7.8), and their `lib.rs`
    lines (1.1–1.5, R14); and that the only change to
    `crates/view-host/src/frame/ui.rs` is widening `FILTER_ID`, `PATH_EDITOR_ID`,
    `NO_FOCUS_ID` and `CANCEL_OPERATION_ID` to `pub(crate)` with their values
    unchanged (18.7, R16, T19)
  - Ensure all tests pass, ask the user if questions arise
  - _Requirements: 23.1–23.4_

## Performance record (tasks 21.1, 21.2)

Observed on 2026-11-28 on the developer's Windows machine with
`cargo test -p view-host --release --test template_performance -- --ignored --nocapture`:

- Display_Order 10,000 entries median: 5.94 ms (target ≤ 8 ms)
- Scroll frame 10,000 entries median: 0.66 ms (target ≤ 16 ms)

Runs vary with machine load and power state; the review measured 2.73 ms and
0.24 ms medians for the same tests. Every run is within budget. An earlier run
while the laptop was on battery and the machine was busy measured 10.3 ms,
which is why the tests are ignored by default and recorded from an idle run.

## Final checkpoint record (task 24)

Observed on 2026-11-28 on the developer's Windows machine (plain `cargo` is the
Windows run per AGENTS.md):

| Command | Observed result |
|---|---|
| `cargo fmt --all -- --check` | Passed, exit 0, no output |
| `cargo clippy --workspace --all-targets -- -D warnings` | Passed, exit 0. Cargo printed pre-existing `unused_dependencies` manifest warnings for `engine-platform-linux` and `app`; no rustc or clippy lint failed |
| `cargo test --workspace --locked` | Passed, exit 0; 74 `test result: ok` lines, no failures |
| Windows run | This host is Windows; the three commands above are the Windows run |
| Linux CI run | Not yet pushed |

Diff checks against `6a03fee`:

- No change under `crates/plugin-host/`, to
  `crates/view-model/tests/dependency_direction.rs`, to
  `crates/view-model/src/value.rs` or its `pub mod value;` line, or to any
  `Cargo.toml`.
- Changes under `crates/view-model/` are limited to `natural.rs`, `group.rs`, the
  `selection.rs` additions with the narrowed invariant, and the two `lib.rs`
  module lines.
- `frame/ui.rs` widens `FILTER_ID`, `PATH_EDITOR_ID`, `NO_FOCUS_ID` and
  `CANCEL_OPERATION_ID` to `pub(crate)` with their values unchanged. It also maps
  `Home`, `End`, `PageUp`, `PageDown` and `Space` in `chord_from_iced`; the task
  text expected only the widening, but Requirements 8.5–8.8 need those keys and
  `chord_from_iced` lives in this file. `frame/keymap.rs` gains the matching
  `KeyName` variants.

## Review round 1 (2026-11-28)

Blocking findings fixed:

- **B1 — → on an expanded folder without children took the next sibling.** `move_to_first_child` now requires the next row's depth to be greater than the parent's before selecting it, so an empty or not-yet-listed folder does nothing (Q3, Requirement 14.6). Regression tests cover both halves: `tree_right_on_an_expanded_folder_without_children_does_nothing` and `tree_right_on_an_expanded_folder_moves_to_the_first_child`.
- **B2 — tree type-ahead cleared on every key.** The buffer is now cleared by movement keys and by the tree's ← / → only, not by every key in a tree, so `Key` + `Char` accumulation works. `tree_type_ahead_accumulates_characters` drives the widget's `Key` then `Char` order.
- **Kind-change `keep` was discarding the fresh state.** While adding the missing kind-change test, `keep` was found to build a fresh state and return without assigning it to `self`; it now does `*self = fresh`, so switching between table, tree and grid actually replaces the state. `keep_with_a_new_kind_starts_a_fresh_state` covers the epoch and reset fields.

Should-fix findings:

- Added the tests task 16.3 claimed: `set_metrics`, kind-change `keep`, grid tile-size change through `keep`, `refresh` with cached groups, Expanded_Set clean-up, the store-change-revealed note filed once, the captured-input `Viewport` report, `Enter → Action::open`, both Q3 halves, and tree type-ahead.
- Task 19.1's both-theme claim is now true: `templates_render_in_the_dark_theme` renders the table with `assets.dark`.
- The grid title fallback now covers `CellContent::Check` as well as `Empty`; `a_bool_grid_title_falls_back_to_the_display_name` covers it.
- `icons.rs` now cites `view.md §12 Q12`.

The Linux / Windows-VM gate is still external: the Windows dev machine is green, and Bitbucket Pipelines runs Linux on the pushed branch.

Round 2 (approved) left one non-blocking coverage nit: a direct gesture test for
`→` on a depth-16 folder. `tree_right_on_a_depth_sixteen_folder_does_nothing`
now asserts the row is at `MAX_DEPTH` with `Chevron::None` and that `→` emits no
output and does not expand.

## Manual verification (developer)

These checks need a person at a desktop (Requirement 23.4). Run
`cargo run -p view-host --example frame` and record for each item whether it appeared
with the layout and keyboard behaviour this document describes:

- Each template (table, tree, grid) draws with correct columns, tiles, groups
- Selection gestures (click, Ctrl+click, Shift+click, double-click) behave correctly
- Keyboard navigation (arrows, Home, End, Page, Enter) behaves correctly
- Type-ahead finds matching entries and wraps
- Tree expansion/collapse works, ← moves to parent, → on expanded folder moves to
  first child, Depth 16 folders show no chevron
- Cut entries appear dimmed on selected and unselected rows
- Switching templates, toggling groups, loading 10,000 entries work

Result: _to be filled by the developer_

## Notes

- Sub-tasks marked `*` are optional and can be skipped for a faster MVP; running all
  tasks skips them.
- Each property test runs at least 100 cases and is tagged
  `Feature: view-templates, Property N: <title>`.
- Tasks reference specific requirements for traceability.
- The quality-gate task records real output; never report a gate as passing unless
  it was observed (hackathon.md claims policy).
- `view_model::value` is used as merged with MOR-21 at 6a03fee; no task copies or
  edits it (Q1, Requirement 1.5).
- No code touches `crates/plugin-host/`, the schema types, or the dependency-direction
  test (Requirement 1).
- The `advanced` feature on `iced` is already enabled by MOR-24 and `proptest` is
  already a dev-dependency; no manifest changes at all (Requirement 1.4).
- Property numbers follow the design's Correctness Properties: 1, 2, 4 (Task 11),
  3 (Task 2), 5–7 (Task 4), 8 (Task 5), 9 (Task 14), 10, 11 (Task 12), 12 (Task 3),
  13 (Task 15), 14 (Task 8). Properties 3, 5–8 and 12 live in `view-model`.
  Property 6 is pointer-only (plain, Ctrl, Shift and Ctrl+Shift clicks, the
  no-anchor cases of 7.4 and 7.12 included, and empty-space clears); the keyboard modes `KeyRange` and `FocusOnly` are checked by
  the Task 4.3 branch examples and the Task 16.3 tests of Requirement 8.17 (R13).

## Task Dependency Graph

```json
{
  "waves": [
    { "id": 0, "tasks": ["1"] },
    { "id": 1, "tasks": ["2.1"] },
    { "id": 2, "tasks": ["2.2"] },
    { "id": 3, "tasks": ["2.3"] },
    { "id": 4, "tasks": ["3.1"] },
    { "id": 5, "tasks": ["3.2"] },
    { "id": 6, "tasks": ["3.3"] },
    { "id": 7, "tasks": ["4.1"] },
    { "id": 8, "tasks": ["4.2"] },
    { "id": 9, "tasks": ["4.3"] },
    { "id": 10, "tasks": ["4.4"] },
    { "id": 11, "tasks": ["4.5"] },
    { "id": 12, "tasks": ["4.6"] },
    { "id": 13, "tasks": ["5.1"] },
    { "id": 14, "tasks": ["5.2"] },
    { "id": 15, "tasks": ["5.3"] },
    { "id": 16, "tasks": ["6"] },
    { "id": 17, "tasks": ["7"] },
    { "id": 18, "tasks": ["8.1"] },
    { "id": 19, "tasks": ["8.2"] },
    { "id": 20, "tasks": ["8.3"] },
    { "id": 21, "tasks": ["8.4"] },
    { "id": 22, "tasks": ["9.1"] },
    { "id": 23, "tasks": ["9.2"] },
    { "id": 24, "tasks": ["10.1"] },
    { "id": 25, "tasks": ["10.2"] },
    { "id": 26, "tasks": ["11.1"] },
    { "id": 27, "tasks": ["11.2"] },
    { "id": 28, "tasks": ["11.3"] },
    { "id": 29, "tasks": ["11.4"] },
    { "id": 30, "tasks": ["11.5"] },
    { "id": 31, "tasks": ["12.1"] },
    { "id": 32, "tasks": ["12.2"] },
    { "id": 33, "tasks": ["12.3"] },
    { "id": 34, "tasks": ["12.4"] },
    { "id": 35, "tasks": ["13.1"] },
    { "id": 36, "tasks": ["13.2"] },
    { "id": 37, "tasks": ["14.1"] },
    { "id": 38, "tasks": ["14.2"] },
    { "id": 39, "tasks": ["14.3"] },
    { "id": 40, "tasks": ["15.1"] },
    { "id": 41, "tasks": ["15.2"] },
    { "id": 42, "tasks": ["15.3"] },
    { "id": 43, "tasks": ["15.4"] },
    { "id": 44, "tasks": ["16.1"] },
    { "id": 45, "tasks": ["16.2"] },
    { "id": 46, "tasks": ["16.3"] },
    { "id": 47, "tasks": ["17.1"] },
    { "id": 48, "tasks": ["17.2"] },
    { "id": 49, "tasks": ["17.3"] },
    { "id": 50, "tasks": ["17.4"] },
    { "id": 51, "tasks": ["18"] },
    { "id": 52, "tasks": ["19.1"] },
    { "id": 53, "tasks": ["19.2"] },
    { "id": 54, "tasks": ["19.3"] },
    { "id": 55, "tasks": ["19.5"] },
    { "id": 56, "tasks": ["19.6"] },
    { "id": 57, "tasks": ["19.4"] },
    { "id": 58, "tasks": ["20"] },
    { "id": 59, "tasks": ["21.1"] },
    { "id": 60, "tasks": ["21.2"] },
    { "id": 61, "tasks": ["22"] },
    { "id": 62, "tasks": ["23"] },
    { "id": 63, "tasks": ["24"] }
  ]
}
```
