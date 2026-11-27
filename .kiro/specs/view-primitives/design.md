# Design Document

Feature: view-primitives, Jira MOR-24 "View: primitives, view-area states, dialogs and feedback".

| Relation | Story | What crosses |
|---|---|---|
| Builds on | MOR-22 (view-frame) | `ViewNode`, tokens, `Palette`, `Assets`, `FrameState`, `reduce`, `HostRequest`, `HostUpdate`, the popover and Esc-cascade patterns |
| Builds on | MOR-17 (engine-operations) | `NameRule`, `EngineError::{AlreadyExists, InvalidName, DestinationInsideSource}`, `OperationKind` |
| Parallel | MOR-21 (Lua → `ViewNode`) | Nothing changes on either side: MOR-24 consumes `ViewNode` as MOR-22 defined it |
| Parallel | MOR-23 (templates) | The Template_Slot callback: MOR-23 supplies the template renderer, MOR-24 calls it |
| Blocks | MOR-25 (integration) | `ViewArea`, `ListingPhase`, `ActiveView`, `DialogRequest`, `NotificationSpec`, `DiagnosticRow`, the new `HostRequest` and `HostUpdate` variants |
| Blocks | MOR-26 (`notes` plugin) | Rendered primitives |

## Overview

MOR-24 makes the View_Area real. Three things go into the existing `view-host` crate:

1. A **view area** module (`view_host::view_area`). It holds the per-view-instance
   state: listing phase, active-view status, the current Definition with its analysis,
   Drafts and id memory. It resolves which host-owned state to show and draws either
   that state or the Definition through the Primitive_Renderer.
2. **Frame overlays** in `view_host::frame`: Dialogs, the Notification_Stack and the
   Diagnostics_Panel. Their state goes into `FrameState`, their messages into
   `FrameMessage` and `reduce`, and they are drawn as layers of the existing
   `frame::ui::view`.
3. A **wording** module (`view_host::wording`). It maps engine errors and name rules
   to the plain sentences that dialogs, notifications and the cannot-open state show.

All decisions are pure functions over plain data, tested without a window. Iced code
only draws, and turns restore and selection effects into widget operations.

The story's goal is working code with the right layout. Styling therefore uses tokens
and simple fills. It does not try for the final look, which the integration story tunes
(Decision D1).

## Goals and non-goals

**Goals**

- Every Must primitive of view.md §7 renders from a `ViewNode` and emits its action.
- Typing into a plugin `input` never loses characters, even when `render` lags.
- Focus, cursor and scroll survive re-renders while an id stays put. When an id moves,
  focus and scroll are restored.
- View-area states resolve as a total, pure function with the 150 ms threshold.
- The dialogs, notifications, operation feedback and diagnostics drawer of view.md §4.4
  and §4.5 work end to end against the Example.
- New code is cheap per frame. The analysis runs once per Definition. Rendering does no
  hashing, parsing or copying of text, and timers run only when something is
  time-dependent.

**Non-goals**

- Visual polish: spinner animation, shadows, transitions, exact spacing (integration story).
- `image`, `tooltip`, context menu, theme packages (Should).
- Deciding when a dialog opens, running operations, queueing them, and choosing the
  nearest existing parent after `NotFound` (MOR-25).
- Template rendering (MOR-23). MOR-24 only provides the slot.
- Any change to `plugin-host`, the View_Model schema or the dependency-direction test.
  MOR-21 is changing those in parallel (Requirement 1).

## Architecture

```mermaid
flowchart LR
    subgraph App["Application (MOR-25 / Example)"]
        A1[plugin runtime results]
        A2[engine listing + operations]
    end
    subgraph VH["view-host"]
        subgraph VA["view_area"]
            M[ViewArea<br/>listing, view status,<br/>definition, analysis,<br/>drafts, id memory]
            R[resolve&#40;&#41;<br/>pure]
            P[Primitive_Renderer]
            S[state renderer<br/>+ OverflowGuard]
        end
        subgraph FR["frame (MOR-22 + overlays)"]
            FS[FrameState<br/>+ dialog, notifications,<br/>diagnostics]
            RD[reduce&#40;&#41;<br/>pure]
            UI[frame::ui::view<br/>+ overlay layers]
        end
        W[wording<br/>pure]
    end
    A1 -- "set_definition / set_view" --> M
    A2 -- "set_listing" --> M
    A2 -- "HostUpdate::{OpenDialog, Notify, DialogRejected, Diagnostics}" --> RD
    M --> R --> S
    S --> P
    P -- "ViewAreaMessage" --> M
    M -- "ViewAreaOutput::Action" --> App
    M -- "ViewAreaOutput::Frame / Request" --> RD
    RD --> FS --> UI
    RD -- "Effect::Request(HostRequest)" --> App
    W --> S
    W --> RD
    S -- "Element (view area)" --> UI
```

The Application owns one `FrameState` and one `ViewArea`. On every Iced `view` it calls
`ViewArea::view(...)` and passes the result to `frame::ui::view(state, assets,
view_area, map)`, which keeps its MOR-22 signature. The frame wraps the result in the
View_Area region and stacks the overlays on top.

### Main flow: typing into a plugin input

```text
user types "b" into input#search (shown "a")
  → text_input on_input("ab")
  → M = map(ViewAreaMessage::Edited { generation, node: 7, value: Text("ab") })
App::update → view_area.update(msg, frame.captures_input())
  → drafts.edit(search, "ab")          shown = "ab", sent = ["a", "ab"]
  → returns ViewAreaOutput::Action(on_change.with_value("ab"))
App routes the action (Action::route → plugin) → plugin-host update → render
  → later: view_area.set_definition(def with search.value = "a")   stale echo
      drafts.reconcile: "a" ∈ sent → keep draft, trim sent to ["ab"]; shown stays "ab"
  → later: set_definition(def with value "ab") → equals shown → draft dropped
```

### Main flow: rename

```text
F2 → reduce → Effect::Request(HostRequest::Rename)               (MOR-22, unchanged)
App: knows the selected entry → HostUpdate::OpenDialog(DialogRequest::Rename { name, is_folder })
reduce → state.dialog = Rename { text: name, original, .. }
       → [BlurFields, FocusField(DialogName), SelectRangeInField { DialogName, 0, stem_graphemes }]
user edits → FrameMessage::Dialog(NameChanged) → error cleared
Enter → text_input on_submit → FrameMessage::Dialog(Submit)
      → pending = true, Effect::Request(HostRequest::SubmitRename { name })
App: engine.rename → Err(InvalidName { reason: ForbiddenCharacter(':') })
      → HostUpdate::DialogRejected(err) → error = "Names can't contain ":" on Windows", pending = false
   or Ok → HostUpdate::DialogClosed → dialog = None
```

## Components and Interfaces

### Module layout

```text
crates/view-host/src/
  lib.rs                  + pub mod view_area; pub mod wording;
  assets.rs               + cached svg::Handle per IconName
  wording.rs              NEW  cannot-open messages, short reasons, NameRule messages
  view_area/
    mod.rs                NEW  ViewArea (session object), ViewAreaMessage, ViewAreaOutput
    model.rs              NEW  ListingPhase, ActiveView, ViewFailure, ViewAreaState, resolve()
    analysis.rs           NEW  Analysis, NodeInfo, RenderNote, analyze()
    drafts.rs             NEW  Drafts, DraftValue (pure)
    memory.rs             NEW  IdMemory, RestoreOp (pure)
    render.rs             NEW  Primitive_Renderer (Iced)
    ui.rs                 NEW  state renderer, restore_task() (Iced)
    overflow.rs           NEW  OverflowGuard widget (Iced)
  frame/
    dialog.rs             NEW  Dialog, DialogRequest, DialogMessage, new_folder_name, stem_range, grapheme_range
    notify.rs             NEW  NotificationSpec, Notification, NotificationStack, DetailLine, result_notification
    diagnostics.rs        NEW  DiagnosticRow, DiagnosticsPanel
    overlay_ui.rs         NEW  dialog, notification and drawer views (Iced)
    state.rs              + dialog, notifications, diagnostics fields; PluginRef; captures_input()
    message.rs            + new FrameMessage, HostRequest, HostUpdate, Effect, FieldSlot variants
    reduce.rs             + arms for the new messages; dialog gate in reduce_key; Esc cascade
    ui.rs                 + overlay layers in view(); timers in subscription(); new effects in run_effects()
crates/view-host/tests/
  primitives.rs           NEW  Simulator and UserInterface tests for primitives
  overlays.rs             NEW  Simulator tests for states, dialogs, notifications, drawer
crates/view-host/examples/frame.rs   + fake definition, dialog answers, demo keys
```

