# Requirements Document

Feature: view-templates, Jira MOR-23 "View: templates (table, tree, grid)".

## Introduction

MOR-23 delivers `docs/specs/view.md` slices V3 and V4 and requirements V-011, V-012
and V-013. It covers:

- **Data binding** (view.md §6.1): a template reads the folder's entries, and the
  children of expanded tree folders, from an entry store the Application fills. The
  plugin passes configuration only (columns, fields, groups), never rows.
- **Field references and formatting**, **entry icons** with the link overlay (view.md §5.3) and
  **sorting** in natural, case-insensitive order (view.md §6.1, D11, engine.md D5).
- **Selection and keyboard**: every gesture of the view.md §6.1 table plus
  type-ahead, as a pure selection model whose results the template reports to the
  host, which owns the selection (plugin.md §10.3).
- **Virtualisation**: row heights fixed by density and tile dimensions fixed by tile
  size and density; a template is a sequence of fixed-height Bands (rows, group
  headers, tile rows), and only the visible Bands plus 10 above and below are built
  (view.md D3).
- **Template state per view instance**: sort, scroll offset, expanded folders, defined
  by `view-host` and held by the Application.
- **The three templates**: table (§6.2), tree (§6.3) and grid (§6.4), and **groups**
  with the trailing `Other` group (D6).
- **Cut entries** drawn dimmed when the host marks them.

Everything is drawn by `view-host` from plain state. The decisions (order, groups,
selection, visible range, type-ahead, icons) are pure functions without Iced types, so
they are tested without a window. `view-host` lists no folder: expanding a tree folder
emits a request that MOR-25 answers.

This spec has its own folder, `.kiro/specs/view-templates/`, instead of new tasks in
the closed `.kiro/specs/view-frame/` spec (MOR-22). That was the maintainer's
decision (Q7), and this spec fulfils the ticket's "add the V3 and V4 tasks" item.

**Goal of this story.** The templates behave like a real file explorer, whatever the
folder size: correct selection, keyboard, sorting, grouping and tree expansion,
smooth scrolling over 10,000 entries, and the right elements in the right places,
styled only through tokens. Visual fine-tuning (exact spacing, hover effects,
animation) is not a goal; the integration story does it. The requirements below
therefore fix structure, behaviour, text and performance, not pixel appearance.

**Working constraints.** The work happens on branch
`feature/MOR-23-view-templates-table-tree-grid`, based on `origin/main` 6a03fee,
which contains MOR-22 (view-frame), MOR-24 (view-primitives) and MOR-21 (Lua to
`ViewNode` conversion, actions and scrapers). MOR-21 builds every template type
MOR-23 reads, and it added `view_model::value`, whose `FieldValue` and `FieldSet`
are the scraped value types that templates format and sort. This story uses the
`view_model::value` module merged with MOR-21 and does not change it (decision Q1).
It also leaves `plugin-host`, the template schema types and
`crates/view-model/tests/dependency_direction.rs`, which MOR-21 extended with the
`plugin-host` → `view-model` rules, untouched (Requirement 1). The MOR-24 `TemplateSlot` type
(`dyn Fn(&'a ViewNode) -> Element<'a, M>`) is used as it is (decision Q8).

Out of scope: thumbnails and the `image` primitive (V-019); column resizing,
watching expanded tree folders and the periodic roots refresh (V-021); the context
menu (V-018); listing a folder when it is expanded, applying the selection to the
plugin, select-all wiring and showing templates in the real app (MOR-25); building
`default-explorer` and `notes` on templates (MOR-26); converting Lua into `ViewNode`
(MOR-21); visual polish (integration story).

## Glossary

- **View_Model**: the crate `crates/view-model`.
- **View_Host**: the crate `crates/view-host`.
- **Plugin_Host**: the crate `crates/plugin-host`.
- **Engine_Core**: the crate `crates/engine-core`.
- **Frame**: the window frame drawn by `view_host::frame` (MOR-22).
- **Frame_State**: `view_host::frame::state::FrameState`.
- **Focus_Region**: `view_host::frame::state::FocusRegion`, the region that holds the frame's focus ring (`Sidebar`, `PathBar` or `ViewArea`).
- **View_Area**: `view_host::view_area::ViewArea`, the MOR-24 view-area session object.
- **Template_Slot**: `view_host::view_area::TemplateSlot`, the callback the View_Area calls to draw a Template_Node (MOR-24).
- **Application**: whatever embeds the View_Host, fills the Entry_Store and answers Template_Outputs; MOR-25 in the product, the Example in this story.
- **Definition**: a `view_model::node::ViewNode` tree returned by the active view.
- **Template_Node**: a `ViewNode::Table`, `ViewNode::Tree` or `ViewNode::Grid`.
- **Template_Kind**: one of `table`, `tree` or `grid`.
- **Template_Renderer**: the View_Host code that draws a Template_Node and turns pointer and key input on it into Template_Outputs; it is reached through the Template_Slot.
- **Session_Id**: `view_model::action::SessionId`, the host-issued opaque id of an entry.
- **Entry_Kind**: the kind of a Store_Entry: `file`, `dir`, `link` or `other`, as in plugin.md §7.1.
- **Store_Entry**: one entry as a template sees it: Session_Id, display name, Entry_Kind, extension, optional size, optional modified and created times in Unix epoch milliseconds, and its Field_Set. The fields mean what the plugin.md §7.1 entry table says.
- **Entry_Store**: the plain data the Application fills and the Template_Renderer reads: the location's visible Store_Entries in listing order, the visible children of each expanded folder keyed by the folder's Session_Id, and the set of Session_Ids marked cut. It resolves any Session_Id it holds to that Store_Entry (Requirement 2.8).
- **Fixture_Store**: an Entry_Store built in a test or in the Example, without a plugin or a filesystem.
- **Field_Ref**: `view_model::field::FieldRef`: `name`, `size`, `modified`, `created`, `kind`, `ext` or `fields.<name>`.
- **Field_Value**: one scraped value: text, number, bool, time or list (plugin.md §9.1); `view_model::value::FieldValue`, merged with MOR-21.
- **Field_Set**: an entry's scraped values keyed by field name; `view_model::value::FieldSet`, merged with MOR-21.
- **Formatter**: the functions of `view_model::format` (`size`, `count`, `group_digits`, `date`).
- **Zone**: the `view_model::format::ZoneOffsets` the Application gives for dates; UTC when none is given.
- **Sort_State**: the `view_model::template::SortSpec` (field and direction) a template currently sorts by.
- **Natural_Order**: the name comparison of Requirement 5.
- **Display_Order**: the sequence of Rows a template shows, after sorting, grouping and tree expansion.
- **Row**: one Entry_Row or one Group_Header in the Display_Order.
- **Entry_Row**: a Row that shows one Store_Entry: a table or tree row, or a grid tile.
- **Group_Header**: a Row that shows a group's title and count.
- **Tile_Row**: one horizontal line of grid tiles.
- **Band**: one unit a template virtualises and hit-tests: in a table or tree, one Row; in a grid, one Group_Header or one Tile_Row.
- **Band_Height**: the fixed height of a Band: the Row_Height for a table or tree Row and for every Group_Header, and the Tile_Height for a Tile_Row (decision Q15).
- **Tile_Height**: the fixed tile height that the Template_Node's tile size (`sm`, `md` or `lg`) and the current density together give in the design; the tile width is fixed the same way (decision R10).
- **Selection**: `view_model::selection::Selection`: the selected Session_Ids, an anchor and a focus. The Application holds it; the template reads it and proposes changes.
- **Gesture**: one pointer press or key press that the Selection_Model applies.
- **Selection_Model**: the pure function that maps a Selection, a Display_Order and a Gesture to the next Selection.
- **Reference_Model**: a deliberately simple second implementation of the Selection_Model rules, used only by the property test of Requirement 7.10.
- **Type_Ahead_Buffer**: the text typed for type-ahead, with the instant of its last character.
- **Template_State**: the per-View_Instance template state that the View_Host defines and the Application holds in its model: Sort_State, scroll offset, expanded folders and Type_Ahead_Buffer (decision Q14).
- **View_Instance**: one active view on one location; it begins when the Application starts a new location or view and ends at the next such start.
- **Expanded_Set**: the Session_Ids of the tree folders that are expanded.
- **Depth**: a tree Row's level; Entry_Rows of the location itself have Depth 1, their children Depth 2, and so on.
- **Max_Depth**: 16, the deepest Depth a tree shows.
- **Row_Height**: `view_model::tokens::row_height_px` of the current density: 24 px compact, 32 px comfortable.
- **Overscan**: 10 Bands built above and 10 below the viewport.
- **Visible_Range**: the half-open range of Band indices the template builds for a scroll offset and viewport height.
- **Natural_Token**: one unit the Natural_Order compares: a maximal run of ASCII digits, or one character that is not an ASCII digit.
- **Other_Group**: the trailing group, titled `Other`, that holds every entry no plugin group placed.
- **Group_Resolution**: the pure function that turns a template's groups and the displayed entries into the groups the template shows.
- **Icon_Table**: the View_Host table from file extension to `view_model::icon::IconName`.
- **Link_Overlay**: the `link` icon drawn at reduced size over a corner of an entry's base icon, as the design places it (view.md §5.3, decision Q12).
- **Template_Scroll_Id**: the Iced widget id of a template's internal scrollable (decision Q13).
- **Template_Output**: what the Template_Renderer asks the Application to do after an input: apply a new Selection, route an action, expand or collapse a folder, apply a frame message, or file a Render_Note.
- **Render_Note**: `view_host::view_area::analysis::RenderNote`, a diagnostic about a Definition that the Application files in the active plugin's diagnostics (MOR-24).
- **Captures_Input**: `FrameState::captures_input()`, true while a dialog is open (MOR-24).
- **Simulator_Tests**: View_Host tests that use `iced_test` 0.14.0's headless `Simulator`, or Iced's `UserInterface` directly when a test needs it.
- **Example**: `crates/view-host/examples/frame.rs`, run with `cargo run -p view-host --example frame`.
- **Reference_Machine**: the developer's Windows machine, on which the performance results are measured and recorded.
- **Quality_Gates**: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
- **Windows_Runner**: `tests/windows/windows-test.mjs`; the Windows VM (`tests/vm/windows/vm.sh`) is its fallback.

