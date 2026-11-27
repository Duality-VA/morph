# Requirements Document

Feature: view-primitives, Jira MOR-24 "View: primitives, view-area states, dialogs and feedback".

## Introduction

MOR-24 delivers `docs/specs/view.md` slices V5 and V6 and requirements V-007, V-008,
V-010 and V-014. It covers four things:

- The **primitives** of view.md §7 rendered from a `ViewNode` tree, including id-based
  state preservation and logged substitutions.
- The **host-owned view-area states** of view.md §5.2: loading, empty, cannot open,
  view failed and no views, plus the thin progress line while pages arrive.
- The **file-operation dialogs, notifications and operation feedback** of view.md §4.5.
- The **diagnostics panel** of view.md §4.4.

Everything is drawn by `view-host` from plain state, and the decisions are pure
functions. `view-host` does no I/O, decides nothing about when a dialog opens, and
performs no file operation. It emits requests that MOR-25 answers.

**Goal of this story.** The code works, the layout is correct, and the new code is
fast and free of major defects. Each region contains the right elements in the right
places, styled only through tokens. Visual fine-tuning (spacing, exact colours,
animation, shadows) is not a goal; the integration story does it. Requirements below
therefore fix structure, behaviour, text and performance, not pixel appearance.

**Working constraints.** The work happens in the MOR-24 worktree. MOR-21 (Lua to
`ViewNode` conversion, the `plugin-host` → `view-model` edge) is in progress
elsewhere, so this story leaves `plugin-host`, the `ViewNode` schema and the
dependency-direction test untouched (Requirement 1). MOR-22 and MOR-17 are merged and
are the base.

Out of scope: the `image` and `tooltip` primitives, the context menu and theme
packages (Should items); performing operations, queueing them and deciding when
dialogs open (MOR-25); templates (MOR-23); converting Lua into `ViewNode` and
budget enforcement in the plugin runtime (MOR-21); animated transitions and
visual polish (integration story).

## Glossary