`overlay_ui.rs` is separate from `frame/ui.rs` to keep `ui.rs` (already 1,300 lines)
reviewable. It uses the same palette and token helpers, so the helpers `col`, `px`,
`space`, `panel`, `icon_element` and `BOLD` become `pub(crate)` in `frame/ui.rs`.

Requirement 1.3 adds no dependency. The one manifest change enables the existing
`iced` `advanced` feature in `crates/view-host/Cargo.toml`, because the OverflowGuard
implements `Widget`. Everything else used ships in `iced` 0.14 with the `tokio` and
`svg` features: `time::every`, `widget::opaque`, `stack`, `text_input::Value`, and the
widget operations `focus`, `select_range`, `move_cursor_to_end` and `scroll_to`.

### Component: `assets` (Requirement 3.5)

```rust
pub struct Assets {
    pub light: Palette,
    pub dark: Palette,
    handles: HashMap<IconName, svg::Handle>,   // built once in load()
}
impl Assets {
    pub fn icon(&self, icon: IconName) -> &'static [u8];          // unchanged
    pub fn icon_handle(&self, icon: IconName) -> svg::Handle;     // Arc clone, no hashing
}
```

`svg::Handle::from_memory` hashes the whole byte slice with FxHash and allocates an
`Arc` on every call. That is fine for the frame's few dozen icons but not for a plugin
layout with hundreds. `load()` builds the 45 handles once. The frame's own
`icon_element` keeps its MOR-22 behaviour. Switching it over is a follow-up, not part of
this story.

### Component: `wording` (Requirements 10, 14.9, 14.10, 17.5)

```rust
pub fn cannot_open(error: &EngineError) -> &'static str;
pub fn short_reason(error: &EngineError, style: PathStyle) -> String;
pub fn name_rule(rule: NameRule, style: PathStyle) -> String;
```

**Cannot-open table** (`cannot_open`):

| `EngineError` | Message |
|---|---|
| `NotFound` | This folder no longer exists |
| `PermissionDenied` | You don't have permission to open this folder |
| `NotDirectory` | This is not a folder |
| `InvalidPath` | This path is not valid |
| `Unsupported` | This location can't be listed |
| `Io { TimedOut }` | The device is not responding |
| `Io { Busy }` | This folder is in use by another program |
| `Io { DiskFull \| ReadOnly \| Other }`, and later `IoKind`s | The device is not ready |
| `Cancelled` | Opening this folder was cancelled |
| `Internal` | Something went wrong inside Morph |
| any other variant (`IsDirectory`, `AlreadyExists`, `InvalidName`, `DestinationInsideSource`, later variants) | This folder can't be opened |

**Name rule table** (`name_rule`). It is written here rather than taken from
`NameRule`'s `Display`. The dialog needs sentence case and "on Windows" where a rule
only exists there, and the engine's `Display` is a log string that may change:

| `NameRule` | Message |
|---|---|
| `Empty` | Enter a name |
| `DotOrDotDot` | "." and ".." can't be used as names |
| `Separator` | Unix: Names can't contain "/"; Windows: Names can't contain "/" or "\" |
| `Nul` | Names can't contain a NUL character |
| `ForbiddenCharacter(c)` | Names can't contain "c" on Windows (a control character as `U+00XX`) |
| `ReservedName` | This name is reserved by Windows |
| `TrailingDotOrSpace` | Names can't end with a dot or a space on Windows |
| `TooLong` | This name is too long |
| later rules | This name can't be used |

**Short reasons** (`short_reason`, used in Detail_Lines and dialog errors):

| `EngineError` | Reason |
|---|---|
| `NotFound` | It no longer exists |
| `PermissionDenied` | Permission denied |
| `AlreadyExists` | An item with this name already exists |
| `InvalidName { reason }` | `name_rule(reason, style)` |
| `DestinationInsideSource` | A folder can't be copied or moved into itself |
| `NotDirectory` | It is not a folder |
| `IsDirectory` | It is a folder |
| `InvalidPath` | The path is not valid |
| `Unsupported` | This location doesn't support it |
| `Io { DiskFull }` | The disk is full |
| `Io { ReadOnly }` | The location is read-only |
| `Io { TimedOut }` | The device is not responding |
| `Io { Busy }` | It is in use by another program |
| `Io { Other }`, later `IoKind`s | A device error occurred |
| `Cancelled` | Cancelled |
| `Internal` | Something went wrong inside Morph |
| later variants | It couldn't be processed |

No function puts a path, an OS message or `EngineError`'s `Display` text into its
output (Requirement 10.3). Paths reach the user only as the Detail_Line's own path
column, which the Application supplies as display text.

### Component: `view_area::model` (Requirements 9, 10, 11)

```rust
/// Where the listing of the current location stands.
pub enum ListingPhase {
    Pending { since: Instant },   // no page yet
    Partial,                      // ≥ 1 page, more coming
    Complete,
    Failed(EngineError),
}

/// What the active view can show.
pub enum ActiveView {
    Ready,
    Failed(ViewFailure),
    NoViews { plugin_dir: Option<String> },
}

pub struct ViewFailure {
    pub plugin: PluginRef,
    pub plugin_name: String,
    pub view_title: String,
    pub reason: String,           // shown cut to one line, ≤ 200 chars (11.5)
}

pub enum ViewAreaState<'a> {
    Blank,
    Loading,
    Empty,
    NoMatches { filter: &'a str },          // trimmed
    CannotOpen { message: &'static str },
    ViewFailed(&'a ViewFailure),
    NoViews { plugin_dir: Option<&'a str> },
    Content { more_pages: bool },
}

pub const LOADING_DELAY: Duration = Duration::from_millis(150);

pub fn resolve<'a>(
    listing: &'a ListingPhase,
    view: &'a ActiveView,
    visible: u64,          // FrameState.pane.listing.item_count
    filter: &'a str,       // FrameState.pane.filter
    now: Instant,
) -> ViewAreaState<'a>;
```

`resolve` checks the rules of Requirement 9.1 in order. `visible` and `filter` come from
`FrameState` so the view area and the status bar can never disagree about the count.
`Instant::saturating_duration_since` keeps the function total when `now` is before
`since`.

**Why `Empty` waits for `Complete`.** A folder whose first page is all hidden files, or
whose first page arrived empty, would otherwise flash "This folder is empty" before the
second page. While pages are still arriving, the plugin's content shows with the
progress line (Decision D3).

### Component: `view_area::analysis` (Requirements 6.7, 7)

```rust
pub struct Analysis {
    pub generation: u64,
    pub nodes: Vec<NodeInfo>,                  // indexed by depth-first pre-order index
    pub ids: HashMap<ElementId, IdEntry>,      // owners only
    pub notes: Vec<RenderNote>,
    pub root_scrolls: bool,                    // root is a scrollable or a template
}

pub struct NodeInfo {
    pub widget_id: Option<widget::Id>,         // "morph.view.<id>", owners only
    pub draft: bool,                           // owner of an input/toggle/select id
    pub substitution: Option<Substitution>,
    pub axis: Axis,                            // parent's main axis: Row, Column or Free
}

pub struct IdEntry { pub path: Box<[u16]>, pub kind: IdKind, pub node: u32 }
pub enum IdKind { Input, Toggle, Select, Scrollable }

pub enum Substitution {
    EmptyButton,            // neither label nor icon → empty label
    UnknownSelectValue,     // value matches no option → nothing chosen
    SpacerOnScrollAxis,     // grow along an enclosing scroll axis → zero size
    WrapInHorizontalScroll, // wrap = true inside a horizontal scrollable → one line
}

pub struct RenderNote { pub kind: RenderNoteKind, pub message: String }
pub enum RenderNoteKind { Substitution, DuplicateId, Overflow, Limit }

pub enum LimitBreach { Nodes(usize), Depth(usize) }

pub fn analyze(definition: &ViewNode, generation: u64) -> Result<Analysis, LimitBreach>;
```