## Requirements

### Requirement 1: Scope and crate boundaries

**User Story:** As the maintainer, I want MOR-23, based on `origin/main` 6a03fee with MOR-21 merged, to stay inside `view-model`, `view-host` and the documents without changing what MOR-21 delivered, so that the story reopens none of MOR-21's `plugin-host` work, value types or dependency rules.

#### Acceptance Criteria

1. THE MOR-23 change SHALL leave every file under `crates/plugin-host/` unchanged.
2. THE MOR-23 change SHALL leave the public shape of `ViewNode`, `TableSpec`, `GridSpec`, `ColumnSpec`, `ColumnAlign`, `SortSpec`, `SortDir`, `TileSize`, `Group`, `FieldRef` and `Action` unchanged, and SHALL leave `crates/view-model/tests/dependency_direction.rs` unchanged.
3. THE MOR-23 change SHALL make only additive changes to the View_Model, except for the Selection change of Requirement 7.8, and SHALL keep the View_Model's direct normal dependencies at exactly `thiserror` and `toml`.
4. THE MOR-23 change SHALL add no dependency, no dependency feature and no workspace member to any manifest; the Iced `advanced` feature the templates use is already enabled in `crates/view-host/Cargo.toml` by MOR-24.
5. THE MOR-23 change SHALL use the `view_model::value` module merged with MOR-21 for Field_Value and Field_Set, and SHALL leave `crates/view-model/src/value.rs` and its `pub mod value;` line unchanged (decision Q1).
6. THE View_Host SHALL contain no filesystem call and no blocking call in any code that runs on the UI thread, and the View_Host SHALL keep `plugin-host` and `mlua` out of its dependency closure.
7. THE Template_Renderer SHALL style every element only through the tokens of view.md §3.1 and the resolved palette, with no colour literal outside `view_host::theme`.
8. THE Natural_Order, sorting, Group_Resolution, Selection_Model, Visible_Range and type-ahead functions SHALL take and return no Iced type, so that their tests run without a window.
9. THE View_Model SHALL provide the Natural_Order, the Group_Resolution and the Selection_Model, each defined over names or Session_Ids only, and THE View_Host SHALL provide the Store_Entry, the Entry_Store, the sort, the Icon_Table, the Visible_Range, the type-ahead search and the Template_State (decision Q9).

### Requirement 2: Data binding

**User Story:** As a plugin author, I want a template to show the folder's entries from host state, so that a 10,000-entry folder costs my plugin nothing per entry (view.md §6.1, D3).

#### Acceptance Criteria

1. THE Template_Renderer SHALL draw a Template_Node from the Template_Node's configuration, the Entry_Store, the Selection and the Template_State, and SHALL take no per-entry data from the Definition.
2. THE Entry_Store SHALL hold the location's Store_Entries after the hidden and name-filter rules, in listing order, exactly as `data.entries` holds them for the plugin (plugin.md §7.3), so that the template and the plugin see the same entries.
3. THE Entry_Store SHALL hold, for each folder in the Expanded_Set whose children the Application has listed, that folder's visible children as Store_Entries keyed by the folder's Session_Id.
4. THE Entry_Store SHALL hold the set of Session_Ids the Application marks as cut.
5. THE Entry_Store SHALL hold no `VfsPath`, native path or platform handle.
6. THE Template_Renderer SHALL draw each Template_Kind from a Fixture_Store with no Plugin_Host, no Lua state and no filesystem.
7. WHEN the Entry_Store changes, THE Template_Renderer SHALL show the change on the next render without a new Definition from the plugin.
8. WHEN the Entry_Store is asked for a Session_Id, THE Entry_Store SHALL return the Store_Entry with that Session_Id, whether the entry is a location entry or a child of an expanded folder, and SHALL return no entry for a Session_Id it does not hold.
9. THE Template_Renderer SHALL show each Session_Id in at most one Entry_Row of the Display_Order of a table, a tree or a grid, keeping only its first occurrence in Display_Order, whatever the Entry_Store holds, so that a faulty Entry_Store cannot duplicate an Entry_Row (decision R22).

### Requirement 3: Field references and formatting

**User Story:** As a plugin author, I want to name what a column or tile shows with a field reference, so that values look the same in every view (view.md §6.1).

#### Acceptance Criteria

1. WHEN a template shows the Field_Ref `name`, THE Template_Renderer SHALL show the entry's display name.
2. WHEN a template shows the Field_Ref `size`, THE Template_Renderer SHALL show `format::size` of the entry's size, and an empty cell for an entry without a size.
3. WHEN a template shows the Field_Ref `modified` or `created`, THE Template_Renderer SHALL show `format::date` of the time with the Zone, and an empty cell for an entry without that time.
4. WHEN a template shows the Field_Ref `kind`, THE Template_Renderer SHALL show the kind label of decision Q4.
5. WHEN a template shows the Field_Ref `ext`, THE Template_Renderer SHALL show the entry's extension as stored, and an empty cell when the extension is empty.
6. WHEN a template shows a Field_Ref `fields.<name>` whose Field_Value exists, THE Template_Renderer SHALL format the value by its type: a text as itself; a number as an integer without a decimal point when the number is integral and its magnitude is below 2^53, and otherwise in Rust's shortest round-trip decimal form; a bool as a `check` icon when true and an empty cell when false; a time as `format::date` with the Zone; a list as one badge per item in list order.
7. WHEN a template shows a Field_Ref `fields.<name>` and the entry has no value for that field, THE Template_Renderer SHALL show an empty cell and SHALL produce no Render_Note.
8. THE Template_Renderer SHALL format sizes, dates and counts only through the Formatters, so that a template and `fmt.*` (plugin.md §11) print the same value the same way.

### Requirement 4: Entry icons

**User Story:** As a user, I want every view to agree on what a PDF or a folder looks like, so that icons mean the same thing everywhere (view.md §5.3).

#### Acceptance Criteria

1. THE View_Host SHALL provide a pure function that, given an Entry_Kind, an extension and whether the entry is an expanded tree folder, returns a base `IconName` and whether a Link_Overlay is drawn: `FolderOpen` for an expanded tree folder, `Folder` for any other `dir`, `File` for an `other`, for a `file` the Icon_Table's icon for the lowercased extension or `File` when the table has no row for it, and for a `link` the rule of criterion 6; only a `link` with an Icon_Table row has a Link_Overlay.
2. THE Icon_Table SHALL map extensions only to the icons `Image`, `Video`, `Audio`, `Archive`, `Code`, `Document`, `Spreadsheet`, `Presentation`, `Pdf`, `Note` and `Text`, with each of these icons reached by at least one extension; the rows are listed in the design.
3. THE icon function SHALL look an extension up without a heap allocation.
4. THE Template_Renderer SHALL draw every entry's icon through the icon function, in the table's and tree's name cell and on every grid tile, drawing the Link_Overlay over the base icon when the icon function asks for one.
5. THE View_Host tests SHALL check every Icon_Table row, every Entry_Kind case of criterion 1 and both cases of criterion 6.
6. WHEN the icon function is given a `link`, THE icon function SHALL return the Icon_Table's icon for the link's own lowercased extension with a Link_Overlay when the table has a row for it, and `Link` with no Link_Overlay otherwise, using only the Store_Entry's own kind and extension and resolving no link target (decision Q12).

### Requirement 5: Natural name order

**User Story:** As a user, I want names sorted the way people count, so that `file2` comes before `file10` and `Apple` sits next to `apple` (view.md §6.1, D11).

#### Acceptance Criteria