- **View_Model**: the crate `crates/view-model`.
- **View_Host**: the crate `crates/view-host`.
- **Plugin_Host**: the crate `crates/plugin-host`.
- **Engine_Core**: the crate `crates/engine-core`.
- **Frame**: the window frame drawn by `view_host::frame` (MOR-22).
- **Frame_State**: `view_host::frame::state::FrameState`.
- **Reducer**: `view_host::frame::reduce::reduce`.
- **Host_Request**: a `view_host::frame::message::HostRequest` the View_Host asks the application to perform.
- **Host_Update**: a `view_host::frame::message::HostUpdate` the application sends to the Frame.
- **Application**: whatever embeds the View_Host and answers Host_Requests; MOR-25 in the product, the Example in this story.
- **Definition**: a `view_model::node::ViewNode` tree returned by the active view and already converted by the Plugin_Host.
- **Primitive**: a `ViewNode` variant other than `Table`, `Tree` and `Grid`.
- **Template_Node**: a `ViewNode::Table`, `ViewNode::Tree` or `ViewNode::Grid`.
- **Template_Slot**: the callback the Application passes to the View_Area_Renderer to draw a Template_Node; MOR-23 supplies the real one.
- **Element_Id**: a `view_model::field::ElementId` on a `scrollable`, `input`, `toggle` or `select`.
- **Id_Path**: the sequence of child indices from the Definition root to the node carrying an Element_Id.
- **Primitive_Renderer**: the View_Host function that turns a Definition into an Iced element.
- **Definition_Analysis**: the pure pass the View_Host runs once per new Definition; it finds Element_Ids and their Id_Paths, duplicate ids, substitutions and limit breaches.
- **Render_Note**: a diagnostic the View_Host produces about a Definition (substitution, duplicate id, overflow, limit breach) and hands to the Application, which files it in the active plugin's diagnostics.
- **Draft**: the value the View_Host shows for an `input`, `toggle` or `select` after the user changed it and before the Definition reflects the change.
- **View_Area**: the region of the Frame between the Sidebar and the right window edge, below the Path_Bar and above the Status_Bar.
- **View_Area_Model**: the plain state the View_Area is drawn from: listing phase, Definition, active-view status, filter and timestamps.
- **View_Area_State**: the value a pure function resolves from the View_Area_Model: `Blank`, `Loading`, `Empty`, `NoMatches`, `CannotOpen`, `ViewFailed`, `NoViews` or `Content`.
- **View_Area_Renderer**: the View_Host function that draws the resolved View_Area_State.
- **Listing_Phase**: one of `Pending` (no page of the location yet, with the time the request started), `Partial` (at least one page arrived and more are coming), `Complete`, or `Failed` (with the `EngineError` the listing returned).
- **Dialog**: one of the four modal dialogs New_Folder_Dialog, Rename_Dialog, Delete_Dialog and No_Trash_Dialog.
- **Name_Field**: the text field of the New_Folder_Dialog or the Rename_Dialog.
- **Notification**: a transient message card in the Notification_Stack.
- **Notification_Stack**: the column of Notifications at the bottom right of the window, above the Status_Bar.
- **Detail_Line**: one failed or skipped path with its reason, listed by a Notification's Details control.
- **Diagnostics_Panel**: the drawer listing diagnostics over the bottom of the View_Area.
- **Diagnostic_Row**: one row the Application gives the Diagnostics_Panel: plugin, view, phase, message, time.
- **Plugin_Ref**: a View_Host newtype holding a plugin id as text, so the View_Host needs no Plugin_Host type.
- **Name_Rule**: `engine_core::error::NameRule`.
- **Simulator_Tests**: View_Host tests that use `iced_test` 0.14.0's headless `Simulator`, or Iced's `UserInterface` directly when a test must rebuild the interface with its previous cache.
- **Example**: `crates/view-host/examples/frame.rs`, run with `cargo run -p view-host --example frame`.
- **Quality_Gates**: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings` and `cargo test --workspace`.
- **Windows_Runner**: `tests/windows/windows-test.mjs`; the Windows VM (`tests/vm/windows/vm.sh`) is its fallback.

## Requirements

### Requirement 1: Scope and crate boundaries

**User Story:** As the maintainer running MOR-21 and MOR-24 in parallel, I want MOR-24 to stay inside `view-host` and the documents, so that the two branches merge without conflicts.

#### Acceptance Criteria

1. THE MOR-24 change SHALL leave every file under `crates/plugin-host/` unchanged.
2. THE MOR-24 change SHALL leave the public shape of `view_model::node::ViewNode`, `view_model::action::Action` and the other View_Model schema types unchanged, and SHALL leave `crates/view-model/tests/dependency_direction.rs` unchanged.
3. THE MOR-24 change SHALL add no dependency to any crate manifest and SHALL add no workspace member. Enabling a feature on an already-declared dependency is allowed; in particular, the existing `iced` `advanced` feature is enabled for the OverflowGuard.
4. THE View_Host SHALL contain no filesystem call and no blocking call in any code that runs on the UI thread, and the existing `std::fs` check of the dependency-direction test SHALL keep passing.
5. THE View_Host SHALL take Plugin_Host data only as View_Host-owned plain types (Plugin_Ref, Diagnostic_Row, Render_Note), so that the View_Host Closure still excludes `plugin-host` and `mlua`.
6. THE View_Host SHALL style every new element only through the tokens of view.md §3.1 and the resolved Palette, with no colour literal outside `view_host::theme`.

### Requirement 2: Layout primitives

**User Story:** As a plugin author, I want rows, columns, containers, scrollables, spacers and dividers, so that I can build my own layout around or instead of a template (view.md §7).

#### Acceptance Criteria

1. WHEN the Primitive_Renderer draws a `Column` or `Row`, THE Primitive_Renderer SHALL lay its children out vertically or horizontally in Definition order, with `gap` as the spacing between children, `padding` as inner padding and `align` as the cross-axis alignment, all converted through the Space token scale; an absent `gap` or `padding` SHALL mean zero.
2. WHEN the Primitive_Renderer draws a `Container`, THE Primitive_Renderer SHALL draw its one child with `padding` as inner padding, a fill of `surface` for tone `surface`, `surface_alt` for tone `raised` and no fill for tone `none`, and a one-pixel `border`-token outline with the `md` radius WHEN `border` is true.
3. WHEN the Primitive_Renderer draws a `Scrollable`, THE Primitive_Renderer SHALL draw its one child in a viewport that scrolls in the given `direction` and shows a scrollbar only in that direction.
4. WHEN the Primitive_Renderer draws a `Spacer` with `grow` true, THE Primitive_Renderer SHALL make it fill the remaining space along its parent row's or column's main axis, or along both axes when its parent is neither a row nor a column.
5. WHEN the Primitive_Renderer draws a `Spacer` with `grow` false, THE Primitive_Renderer SHALL give it the `md` spacing size along its parent's main axis and zero size across it.
6. WHEN the Primitive_Renderer draws a `Divider`, THE Primitive_Renderer SHALL draw a one-pixel line in the `border` colour: horizontal inside a column or outside any row, vertical inside a row.
7. THE Primitive_Renderer SHALL produce a widget structure that depends only on each node's variant and number of children, never on its property values, so that a change of a property between two Definitions keeps every Iced widget state in place.

### Requirement 3: Content primitives

**User Story:** As a plugin author, I want text, icons, badges and progress bars styled by tokens, so that my view looks like the rest of Morph (view.md §3.1, §7).

#### Acceptance Criteria

1. WHEN the Primitive_Renderer draws a `Text`, THE Primitive_Renderer SHALL draw `value` at the `size` token scaled by the current font scale, in the colour of its `tone`, in Inter Regular or Inter Bold for `weight`, wrapping at word boundaries WHEN `wrap` is true and on a single line WHEN `wrap` is false.
2. WHEN the Primitive_Renderer draws an `Icon`, THE Primitive_Renderer SHALL draw the bundled SVG for `name` as a square of the `size` token's scaled pixel size, tinted with the colour of its `tone`.
3. WHEN the Primitive_Renderer draws a `Badge`, THE Primitive_Renderer SHALL draw `label` in the `xs` text size and the colour of its `tone`, inside a one-pixel outline of the same colour with the `sm` radius.
4. WHEN the Primitive_Renderer draws a `Progress`, THE Primitive_Renderer SHALL draw a horizontal bar filled to `value` of its length, in the colour of its `tone`, with tone `default` drawn in `accent`.
5. THE View_Host SHALL create the Iced SVG handle for each Icon_Name once, when the assets load, and the Primitive_Renderer SHALL reuse those handles on every render.
6. THE Primitive_Renderer SHALL borrow text values from the Definition and SHALL NOT copy them while building the element tree.

### Requirement 4: Input primitives and their actions

**User Story:** As a plugin author, I want buttons, text inputs, toggles and selects that send my action tables, so that my view reacts to the user (view.md §7, plugin.md §10.2).

#### Acceptance Criteria

1. WHEN the Primitive_Renderer draws a `Button`, THE Primitive_Renderer SHALL draw its optional icon followed by its optional `label`, in the `primary` (fill `accent`, text `on_accent`), `secondary` (fill `surface_alt`, text `text`) or `ghost` (no fill, text `text`) style.
2. WHEN the user presses a `Button` that has `on_press`, THE View_Host SHALL emit that action unchanged; WHEN a `Button` has no `on_press`, THE Primitive_Renderer SHALL draw it disabled.
3. WHEN the user edits an `Input` that has `on_change`, THE View_Host SHALL emit a copy of `on_change` whose `value` field is the input's new text as a string.
4. WHEN the user presses Enter in an `Input` that has `on_submit`, THE View_Host SHALL emit a copy of `on_submit` whose `value` field is the input's current text as a string.
5. WHEN an `Input` has neither `on_change` nor `on_submit`, THE Primitive_Renderer SHALL draw it read-only with its `value`.
6. WHEN the Primitive_Renderer draws an `Input` with an empty value and a `placeholder`, THE Primitive_Renderer SHALL show the placeholder in `text_muted`.
7. WHEN the user flips a `Toggle` that has `on_toggle`, THE View_Host SHALL emit a copy of `on_toggle` whose `value` field is the new state as a boolean.
8. WHEN the user chooses an option of a `Select` that has `on_select`, THE View_Host SHALL emit a copy of `on_select` whose `value` field is the chosen option's `value` as a string.
9. WHEN the Primitive_Renderer draws a `Select`, THE Primitive_Renderer SHALL list the options' `label`s in Definition order and show the option whose `value` equals the Select's `value` as chosen.
10. THE View_Host SHALL deliver every emitted action to the Application without routing it; routing between host actions and plugin actions stays with the Application and `Action::route` (plugin.md §10.2).
11. WHEN a `Select` has no `on_select`, THE View_Host SHALL emit no action and record no Draft for it, so the control never shows a choice the plugin was never told about, matching the disabled `Button` and the inert `Toggle`.

### Requirement 5: Drafts for edited values

**User Story:** As a user typing into a plugin's text field, I want every character I type to stay visible even when the plugin re-renders a little late, so that fast typing never loses input.

#### Acceptance Criteria

1. WHEN the user changes an `input`, `toggle` or `select` with an Element_Id, THE View_Host SHALL record a Draft for that id with the new value and SHALL show the Draft instead of the Definition's value.
2. WHEN a new Definition gives an id with a Draft a value equal to the Draft, THE View_Host SHALL discard the Draft.
3. WHEN a new Definition gives an id with a Draft a value that the View_Host emitted for that id since the Draft began, THE View_Host SHALL keep the Draft, because the plugin has not yet seen the later changes.
4. WHEN a new Definition gives an id with a Draft a value that equals that id's value in the previous Definition, THE View_Host SHALL keep the Draft.
5. WHEN a new Definition gives an id with a Draft a value that none of criteria 2 to 4 covers, THE View_Host SHALL discard the Draft and show the Definition's value, because the plugin set the value itself.
6. WHEN a new Definition no longer contains an id, or the Application starts a new location or view, THE View_Host SHALL discard that id's Draft or every Draft respectively.
7. THE View_Host SHALL keep at most 32 emitted values per Draft, discarding the oldest first.
8. FOR ALL sequences of user edits and Definitions in which the plugin echoes the emitted values in order and with any delay, THE View_Host SHALL show the latest user edit after every step (no-lost-input property).
9. FOR ALL Definitions that set an id to a value the View_Host never emitted and that differs from the previous Definition's value, THE View_Host SHALL show the Definition's value after that Definition (plugin-wins property).

### Requirement 6: Id-based state preservation

**User Story:** As a user, I want a focused input to keep its focus and cursor, and a scrolled area to keep its position, while the plugin re-renders, so that the view does not jump under my hands (view.md §7).

#### Acceptance Criteria

1. WHEN two consecutive Definitions place a node with the same Element_Id at the same Id_Path with the same variant, THE View_Host SHALL keep that widget's Iced state, including focus, cursor position, selection and scroll offset.
2. THE Primitive_Renderer SHALL give every `input` and `scrollable` with an Element_Id an Iced widget id of `morph.view.` followed by the Element_Id, so that frame widget ids and view widget ids never collide.
3. WHILE the View_Host shows a Definition, THE View_Host SHALL record the latest scroll offset reported by each `scrollable` with an Element_Id, and the id of the last `input` the user edited or submitted as the focused input; WHEN the frame removes focus from every field, THE View_Host SHALL drop the focused input, so a later Definition cannot steal the focus back.
4. WHEN a new Definition places an Element_Id at a different Id_Path than the previous Definition, THE View_Host SHALL return restore operations that focus that input and move its cursor to the end of its text WHEN it was the focused input, and scroll that scrollable to its recorded offset.
5. WHEN an Element_Id of a `scrollable` reappears in a Definition after being absent, within the same location and view, THE View_Host SHALL return a restore operation that scrolls it to its last recorded offset.
6. WHEN the Application starts a new location or view, THE View_Host SHALL discard every recorded offset and the focused input.
7. IF a Definition contains the same Element_Id more than once, THEN THE Definition_Analysis SHALL keep the first occurrence in depth-first order as the id's owner, draw the others without a widget id and without a Draft, and produce one Render_Note naming the duplicated id.

### Requirement 7: Definition analysis, substitutions and limits

**User Story:** As a plugin author, I want to be told when the host could not draw exactly what I asked for, so that I can fix my view instead of guessing (view.md §7).

#### Acceptance Criteria

1. WHEN the Application hands the View_Host a new Definition, THE View_Host SHALL run the Definition_Analysis exactly once for it, and the Primitive_Renderer SHALL use the stored analysis on every later render of that Definition.
2. THE Definition_Analysis SHALL produce one Render_Note per substitution, naming the node's Id_Path, the requested form and the drawn form, for each case in the design's substitution table, which includes at least: a `Button` with neither `label` nor `icon` (drawn with an empty label), a `Select` whose `value` matches no option (drawn with nothing chosen), and a growing `Spacer` whose growth axis is the scroll axis of an enclosing `scrollable` (drawn at zero size along that axis).
3. THE Definition_Analysis SHALL produce the same Render_Notes for the same Definition every time (deterministic property).
4. IF a Definition has more than 5,000 nodes or is deeper than 32 levels, THEN THE View_Host SHALL not render it, SHALL resolve the View_Area_State `ViewFailed` with the reason `The view is too large to draw` and with the plugin and view the Definition came from, so the card names them and `Retry` reloads the plugin, and SHALL produce one Render_Note naming the limit, so that the renderer's recursion is bounded even when an upstream check is missing.
5. WHEN the Primitive_Renderer reaches a Template_Node, THE Primitive_Renderer SHALL draw it through the Template_Slot, and WHEN no Template_Slot is given, THE Primitive_Renderer SHALL draw a placeholder naming the template kind.
6. THE View_Host SHALL hand Render_Notes to the Application as data and SHALL NOT log, print or store them itself.

### Requirement 8: View-area bounds

**User Story:** As a user, I want a plugin's content to stay inside the view area, so that a plugin can never draw over the toolbar, sidebar or status bar (view.md §5.1).

#### Acceptance Criteria

1. THE View_Area_Renderer SHALL clip every View_Area_State's content, including plugin content, to the View_Area's bounds.
2. WHEN the laid-out plugin content extends beyond the View_Area's bounds on its main axis and the Definition's root node is neither a `scrollable` nor a Template_Node, THE View_Host SHALL produce one Render_Note that says the content was clipped and suggests a `scrollable` as the root. Content that is only wider than the View_Area is compressed or clipped without a note (view.md §5.1).
3. THE View_Host SHALL produce the overflow Render_Note at most once per Definition, and again only after a Definition whose content fits.
4. THE View_Host SHALL detect overflow by laying the plugin content out twice in one `layout` call: once with the limits the View_Area gave it, which the widgets keep as their layout of record, and once more with the main axis unbounded as a measurement; THE cost SHALL be at most twice the content's layout and never a third pass. A subtree that is fluid on the unbounded axis, and content positioned after it, are skipped by the comparison, because the record pass is what sizes them.

> **Accepted changes from the original story text (recorded after the PR #12
> review — these are decisions, not side effects).**
>
> - Criterion 2 is narrowed to the main axis. The original "in either axis" cannot
>   be detected against Iced: every widget resolves inside the bounds it receives,
>   so a wide child is compressed, and a width-unbounded measurement would unwrap
>   wrapped text and report its single-line width. Content that is only wider than
>   the View_Area is therefore compressed or clipped without a note (view.md §5.1).
> - Criterion 4 is rewritten from "without laying the plugin content out a second
>   time" to "two layouts in one call". The original wording is impossible against
>   Iced 0.14: bounded limits compress content (which is exactly the case criterion
>   2 exists for), so the natural size is only visible in an unbounded measurement.
>   This is the requirement moving to match the implementation; the consequence is
>   that every plugin view pays two layouts per frame, bounded at two.

### Requirement 9: View-area state resolution

**User Story:** As a user, I want loading, empty and error states to look the same in every view and never to flicker on fast folders, so that the window always tells me what is happening (view.md §5.2).

#### Acceptance Criteria

1. THE View_Host SHALL resolve the View_Area_State as a pure function of the View_Area_Model and the current instant, checking these rules in order and returning the first that applies: `CannotOpen` WHEN the Listing_Phase is `Failed`; `Blank` WHEN the Listing_Phase is `Pending` and less than 150 ms have passed since it started; `Loading` WHEN the Listing_Phase is `Pending` and 150 ms or more have passed; `ViewFailed` WHEN the active view failed; `NoViews` WHEN no view is available; `NoMatches` WHEN the Listing_Phase is `Complete`, no entry is visible and the trimmed filter is not empty; `Empty` WHEN the Listing_Phase is `Complete`, no entry is visible and the trimmed filter is empty; `Content` otherwise.
2. WHEN the View_Area_State is `Blank`, THE View_Area_Renderer SHALL draw only the View_Area background.
3. WHEN the View_Area_State is `Loading`, THE View_Area_Renderer SHALL draw a centred loading indicator with the text `Loading…`.
4. WHEN the View_Area_State is `Empty`, THE View_Area_Renderer SHALL draw the centred text `This folder is empty`.
5. WHEN the View_Area_State is `NoMatches`, THE View_Area_Renderer SHALL draw the centred text `No items match "<filter>"`, with the trimmed filter text in place of `<filter>`, and a Clear filter button.
6. WHEN the user presses the Clear filter button, THE View_Host SHALL clear the filter the same way the Esc cascade does, so that the Frame sends `HostRequest::FilterChanged` with an empty string.
7. WHILE the Listing_Phase is `Partial` and the View_Area_State is `Content`, THE View_Area_Renderer SHALL draw a two-pixel `accent` line across the top of the View_Area above the plugin content.
8. WHILE the Listing_Phase is `Pending` and the 150 ms threshold has not passed, THE View_Host SHALL subscribe to a timer that ticks at most every 50 ms, and SHALL drop that subscription once the threshold passes or the Listing_Phase changes.
9. FOR ALL elapsed times below 150 ms, THE View_Host SHALL resolve `Blank` for a `Pending` listing, and FOR ALL elapsed times of 150 ms or more, `Loading` (threshold property).

### Requirement 10: Cannot-open messages

**User Story:** As a user, I want a failed folder to explain itself in plain words, so that I know whether to fix permissions, reconnect a drive or go elsewhere (view.md §5.2, engine.md §4.7).

#### Acceptance Criteria

1. WHEN the View_Area_State is `CannotOpen`, THE View_Area_Renderer SHALL draw a centred warning icon and the message for the listing's `EngineError`.
2. THE View_Host SHALL map each `EngineError` variant, and each `IoKind` of `EngineError::Io`, to one message, as follows: `NotFound` → `This folder no longer exists`; `PermissionDenied` → `You don't have permission to open this folder`; `NotDirectory` → `This is not a folder`; `InvalidPath` → `This path is not valid`; `Unsupported` → `This location can't be listed`; `Io` with `TimedOut` → `The device is not responding`; `Io` with `Busy` → `This folder is in use by another program`; `Io` with `DiskFull`, `ReadOnly` or `Other` → `The device is not ready`; `Cancelled` → `Opening this folder was cancelled`; `Internal` → `Something went wrong inside Morph`; an `Io` with any other `IoKind`, including kinds added later → `The device is not ready`; every other `EngineError` variant, including variants added later → `This folder can't be opened`.
3. THE cannot-open messages SHALL contain no path, no platform error text and no `EngineError` message string.
4. THE View_Host tests SHALL check the message of every `EngineError` variant and every `IoKind` named in criterion 2.