- **One walk, iterative.** `analyze` uses an explicit stack, never recursion. It stops
  as soon as it passes 5,000 nodes or 32 levels, so a malformed tree can neither
  overflow the stack nor take long (Requirement 7.4). Only a tree that passes is
  handed to the recursive renderer, whose depth is then bounded by 32.
- **Pre-order indices.** The renderer walks the tree in the same order with a running
  counter, so `nodes[i]` lookups are O(1) and messages can name a node by index instead
  of cloning its action (see Component: `view_area`).
- **Ids.** The first occurrence in pre-order owns the id. Later duplicates get
  `widget_id: None` and `draft: false`, plus one `DuplicateId` note per duplicated id
  (Requirement 6.7).
- **Scroll context.** The walk keeps the directions of the enclosing scrollables on its
  stack, which is how `SpacerOnScrollAxis` and `WrapInHorizontalScroll` are detected
  without a second pass.
- Notes name the node by Id_Path, written `root/2/0`, so a plugin author can find it.
  The same tree always gives the same notes in the same order (Requirement 7.3).

**Substitution table** (Requirement 7.2; it goes into view.md §7):

| Requested | Drawn | Why |
|---|---|---|
| `button` with neither `label` nor `icon` | A button with an empty label at the standard height | Iced has no content-less button with a hit area |
| `select` whose `value` is in no option | The select with nothing chosen | `pick_list` can only show an option it has |
| `spacer { grow = true }` whose growth axis is an enclosing `scrollable`'s scroll axis | Zero size on that axis | A scroll axis is unbounded, so there is nothing to fill |
| `text { wrap = true }` inside a horizontal `scrollable` | One line | Width is unbounded, so there is no wrap point |

### Component: `view_area::drafts` (Requirement 5)

```rust
pub enum DraftValue { Text(String), Bool(bool), Choice(String) }

pub struct Drafts { by_id: HashMap<ElementId, Draft> }
struct Draft {
    shown: DraftValue,
    sent: VecDeque<DraftValue>,   // values emitted since the draft began, oldest first, ≤ 32
    base: Option<DraftValue>,     // the value in the last Definition seen
}

impl Drafts {
    pub fn edit(&mut self, id: &ElementId, value: DraftValue, definition_value: DraftValue);
    pub fn reconcile(&mut self, id: &ElementId, definition_value: DraftValue);
    pub fn retain(&mut self, live: impl Fn(&ElementId) -> bool);
    pub fn shown(&self, id: &ElementId) -> Option<&DraftValue>;
    pub fn clear(&mut self);
}
```

`reconcile` runs for every draft-owning id in a new Definition. With `p` the
Definition's value:

```text
if p == shown                       → drop the draft            (caught up, 5.2)
else if let Some(i) = sent.position(p)
                                    → sent.drain(..=i); keep    (stale echo, 5.3)
else if Some(p) == base             → keep                      (plugin ignores input, 5.4)
else                                → drop; show p              (plugin set it, 5.5)
base = p
```

`retain` drops drafts whose id left the Definition (5.6). `edit` pushes to `sent` and
pops the front past 32 entries (5.7). For a `select`, the Definition's value is
`Option<String>`. `None` never equals a `Choice`, so a plugin that clears its select
wins.

**Why not just show the Definition's value?** Iced's `text_input` is controlled. The
next keystroke's `on_input` string is built from the *displayed* value. If the plugin's
render lags one keystroke, the displayed value is stale and each further keystroke
overwrites the previous one, which loses characters. A draft keeps the displayed value
ahead of the plugin without taking control away from it (Decision D4).

### Component: `view_area::memory` (Requirement 6)

```rust
pub struct IdMemory {
    paths: HashMap<ElementId, (IdKind, Box<[u16]>)>,  // from the previous Definition
    offsets: HashMap<ElementId, AbsoluteOffset>,      // last reported per scrollable
    focused: Option<ElementId>,                       // last input edited or submitted
}

pub enum RestoreOp {
    Focus { id: ElementId },          // + move cursor to end
    ScrollTo { id: ElementId, x: f32, y: f32 },
}

impl IdMemory {
    pub fn scrolled(&mut self, id: &ElementId, x: f32, y: f32);
    pub fn edited(&mut self, id: &ElementId);
    pub fn blurred(&mut self);                           // the frame dropped every focus
    pub fn next_definition(&mut self, analysis: &Analysis) -> Vec<RestoreOp>;
    pub fn clear(&mut self);
}
```

`next_definition` compares each owner id's path with the previous Definition's:

- **Same path and kind:** no operation. Iced's positional tree diff already kept the
  state (6.1).
- **Different path:** `Focus` if it is the focused input, and `ScrollTo` for a
  scrollable with a recorded offset (6.4).
- **A scrollable absent last time but recorded earlier:** `ScrollTo` (6.5).

The focused id is dropped when its id leaves the Definition, on `BlurFields`, or on
`ViewArea::blurred()` — the call the Application makes when the frame's effects contain
`Effect::BlurFields`, so an open dialog's name field or the next focus region never
has a plugin input steal the focus back. Offsets and focus are cleared on
`ViewArea::reset` (6.6).

**Why the renderer's shape must not depend on property values (Requirement 2.7).**
Iced reconciles widget state by position and widget type (`Tree::diff` compares the
state tag, then children by index). If, for example, a `container` with `padding = nil`
skipped the Iced container, toggling padding would shift every descendant's tree
position and reset focus. The renderer therefore always emits the same wrapper set per
variant: a container always becomes `container(child)`, a button always
`button(row[icon slot, label slot])`, and so on.

**Alternatives considered.** Iced's `keyed_column` reconciles children by key, but it
exists only for columns (no keyed row). It also cannot follow an id that moves between
parents. Positional diff plus restore covers both with less code (Decision D5).

### Component: `view_area` session object (Requirements 4, 5, 6, 7, 8, 12.10)

```rust
pub struct ViewArea {
    listing: ListingPhase,
    view: ActiveView,
    definition: Option<ViewNode>,
    analysis: Option<Analysis>,
    too_large: Option<ViewFailure>,
    drafts: Drafts,
    memory: IdMemory,
    generation: u64,
    overflow_reported: bool,
    now: Instant,
}

#[derive(Debug, Clone)]
pub enum ViewAreaMessage {
    Pressed  { generation: u64, node: u32 },
    Edited   { generation: u64, node: u32, value: DraftValue },
    Submitted{ generation: u64, node: u32 },
    Scrolled { generation: u64, node: u32, x: f32, y: f32 },
    Overflowed { generation: u64, overflowed: bool },
    ClearFilter, Retry, UseDefaultExplorer, Details, OpenPluginDirectory,
    Tick(Instant),
}

pub enum ViewAreaOutput {
    Nothing,
    Action(Action),          // route with Action::route; 4.10
    Frame(FrameMessage),     // ClearFilter, OpenDiagnostics
    Request(HostRequest),    // RetryPlugin, UseDefaultExplorer, OpenPluginDirectory
    Note(RenderNote),        // overflow
}

pub struct Applied { pub notes: Vec<RenderNote>, pub restore: Vec<RestoreOp> }

/// The plugin and view a Definition came from, used only by the too-large
/// failure card and its Retry (11.1, 11.2).
pub struct ViewSource {
    pub plugin: PluginRef,
    pub plugin_name: String,
    pub view_title: String,
}

impl ViewArea {
    pub fn new(now: Instant) -> Self;
    pub fn reset(&mut self, now: Instant);                 // new location or view
    pub fn set_listing(&mut self, phase: ListingPhase);
    pub fn set_view(&mut self, view: ActiveView);
    pub fn blurred(&mut self);                            // follow Effect::BlurFields
    pub fn set_definition(&mut self, definition: ViewNode, source: ViewSource) -> Applied;
    pub fn update(&mut self, message: ViewAreaMessage, captures_input: bool) -> ViewAreaOutput;
    pub fn state<'a>(&'a self, frame: &'a FrameState) -> ViewAreaState<'a>;
    pub fn view<'a, M: Clone + 'a>(
        &'a self,
        frame: &'a FrameState,
        assets: &'a Assets,
        map: &'a dyn Fn(ViewAreaMessage) -> M,
        templates: Option<&'a TemplateSlot<'a, M>>,
    ) -> Element<'a, M>;
    pub fn subscription(&self) -> Subscription<ViewAreaMessage>;
}

pub type TemplateSlot<'a, M> = dyn Fn(&'a ViewNode) -> Element<'a, M> + 'a;
pub fn restore_task<M: Send + 'static>(ops: Vec<RestoreOp>) -> Task<M>;
```