1. THE Natural_Order SHALL split each name into Natural_Tokens and compare the two token sequences token by token: two digit runs by numeric value for runs of any length, and two other characters after per-character Unicode lowercasing, the same folding `view_model::filter::name_matches` uses.
2. THE Natural_Order SHALL order `file2` before `file10`, `a` before `B`, and `Apple` and `apple` next to each other with no other name between them.
3. WHEN two entries are equal under the Natural_Order, THE sort SHALL order them by the byte order of their display names, and then by their Session_Ids, so that `02` sorts before `2` and `Apple` before `apple`; the Natural_Order itself has no length tie-break for equal digit runs.
4. FOR ALL pairs and triples of Store_Entries, THE entry comparison SHALL be a total order: it SHALL be antisymmetric, transitive, and report two entries equal only when their Session_Ids are equal (total-order property).
5. FOR ALL lists of Store_Entries and every permutation of such a list, THE sort SHALL produce the same Display_Order, so that the order never depends on the order the OS listed entries in (deterministic-tie property, engine.md D5).
6. THE Natural_Order SHALL compare digit runs longer than 20 digits without overflow and without a panic.
7. WHEN the Natural_Tokens at the same position are a digit run in one name and a non-digit character in the other, THE Natural_Order SHALL order the name with the digit run first, so that `2fast` sorts before `alpha`, `file2` before `filea` and `1` before `_` (decision R11).
8. WHEN the token sequence of one name is a proper prefix of the other's under criterion 1, THE Natural_Order SHALL order the shorter name first, so that `file` sorts before `file2`.
9. FOR ALL pairs of names whose first Natural_Tokens are a digit run in one and a non-digit character in the other, THE Natural_Order SHALL order the digit-led name first (digit-before-letter property).

### Requirement 6: Sorting

**User Story:** As a user, I want folders first and a column header I can click to sort and reverse, so that sorting works like Explorer and GNOME Files (view.md §6.1–§6.2).

#### Acceptance Criteria

1. WHILE the Template_Node's `folders_first` is true, THE sort SHALL place every `dir` entry before every other entry, in both directions.
2. THE sort SHALL order entries by the Sort_State's field in ascending value order, and SHALL break ties by Natural_Order and then by Requirement 5.3.
3. WHEN the Sort_State's direction is descending, THE sort SHALL order the entries of each partition in exactly the reverse of their ascending order, tie-breaks of criterion 2 and Requirement 5.3 included, and SHALL keep the partitions in their ascending placement, where the partitions are, in order: while `folders_first` is true, the `dir` entries with a value for the sort field, the `dir` entries without one, the other entries with one and the other entries without one; while `folders_first` is false, the entries with a value and the entries without one (decision R9).
4. THE sort SHALL place entries that have no value for the sort field (no size, no modified or created time, or no scraped value) after the entries that have one, in both directions.
5. THE sort SHALL compare sizes and times numerically, `kind` by its kind label in Natural_Order, `ext` in Natural_Order, scraped texts in Natural_Order, numbers numerically, `false` before `true`, times numerically, and lists item by item in Natural_Order with a list that is a prefix of another first; values of different Field_Value types SHALL be ordered text, number, bool, time, list.
6. WHEN a View_Instance shows its first Template_Node, THE Template_State SHALL take the Template_Node's `sort` as the Sort_State, or `name` ascending when the Template_Node has none.
7. WHEN the user clicks the header of a column that is not the Sort_State's field, THE Template_Renderer SHALL sort by that column's field in ascending order.
8. WHEN the user clicks the header of the column that is the Sort_State's field, THE Template_Renderer SHALL reverse the direction.
9. WHEN a new Definition's Template_Node has a `sort` different from the previous Definition's Template_Node `sort`, THE Template_State SHALL take the new `sort` as the Sort_State, or `name` ascending when the new Template_Node has no `sort`, and SHALL use the new Template_Node's `sort`, or its absence, as the previous `sort` for the next Definition; otherwise THE Template_State SHALL keep the Sort_State the user chose (decision Q5).
10. THE sort SHALL accept a sort field that no column shows.
11. FOR ALL lists of Store_Entries, sort fields and values of `folders_first`, THE sort's descending result SHALL equal its ascending result with each partition of criterion 3 reversed in place (descending-reverse property).

### Requirement 7: Selection by pointer

**User Story:** As a user, I want click, Ctrl+click, Shift+click and double-click to behave as in every desktop file manager, so that I can select without thinking (view.md §6.1).

#### Acceptance Criteria

1. WHEN the user clicks an Entry_Row without modifiers, THE Selection_Model SHALL select only that entry and make it the anchor and the focus.
2. WHEN the user Ctrl+clicks an Entry_Row, THE Selection_Model SHALL toggle that entry's membership and make it the anchor and the focus, keeping every other selected entry.
3. WHEN the user Shift+clicks an Entry_Row and the anchor is in the Display_Order, THE Selection_Model SHALL select exactly the Entry_Rows from the anchor to the clicked entry in Display_Order, inclusive, keep the anchor and make the clicked entry the focus.
4. WHEN the user Shift+clicks an Entry_Row with the pointer and the anchor is absent or not in the Display_Order, THE Selection_Model SHALL apply criterion 1, whether or not a focus exists; this rule is for the pointer only, and Shift with a movement key follows Requirement 8.7 instead (decision R13).
5. WHEN the user Ctrl+Shift+clicks an Entry_Row and the anchor is in the Display_Order, THE Selection_Model SHALL add the range of criterion 3 to the current selection, keep the anchor and make the clicked entry the focus; criterion 12 covers a Ctrl+Shift+click with the anchor absent or not in the Display_Order.
6. WHEN the user clicks empty space inside the template's body, meaning a point on no Entry_Row, on no Group_Header and off the template's scrollbar (below the last Band, or in a grid Tile_Row beside its last tile), THE Selection_Model SHALL clear the selected ids, the anchor and the focus.
7. WHEN the user double-clicks an Entry_Row, THE Template_Renderer SHALL apply criterion 1 and then emit `Action::open` with that entry's Session_Id.
8. THE Selection SHALL allow its anchor and its focus to name entries that are not selected, so that Ctrl+click can deselect the anchor and Ctrl+arrow can move the focus without selecting; the view-frame Selection invariant (view-frame Property 9) is narrowed accordingly.
9. THE Selection_Model SHALL keep every selected id, the anchor and the focus among the Entry_Rows of the Display_Order after every Gesture, and SHALL ignore a Gesture that names an entry not in the Display_Order.
10. FOR ALL Display_Orders and all sequences of plain, Ctrl, Shift and Ctrl+Shift clicks, including Shift and Ctrl+Shift clicks while the anchor is absent or not in the Display_Order (criteria 4 and 12), THE Selection_Model SHALL produce the same Selection as the Reference_Model after every click (reference-model property); this property covers pointer gestures only, and the keyboard rule of Requirement 8.7 is checked by the tests of Requirement 8.17 (decisions R13, R18).
11. WHEN the user clicks a column header, a tree chevron, a Group_Header or the template's scrollbar, THE Selection_Model SHALL leave the Selection unchanged; a press on a Group_Header SHALL be reported as a Group_Header press, distinct from the empty-space press of criterion 6, which clears the Selection.
12. WHEN the user Ctrl+Shift+clicks an Entry_Row and the anchor is absent or not in the Display_Order, THE Selection_Model SHALL add that entry to the selection, keep every other selected entry, and make that entry the anchor and the focus (decision R18).

### Requirement 8: Keyboard navigation

**User Story:** As a keyboard user, I want arrows, Home, End and Page keys to move and extend the selection, so that I never need the mouse in a file list (view.md §6.1, §4.7).

#### Acceptance Criteria