### Requirement 11: View failed and no views

**User Story:** As a user, I want a broken view to show a card with ways out, and a folder with no views to say so, so that a plugin bug never leaves me with a blank window (view.md §5.2, plugin.md §15).

#### Acceptance Criteria

1. WHEN the View_Area_State is `ViewFailed`, THE View_Area_Renderer SHALL draw a centred card with the plugin's name, the view's title, a one-line reason, and three buttons labelled `Retry`, `Use default explorer` and `Details`.
2. WHEN the user presses `Retry`, THE View_Host SHALL emit `HostRequest::RetryPlugin` with the failed view's Plugin_Ref.
3. WHEN the user presses `Use default explorer`, THE View_Host SHALL emit `HostRequest::UseDefaultExplorer`.
4. WHEN the user presses `Details`, THE View_Host SHALL open the Diagnostics_Panel as `FrameMessage::OpenDiagnostics` does.
5. THE View_Host SHALL cut the reason to its first line and to at most 200 characters, ending a cut reason with `…`.
6. WHEN the View_Area_State is `NoViews`, THE View_Area_Renderer SHALL draw the centred text `No views available for this folder` and, WHEN the Application gives a plugin directory location, that location as text followed by an `Open plugin folder` button.
7. WHEN the user presses `Open plugin folder`, THE View_Host SHALL emit `HostRequest::OpenPluginDirectory`.