- **`set_definition`** bumps `generation` and runs `analyze`. On a limit breach it keeps
  the old Definition out of view and records `too_large` from `source` (`state()` then
  resolves `ViewFailed` with "The view is too large to draw", the source's plugin name
  and view title, and `Retry` reloads `source.plugin`). Otherwise it reconciles drafts,
  runs `memory.next_definition`, resets `overflow_reported`, and returns the analysis
  notes plus restore operations. This is the only place the analysis runs (7.1).
- **Messages carry a node index, not an action.** Building
  `on_press(M::Pressed(action.clone()))` for every button on every render would clone a
  `BTreeMap` per button per frame. A `(generation, node)` pair is two integers.
  `update` walks the stored Definition to node `node` in pre-order, in O(n) for at most
  5,000 nodes. It happens per user interaction, not per frame. It then clones that one
  action and calls `with_value` where Requirement 4 says so. A message whose
  `generation` is not the current one is dropped.
- **`update` with `captures_input` true** drops every primitive message (12.10).
  `Tick`, `Overflowed` and `Scrolled` are still applied, because they are not user
  commands.
- **`subscription`** is `time::every(50 ms)` only while the listing is `Pending` and
  under the 150 ms threshold, and `Subscription::none()` otherwise (9.8, 21.4).
- **`view`** resolves the state with `self.now` and renders it. `Content` renders the
  Definition through the Primitive_Renderer inside the OverflowGuard, plus the progress
  line when `more_pages`. Every state is wrapped in a clipping container (8.1).

### Component: `view_area::render` — Primitive_Renderer (Requirements 2, 3, 4)

```rust
pub(crate) struct Cx<'a, M> {
    pub palette: Palette,
    pub scale: FontScale,
    pub assets: &'a Assets,
    pub analysis: &'a Analysis,
    pub drafts: &'a Drafts,
    pub map: &'a dyn Fn(ViewAreaMessage) -> M,
    pub templates: Option<&'a TemplateSlot<'a, M>>,
}
pub(crate) fn node<'a, M: Clone + 'a>(cx: &Cx<'a, M>, node: &'a ViewNode, index: &mut u32) -> Element<'a, M>;
```

| Node | Iced form | Notes |
|---|---|---|
| `Column` / `Row` | `column(children)` / `row(children)` with `spacing`, `padding`, `align_x` / `align_y` | Absent gap and padding mean 0 |
| `Container` | `container(child).padding(..).style(..)` | `surface` → `surface`, `raised` → `surface_alt`, `none` → no fill; `border` → 1 px `border`, radius `md` |
| `Scrollable` | `scrollable(child).direction(..).id(..).on_scroll(..)` | Scrollbar only on its axis; `on_scroll` only for id owners |
| `Spacer` | `Space` | `grow`: `Fill` on parent axis (both when Free); else `md` on parent axis; substitution → 0 |
| `Divider` | `rule::horizontal(1)` / `rule::vertical(1)` | `border` colour |
| `Text` | `text(&value).size(..).color(..).font(..).wrapping(..)` | Borrowed `&str`; bold uses the Inter Bold `Font` |
| `Icon` | `svg(assets.icon_handle(name))` | Square of `text_px(size, scale)`, tinted by tone |
| `Badge` | `container(text(label))` with 1 px outline in tone colour, radius `sm`, `xs` text | |
| `Progress` | `progress_bar(0.0..=1.0, value)` | Tone colour; `default` → `accent` |
| `Button` | `button(row![icon slot, label slot])` | Slots always present (2.7); `on_press` only when the action exists |
| `Input` | `text_input(placeholder, shown)` with `id`, `on_input`, `on_submit` | `shown` = draft or value; no `on_input` when neither action exists, so read-only |
| `Toggle` | `toggler(shown).label(&label).on_toggle(..)` | |
| `Select` | `pick_list(choices, selected, on_select)` | `choices: Vec<Choice<'a>>`, a wrapper over `&SelectOption` whose `Display` is the label |
| `Table` / `Tree` / `Grid` | `templates(node)` or a placeholder box "Table template" | MOR-23 supplies the slot |

Tone → colour uses `Tone::color()` from View_Model. Text sizes use `text_px(size,
scale)`, spacing `space_px`, radius `radius_px`. No colour literal appears outside
`view_host::theme` (1.6). The new style closures (`primitive_button`, `badge`,
`container_tone`, `dialog_card`, `notification`, `drawer`) go into `theme.rs` next to
MOR-22's.

### Component: `view_area::overflow` — OverflowGuard (Requirement 8)

A small custom `Widget` that wraps the plugin content:

- Bounded limits do not reveal overflow: Iced resolves every widget inside the limits
  it receives, so an over-tall column is compressed into the view area and its later
  children shrink to zero height, with no descendant bound ever crossing the root.
  `layout` therefore lays the child out **twice**:
  - the **record pass** with the limits the parent gave the guard; its node is the
    layout every widget keeps (a nested `scrollable` gets its bounded share and scrolls
    inside it, a growing spacer fills its share) and the node the guard returns;
  - the **measurement pass** with the main axis unbounded and the cross axis as narrow
    as before, which reveals the natural size the record pass compresses away.
- `overflows(measured, own_height)` walks the measured node: a subtree with an infinite
  extent — a fluid child (a `scrollable`, a growing spacer), or content positioned
  after one — is skipped, because the record pass is what sizes it and positions its
  siblings; any other descendant's bottom past the guard's own height is overflow
  (8.2). The cross axis stays bounded in the measurement pass, because an unbounded
  width would lay wrapped text out on one line and report its natural single-line
  width as horizontal overflow.
- The cost is at most twice the content's layout, never a third pass (8.4, amended:
  the original "no second layout" wording cannot detect compression, which is the
  very case Requirement 8.2 exists for).
- `update` on `Event::Window(RedrawRequested)` publishes
  `Overflowed { generation, overflowed }` when the flag changed since the last publish.
- All other trait methods delegate to the child.

`ViewArea::update(Overflowed)` turns the first `true` per generation into
`ViewAreaOutput::Note` when the root is neither a scrollable nor a template, and sets
`overflow_reported` (8.2, 8.3). A later fitting Definition clears the flag through
`set_definition`.

### Component: `view_area::ui` — state renderer (Requirements 9 to 11)

| State | Layout |
|---|---|
| `Blank` | Empty `container` with the `background` fill |
| `Loading` | Centred column: `refresh` icon, `Loading…` (`text_muted`). The icon is static; animation is integration polish (D1) |
| `Empty` | Centred `This folder is empty` (`text_muted`) |
| `NoMatches` | Centred column: `No items match "<filter>"`, `Clear filter` secondary button |
| `CannotOpen` | Centred column: `warning` icon in `warning`, message in `text` |
| `ViewFailed` | Centred card (`surface`, border, radius `md`, max width 420): plugin name (bold), view title (`text_muted`), reason, row of `Retry` (primary), `Use default explorer` (secondary), `Details` (ghost) |
| `NoViews` | Centred column: `No views available for this folder`; when known, the plugin directory as `text_muted` text and an `Open plugin folder` ghost button |
| `Content` | `column![progress line (2 px accent, only when more pages), OverflowGuard(definition)]` |

The view-failed reason is cut by `first_line_capped(reason, 200)` (11.5). The function
is pure and character-boundary safe.