1. THE Template_Renderer SHALL handle a key press only WHILE the Focus_Region is `ViewArea`, Captures_Input is false, no widget captured the key and the Frame keymap matched no frame shortcut for it.
2. WHEN the user presses ↑ or ↓ in a table or tree, THE Selection_Model SHALL move the focus to the previous or next Entry_Row, select only that entry and make it the anchor.
3. WHEN the user presses ← or → in a grid, THE Selection_Model SHALL move the focus to the previous or next tile in Display_Order, select only that entry and make it the anchor.
4. WHEN the user presses ↑ or ↓ in a grid, THE Selection_Model SHALL move the focus to the tile in the same column of the previous or next Tile_Row, or to that Tile_Row's last tile when the Tile_Row has no tile in that column, select only that entry and make it the anchor.
5. WHEN the user presses Home or End, THE Selection_Model SHALL move the focus to the first or last Entry_Row, select only that entry and make it the anchor.
6. WHEN the user presses PgUp or PgDn, THE Selection_Model SHALL move the focus back or forward by the page count, select only that entry and make it the anchor, where the page count is the number of Rows (in a grid, Tile_Rows at the Tile_Height) that fit completely in the viewport, at least one; in a table or tree the move counts Entry_Rows, and in a grid the move counts Tile_Rows and keeps the focus's column by the rule of criterion 4, landing on the target Tile_Row's last tile when that Tile_Row has no tile in the column (decision R12).
7. WHEN the user holds Shift, with or without Ctrl, with a movement key of criteria 2 to 6, THE Selection_Model SHALL move the focus as the key does (criterion 11 included) and then: when the previous focus and the anchor are both in the Display_Order, select exactly the Entry_Rows from the anchor to the new focus in Display_Order, inclusive, and keep the anchor; when the previous focus is in the Display_Order and the anchor is absent or not in the Display_Order, make the previous focus the anchor and select exactly the Entry_Rows from that anchor to the new focus, inclusive; and when the previous focus is not in the Display_Order, whatever the anchor, select only the new focus and make it the anchor, as criterion 11 does (decisions R13, R17).
8. WHEN the user holds Ctrl without Shift with a movement key of criteria 2 to 6 and a focus exists in the Display_Order, THE Selection_Model SHALL move the focus as the key does and leave the selected ids and the anchor unchanged; with no focus in the Display_Order, criterion 11 applies instead (decision R17).
9. WHEN the user presses Ctrl+Space, THE Selection_Model SHALL toggle the focused entry's membership and make it the anchor.
10. WHEN the user presses Enter and a focus exists, THE Template_Renderer SHALL emit `Action::open` with the focused entry's Session_Id.
11. WHEN the user presses a movement key of criteria 2 to 6, with or without Ctrl, Shift or both, and no focus exists in the Display_Order, THE Selection_Model SHALL focus the last Entry_Row for End and the first Entry_Row for every other movement key, select only that entry and make it the anchor, whatever the previous selected ids and anchor (decision R17).
12. WHEN a movement key in a table or tree, or ←, →, Home or End in a grid, would move the focus past the first or last Entry_Row, THE Selection_Model SHALL keep the focus on that first or last Entry_Row; ↑, ↓, PgUp and PgDn in a grid follow criterion 18 instead (decision R19).
13. THE Selection_Model SHALL skip Group_Headers when it moves the focus.
14. WHEN the focus moves by a key or by type-ahead, THE Template_Renderer SHALL scroll by the smallest distance that shows the focused entry's Band completely, using the Band offsets of Requirement 11.8.
15. THE Template_Renderer SHALL act on auto-repeated movement keys and SHALL ignore auto-repeated Enter and Ctrl+Space.
16. WHEN the user presses ← or → in a table, THE Template_Renderer SHALL leave the Selection and the Template_State unchanged (decision Q10).
17. THE View_Host tests SHALL check every gesture and key of the view.md §6.1 selection table and of criteria 2 to 16 and 18 against the Selection_Model, for the table, the tree and the grid, including each of the three Shift cases of criterion 7 (previous focus and anchor in the Display_Order; previous focus with the anchor absent; no previous focus, with and without an anchor in the Display_Order), the same three cases with Ctrl+Shift giving the same Selection as Shift, Ctrl with a movement key and no focus, with and without selected ids and an anchor in the Display_Order, selecting only the criterion 11 target and making it the anchor, the grid edge cases of criteria 12 and 18 (← on the first tile, → on the last tile, Home and End; ↑ and PgUp past the first Tile_Row and ↓ and PgDn past the last Tile_Row, landing in the kept column or on a short Tile_Row's last tile, and keeping the focus where it is when the focus is already on that Tile_Row), a Shift+click with no anchor, which follows Requirement 7.4 instead, and a Ctrl+Shift+click with no anchor, which follows Requirement 7.12 (decisions R13, R17, R18, R19).
18. WHEN the user presses ↑, ↓, PgUp or PgDn in a grid, a focus exists in the Display_Order and the move would pass the first or last Tile_Row, THE Selection_Model SHALL move the focus to that first or last Tile_Row with the column kept by the rule of criterion 4, or keep the focus where it is when the focus is already on that Tile_Row, and then apply the selection result of criteria 4, 6, 7 or 8 to that focus (decision R19).

### Requirement 9: Type-ahead

**User Story:** As a user, I want to type the start of a name to jump to it, so that I can find an entry in a long list quickly (view.md §6.1).

#### Acceptance Criteria

1. WHEN the user types a printable character without Ctrl, Alt or the logo key under the conditions of Requirement 8.1 and the Type_Ahead_Buffer's last character was typed less than 1 second earlier, THE Template_Renderer SHALL append the character to the Type_Ahead_Buffer.
2. WHEN the user types a printable character without Ctrl, Alt or the logo key under the conditions of Requirement 8.1 and the Type_Ahead_Buffer is empty or its last character was typed 1 second or more earlier, THE Template_Renderer SHALL start a new Type_Ahead_Buffer holding only that character.
3. WHEN the Type_Ahead_Buffer changes, THE Template_Renderer SHALL search the Entry_Rows of the current Display_Order, including the shown children of expanded tree folders, for the first name that starts with the buffer under per-character Unicode lowercasing, beginning after the focused entry when the buffer holds one character and at the focused entry when it holds more, and wrapping around the Display_Order once.
4. WHEN the search finds an entry, THE Selection_Model SHALL move the focus to that entry as decision Q2 records, and THE Template_Renderer SHALL scroll the entry into view as Requirement 8.14 says.
5. WHEN the search finds no entry, THE Selection_Model SHALL leave the Selection unchanged and THE Template_Renderer SHALL keep the Type_Ahead_Buffer.
6. WHEN the user types Space without modifiers, THE Template_Renderer SHALL treat the Space as a type-ahead character only WHILE the Type_Ahead_Buffer is non-empty and its last character is less than 1 second old, and SHALL ignore the Space otherwise.
7. WHEN the user presses a movement key of Requirement 8.2 to 8.6, presses ← or → in a tree, or presses the pointer anywhere in the template (an Entry_Row, a Group_Header, empty space, a column header, a tree chevron or the template's scrollbar), THE Template_Renderer SHALL clear the Type_Ahead_Buffer (decision R15).
8. THE Template_Renderer SHALL decide the 1-second reset by comparing the instants of key presses, and SHALL subscribe to no timer for type-ahead.
9. THE View_Host tests SHALL check that type-ahead finds the next matching name, wraps around, finds a shown child of an expanded tree folder, continues a buffer typed within 999 ms, restarts the buffer at exactly 1,000 ms, and is cleared by each event of criterion 7.

### Requirement 10: Reporting to the host

**User Story:** As the author of MOR-25, I want the template to propose selection changes and requests as messages, so that the host owns the selection and every view keeps the toolbar and status bar truthful (plugin.md §10.3, view-frame D26).

#### Acceptance Criteria

1. WHEN a Gesture changes the Selection, THE Template_Renderer SHALL emit a Template_Output holding the complete new Selection.
2. THE Template_Renderer SHALL draw the selected, anchor and focus state only from the Selection the Application passes in, and SHALL keep no copy of it between renders.
3. WHEN the user presses the pointer anywhere inside a template, including on an Entry_Row, a Group_Header, empty space, a column header, a tree chevron and the template's scrollbar, THE Template_Renderer SHALL also emit `FrameMessage::RegionPressed(FocusRegion::ViewArea)` exactly once per press, in addition to any other Template_Output the press causes; a press on the scrollbar causes no other Template_Output and leaves the Selection unchanged (Requirement 7.11, decision R15).
4. THE Template_Renderer SHALL emit `Action::open` as an action the Application routes with `Action::route`, the same path primitive actions take.
5. THE Template_Renderer SHALL identify entries in its messages by Session_Id, never by Row index, and SHALL ignore a message whose Session_Id is no longer in the Display_Order.
6. WHILE Captures_Input is true, THE View_Host SHALL still deliver every scroll-offset report to the Template_State, so that the kept scroll offset follows the scrollable, and SHALL drop every other template message.
7. THE View_Model SHALL provide, as part of the Selection_Model, a pure function that returns the Selection holding every Entry_Row of a Display_Order, with the first Entry_Row as the anchor and the current focus kept, so that the Application can answer `HostRequest::SelectAll`.
8. THE View_Model SHALL provide, as part of the Selection_Model, a pure prune function that, given a Selection and a Display_Order, removes the selected ids that are not Entry_Rows of the Display_Order and clears an anchor or a focus that is not an Entry_Row of it, and keeps an anchor or a focus that is still an Entry_Row of it even when that entry is unselected (Requirement 7.8, decision Q16).
9. WHEN the Display_Order is recomputed after an Entry_Store change, a group change or a folder collapse, and the prune function of criterion 8 changes the Selection, THE View_Host SHALL emit a Template_Output holding the pruned Selection; for a collapse, the rule of Requirement 14.9 applies first and the prune function then removes what remains outside the Display_Order.

### Requirement 11: Virtualisation

**User Story:** As a user, I want a 10,000-entry folder to scroll as smoothly as a 10-entry one, so that folder size never matters (view.md §6.1, §8.1, D3).

#### Acceptance Criteria

1. THE Template_Renderer SHALL draw every table and tree Row, including Group_Headers, at the Row_Height, every grid Group_Header at the Row_Height, and every grid tile at the fixed width and Tile_Height that the Template_Node's tile size and the current density together give in the design, so that the tile size and the density both fix the tile dimensions (decisions Q15, R10).
2. THE View_Host SHALL provide a pure function that, given a scroll offset, a viewport height and the sequence of Band_Heights, returns the Visible_Range: every Band that intersects the viewport, plus up to the Overscan above and below, clamped to the Bands that exist.
3. THE Template_Renderer SHALL build Bands only for the Visible_Range, with one spacer above whose height is the sum of the Band_Heights before the range and one spacer below whose height is the sum of the Band_Heights after it, so that the scrollable content height equals the sum of all Band_Heights.
4. THE grid SHALL virtualise by Band, so that a grouped grid's Group_Header Bands and Tile_Row Bands, which have different Band_Heights, are built, spaced and hit-tested by the same rules as table Rows.
5. FOR ALL scroll offsets, viewport heights and Band sequences, covering uniform sequences (ungrouped and grouped tables and trees, ungrouped grids) and mixed sequences of Row_Height and Tile_Height Bands (grouped grids), THE Visible_Range SHALL contain every Band that intersects the viewport, SHALL be one contiguous range, the Bands before it, in it and after it SHALL add up to the Band count, and the two spacer heights plus the built Band_Heights SHALL equal the content height, so that scrolling never skips or duplicates a Band (visible-range property).
6. THE Visible_Range function SHALL clamp scroll offsets beyond the content, negative offsets and non-finite offsets, so that it is total.
7. THE number of Bands the Template_Renderer builds SHALL be at most the viewport height divided by the smallest Band_Height, rounded up, plus one plus twice the Overscan, independent of the number of entries.
8. THE View_Host SHALL compute each Band's top offset as the sum of the Band_Heights before it, and the content height as the sum of all Band_Heights, once per Display_Order, once per density change through the Template_State's density update, once per tile-size change through the keep API with the new Definition (Requirement 12.9) and, in a grid, once per change of the number of tiles in a Tile_Row (Requirement 19.1).
9. WHEN the user presses the pointer in the template's body, THE Template_Renderer SHALL find the Band whose span holds the press's content offset (the scroll offset plus the press's height within the body) and SHALL report an Entry_Row press for a table or tree Entry_Row or for the tile under the press in a Tile_Row, a Group_Header press for a Group_Header Band, and an empty-space press for a point below the last Band or on no tile of a Tile_Row.
10. FOR ALL Band sequences and content offsets from zero to below the content height, THE hit test of criterion 9 SHALL select the one Band whose half-open span from its top offset to its top offset plus its Band_Height holds the offset, for uniform and mixed Band sequences alike (band hit-test property).

### Requirement 12: Template state per view instance

**User Story:** As a user, I want my sort, scroll position and expanded folders to stay put while the plugin re-renders or reloads, so that the view does not jump under my hands (view.md §6.1).

#### Acceptance Criteria

1. THE View_Host SHALL define the Template_State type, holding the Sort_State, the scroll offset, the Expanded_Set and the Type_Ahead_Buffer, together with an API to create a Template_State for a View_Instance's first Template_Node, keep it across Definitions and discard it; THE Application SHALL hold the Template_State of each View_Instance in its own model (decision Q14).
2. WHEN a new Definition of the same Template_Kind arrives within the View_Instance, including after the plugin reloads, THE Template_State SHALL keep its values through the keep API, apart from the Sort_State rule of Requirement 6.9.
3. WHEN the Application starts a new location or view, THE Application SHALL discard the ending View_Instance's Template_State through the View_Host's discard API, and the next View_Instance's first Template_Node SHALL start a new Template_State.
4. WHEN a new Definition changes the Template_Kind within the View_Instance, THE View_Host's keep API SHALL replace the Template_State with a new one for the new Template_Kind.
5. THE Selection, including its focus and anchor, SHALL stay with the Application, which keeps it per View_Instance as view.md §6.1 lists it.
6. WHEN a folder in the Expanded_Set leaves the Entry_Store, THE Template_State SHALL remove that folder and every folder below it from the Expanded_Set.
7. WHEN the content becomes shorter than the scroll offset, THE Template_Renderer SHALL clamp the offset to the end of the content.
8. WHEN the template is drawn again or its widget tree is rebuilt within the View_Instance, including after a new Definition, a Template_Kind-preserving plugin reload or a change of the Template_Node's identity within the Definition, THE Template_Renderer SHALL show the scroll offset kept in the Template_State, clamped by criterion 7.
9. WHEN the density or the Template_Node's tile size changes while the View_Instance lives, THE Template_State SHALL apply a density change through its density update (`set_metrics`) and a tile-size change, which arrives as a new `GridSpec` in a new Definition, through the keep API of criteria 2 and 4 rather than through the density update. On either path it SHALL rebuild its Band offsets and content height (Requirement 11.8) from the new Band_Heights and clamp the scroll offset by criterion 7 (decision R20). On the density path it SHALL keep the Expanded_Set and the Sort_State and leave the Selection unchanged. On the tile-size path it SHALL keep the Expanded_Set subject to criterion 6, apply the Sort_State rule of Requirement 6.9 and the prune of Requirement 10.9 to the Selection; when the new Definition changes only the tile size, those rules leave the Expanded_Set, the Sort_State and the Selection unchanged.
10. WHEN the Entry_Store changes while the View_Instance lives, THE Template_State SHALL rebuild the Display_Order and its Band offsets from the current Sort_State, the Expanded_Set and the template configuration of the current Definition's Template_Node (columns, groups, `folders_first` and tile size), and SHALL request no new Definition and make no plugin call (Requirement 2.7, decision R20).

### Requirement 13: Table template

**User Story:** As a plugin author, I want a table with weighted columns and a header that stays visible, so that a list view needs only a column list (view.md §6.2).

#### Acceptance Criteria

1. THE table SHALL draw its columns in the Template_Node's order, with the `name` column first.
2. IF a non-empty column list has no `name` column, THEN THE table SHALL insert a `name` column with weight 3 at the front, and THE View_Host SHALL produce one Render_Note naming the insertion.
3. IF the column list's first `name` column is not first, or the list holds more than one `name` column, THEN THE table SHALL move the first `name` column to the front and drop the other `name` columns, and THE View_Host SHALL produce one Render_Note naming the change.
4. IF a table or tree Template_Node has no columns, THEN THE table SHALL use `TableSpec::default_columns()`.
5. THE table SHALL give each column a share of the width proportional to its `width` weight and SHALL align each cell's content to the column's `align`.
6. THE table SHALL label each column header with the column's `label`, or, without one, `Name`, `Size`, `Modified`, `Created`, `Kind` or `Ext` for the built-in fields and the field name itself for `fields.<name>`.
7. THE table SHALL keep the header row visible above the scrolling Rows at every scroll offset.
8. THE table SHALL mark the sorted column's header with a `chevron-up` icon when ascending and a `chevron-down` icon when descending.
9. THE table SHALL draw the name cell as the entry's icon followed by the entry's name.
10. THE table SHALL draw each cell's text on one line, cut at the column's width.
11. THE table SHALL draw selected Entry_Rows with the `selection` fill and `on_selection` text, and the focused Entry_Row with a one-pixel `accent` outline.
12. THE table and the tree SHALL draw the header labels, the sort marks, the column widths, the cell alignment and the cells of every Row from the column list after criteria 2 to 4 have been applied, never from the plugin's raw column list, so that the header and the Rows always show the same columns in the same order.

### Requirement 14: Tree template

**User Story:** As a plugin author, I want a tree with expandable folders, so that a project view can show nested folders without leaving the location (view.md §6.3).

#### Acceptance Criteria

1. THE tree SHALL draw like the table of Requirement 13, with the name cell indented by its Row's Depth and, before the icon, a chevron slot of fixed width.
2. THE tree SHALL draw a `chevron-right` in the slot for a collapsed `dir` entry above Max_Depth, a `chevron-down` for an expanded one, and an empty slot for every other entry, including `dir` entries at Max_Depth.
3. THE tree SHALL show each expanded folder's children from the Entry_Store directly after the folder, at the next Depth, sorted by the Sort_State with `folders_first` applied within each level.
4. THE tree SHALL show no Row deeper than Max_Depth, and a `dir` entry at Max_Depth SHALL not expand.
5. WHEN the user presses → on a collapsed `dir` entry above Max_Depth, or clicks its chevron, THE tree SHALL add the folder to the Expanded_Set and emit a Template_Output that asks the Application to list the folder.
6. WHEN the user presses → on an expanded folder, THE tree SHALL act as decision Q3 records.
7. WHEN the user presses ← on an expanded folder, or clicks its chevron, THE tree SHALL remove the folder and every folder below it from the Expanded_Set and emit a Template_Output that tells the Application the folder collapsed.
8. WHEN the user presses ← on a Row at Depth 2 or deeper that is not an expanded folder, THE Selection_Model SHALL move the focus to its parent folder, select only the parent and make it the anchor.
9. WHEN a collapse hides selected entries, the anchor or the focus, THE tree SHALL emit a Selection without the hidden entries, with a hidden anchor or focus moved to the collapsed folder.
10. WHEN a folder is expanded and its children are not yet in the Entry_Store, THE tree SHALL draw the folder with a `chevron-down` and no child Rows.
11. WHEN the user expands a folder whose children are already in the Entry_Store, THE tree SHALL still emit the list request, so that collapsing and expanding again refreshes the folder (view.md §6.3).
12. THE View_Host SHALL expose the Expanded_Set, so that the Application can list expanded folders again on Refresh.
13. IF a Session_Id appears more than once in the tree walk, THEN THE tree SHALL show only its first occurrence in Display_Order, as Requirement 2.9 requires of every Template_Kind, so that a faulty Entry_Store cannot loop or duplicate a Row (decision R22).
14. THE View_Host tests SHALL check that → and ← expand and collapse, that ← moves to the parent, and that a folder at Depth 16 shows no chevron and does not expand.

### Requirement 15: Grid template

**User Story:** As a plugin author, I want a grid of tiles with a title, subtitle and badges, so that a notes or photo view can look like cards (view.md §6.4).

#### Acceptance Criteria

1. THE grid SHALL draw each tile with the entry's icon and the formatted value of the Template_Node's `title` field.
2. WHERE the Template_Node sets `subtitle`, THE grid SHALL draw the formatted value of `subtitle` below the title in `text_muted`.
3. WHERE the Template_Node sets `badges`, THE grid SHALL draw the badges of criterion 5 below the title and subtitle.
4. WHEN the grid's `title` field has no value for an entry, THE grid SHALL act as decision Q6 records.
5. THE grid SHALL draw a list Field_Value of `badges` as one badge per item, any other value of `badges` as one badge holding its formatted value, and no badge for a missing value.
6. THE grid SHALL give tiles the fixed width and Tile_Height that the Template_Node's tile size (`sm`, `md` or `lg`) and the current density together give in the design, and SHALL place as many tiles in each Tile_Row as fit the width, at least one (decision R10).
7. THE grid SHALL draw selected tiles with the `selection` fill and `on_selection` text, and the focused tile with a one-pixel `accent` outline.
8. THE grid SHALL start each group on a new Tile_Row below its Group_Header, with the Group_Header as a Band of Row_Height and each Tile_Row as a Band of Tile_Height, so that Requirement 11 applies to a grouped grid's mixed Band_Heights (decision Q15).

### Requirement 16: Groups

**User Story:** As a plugin author, I want to split entries into titled groups without being able to lose any, so that a grouped view is still a complete view of the folder (view.md §6.4, D6, plugin.md §10.3).

#### Acceptance Criteria

1. THE View_Model SHALL provide Group_Resolution as a pure function from a template's groups and the displayed entries to the groups the template shows.
2. THE Group_Resolution SHALL take the displayed Session_Ids already in sorted order, keep the groups in the order the Template_Node gives them, and keep the sorted order of the entries within each group, so that the template's sort applies within each group.
3. THE Group_Resolution SHALL ignore ids that name no displayed entry.
4. WHEN an id appears in more than one group, or more than once in one group, THE Group_Resolution SHALL place the entry only at its first occurrence, and THE View_Host SHALL produce one Render_Note per such id for each Definition.
5. THE Group_Resolution SHALL place every displayed entry that no group names in a trailing Other_Group titled `Other`.
6. THE Group_Resolution SHALL omit every group that holds no entry, including the Other_Group.
7. WHEN the Template_Node's `groups` is absent, THE template SHALL show the entries with no Group_Header.
8. WHEN the Template_Node's `groups` is an empty list, THE template SHALL show every entry in the Other_Group under its Group_Header.
9. THE template SHALL draw each shown group with a Group_Header holding the group's title and its entry count, with the count's digits grouped by `format::group_digits`.
10. THE tree SHALL apply groups to Depth 1 only, with each folder's children following the folder inside its group.
11. FOR ALL groups inputs and entry sets, THE Group_Resolution SHALL place every displayed entry exactly once, SHALL place exactly the unnamed entries in the Other_Group, and SHALL keep the given group order (every-entry property).

### Requirement 17: Cut entries

**User Story:** As a user, I want entries I cut to look dimmed until I paste them, so that I can see what will move (view.md §4.5).

#### Acceptance Criteria

1. WHILE the Entry_Store marks an entry as cut, THE Template_Renderer SHALL draw that entry's icon, Link_Overlay included, and text in `text_muted` in every Template_Kind, on a selected Row as well as on an unselected one (decision Q11).
2. THE View_Host tests, beside the tests of the cut-entry drawing of criterion 1, SHALL check `text_muted` on `selection` at 4.5:1 or more in both bundled themes, reading the colours through the public `view_model::palette::Palette` API and computing the ratio with the public `view_model::tokens::contrast_ratio`, because criterion 1 draws that pair; the test adds nothing to the View_Model, so Requirement 1.3 needs no exception (decision R14).
3. THE cut mark SHALL change neither the Display_Order nor the Selection.

### Requirement 18: Templates inside a Definition

**User Story:** As a plugin author, I want to place a template inside my own layout, so that I can put a toolbar of buttons above a table (view.md §7, D4).

#### Acceptance Criteria

1. THE View_Host SHALL provide the Template_Renderer as a function the Application passes to the View_Area as the Template_Slot.
2. THE Template_Renderer SHALL fill the width and height its parent gives it.
3. IF a Template_Node lies inside a `scrollable`, THEN THE Template_Renderer SHALL draw it at the fixed size along that scrollable's axis that the design's substitution table names, and THE View_Host SHALL produce one Render_Note naming the substitution, because a virtualised template needs a bounded viewport.
4. IF a Definition contains more than one Template_Node, THEN THE View_Host SHALL draw the first one in depth-first order as a template, draw the others as the MOR-24 placeholder, and produce one Render_Note, so that one template owns focus, selection and type-ahead (view.md D4).
5. THE View_Host SHALL produce the Render_Notes of Requirements 13.2, 13.3, 16.4, 18.3 and 18.4 at most once per Definition, including across Entry_Store changes while that Definition is shown (criterion 8).
6. THE View_Host SHALL find the Template_Nodes, their depth-first order and whether each lies inside a `scrollable` once per new Definition, and the Template_Renderer SHALL recognise the first Template_Node by its identity within the Definition, so that the MOR-24 `TemplateSlot` signature stays unchanged (decision Q8).
7. THE Template_Renderer SHALL give its internal scrollable a Template_Scroll_Id that lies outside the `morph.view.` namespace into which the View_Host maps every plugin `ElementId`, and that differs from each widget id the Frame gives its own widgets (today the filter field, the path editor, the no-focus target, the cancel-operation button and the dialog name field), so that no plugin `ElementId` (any non-empty string of at most 64 bytes, `view_model::field::ElementId`) can name or scroll the template's scrollable and no Frame operation reaches it; a View_Host unit test inside the crate SHALL compare the Template_Scroll_Id with the ids the Frame actually uses, without making those ids public (decisions Q13, R16).
8. WHEN the Entry_Store changes while the same Definition is shown, THE View_Host SHALL produce only those Render_Notes of criterion 5 not yet produced for that Definition, such as the Requirement 16.4 note for a duplicated group id whose entry the change made displayed, and SHALL produce no Render_Note that it already produced for that Definition (decision R21).

### Requirement 19: Performance

**User Story:** As a user, I want large folders to stay smooth, so that Morph meets view.md §8.1 with templates.

#### Acceptance Criteria

1. THE View_Host SHALL compute the Display_Order only when the Entry_Store, the Sort_State, the groups, the Expanded_Set or `folders_first` changes, and never while drawing a frame.
2. THE View_Host SHALL compute the Display_Order of a 10,000-entry Fixture_Store in at most 8 ms in a release build on the Reference_Machine, measured by an ignored test run with `cargo test --release -- --ignored` and recorded in `tasks.md`.
3. THE View_Host SHALL build, lay out and draw one scroll frame of a 10,000-entry table, tree and grid in at most 16 ms in a release build on the Reference_Machine, measured by an ignored test at several scroll offsets with the headless renderer and recorded in `tasks.md` against view.md §8.1.
4. THE Template_Renderer SHALL do no sorting, no Group_Resolution and no parsing while drawing a frame, and its per-frame work SHALL depend on the Visible_Range and the column count, not on the number of entries.
5. THE View_Host SHALL subscribe to no timer for templates, so that an idle window does not wake.

### Requirement 20: Tests

**User Story:** As the maintainer, I want the templates exercised headlessly and their rules covered by properties, so that a broken gesture or a lost entry is caught in CI (view.md §10).

#### Acceptance Criteria

1. THE Simulator_Tests SHALL render a table, a tree and a grid from a Fixture_Store at 900 × 560 in both themes, and SHALL find the entry names, the column headers, a Group_Header and the `Other` header.
2. WHEN the Simulator_Tests click an Entry_Row, double-click an Entry_Row, click a column header, click a tree chevron and click a Group_Header, THE Simulator_Tests SHALL observe the new Selection, the `host.open` action, the changed sort, the list request and the unchanged Selection, and SHALL observe `RegionPressed(ViewArea)` for each of these presses.
3. THE property tests SHALL cover Requirements 5.4, 5.5, 5.9, 6.11, 7.10, 11.5, 11.10 and 16.11, each with at least 100 cases.
4. THE tests SHALL never depend on OS enumeration order: every test that compares entry orders SHALL build its expected order from the rules, not from an input order.
5. THE CI test steps SHALL keep setting `ICED_TEST_BACKEND=tiny-skia`, and IF a Simulator_Test cannot run in an environment, THEN the task record SHALL say so and the pure tests SHALL remain the evidence.

### Requirement 21: Example

**User Story:** As a reviewer, I want to see each template in the frame example, so that I can check the layout and the keyboard by eye without MOR-25.

#### Acceptance Criteria

1. WHEN the Example runs, THE Example SHALL show a table, a tree or a grid from a Fixture_Store in the View_Area, with a way to switch between them, to turn groups on and off, and to load a 10,000-entry Fixture_Store, all documented in its header comment.
2. THE Example SHALL hold the Selection, apply every Selection the template emits, and update the Frame's selection summary from it.
3. THE Example SHALL answer a tree's list request by putting the folder's fake children into the Fixture_Store, and SHALL answer Cut by marking the selected entries as cut.
4. THE Example SHALL echo every `host.open` action and list request to standard output.

### Requirement 22: Documentation write-back

**User Story:** As the owner of the long-term contract, I want view.md to state what this story decided, so that MOR-25, MOR-26 and plugin authors read one source of truth.

#### Acceptance Criteria

1. THE `docs/specs/view.md` file SHALL record the resolutions listed in the design's view.md write-back table, each in the section its row names, including the decisions of the "Decisions" section below, the Icon_Table, the Link_Overlay rule of Requirement 4.6, the tile dimensions per tile size and density, the Band model of Requirement 11, the Template_State ownership of Requirement 12.1 and the template substitution of Requirement 18.3.
2. THE `.kiro/specs/view-templates/tasks.md` file SHALL record the observed Quality_Gates results and the measurements of Requirements 19.2 and 19.3.

### Requirement 23: Quality gates and platform verification

**User Story:** As the maintainer, I want observed gate results on Linux and Windows, so that no claim in the submission is unobserved (hackathon.md claims policy).

#### Acceptance Criteria

1. THE Quality_Gates SHALL pass on Linux, and the implementation tasks SHALL record the observed result.
2. THE Quality_Gates SHALL pass on Windows, run directly on a Windows host or from Linux through the Windows_Runner, and the implementation tasks SHALL record the observed result and the route used.
3. THE implementation SHALL not run the Recycle Bin test group, because this story changes no Windows trash code.
4. WHEN the Example runs on a desktop session, THE developer SHALL record in the "Manual verification (developer)" section of `tasks.md` whether each template, the groups and the keyboard behaved as this document describes, or that no desktop session was available.

## Decisions

These choices were made without asking, under the maintainer's policy for this
story: where the ticket and view.md disagree or are silent, pick the option that
unblocks MOR-23, serves MOR-25 and MOR-26, and avoids rework. Each is open to review;
changing one changes only the requirements it names. The design's view.md write-back
table carries them into view.md (Requirement 22.1).

| ID | Question | Choice | Reason |
|---|---|---|---|
| Q1 | Where does `FieldValue` come from? | Use the `view_model::value` module merged with MOR-21; this story does not change it (Requirement 1.5) | The earlier choice, a byte-identical copy of `value.rs` and its `pub mod value;` line from the MOR-21 branch at 793279b, became unnecessary when MOR-21 merged at 6a03fee. The merged file is byte-identical to 793279b, so the formatting and sorting rules written against it still hold. Templates need the real type to format and sort scraped values, and a local stand-in would be rework for MOR-25 |
| Q2 | Does type-ahead select the entry it finds, or only focus it? | Focus it, select only it and make it the anchor (Requirement 9.4) | Explorer and GNOME Files do this, and Enter, the toolbar and the status bar then act on what the user sees |
| Q3 | What does → do on an expanded folder? | Move the focus to its first child and select only that child when the folder has children in the Entry_Store; do nothing otherwise (Requirement 14.6) | The common tree-view convention (Explorer's navigation pane, GTK trees). It makes → and ← inverse moves, which the tests can check |
| Q4 | What does the `kind` field show? | `Folder` for a `dir`; `<EXT> file` with the extension uppercased (`PDF file`) for a file with an extension; `File` for a file without one; `Link`; `Other` (Requirement 3.4) | view.md names the field but not its text. This form needs no MIME table, is the same on Linux and Windows, and sorts in a useful order |
| Q5 | Is the plugin's `sort` only the initial sort? | A later Definition whose `sort` differs from the previous Definition's `sort` replaces the user's choice, taking `name` ascending when the new Definition has no `sort`; an unchanged `sort` keeps it (Requirement 6.9) | view.md says the plugin sets the initial sort, and every re-render repeats it. Comparing with the previous Definition keeps the user's header click across re-renders while still letting a plugin change the sort on purpose. MOR-24 resolves Draft values the same way |
| Q6 | What does a grid tile show when its `title` field has no value yet? | The entry's display name (Requirement 15.4) | Scraping is progressive (plugin.md §9.2). A grid titled by a scraped field would otherwise start as blank tiles that cannot be told apart, which matters for MOR-26's notes view |
| Q7 | Where do the V3 and V4 tasks go? The ticket says `.kiro/specs/view-frame/` | A separate spec folder, `.kiro/specs/view-templates/`, which fulfils the ticket's "add the V3 and V4 tasks" item | The maintainer asked for it. `view-frame` is MOR-22's closed spec, and a separate folder keeps its record and task status unchanged |
| Q8 | Does the MOR-24 `TemplateSlot` (`Fn(&'a ViewNode) -> Element<'a, M>`) need more parameters? | No. The Application builds the slot as a closure over the Entry_Store, the Selection and the Template_State, and the per-Definition analysis of Requirement 18.6 supplies template order and `scrollable` context (Requirement 18.1, 18.6) | Changing the merged MOR-24 type would be rework in `view_area` and its tests. The closure already carries everything else the renderer needs |
| Q9 | Which crate holds which part? | `view-model`: Natural_Order, Group_Resolution and the Selection_Model, over names and Session_Ids. `view-host`: Store_Entry, Entry_Store, the sort, the Icon_Table, the Visible_Range, type-ahead and Template_State (Requirement 1.9) | structure.md puts selection in `view-model`, and its `Selection` doc already assigns the gesture logic to MOR-23. view.md §10 lists group resolution as a `view-model` test and §5.3 puts the icon table in `view-host`. Defining the shared rules over ids keeps entry types and Iced out of `view-model` |
| Q10 | What do ← and → do in a table? | Nothing (Requirement 8.16) | view.md §6.1 gives ← and → to the grid and §6.3 to the tree only. A table fills its width, so there is nothing to scroll sideways |
| Q11 | How is a cut entry drawn when it is also selected? | Icon and text in `text_muted` on the `selection` fill, with a contrast test for that pair (Requirement 17.1, 17.2) | The dimming then stays visible on selected Rows. By the palette values in view.md §3.1, `text_muted` on `selection` is about 4.8:1 in light and 4.9:1 in dark, above the 4.5:1 target; the test makes that a checked fact |
| Q12 | How is the view.md §5.3 link overlay drawn, given that the engine never resolves link targets? | A `link` whose own lowercased extension has an Icon_Table row gets that row's icon with a small `link` overlay; any other `link` gets the plain `Link` icon with no overlay. The rule reads only the Store_Entry's own kind and extension (Requirement 4.1, 4.6) | `engine_core::dto` reports links unfollowed (`EntryKind::Symlink`), and `symlink_target` is a display hint only, so the target kind is never known and resolving it would need an engine change. plugin.md §7.1 already gives links an `ext`, so this costs nothing new. The overlay keeps "this is a link" visible, and the plain `Link` icon avoids drawing a link to a folder as a file |
| Q13 | Which widget id does the template's own scrollable use? | An id outside the `morph.view.` namespace, distinct from every Frame widget id, fixed in the design (Requirement 18.7) | `ElementId` accepts any non-empty string of at most 64 bytes, and the View_Host maps plugin ids to `morph.view.<id>`, so `morph.view.template` collides with a plugin scrollable whose id is `template`. No plugin id can produce a name outside that namespace |
| Q14 | Who owns the Template_State? | `view-host` defines the type and its create, keep and discard API; the Application holds one per View_Instance in its model and calls discard when the View_Instance ends (Requirement 12.1–12.4) | Iced state lives in the application model, as the MOR-24 `ViewArea` session already does. `view-host` then keeps the rules testable without owning app lifetime, and MOR-25 wires the discard where it starts a new location or view |
| Q15 | How tall is a grid Group_Header, and how does a grouped grid virtualise? | A grid Group_Header is a Band of Row_Height; each Tile_Row is a Band of Tile_Height; Visible_Range, spacers and hit testing work over the Band_Height sequence (Requirement 11, 15.8) | A grouped grid mixes two heights, so a single row height cannot place or hit-test its Bands. One Band model serves tables, trees and grids, and reusing Row_Height for headers keeps tables and trees uniform |
| Q16 | What happens to selected ids, the anchor and the focus that leave the Display_Order through a store change, group change or collapse? | A pure prune removes selected ids outside the Display_Order and clears an anchor or focus outside it, keeps an unselected anchor or focus still in it, and the pruned Selection is reported to the Application; the collapse rule of Requirement 14.9 runs first (Requirement 10.8, 10.9) | Requirement 7.9 forbids ids outside the Display_Order, and Requirement 7.8 lets the anchor and focus be unselected, so `Selection::retain`, which drops an unselected anchor or focus, cannot be used. Clearing is simpler than guessing a neighbour, and the host must see the change to keep the toolbar and status bar truthful |
| R1 | Who applies the hidden and name-filter rules to template entries? | The Application, before the entries reach the Entry_Store, exactly as for `data.entries` (Requirement 2.2) | view.md D5 and §4.2 say the host filters before data reaches the plugin; the template and the plugin then see the same entries |
| R2 | May the focus and the anchor name unselected entries? | Yes (Requirement 7.8) | Ctrl+click on the anchor and Ctrl+arrow need it. `view_model::selection::Selection` is used only inside `view-model` on main, so the change is local |
| R3 | Do folders stay first when the sort is descending? | Yes (Requirement 6.1) | GNOME Files and Explorer keep folders first in both directions |
| R4 | Where do entries without a value sort? | Last in both directions, for built-in and scraped fields (Requirement 6.4) | The ticket says "entries without a scraped value sort last"; applying the same rule to missing sizes and times keeps one rule |
| R5 | What do gestures the view.md table does not list do? | Ctrl+Shift+click adds a range (Requirement 7.5), or only the clicked entry when there is no anchor in the Display_Order (Requirement 7.12, decision R18); Home, End and the Page keys follow the arrow-key modifier rules (Requirement 8.5–8.8) | Desktop convention, and one rule for all movement keys is simpler to test |
| R6 | How is tree depth counted? | The location's entries are Depth 1; Rows go to Depth 16; a folder at Depth 16 has no chevron and does not expand (Requirement 14.2, 14.4) | view.md says "up to 16 levels deep" without a base; this reading shows 16 levels of Rows and makes "depth stops at 16" a single testable boundary |
| R7 | What happens to a template inside a `scrollable`, or to a second template? | Drawn with a substitution and one Render_Note (Requirement 18.3, 18.4), using the MOR-24 Render_Note mechanism | A virtualised template needs a bounded viewport, and view.md D4 allows one template per view. The plugin author sees a diagnostic instead of a silent failure |
| R8 | Which Windows route counts for the gates? The ticket says "the Windows VM" | Either the developer's Windows machine (directly or through the Windows_Runner) or the VM (Requirement 23.2) | Steering and AGENTS.md make the Windows machine the default and the VM the fallback; MOR-24 accepted either |
| R9 | What exactly does a descending sort do? | Each partition (folders first, then entries with a value before entries without one) is the exact reverse of its ascending order, tie-breaks included; the partitions keep their places (Requirement 6.3, 6.11) | Keeps R3 and R4 while making descending a checkable property: descending equals ascending with each partition reversed |
| R10 | What fixes tile dimensions? | The tile size (`sm`, `md`, `lg`) and the density together; the design lists the six width and height pairs (Requirement 11.1, 15.6) | The ticket says row and tile heights are fixed by density, and the plugin chooses the tile size, so both inputs fix a tile |
| R11 | How do a digit run and a letter compare at the same position? | The digit run sorts first (`2fast` before `alpha`), and a name whose tokens are a prefix of the other's sorts first (Requirement 5.7, 5.8) | Matches ASCII order and the natural-sort convention of Explorer and GNOME Files, and closes a gap the total-order property would otherwise find |
| R12 | Do PgUp and PgDn keep the column in a grid? | Yes, by the ↑/↓ rule of Requirement 8.4, moving by whole Tile_Rows (Requirement 8.6) | One column rule for every vertical grid move is simpler to test and matches desktop grids |
| R13 | What does Shift do with no anchor? Requirement 8.7 used the previous focus, while 7.4 and the design's `apply` turn a Range with no anchor into Replace | Split by input. Pointer Shift+click with no anchor in the Display_Order acts as a plain click (Requirement 7.4). Shift with a movement key makes the previous focus the anchor; with no focus either, it acts as the plain move, selecting only the target and making it the anchor (Requirement 8.7). The Reference_Model property stays pointer-only (7.10); the View_Host keyboard tests check the three Shift cases (8.17) | Keeps the pointer path and the 7.10 Reference_Model unchanged. Extending from the focus is the keyboard convention of Explorer and GTK lists, and a click has a target but no meaningful previous focus. The design must give the keyboard path a way to anchor on the previous focus before the range is taken |
| R14 | Where does the `text_muted` on `selection` contrast test live? | In the View_Host tests beside the cut-entry drawing, through `Palette::get` on the bundled themes and the public `view_model::tokens::contrast_ratio` (Requirement 17.2) | Both are already public, and `view-host` already parses the bundled themes, so the test needs no new `view-model` code and the `view-model` change stays limited to the files the design lists. A test added to `palette.rs` would have needed an exception there |
| R15 | Is a press on the template's scrollbar a template press? | Yes: it emits `RegionPressed(ViewArea)` and clears the Type_Ahead_Buffer, leaves the Selection unchanged and is not an empty-space press (Requirements 7.6, 7.11, 9.7, 10.3) | The design's single `PointerDown` path (T11) already reports every press inside the template, the scrollbar included, so stating it costs no rework. Clearing the Selection when the user grabs the scrollbar would surprise the user |
| R16 | How is "differs from every Frame widget id" checked when those ids are private? | By a unit test inside `view-host` that compares the Template_Scroll_Id with the ids the Frame passes to its widgets; the ids stay private (Requirement 18.7) | The four ids in `frame/ui.rs` are private constants and `morph.dialog-name` is `pub(crate)` in `frame/overlay_ui.rs`. A test in the `frame::ui` test module can read all five, or the four can become `pub(crate)`; either way the rule is checked against the ids in use without adding public API |
| R17 | What do Ctrl+movement and Shift+movement do with no focus, and what does Ctrl+Shift+movement do? Requirement 8.11 focused and selected the target while 8.8 moved only the focus, and Ctrl+Shift was not specified | With no focus in the Display_Order, every movement key, plain, Ctrl, Shift or Ctrl+Shift, focuses the criterion 8.11 target, selects only it and makes it the anchor, whatever the previous selected ids and anchor. Ctrl+Shift with a movement key behaves as Shift (Requirement 8.7, 8.8, 8.11, 8.17) | With no focus there is no position to keep and nothing to extend from, so one rule for all modifiers removes the 8.8 and 8.11 conflict and is simpler to test. Explorer and GTK lists treat Ctrl+Shift+arrow as Shift+arrow, and treating it as Shift gives every modifier combination a defined result |
| R18 | What does Ctrl+Shift+click do when the anchor is absent or not in the Display_Order? Requirement 7.5 covered only a present anchor | Add the clicked entry to the selection, keep every other selected entry, and make the clicked entry the anchor and the focus (Requirement 7.12). The Reference_Model property covers it (7.10) and the View_Host tests check it (8.17) | With no anchor there is no range to add, and dropping the existing selection would surprise a user who holds Ctrl to keep it. Adding the one clicked entry is the range from the clicked entry to itself, so the rule stays consistent with 7.5 |
| R19 | What does a grid move past the first or last Tile_Row do? Requirement 8.12 kept the focus on the first or last Entry_Row, while the design's T16 clamps ↑, ↓, PgUp and PgDn to the first or last Tile_Row in the kept column | In a table or tree, and for ←, →, Home and End in a grid, the focus stays on the first or last Entry_Row (Requirement 8.12). In a grid, ↑, ↓, PgUp and PgDn clamp to the first or last Tile_Row, keeping the column by the 8.4 rule, and leave the focus where it is when it is already on that Tile_Row; the selection result of 8.4, 8.6, 8.7 or 8.8 then applies (Requirement 8.18, tested by 8.17) | Matches common file-manager behaviour and the existing design T16, so the design needs no rework |
| R20 | What happens when the density or the tile size changes, or the Entry_Store changes, while a View_Instance lives? | Density change through `set_metrics`; tile-size change through `keep` with the new Definition. Either path rebuilds the Band offsets and content height and clamps the scroll offset by the 12.7 rule; the density path keeps the Expanded_Set and the Sort_State and leaves the Selection unchanged, while the tile-size path keeps the Expanded_Set subject to 12.6, applies the Sort_State rule of 6.9 and prunes the Selection by 10.9 (Requirement 12.9, 11.8). An Entry_Store change rebuilds the Display_Order from the current Definition's template configuration with no plugin call (Requirement 12.10) | Band_Heights depend on the density and the tile size, so a cached layout would place and hit-test Bands at the old heights. The plugin passes configuration only (view.md §6.1), so a store change needs nothing new from the plugin |
| R21 | Does an Entry_Store change within the same Definition repeat Render_Notes? | No. It produces only the notes not yet produced for that Definition, such as a duplicated group id whose entry has just become displayed, and never repeats one (Requirement 18.5, 18.8) | A store change can reveal a new problem in the same Definition, which the plugin author should see once, while repeating a note on every listing update would flood the plugin's diagnostics |
| R22 | May a Session_Id appear in more than one Entry_Row? Requirement 14.13 ruled this out only for the tree | No, in every Template_Kind: the first occurrence in Display_Order wins, whatever the Entry_Store holds (Requirement 2.9, 14.13) | A faulty Entry_Store could otherwise duplicate an Entry_Row in a table or grid, and the Selection_Model, which identifies entries by Session_Id (Requirement 10.5), cannot tell two such Rows apart |