### Requirement 12: Dialog lifecycle and input capture

**User Story:** As a user, I want a dialog to own the keyboard and mouse while it is open, so that I cannot change the folder or selection behind a question I have not answered (view.md §4.5, D10).

#### Acceptance Criteria

1. WHEN the Frame receives `HostUpdate::OpenDialog` with a dialog request, THE Reducer SHALL open that Dialog, replacing any open Dialog, close any open popover, and return effects that remove focus from every text field and, for the New_Folder_Dialog and the Rename_Dialog, focus the Name_Field and select its initial range.
2. WHILE a Dialog is open, THE Frame SHALL draw a backdrop over the whole window beneath the Dialog that absorbs every pointer press and scroll, so that no press reaches the Toolbar, Path_Bar, Sidebar, View_Area, Status_Bar or Notification_Stack.
3. WHILE a Dialog is open, THE Reducer SHALL ignore every frame keyboard command except Esc and Enter.
4. WHEN the user presses Esc or the Dialog's `Cancel` button while a Dialog is open, THE Reducer SHALL close the Dialog and emit no Host_Request, including WHILE the Dialog is pending; the request already in flight is allowed to finish, and its rejection is then dropped by criterion 7's pending check.
5. WHEN the user presses Enter or the Dialog's confirm button while a Dialog is open and its confirm control is enabled, THE Reducer SHALL submit the Dialog.
6. WHEN a Dialog is submitted, THE Reducer SHALL emit the Dialog's Host_Request and mark the Dialog pending; WHILE a Dialog is pending, THE Frame SHALL draw its confirm button disabled and the Reducer SHALL ignore a further submit.
7. WHEN the Frame receives `HostUpdate::DialogRejected` with an `EngineError` while a Dialog is pending, THE Reducer SHALL clear the pending mark and show the error's message inline in the Dialog (Requirement 14 for name errors, the Requirement 10 short reason otherwise).
8. WHEN the Frame receives `HostUpdate::DialogClosed`, THE Reducer SHALL close the Dialog.
9. THE Frame SHALL expose `FrameState::captures_input()`, true while a Dialog is open, so that the Application and the template code can drop view-area keyboard events.
10. WHILE a Dialog is open, THE View_Host SHALL drop every message from the View_Area's primitives.
11. WHILE a Dialog is open, THE Application SHALL NOT navigate or change the selection behind the Dialog; the Reducer leaves an open Dialog intact when a `HostUpdate` arrives anyway, because a submit must always target the folder the Dialog was opened for.