### Component: `frame::dialog` (Requirements 12 to 15)

```rust
pub enum DialogRequest {
    NewFolder { name: String },                  // the Application calls new_folder_name
    Rename { name: String, is_folder: bool },
    DeletePermanently { count: u64, names: Vec<String> },
    NoTrash { count: u64, names: Vec<String> },
}

pub enum Dialog {
    NewFolder(NameDialog),
    Rename(NameDialog),                          // original: Some(current name)
    DeletePermanently(ConfirmDialog),
    NoTrash(ConfirmDialog),
}
pub struct NameDialog { pub text: String, pub original: Option<String>, pub error: Option<String>, pub pending: bool }
pub struct ConfirmDialog { pub count: u64, pub names: Vec<String>, pub pending: bool }  // names ≤ 3

pub enum DialogMessage { NameChanged(String), Submit, Cancel }

pub fn new_folder_name<'a>(existing: impl IntoIterator<Item = &'a str>, style: PathStyle) -> String;
pub fn stem_range(name: &str, is_folder: bool) -> Range<usize>;          // bytes
pub fn grapheme_range(text: &str, bytes: Range<usize>) -> (usize, usize); // via text_input::Value
pub fn confirm_enabled(dialog: &Dialog) -> bool;                          // !pending && trimmed non-empty
```

- **`new_folder_name`** collects existing names into a `HashSet`, lowercased per
  character on the Windows style. It then tries `New folder`, `New folder (2)`, … up to
  `New folder (9999)`, returning the first free one, or `New folder` when all are taken
  (13.1 to 13.3). Each candidate costs O(1).
- **`stem_range`**: `0..name.len()` for a folder. For a file, `rfind('.')` at index `i`
  with `0 < i < len - 1` gives `0..i`; anything else gives `0..len`. `rfind` on `'.'`
  returns a byte index on a character boundary, which is what Property 7 checks.
- **`grapheme_range`** maps byte offsets to positions in `text_input::Value` (Iced's
  grapheme-based value) by measuring `Value::new(&text[..offset]).len()`. Iced's
  `select_range` counts graphemes, so `é` or an emoji in the stem selects correctly
  (14.4).

**Reducer integration** (`frame::reduce`):

| Message | Effect on state | Effects |
|---|---|---|
| `Host(OpenDialog(req))` | `dialog = Some(..)` (names cut to 3), `popover = None` | `BlurFields`; for name dialogs `FocusField(DialogName)`, `SelectRangeInField { DialogName, start, end }` |
| `Dialog(NameChanged(t))` | `text = t`, `error = None` | — |
| `Dialog(Submit)` if `confirm_enabled` | `pending = true` | `Request(CreateFolder{name} / SubmitRename{name} / ConfirmDeletePermanently / ConfirmDeleteWithoutTrash)` |
| `Dialog(Submit)` on Rename with trimmed text == original | `dialog = None` | — |
| `Dialog(Cancel)` | `dialog = None` | — |
| `Host(DialogRejected(err))` | `pending = false`, `error = Some(message)` | — |
| `Host(DialogClosed)` | `dialog = None` | — |
| `Key{..}` while dialog open | Esc → `Cancel`; uncaptured plain Enter → `Submit`; anything else ignored | — |
| `TextFocusResolved` while dialog open | ignored | — |

The rejected-error message is `wording::name_rule(reason, style)` for `InvalidName`,
`An item with this name already exists` for `AlreadyExists`, and
`wording::short_reason` otherwise. `style` is `LocationPath::host_style()`.

**Enter handling.** In the name dialogs, Enter inside the focused Name_Field reaches
`text_input::on_submit`, and Iced reports that key event as captured, so `reduce_key`
ignores it and the dialog is not submitted twice. In the confirm dialogs no field has
focus, so the uncaptured Enter submits (15.6, Decision D6).

**Input capture.** `frame::ui::view` stacks, in order: the base frame;
`opaque(mouse_area(backdrop))` covering the window, which swallows presses and scroll;
and the centred dialog card. The backdrop is a translucent `background` fill. Keyboard
capture is the `reduce_key` gate above plus `BlurFields` on open, so a focused
view-area input loses focus; the Application answers `Effect::BlurFields` with
`ViewArea::blurred()`, which also drops the remembered focused id, so a later
re-render cannot steal the focus back (Requirement 6.3). `FrameState::captures_input()`
lets MOR-23's template key handling and the Application check the same thing (12.9).

**Esc while a Dialog is pending** closes the Dialog (12.4): the request already in
flight is allowed to finish, and its rejection is dropped by the `pending()` check,
so it cannot corrupt a later Dialog (Requirement 12.7). **Navigation while a Dialog
is open** is the Application's to avoid (12.11): the Reducer leaves an open Dialog
intact when a `Navigated` update arrives, so a submit always targets the folder the
Dialog was opened for.

**Layout** (all dialogs): a card of width 400, `surface` fill, border, radius `md`,
padding `lg`. It holds the title (`lg`, bold), the body, then a right-aligned button row
with Cancel (secondary) and the confirm button: primary for the name dialogs, `danger`
fill with `on_accent` text for the delete dialogs. In the name dialogs the body is the
Name_Field, plus an inline error line in `danger` `sm` that is always present (empty
when there is no error, so the card never changes height). In the delete dialogs the
body is the names list, `and <k> more`, and `This can't be undone.`

### Component: `frame::notify` (Requirements 16, 17)

```rust
pub struct DetailLine { pub path: String, pub reason: String }
pub struct NotificationSpec { pub text: String, pub tone: Tone, pub details: Vec<DetailLine>, pub raised_at: Instant }
pub struct NotificationId(u64);
pub struct Notification { pub id: NotificationId, pub spec: NotificationSpec, pub expanded: bool }

pub struct NotificationStack { items: Vec<Notification>, next: u64 }   // oldest first
impl NotificationStack {
    pub const LIMIT: usize = 5;
    pub const AUTO_CLOSE: Duration = Duration::from_secs(5);
    pub fn push(&mut self, spec: NotificationSpec) -> NotificationId;
    pub fn dismiss(&mut self, id: NotificationId);
    pub fn toggle(&mut self, id: NotificationId);
    pub fn expire(&mut self, now: Instant);
    pub fn has_timed(&self) -> bool;
    pub fn iter(&self) -> impl Iterator<Item = &Notification>;
}

pub struct FailedItem { pub path: String, pub error: EngineError }
pub fn result_notification(
    kind: OperationLabel, completed: u64, failed: &[FailedItem], skipped: &[FailedItem],
    cancelled: bool, raised_at: Instant, style: PathStyle,
) -> NotificationSpec;
```

- `push` evicts before inserting when the stack is full: the oldest timed item first,
  else the oldest item (16.7).
- `expire` keeps items with details or with `now - raised_at < 5 s`, using
  `saturating_duration_since` (16.3, 16.4, 16.9).
- The result text is `<verb> <count(completed, "item")>[ to Trash]`, then
  `, <f> failed`, `, <s> skipped`, `, cancelled`. The tone is `success` when
  `failed + skipped == 0 && !cancelled`, `danger` when `completed == 0 && failed > 0`,
  and `warning` otherwise. Details hold the failed items and then the skipped ones,
  each reason from `wording::short_reason` (17.2 to 17.5).
- Messages: `FrameMessage::Notification(NotificationMessage::{Dismiss(id),
  ToggleDetails(id)})`, `FrameMessage::Tick(Instant)` → `expire`, and
  `HostUpdate::Notify(spec)` → `push`.
- The frame `subscription` adds `time::every(250 ms).map(FrameMessage::Tick)` only
  while `has_timed()` (16.8).

**Layout.** A `column` of cards, each 360 wide, aligned bottom-right with `md` margin,
inside a `stack` layer above the body and below any dialog. Each card is a row: tone
icon (`check` for success, `warning` otherwise), text in the tone colour, `Details`
ghost button when there are details, and a `close` icon button. When expanded, a
`scrollable` of `path — reason` lines follows, `max_height(240)`.

### Component: `frame::diagnostics` (Requirement 19)