### Requirement 13: New folder dialog

**User Story:** As a user, I want a new folder dialog with a sensible name already filled in, so that I can press Enter to create a folder (view.md §4.5).

#### Acceptance Criteria

1. THE View_Host SHALL provide a pure function that, given the names in the current folder and the host path style, returns `New folder` WHEN no name equals it, and otherwise `New folder (n)` for the smallest n from 2 to 9999 whose name is not taken.
2. WHEN every candidate from `New folder` to `New folder (9999)` is taken, THE function SHALL return `New folder`, leaving the engine to report `AlreadyExists`.
3. THE function SHALL compare names exactly on the Unix path style and case-insensitively (Unicode lowercase) on the Windows path style.
4. FOR ALL sets of existing names in which some candidate up to `New folder (9999)` is free, THE function SHALL return a name not in the set (freshness property).
5. WHEN the New_Folder_Dialog opens, THE Frame SHALL show the title `New folder`, the Name_Field holding the prefilled name with the whole name selected, a `Cancel` button and a `Create` button.
6. WHEN the user submits the New_Folder_Dialog, THE Reducer SHALL emit `HostRequest::CreateFolder` with the Name_Field text trimmed of leading and trailing whitespace.
7. WHILE the trimmed Name_Field text is empty, THE Frame SHALL draw the `Create` button disabled.
8. WHEN the user edits the Name_Field, THE Reducer SHALL clear the inline error.

### Requirement 14: Rename dialog

**User Story:** As a user, I want rename to select the name without its extension and to explain a refused name, so that a typical rename is one word and an invalid one tells me why (view.md §4.5, engine.md §5.7).

#### Acceptance Criteria

1. THE View_Host SHALL provide a pure function that, given a name and whether it is a folder, returns the byte range to preselect: the whole name for a folder; for a file whose last `.` is neither the first nor the last character, the part before that `.`; the whole name otherwise.
2. THE preselection function SHALL return `report` for `report.pdf`, `archive.tar` for `archive.tar.gz`, the whole name for `.bashrc`, `file.`, `README` and any folder name such as `photos.2024`.
3. FOR ALL names and kinds, THE preselection function SHALL return a range that starts at 0, ends on a UTF-8 character boundary, and is non-empty WHEN the name is non-empty (range property).
4. THE View_Host SHALL convert the byte range to the Name_Field's grapheme positions before selecting it, so that names with multi-byte characters select the same text.
5. WHEN the Rename_Dialog opens, THE Frame SHALL show the title `Rename`, the Name_Field holding the current name with the preselected range selected, a `Cancel` button and a `Rename` button.
6. WHEN the user submits the Rename_Dialog with trimmed text equal to the current name, THE Reducer SHALL close the Dialog and emit no Host_Request.
7. WHEN the user submits the Rename_Dialog with other non-empty trimmed text, THE Reducer SHALL emit `HostRequest::SubmitRename` with that text.
8. WHILE the trimmed Name_Field text is empty, THE Frame SHALL draw the `Rename` button disabled.
9. THE View_Host SHALL give each Name_Rule one inline message for the Rename_Dialog and the New_Folder_Dialog: `Empty` → `Enter a name`; `DotOrDotDot` → `"." and ".." can't be used as names`; `Separator` → `Names can't contain "/"` on the Unix path style and `Names can't contain "/" or "\"` on the Windows path style; `Nul` → `Names can't contain a NUL character`; `ForbiddenCharacter(c)` → `Names can't contain "c" on Windows`, with a control character written as `U+00XX`; `ReservedName` → `This name is reserved by Windows`; `TrailingDotOrSpace` → `Names can't end with a dot or a space on Windows`; `TooLong` → `This name is too long`; any later rule → `This name can't be used`.
10. WHEN the Frame receives `HostUpdate::DialogRejected` with `EngineError::AlreadyExists` for a Name_Field Dialog, THE Frame SHALL show `An item with this name already exists`.
11. THE View_Host tests SHALL check the inline message of every Name_Rule named in criterion 9.

### Requirement 15: Delete confirmations

**User Story:** As a user, I want a permanent delete, and a delete where there is no Trash, to ask first and name what goes, so that I never lose files by accident (view.md §4.5, D7).

#### Acceptance Criteria

1. WHEN the Delete_Dialog opens for one item, THE Frame SHALL show the title `Delete "<name>" permanently?`; for more items, `Delete <n> items permanently?` with `n` grouped as the count formatter groups digits.
2. THE Delete_Dialog and the No_Trash_Dialog SHALL list the first three names given, followed by `and <k> more` WHEN more items exist, and the sentence `This can't be undone.`
3. WHEN the No_Trash_Dialog opens, THE Frame SHALL show the title `This location has no Trash` and the question `Delete <count> permanently instead?`, where `<count>` is `"<name>"` for one item and `<n> items` otherwise.
4. THE Delete_Dialog and the No_Trash_Dialog SHALL have a `Cancel` button and a confirm button labelled `Delete permanently` drawn in the `danger` tone.
5. WHEN the user submits the Delete_Dialog, THE Reducer SHALL emit `HostRequest::ConfirmDeletePermanently`; WHEN the user submits the No_Trash_Dialog, THE Reducer SHALL emit `HostRequest::ConfirmDeleteWithoutTrash`.
6. THE Delete_Dialog and the No_Trash_Dialog SHALL accept Enter as confirmation, so that the dialog works from the keyboard alone.