```rust
pub struct PluginRef(String);                      // in frame::state, used by HostRequest
pub struct DiagnosticRow {
    pub plugin: Option<PluginRef>, pub plugin_label: String,
    pub view: Option<String>, pub phase: Option<String>,
    pub message: String, pub time_ms: i64,
}
pub struct DiagnosticsPanel { pub open: bool, rows: Vec<DiagnosticRow>, pub zone: FixedOffset }
impl DiagnosticsPanel {
    pub const SHOWN: usize = 500;
    pub fn set_rows(&mut self, rows: Vec<DiagnosticRow>);       // reverse, then stable sort by time desc
    pub fn rows(&self) -> &[DiagnosticRow];
    pub fn retry_targets(&self) -> Vec<(&PluginRef, &str)>;    // distinct, order of newest row
}
```

Reversing before a stable descending sort puts later rows first among equal times
(19.2). `retry_targets` is one pass with a small seen-set. Messages longer than 1,000
characters are shown cut with `…` to bound layout cost, and the full text stays in the
row.

**Reducer.** `OpenDiagnostics` sets `open = true` and still emits
`Request(OpenDiagnostics)`, which keeps the MOR-22 behaviour and adds the state change
(19.1). There is a new `CloseDiagnostics` message and a new
`RetryPlugin(PluginRef)` → `Request(RetryPlugin)`. `Host(Diagnostics(rows))` calls
`set_rows`.

**Layout.** Inside the View_Area region, the frame stacks
`column![Space(FillPortion 3), drawer(FillPortion 2)]`, which gives 40 %. The drawer is a
`surface` container with a top border. Its header row has `Diagnostics` (bold) and a
close icon button. Below it are a wrapping row of `Retry <label>` secondary buttons and
a `scrollable` column of row lines: time (`date(time_ms, &zone)`), plugin, view, phase
(`text_muted`, fixed-width cells) and message (wrapping). When more than 500 rows exist,
a last line says how many are hidden. With no rows, it shows `No diagnostics`.

### Component: `frame::state`, `message`, `reduce` changes (Requirement 20)

```rust
// state.rs
pub struct FrameState {
    /* MOR-22 fields unchanged */
    pub dialog: Option<Dialog>,
    pub notifications: NotificationStack,
    pub diagnostics: DiagnosticsPanel,
}
impl FrameState { pub fn captures_input(&self) -> bool { self.dialog.is_some() } }

// message.rs — additions only
FrameMessage += Dialog(DialogMessage) | Notification(NotificationMessage) | Tick(Instant)
              | CloseDiagnostics | RetryPlugin(PluginRef) | ClearFilter
HostRequest  += CreateFolder { name } | SubmitRename { name } | ConfirmDeletePermanently
              | ConfirmDeleteWithoutTrash | RetryPlugin(PluginRef) | UseDefaultExplorer
              | OpenPluginDirectory
HostUpdate   += OpenDialog(DialogRequest) | DialogRejected(EngineError) | DialogClosed
              | Notify(NotificationSpec) | Diagnostics(Vec<DiagnosticRow>)
Effect       += SelectRangeInField { slot: FieldSlot, start: usize, end: usize }
FieldSlot    += DialogName
```

`HostUpdate` derives `PartialEq, Eq` today. `EngineError`, `Instant` and the new types
all implement `Eq`, so the derive stays. `FrameMessage` keeps `PartialEq` only.

**Esc cascade** (`resolve_escape`) gains two arms: `CloseDialog` first and
`CloseDiagnostics` after `ClosePopover` (20.1). `reduce_key` checks
`state.dialog.is_some()` before the keymap lookup, so no MOR-22 binding fires while a
dialog is open, and MOR-22 behaviour is untouched otherwise (20.2).

`ClearFilter` reuses the cascade's clear-filter arm. It clears `pane.filter` and emits
`FilterChanged("")` without moving focus, unlike `FilterChanged` from typing (9.6).

## Data Models

| Type | Module | Crosses to | Notes |
|---|---|---|---|
| `ListingPhase` | `view_area::model` | Application → View_Host | `Failed` holds the listing's `EngineError` |
| `ActiveView`, `ViewFailure` | `view_area::model` | Application → View_Host | Built from plugin-host results by MOR-25 |
| `ViewAreaState<'a>` | `view_area::model` | internal | Borrowed; resolved per render |
| `Analysis`, `NodeInfo`, `IdEntry` | `view_area::analysis` | internal | One per Definition |
| `RenderNote` | `view_area::analysis` | View_Host → Application | Filed into the plugin's diagnostics by MOR-25 |
| `DraftValue`, `Drafts` | `view_area::drafts` | internal | |
| `RestoreOp` | `view_area::memory` | View_Host → Application → `restore_task` | |
| `ViewAreaMessage`, `ViewAreaOutput` | `view_area` | View_Host ↔ Application | Messages carry `(generation, node)` |
| `PluginRef` | `frame::state` | both ways | Opaque plugin id text |
| `DialogRequest`, `Dialog` | `frame::dialog` | Application → Frame | |
| `NotificationSpec`, `DetailLine`, `FailedItem` | `frame::notify` | Application → Frame | |
| `DiagnosticRow` | `frame::diagnostics` | Application → Frame | Built from `plugin_host::Diagnostic` by MOR-25 |

## Algorithmic Pseudocode

### resolve

```text
fn resolve(listing, view, visible, filter, now):
    match listing:
        Failed(e)          → return CannotOpen(wording::cannot_open(e))
        Pending { since }  → return if now.saturating_duration_since(since) < 150 ms { Blank } else { Loading }
        _ → ()
    match view:
        Failed(f)          → return ViewFailed(f)
        NoViews { dir }    → return NoViews(dir)
        Ready → ()
    let f = filter.trim()
    if listing == Complete and visible == 0:
        return if f.is_empty() { Empty } else { NoMatches(f) }
    Content { more_pages: listing == Partial }
```

### analyze

```text
fn analyze(root, generation):
    stack = [(root, depth 1, path [], axis Free, scroll_dirs [])]
    while let Some(frame) = stack.pop():
        index = nodes.len(); if index ≥ 5_000 → Err(Nodes)
        if depth > 32 → Err(Depth)
        info = NodeInfo { axis, .. }
        match node:
            Scrollable { id, direction, .. } | Input { id } | Toggle { id } | Select { id }:
                if ids.insert_if_absent(id, IdEntry { path, kind, node: index }):
                    info.widget_id / info.draft = …
                else: duplicates.insert(id)
            Button { label: None, icon: None } → info.substitution = EmptyButton
            Select { value: Some(v), options } if v ∉ options → UnknownSelectValue
            Spacer { grow: true } if axis ∈ scroll_dirs → SpacerOnScrollAxis
            Text { wrap: true } if Horizontal ∈ scroll_dirs → WrapInHorizontalScroll
        nodes.push(info)
        push children in reverse so pre-order pops them in order
    notes = substitutions in pre-order, then one DuplicateId per duplicated id (sorted)
```

### Drafts::reconcile

See Component: `view_area::drafts`.

## Example Usage

```rust
// Application::update (MOR-25 shape; the Example does the same with fake data)
Message::View(msg) => match self.view_area.update(msg, self.frame.captures_input()) {
    ViewAreaOutput::Action(action) => self.route(action),         // Action::route
    ViewAreaOutput::Frame(m)       => return self.frame_update(m),
    ViewAreaOutput::Request(r)     => self.handle(r),
    ViewAreaOutput::Note(n)        => self.file_note(n),
    ViewAreaOutput::Nothing        => {}
},
Message::Rendered(definition) => {
    let applied = self.view_area.set_definition(definition);
    applied.notes.into_iter().for_each(|n| self.file_note(n));
    return view_area::restore_task(applied.restore);
}

// Application::view
let area = self.view_area.view(&self.frame, &self.assets, &Message::View, None);
frame::ui::view(&self.frame, &self.assets, area, Message::Frame)
```

## Correctness Properties

*A property is a characteristic or behavior that should hold true across all valid
executions of a system — essentially, a formal statement about what the system should
do. Properties serve as the bridge between human-readable specifications and
machine-verifiable correctness guarantees.*

Each is a `proptest` in `view-host`, at least 100 cases, tagged
`Feature: view-primitives, Property N: <title>`. Finite tables (cannot-open messages,
name-rule messages per variant) are example tests that enumerate every case instead
(see Testing Strategy).

### Property 1: View-area resolution order and threshold

*For any* listing phase, active view, visible count, filter text, start instant and
elapsed time, `resolve` returns exactly the state the first applicable rule of
Requirement 9.1 names. In particular, a `Pending` listing gives `Blank` for every
elapsed time below 150 ms and `Loading` for every elapsed time of 150 ms or more, and
`Empty` or `NoMatches` never appears unless the listing is `Complete`.

**Validates: Requirements 9.1, 9.9**

### Property 2: Drafts never lose input

*For any* sequence of user edits to one id, and *for any* interleaving of Definitions in
which the plugin echoes the emitted values in order and with any lag, the shown value
after every step equals the latest user edit. When the plugin finally echoes the
latest edit, the draft is gone.

**Validates: Requirements 5.1, 5.2, 5.3, 5.8**

### Property 3: Plugin-set values win

*For any* draft state and *for any* Definition value that was never emitted for that id
and differs from the previous Definition's value, the shown value after reconciling is
the Definition's value and no draft remains.

**Validates: Requirements 5.5, 5.9**

### Property 4: Draft history is bounded

*For any* sequence of edits without a Definition in between, the draft's emitted-value
history never exceeds 32 entries and always ends with the latest edit.

**Validates: Requirements 5.7**

### Property 5: Analysis is deterministic and assigns ids once

*For any* generated `ViewNode` tree within the limits, `analyze` returns equal results
on repeated runs. Every Element_Id that occurs has exactly one owner, the first in
pre-order. Every other occurrence is non-owning. One `DuplicateId` note exists per
duplicated id. `nodes.len()` equals the tree's node count.

**Validates: Requirements 6.7, 7.1, 7.3**

### Property 6: Limits are enforced without recursion

*For any* tree with more than 5,000 nodes, or deeper than 32 levels (including chains
far deeper than the stack could recurse through), `analyze` returns the matching
`LimitBreach` and does not overflow the stack. *For any* tree within both limits, it
returns `Ok`.

**Validates: Requirements 7.4**

### Property 7: Rename preselection is a valid prefix

*For any* name and folder flag, `stem_range` returns a range starting at 0 and ending
on a UTF-8 character boundary, non-empty when the name is non-empty. It is the whole
name for folders and for files whose last `.` is first, last or absent, and otherwise
ends at the last `.`. `grapheme_range` of that range is ordered and does not exceed
the name's grapheme count.

**Validates: Requirements 14.1, 14.3, 14.4**

### Property 8: New folder names are fresh

*For any* set of existing names and path style in which some candidate up to
`New folder (9999)` is free, `new_folder_name` returns a candidate not in the set under
that style's comparison, and no smaller free candidate exists.

**Validates: Requirements 13.1, 13.3, 13.4**

### Property 9: Notification expiry and limit

*For any* sequence of pushes, dismissals and ticks, the stack after each tick holds
exactly the notifications that have details or were raised less than 5 s before the
tick. Its length never exceeds 5. An eviction removes a timed notification whenever one
exists.

**Validates: Requirements 16.3, 16.4, 16.7, 16.9**

### Property 10: Result text and tone

*For any* operation kind, completed count, failed and skipped lists and cancelled flag,
the result text starts with the kind's verb and the completed count, contains the
`failed`, `skipped` and `cancelled` parts exactly when they apply and in that order,
and the tone follows Requirement 17.4. The details list has one line per failed and
then per skipped item, in input order.

**Validates: Requirements 17.2, 17.3, 17.4, 17.5**

### Property 11: Diagnostics order and retry targets

*For any* list of rows, `set_rows` orders them by time descending, with later input
position first among equal times. `retry_targets` lists each distinct plugin of the
rows exactly once, in the order of each plugin's newest row, and omits rows without a
plugin.

**Validates: Requirements 19.2, 19.3**

### Property 12: Restore only what moved

*For any* two consecutive analyses and recorded memory, `next_definition` returns no
operation for an id with an unchanged path and kind. It returns `Focus` only for the
focused input when its path changed, and `ScrollTo` only for scrollables with a
recorded offset whose path changed or which reappeared.

**Validates: Requirements 6.1, 6.4, 6.5**

### Property 13: Reduce stays total with overlays

*For any* frame state (with or without a dialog, notifications and an open drawer) and
*for any* sequence of frame messages, including the new ones, `reduce` returns without
panicking. While a dialog is pending, a further `Submit` emits no request. While a
dialog is open, no key except Esc and Enter changes anything but the dialog.

**Validates: Requirements 12.3, 12.6, 20.2, 20.3**

### Property 14: Esc closes the newest overlay first

*For any* frame state, `resolve_escape` returns the first applicable action in the order
dialog, popover, diagnostics, path edit, filter, selection.

**Validates: Requirements 20.1**

### Property 15: Wording is total and path-free

*For any* `EngineError` built from generated variants, paths and messages, and *for any*
`NameRule` including every `ForbiddenCharacter(c)`, the wording functions return a
non-empty string. No result contains the error's path text or message text, and each
`ForbiddenCharacter(c)` message contains `c` (or its `U+00XX` form for control
characters).

**Validates: Requirements 10.2, 10.3, 14.9**

## Error Handling

| Situation | Handling |
|---|---|
| Definition over the limits | `set_definition` keeps it out of the renderer and resolves `ViewFailed` with "The view is too large to draw", plus a `Limit` note (7.4) |
| Duplicate Element_Id | The first owns it; the others render without id or draft; a `DuplicateId` note (6.7) |
| Unrenderable property combination | The substitution table; a `Substitution` note (7.2) |
| Stale message (older generation) | Dropped in `ViewArea::update` |
| Message whose node index has no action | Treated as `Nothing`; it cannot happen with a matching generation, but `update` never indexes unchecked |
| Restore operation for a widget id that no longer exists | Iced operations ignore unmatched ids, so it is a no-op |
| `now` earlier than a start instant | `saturating_duration_since` gives zero, so the result is `Blank` or "not expired" |
| Dialog update with no dialog open (`DialogRejected`, `DialogClosed`) | Ignored |
| Non-exhaustive `EngineError`, `NameRule`, `IoKind` | A wildcard arm with the generic sentence; no `unreachable!` |
| Text cut on a multi-byte boundary | `first_line_capped` and the 1,000-char cut use `char_indices`, never byte slicing at arbitrary offsets |

No new code calls `unwrap`, `expect` or indexing on data from a plugin or the
Application (structure.md).

## Testing Strategy

### Unit tests (pure, no window)

- `wording`: every row of the three tables, including each `IoKind` and each
  `NameRule` variant on both path styles (10.4, 14.11).
- `model::resolve`: one example per state and the priority pairs, for example `Failed`
  beats `ViewFailed` and `Partial` with zero entries gives `Content`.
- `analysis`: each substitution, the root-scrolls flag, Id_Path text.
- `drafts`, `memory`: the flows in the main-flow section as examples.
- `dialog`: the story's examples (`report.pdf` → `report`, `.bashrc`, a folder,
  `archive.tar.gz`), `New folder (2)` and the case-insensitive Windows collision, and
  the reducer table rows.
- `notify`: 4.9 s kept and 5.0 s removed, details kept forever, eviction order, result
  texts for each kind.
- `diagnostics`: ordering, retry strip, the 500-row cut text.
- `reduce`: Esc order with every overlay, the dialog key gate, `OpenDiagnostics`
  opening the drawer and still emitting the request, `ClearFilter`.

### Property-based tests

Properties 1 to 15 above, with `proptest` (already a view-host dev-dependency).
Generators: bounded `ViewNode` trees (depth ≤ 6, width ≤ 6, ids from a small alphabet
so duplicates occur), and deep chains built iteratively for Property 6. Draft scenarios
are generated as an edit list plus an echo schedule.

### Iced headless tests