### Requirement 16: Notifications

**User Story:** As a user, I want short result messages that go away on their own unless they hold details I need, so that I learn what happened without clearing pop-ups (view.md §4.5).

#### Acceptance Criteria

1. WHEN the Frame receives `HostUpdate::Notify` with a text, a tone, Detail_Lines and the instant it was raised, THE Reducer SHALL add a Notification with a new identifier to the Notification_Stack.
2. THE Frame SHALL draw the Notification_Stack at the bottom right of the window, above the Status_Bar and over the View_Area, newest at the bottom, each Notification showing its text in its tone's colour and a close button, and a `Details` button WHEN it has Detail_Lines.
3. WHEN at least 5 seconds have passed since a Notification without Detail_Lines was raised, THE Reducer SHALL remove it on the next tick.
4. THE Reducer SHALL never remove a Notification with Detail_Lines on a tick.
5. WHEN the user presses a Notification's close button, THE Reducer SHALL remove that Notification.
6. WHEN the user presses `Details`, THE Reducer SHALL toggle that Notification between collapsed and expanded, and the expanded Notification SHALL list each Detail_Line as its path followed by its reason, in a scrollable area at most 240 pixels high.
7. WHEN adding a Notification would make the Notification_Stack hold more than 5, THE Reducer SHALL remove the oldest Notification without Detail_Lines, or the oldest Notification when every one has Detail_Lines.
8. WHILE the Notification_Stack holds a Notification without Detail_Lines, THE Frame SHALL subscribe to a timer that ticks every 250 ms, and SHALL drop it when no such Notification remains.
9. FOR ALL Notification_Stacks and tick instants, THE Reducer SHALL keep exactly the Notifications that have Detail_Lines or were raised less than 5 seconds before the tick (expiry property).

### Requirement 17: Operation result text

**User Story:** As a user, I want every finished operation summarised the same way, so that I can tell at a glance whether anything failed (view.md §4.5).

#### Acceptance Criteria

1. THE View_Host SHALL provide a pure function that builds the result Notification from the operation kind, the number of completed items, the failed items and the skipped items (each with a display path and an `EngineError`), whether the operation was cancelled, and the instant.
2. THE result text SHALL start with `Copied <n>`, `Moved <n>`, `Moved <n> to Trash` or `Deleted <n>` for the Copy, Move, Trash and DeletePermanently kinds, where `<n>` is the count formatter's `item` count of completed items.
3. THE result text SHALL append `, <f> failed` WHEN items failed, `, <s> skipped` WHEN items were skipped, and `, cancelled` WHEN the operation was cancelled, in that order.
4. THE result Notification SHALL use the `success` tone WHEN nothing failed, was skipped or was cancelled; the `danger` tone WHEN no item completed and at least one failed; and the `warning` tone otherwise.
5. THE result Notification SHALL hold one Detail_Line per failed item followed by one per skipped item, each with the item's display path and the short reason for its `EngineError` from the design's reason table, which uses the Requirement 10 and Requirement 14 wording.

### Requirement 18: Operation progress in the status bar

**User Story:** As a user, I want the running operation's kind, size, progress, queue and Cancel in the status bar, so that I can follow or stop it (view.md §4.4, §4.5).

#### Acceptance Criteria

1. WHILE an operation runs, THE Status_Bar SHALL show the operation text of view.md §4.4 (kind, item count, percentage and `· +N queued`), a progress bar and a Cancel button, as delivered by MOR-22.
2. WHEN the user presses the Status_Bar Cancel button, THE Frame SHALL emit `HostRequest::CancelOperation`.
3. THE Simulator_Tests SHALL find the operation text with a queued count in the Status_Bar and SHALL observe the Cancel message when the Cancel button is clicked.

### Requirement 19: Diagnostics panel

**User Story:** As a plugin author or curious user, I want a drawer that lists what went wrong, newest first, with a way to reload a plugin, so that I can debug a view from inside the window (view.md §4.4, plugin.md §13, §15).

#### Acceptance Criteria

1. WHEN the Frame receives `FrameMessage::OpenDiagnostics`, THE Reducer SHALL open the Diagnostics_Panel and emit `HostRequest::OpenDiagnostics`, so that the Application can send fresh rows.
2. WHEN the Frame receives `HostUpdate::Diagnostics` with Diagnostic_Rows, THE Reducer SHALL replace the panel's rows with them, ordered newest first by time and, for equal times, by later position in the update first.
3. WHILE the Diagnostics_Panel is open, THE Frame SHALL draw it as a drawer over the bottom 40 % of the View_Area, with a header holding the title `Diagnostics` and a close button, a strip with one `Retry <plugin>` button per distinct plugin among the rows in order of each plugin's newest row, and a scrollable list of rows.
4. THE Diagnostics_Panel SHALL draw each row with its plugin, view, phase, message and time, the time formatted by the date formatter with the offset the Application gives (UTC by default), and an empty cell for an absent view or phase.
5. THE Diagnostics_Panel SHALL draw at most the 500 newest rows and, WHEN more rows exist, a final line `<k> older diagnostics not shown`.
6. WHEN the user presses a `Retry <plugin>` button, THE View_Host SHALL emit `HostRequest::RetryPlugin` with that Plugin_Ref.
7. WHEN the panel has no rows, THE Diagnostics_Panel SHALL show `No diagnostics`.
8. WHEN the user presses the close button, THE Reducer SHALL close the Diagnostics_Panel.