- `tests/primitives.rs` (Requirement 22.1 to 22.3):
  - Build a Definition with every primitive in a `Simulator` at 900 × 560, find texts,
    click the button, type and submit into the input, flip the toggle and choose a
    select option, then check the mapped messages and the resulting
    `ViewAreaOutput::Action` values.
  - The re-render test drives Iced's `UserInterface` directly through
    `iced_test::runtime`. It builds, focuses the input with a widget operation, types,
    moves the cursor left, keeps `into_cache()`, rebuilds with a changed-property
    Definition, types again, and asserts the inserted position. This is needed because
    `Simulator` cannot rebuild from a cache.
- `tests/overlays.rs` (22.4 to 22.6): every View_Area_State, each Dialog, a Notification
  with Details, and the drawer, in both themes. Also the three view-failed buttons, and
  "no message while a dialog is open" by clicking a toolbar control and a view-area
  button behind the backdrop.
- Both files run with `ICED_TEST_BACKEND=tiny-skia` as in CI (22.7).

### Performance check

`#[ignore]` test `render_5000_nodes_under_budget` (Requirement 21.1) builds a
5,000-node Definition: rows of text, icon, badge and button inside columns. It runs
`analyze` once, then times 100 `ViewArea::view` calls and asserts a median of at most
8 ms. It is run with `cargo test -p view-host --release -- --ignored` and the
measurement is recorded in `tasks.md`.

### Integration

The Example (Requirement 23) is the manual check of layout and flows. Real data
wiring is MOR-25.

## Performance Considerations

| Cost | Approach |
|---|---|
| Definition analysis | Once per Definition, O(n), iterative (21.2) |
| Element build per frame | O(n) widgets; text borrowed; actions not cloned; icon handles cached; one `Vec<Choice>` per select (21.3) |
| Per-message work | `update` is O(1) except node lookup, O(n ≤ 5,000) per user interaction (21.5) |
| Scroll events | `on_scroll` only on id-owning scrollables; each event is one `HashMap` insert |
| Timers | 50 ms only while loading is pending under 150 ms; 250 ms only while a timed notification exists (21.4) |
| Overflow detection | Two layout passes of the plugin content in the guard (record and measurement), plus one walk over the measured nodes (8.4, amended); measured at a median **2.038 ms** for 4,996 nodes in release, against a 16 ms (2 × 8 ms) budget |
| Diagnostics drawer | At most 500 rows, messages cut at 1,000 characters for layout |

## Security Considerations

- Plugin text is drawn as text only; nothing is interpreted as markup.
- Every plugin-derived size is bounded before rendering: node count, depth, and through
  MOR-21 the 4 KiB per text. The renderer cannot be driven into unbounded recursion
  (Property 6). The Definition_Analysis deliberately does not re-enforce the 4 KiB
  per-text budget: MOR-21's plugin runtime owns it (view.md §"Budgets"), and the host
  would only see text already truncated upstream.
- No path or OS error text reaches dialogs, notifications or states except Detail_Line
  paths, which the Application supplies as display text for the user's own files.

## Dependencies

No new crates. Iced 0.14 APIs used: `widget::{opaque, stack, mouse_area, scrollable,
text_input, toggler, pick_list, progress_bar, rule, svg, container, column, row}`,
`widget::operation::{focus, select_range, move_cursor_to_end, scroll_to}`,
`widget::text_input::Value`, `time::every` (enabled by the `tokio` feature),
`advanced::widget::Widget` for the OverflowGuard, and `iced_test::runtime::UserInterface`
in tests.

## Acceptance criteria traceability

| Story acceptance criterion | Requirements | Evidence |
|---|---|---|
| Every Must primitive renders and its action carries the payload | 2, 3, 4, 22.1, 22.2 | `tests/primitives.rs` |
| Same-id input keeps focus and cursor across a re-render | 6.1, 22.3 | `UserInterface` rebuild test |
| Loading under 150 ms shows nothing; pure function of time | 9.1, 9.9 | Property 1 |
| Each listing `EngineError` has a cannot-open message | 10 | `wording` table tests |
| Each `NameRule` has a rename message | 14.9, 14.11 | `wording` table tests, Property 15 |
| Rename preselects `report`; whole name for folder or dotfile | 14.1, 14.2 | `dialog` examples, Property 7 |
| View-failed card emits Retry, Use default explorer, Open diagnostics | 11.2 to 11.4, 22.5 | `tests/overlays.rs` |
| While a dialog is open the frame and view ignore input | 12.2, 12.3, 12.10, 22.6 | Property 13, `tests/overlays.rs` |
| Details notification stays; others close after 5 s | 16.3, 16.4 | Property 9 |
| Gates pass on Linux and Windows | 25 | `tasks.md` record |

## Decisions to confirm

| # | Decision | Why | Alternative |
|---|---|---|---|
| D1 | Layout and token-correct styling only; no animation, shadows or tuned spacing | Story goal: works and is laid out correctly; integration polishes | Polish now (slower, conflicts with the integration pass) |
| D2 | State order: CannotOpen > Blank/Loading > ViewFailed > NoViews > NoMatches/Empty > Content | A listing error explains everything; a broken view must be visible even in an empty folder | Empty before ViewFailed (hides plugin bugs) |
| D3 | `Empty` / `NoMatches` only when the listing is `Complete` | Prevents an "empty" flash while later pages arrive | Show empty on any zero count |
| D4 | Drafts with an echo history (32) for input, toggle and select | Controlled `text_input` drops keystrokes when `render` lags | Uncontrolled inputs (plugin cannot set the value) |
| D5 | Positional state + restore for moved ids; no `keyed_column` | Covers rows and cross-parent moves; less code | `keyed_column` for columns only |
| D6 | Enter confirms every dialog, including permanent delete | view.md requires full keyboard operation, and Iced 0.14 buttons take no keyboard focus | Enter does nothing in delete dialogs (mouse only) |
| D7 | Non-growing `spacer` = `md` along the parent axis | A zero-size spacer is useless; `md` is the base gap | Zero size |
| D8 | `progress` with tone `default` draws in `accent` | `text` colour reads as a bar outline, not a fill | `text` colour |
| D9 | Notification limit 5, every card closable, details expand inline | Bounded stack; a sticky card must be dismissible; no second modal | Unbounded; details in a dialog |
| D10 | Renaming to the same trimmed name closes without a request | Nothing to do; avoids an engine round trip | Send it anyway |
| D11 | Own wording tables instead of `NameRule`'s `Display` | Sentence case and "on Windows" for the dialog; the engine string stays a log string | Capitalise `Display` |
| D12 | Diagnostics drawer at 40 % of the View_Area, 500 rows | Bounded layout; enough history | Full ring (200 per plugin × N) |
| D13 | Messages carry `(generation, node)`, not cloned actions | No per-frame `BTreeMap` clones; stale messages are dropped | Clone actions into messages |

## view.md write-back

| Section | Write-back |
|---|---|
| §5.2 | State order (D2); `Empty` waits for a complete listing (D3); the loading indicator may be static in v1 |
| §5.1 | Overflow note at most once per Definition until content fits again |
| §7 | Non-growing spacer size (D7); progress default tone (D8); the substitution table; widget ids are `morph.view.<id>`; the Draft rule (D4); moved ids restore focus with the cursor at the end, and scroll offsets |
| §4.5 | Enter confirms (D6); same-name rename closes (D10); notification limit, close button and inline details (D9); the result-text format of Requirement 17; the name-rule and short-reason tables (D11) |
| §4.4 | Drawer size and row limit (D12); one Retry per plugin in a strip above the rows |

## Follow-ups (not in this story)

- Switch the frame's own `icon_element` to the cached icon handles.
- Animated loading indicator and transitions (integration).
- Watch a focused view input precisely, using an Iced focus query instead of "last
  edited", if the cursor-to-end restore turns out to be noticeable.

## Related documents

- `docs/specs/view.md` §4.4, §4.5, §5.1, §5.2, §7, §8.1, §9, §11, §12
- `docs/specs/engine.md` §4.7, §5.7
- `docs/specs/plugin.md` §10.2, §13, §15
- The view-frame spec's `design.md` (MOR-22)
- The engine-operations spec's `design.md` (MOR-17)