### Requirement 20: Frame keyboard and Esc cascade

**User Story:** As a keyboard user, I want Esc to close the newest thing first, so that the new overlays fit the frame's existing keyboard rules (view.md §4.7).

#### Acceptance Criteria

1. THE Reducer SHALL resolve Esc in this order and apply the first match: close the open Dialog; close the open popover; close the Diagnostics_Panel; cancel path editing; clear the filter; clear the selection.
2. THE Reducer SHALL keep every MOR-22 keyboard rule unchanged WHILE no Dialog is open.
3. THE Reducer SHALL stay total: for every Frame_State and every Frame message, including the new ones, it SHALL return without panicking (totality property).

### Requirement 21: Performance

**User Story:** As a user, I want plugin views and the new overlays to stay smooth, so that Morph meets view.md §8.1 with custom layouts too.

#### Acceptance Criteria

1. THE View_Host SHALL build the element tree for a 5,000-node Definition in at most 8 ms in a release build on the reference machine, measured by an ignored test run with `cargo test --release -- --ignored` and recorded in `tasks.md`.
2. THE Definition_Analysis SHALL run in time linear in the number of nodes and SHALL run once per Definition, never during a render.
3. THE View_Host SHALL do no hashing of icon bytes, no parsing and no per-node heap allocation beyond the Iced widgets themselves and one option list per `select` while rendering a Definition.
4. THE View_Host SHALL subscribe to timers only while a time-dependent state exists (Requirements 9.8 and 16.8), so that an idle window does not wake.
5. THE Reducer SHALL handle every new message in time independent of the Definition size, except the Definition_Analysis of Requirement 7.

### Requirement 22: Headless widget tests

**User Story:** As the maintainer, I want the new widgets exercised headlessly, so that a broken widget tree or a lost action is caught in CI (view.md §10).

#### Acceptance Criteria

1. THE Simulator_Tests SHALL render a Definition holding every Primitive and SHALL find the text of each `text`, `badge`, `button`, `input` and `toggle` in it.
2. WHEN the Simulator_Tests click a `button`, type into an `input`, submit an `input`, flip a `toggle` and choose a `select` option, THE Simulator_Tests SHALL observe the emitted action with the expected `type` and, for the last four, the expected `value`.
3. WHEN a Simulator_Test focuses an `input`, types into it, moves the cursor left, and rebuilds the interface from its cache with a new Definition that changes only property values, THE Simulator_Test SHALL observe that the next typed character is inserted at the earlier cursor position, which shows that focus and cursor survived the re-render.
4. THE Simulator_Tests SHALL render each View_Area_State, each Dialog, a Notification with Details and the open Diagnostics_Panel at 900 × 560 in both themes and find their key text.
5. WHEN the Simulator_Tests click the three buttons of the view-failed card, THE Simulator_Tests SHALL observe `RetryPlugin`, `UseDefaultExplorer` and the open-diagnostics message.
6. WHILE a Dialog is open, WHEN the Simulator_Tests click a Toolbar control and a View_Area button, THE Simulator_Tests SHALL observe no message from either.
7. THE CI test steps SHALL keep setting `ICED_TEST_BACKEND=tiny-skia`, and IF a Simulator_Test cannot run in an environment, THEN the task record SHALL say so and the pure tests SHALL remain the evidence.

### Requirement 23: Example

**User Story:** As a reviewer, I want to see every new state and dialog in the frame example, so that I can check the layout by eye without MOR-25.

#### Acceptance Criteria

1. WHEN the Example runs, THE Example SHALL show a fake plugin Definition in the View_Area that uses every Primitive, and SHALL echo every emitted action to standard output and into the Definition.
2. THE Example SHALL answer the New folder, Rename, Delete and Shift+Delete requests by opening the matching Dialog, and SHALL answer the Dialog submits by closing the Dialog and raising a result Notification, or by rejecting a name containing `/` with the `Separator` rule.
3. THE Example SHALL offer a way, documented in its header comment, to show each View_Area_State, a Notification with Details, a running operation with a queue, and the Diagnostics_Panel with fake rows.

### Requirement 24: Documentation write-back

**User Story:** As the owner of the long-term contract, I want view.md to state what this story decided, so that MOR-25 and plugin authors read one source of truth.

#### Acceptance Criteria

1. THE `docs/specs/view.md` file SHALL record the resolutions listed in the design's view.md write-back table, each in the section its row names, including the View_Area_State order, the non-growing spacer size, the substitution table, the Draft rule, Enter confirming a Dialog and the Notification_Stack limit.
2. THE `.kiro/specs/view-primitives/tasks.md` file SHALL record the observed Quality_Gates results and the performance measurement of Requirement 21.1.

### Requirement 25: Quality gates and platform verification

**User Story:** As the maintainer, I want observed gate results on Linux and Windows, so that no claim in the submission is unobserved (hackathon.md claims policy).

#### Acceptance Criteria

1. THE Quality_Gates SHALL pass on Linux, and the implementation tasks SHALL record the observed result.
2. THE Quality_Gates SHALL pass on Windows, run directly on a Windows host or from Linux through the Windows_Runner, and the implementation tasks SHALL record the observed result and the route used.
3. THE implementation SHALL not run the Recycle Bin test group, because this story changes no Windows trash code.
4. WHEN the Example runs on a desktop session, THE developer SHALL record in the "Manual verification (developer)" section of `tasks.md` whether each new state, Dialog, Notification and the Diagnostics_Panel appeared with the layout this document describes, or that no desktop session was available.
