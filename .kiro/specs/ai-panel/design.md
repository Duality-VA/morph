# Design Document

Feature: ai-panel, Jira MOR-27 "AI panel: right-hand side panel for the plugin-creating assistant".

| Relation | Story | What crosses the boundary |
|---|---|---|
| Builds on | MOR-17…MOR-25 (engine, platforms, plugin host, view host, app shell) | `Vfs`, file operations, `Runtime`, `LocationEvent`, `FrameState`, the pure `Update_Function`, `Command`, settings and response pumps |
| Parallel with | MOR-26 (`default-explorer`, `notes`) | The generated-plugin path uses the same public plugin API; overlap is limited to the view switcher, `Views` update and three documents |
| Produces | `crates/ai-host`, the assistant panel, engine file writes, runtime plugin addition | A provider-neutral agent host, host-owned panel, approved tool execution and live plugin installation |
| Writes back | `docs/specs/view.md`, `plugin.md`, `engine.md`, `integration.md`, `README.md` | The long-form contracts named by Requirement 1 and a separate README assistant section |

## Overview

MOR-27 adds a host-owned assistant panel to the right side of Morph's body. The first
implementation priority is an end-to-end working path: open and close the correctly
positioned panel, connect a provider, stream a turn, approve a file plan, install a Lua
plugin, and see its offered views without restarting. Token styling and visual refinement
come after those flows work.

The feature has three boundaries:

1. **`ai-host` owns meaning and policy.** It owns connections, provider adapters, the
   agent loop, typed tools, permission decisions, budgets, redaction, chat persistence and
   the deterministic fake provider. Its public surface names only Morph types. No `rig`
   type crosses it.
2. **`view-host` owns drawing and interaction.** A self-contained
   `frame/assistant/` module draws the panel from plain `view-model` transcript data and
   reduces panel messages. It has no dependency on `ai-host` or `plugin-host`.
3. **`app` owns effects.** The Shell bridges assistant requests to the engine, operation
   queue, key store, plugin runtime, opener, settings and internal data directories. The
   pure `Update_Function` describes work; the `Command` runner performs it away from the
   user-interface thread.

The security model does not depend on the model following instructions. Tool arguments are
decoded into typed Rust values. `PermissionGate` decides from those values, the fixed turn
scope, the mode and grants. A file, model response or instruction can request a tool, but
only a user input event or an existing grant can approve it. User-file tools have no direct
filesystem access and there is no permanent-delete tool.

### Research summary

The following findings were checked while writing this design and determine the choices
below:

- **Rig 0.47.1.** crates.io reports `rig-core =0.47.1`, `rig-agent =0.47.1` and
  `rig-reqwest =0.47.1`, MIT, minimum supported Rust version 1.97.1. `rig-core` exposes
  provider wires, `Model`/`DynModel`, `Streamed`, `StreamEvent` text/reasoning/tool
  argument events, model listing, `catalog`, and `redact`. `rig-agent` owns the agent loop.
  `AgentRunner::stream` exposes streamed assistant and tool lifecycle items;
  `AgentHook::on_dispatch` runs before a tool handler and can proceed, patch or deny; and
  `DynamicTool::new` accepts a runtime-generated JavaScript Object Notation (JSON) schema
  and async callback. The `rig_tool` derive was checked but is deliberately not used:
  deriving it on shared tool argument types would couple those types to Rig. Morph uses
  `schemars` over its own argument structs, then converts schemas to `DynamicTool` only in
  the provider implementation module. This keeps Requirement 2.9 true. Rig documents
  hooks as suitable for approval and guardrail flows, and `AgentRunner` as the owner of
  one prompt's loop ([Rig hooks](https://rig.rs/docs/concepts/hooks/),
  [AgentRunner](https://rig.rs/docs/concepts/agentrunner/),
  [rig-core 0.47.1](https://docs.rs/rig-core/0.47.1/rig_core/),
  [rig-agent 0.47.1](https://docs.rs/rig-agent/0.47.1/rig_agent/)).
- **Provider transport.** `rig-reqwest` can wrap a caller-built `reqwest::Client`; Rig
  provider configurations can connect to that client. The Shell therefore uses
  `reqwest =0.13.5` with Rustls and a redirect policy that rejects any change of scheme,
  host or effective port. This is stricter than Rig's default, which strips credentials
  before a cross-origin redirect, and implements Requirement 15.11 directly
  ([reqwest 0.13.5](https://docs.rs/reqwest/0.13.5/reqwest/redirect/struct.Policy.html)).
- **Provider failures and catalog.** Rig 0.47.1 preserves response status and headers,
  classifies 401/403 authentication, exposes retry-after parsing and context-overflow
  detection, and its built-in catalog provides context window, reasoning, tools and
  pricing when known. Morph maps these into its own `ProviderError`; raw bodies and Rig
  errors never cross the adapter.
- **Key storage.** crates.io reports `keyring =4.2.0`, MIT OR Apache-2.0, minimum supported
  Rust version 1.88. Its default `v1` feature selects Windows Credential Manager on
  Windows and the Secret Service through zbus on Linux. `Entry::new`, `set_password`,
  `get_password` and `delete_credential` cover Morph's needs; `store_status` and typed
  failures distinguish a missing/unavailable store. Calls are blocking and therefore run
  through `spawn_blocking`, never in `Update_Function`
  ([keyring 4.2.0](https://docs.rs/keyring/4.2.0/keyring/v1/index.html)).
- **Markdown.** Iced 0.14 has an optional `markdown` widget backed by
  `pulldown-cmark`, but the workspace does not enable that feature. More importantly, its
  accepted syntax is broader than Morph's subset and it does not provide the required
  `Markdown_Doc -> text -> Markdown_Doc` contract. OD-3 therefore uses a small parser and
  printer in `view-model`; no Markdown dependency is added. The panel renders that block
  tree with ordinary Iced widgets.
- **Composer.** Iced 0.14's `text_editor` supports a widget id, explicit height,
  `max_height` and key binding. The composer uses it rather than trying to make the
  one-line `text_input` grow.
- **Icon.** `assets/icons/manifest.toml` already identifies Tabler Icons 3.53.0 under the
  repository's Tabler MIT licence. The 3.53.0 distribution contains the outline
  `sparkles.svg`; PD-1 is valid. `assistant = "sparkles"` is added to the manifest and
  `IconName::Assistant` to `view-model`.
- **Existing code seams.** `Vfs` has defaulted `create_dir`, `rename` and `start` methods
  but no write method. `PlatformFs` already has `create_new`, `PlatformWriter` and
  no-replace rename, so create-new writing is mostly present; replace needs one platform
  replace primitive. `Runtime::reload` rejects an unknown plugin and discovery runs only
  at startup, confirming both requirement gaps. The frame currently builds
  `row![sidebar, divider, view_region]`, and notifications wrap that whole row. The panel
  layout must therefore move notifications into the view slot and make that slot
  responsive, rather than layering the panel above the entire body.

Content from external sources was rephrased for compliance with licensing restrictions.
Versions must be checked again when implementation edits `Cargo.toml`; this design records
what was observed, not a future crates.io state.

## Goals and non-goals

**Goals**

- Correct docked/overlay panel geometry for every supported window, sidebar and stored
  panel width (Requirements 3-5).
- Complete empty, setup, chat, history, settings, plan-approval and plugin-install flows
  with keyboard access (Requirements 6-13, 17-18, 23-24, 27).
- Provider-neutral streaming and tool calling, with all Rig use behind `ProviderClient`
  and a no-network `FakeModel` (Requirements 7, 11, 22-23, 29).
- Code-enforced scope, approval, grant and mode boundaries (Requirements 15-19).
- OS keychain storage, content-free chat history, privacy/tool logs and redaction
  (Requirements 8, 20-21, 27-28).
- Engine-level atomic file writing and runtime plugin addition through public contracts
  (Requirements 25-26).
- No blocking work on the user-interface thread, and properties for the universal
  invariants (Requirements 31 and 33).

**Non-goals**

- Model billing or provider selection on the user's behalf, OAuth, cloud chat sync, web
  search, external agent protocols, images, voice or attachments.
- An editor for generated plugin source. The approval card is read-only.
- Permanent deletion, changing bundled plugins, or changing a plugin from another
  conversation.
- Visual polish beyond existing tokens, correct hierarchy, focus and usable error states.
- Letting plugins call the assistant or draw outside the view area.

## Architecture

### Crate and module layout

```text
crates/
  ai-host/
    Cargo.toml
    src/
      lib.rs                    public, Rig-free surface
      runtime.rs                AssistantHandle, request/event pumps, cancellation
      provider.rs               ProviderClient trait, ProviderEvent/Error, FakeModel
      providers/rig.rs          all rig-core/rig-agent use, provider construction,
                                catalog lookup and Rig secret detection
      agent.rs                  Turn coordinator and state machine
      tools/
        mod.rs                  ToolSpec and typed argument structs + generated schemas
        read.rs                 list/stat/read/find validation
        plan.rs                 Plan parsing and execution protocol
        plugin.rs               proposed package validation and repair state
      permission.rs             PermissionGate, grants, scope and decisions
      budget.rs                 TurnBudget counters
      redact.rs                 Redactor over rig redact plus Morph key formats
      key_store.rs              KeyStore trait, keyring implementation, memory fake
      chat_store.rs             ChatFile persistence and damaged-file isolation
      tool_log.rs               JSON Lines audit log and rotation
      instructions.rs           compiled AGENTS.md and Plugin Skills
      error.rs                  typed public errors
    instructions/
      AGENTS.md
      plugin-api.md
      plugin-sandbox.md
  view-model/src/
    assistant.rs                transcript, cards, MarkdownDoc and panel boundary DTOs
    markdown.rs                 pure parser/printer and supported-construct list
  view-host/src/frame/assistant/
    mod.rs
    state.rs                    PanelState and screen substates
    message.rs                  PanelMessage
    reduce.rs                   pure screen/focus/interaction state machine
    ui.rs                       panel and overlay rendering
    markdown.rs                 MarkdownDoc -> Iced elements only
  app/src/assistant/
    mod.rs                      wiring and conversion at boundaries
    bridge.rs                   channel-backed ToolEnvironment implementation
    update.rs                   pure assistant event/request reducer
    commands.rs                 async provider/store/key/tool commands
    plans.rs                    operation-queue plan sequencing
    plugins.rs                  write, prepare, add, repair, choose view
    settings.rs                 assistant settings conversion
```

The Shell adds `ai-host`; no other workspace crate does. `ai-host` depends on only
`engine-core` and `view-model` among workspace crates. It does not call `Vfs` for a user
file itself: the `engine-core` dependency supplies `VfsPath`, `Entry` and typed error/data
transfer objects for its public tool protocol. Internal chat/log files are private
`Data_Directory` state, written off the user-interface thread by bounded store modules.

Dependencies checked for `ai-host` are `async-trait`, `futures`, `keyring =4.2.0`,
`reqwest =0.13.5` with Rustls, `rig-core =0.47.1` with `reqwest` and `rustls`,
`rig-agent =0.47.1`, `schemars =1.2.3`, `serde`, `serde_json`, `thiserror`, `tokio`,
`url =2.5.9` and `uuid =1.29.3`. Exact versions are declared once in workspace
`Cargo.toml`. `rig-core` is declared with `default-features = false` and only `reqwest` and
`rustls`; `rig-agent` also disables its unused derive default because Morph builds dynamic
tools. Because Rig 0.47.1 requires Rust 1.97.1, implementation raises
`workspace.package.rust-version` from 1.91 to 1.97.1; the installed 1.100 toolchain satisfies
it, and CI must report a compiler at least that new. Leaving 1.91 would advertise a minimum
version that cannot build the dependency graph. `view-model` gains no dependency; its direct
normal dependencies remain exactly `thiserror` and `toml`.

### Dependency direction

```mermaid
flowchart TD
    app["app / Shell"] --> ah["ai-host"]
    app --> vh["view-host"]
    app --> ph["plugin-host"]
    app --> efl["engine-fs-local"]
    ah --> ec["engine-core"]
    ah --> vm["view-model"]
    ah --> rig["rig-core + rig-agent\n(private adapter only)"]
    vh --> ec
    vh --> vm
    ph --> ec
    ph --> vm
    efl --> ec
    epl["engine-platform-linux"] --> efl
    epw["engine-platform-windows"] --> efl
```

`crates/view-model/tests/dependency_direction.rs` gains explicit assertions that:

- `ai-host` has no direct workspace dependency except `engine-core` and `view-model`, and
  its closure contains no Iced, `mlua`, `view-host`, `plugin-host`, `engine-fs-local` or
  platform crate;
- only `morph` directly depends on `ai-host`;
- `view-host` has no `ai-host` or `plugin-host` in its closure;
- the existing strict `view-model` direct dependency set is unchanged.

### Runtime boundaries

```mermaid
flowchart LR
    subgraph UI["User-interface thread"]
        W["assistant widgets"] --> PR["assistant::reduce"]
        PR --> U["app Update_Function"]
        U --> AS["AppState + PanelState"]
    end
    subgraph AR["Tokio async runtime"]
        PUMP["assistant event pump"]
        AH["AssistantRuntime / AgentLoop"]
        PC["ProviderClient"]
        TB["Tool bridge"]
        STORES["ChatStore / ToolLog"]
    end
    subgraph BLOCK["blocking workers"]
        KS["OS keychain"]
        PD["plugin prepare/discovery"]
    end
    U -->|AssistantRequest| AH
    AH --> PC
    AH --> STORES
    AH -->|ToolRequest| TB
    TB -->|Msg with oneshot reply| U
    U -->|Command| VFS["Vfs / OperationQueue"]
    AH -->|AssistantEvent| PUMP --> U
    AH --> KS
    U --> PD
```

The `AssistantRuntime` is started as an application `Command`. It returns a cloneable
`AssistantHandle` and an `AssistantEvents` receiver. A response-pump task reads that
receiver and emits one `Msg::AssistantEvent` at a time, exactly like the plugin response
pump. `AssistantHandle::send` only queues data and is safe from the update thread.
Provider calls, chat/log writes and user-instruction reads run on Tokio. Keyring and plugin
preparation use `spawn_blocking`. Engine methods and the operation queue remain Shell
commands.

The `ToolEnvironment` implementation in `app` is a channel bridge. Each async method creates
a oneshot reply, sends a `Msg::AssistantToolRequest`, then awaits the reply. The update
function validates the request generation and creates existing engine commands. It holds no
mutex and no lock crosses an await. A tool cannot bypass this bridge because Rig dynamic
tool callbacks are private and hold only an `Arc<dyn ToolEnvironment>`.

### One turn

```mermaid
sequenceDiagram
    participant UI as Panel / Update_Function
    participant A as ai-host AgentLoop
    participant R as Rig ProviderClient
    participant G as PermissionGate
    participant S as Shell ToolEnvironment
    participant E as Engine / OperationQueue

    UI->>A: StartTurn(scope, mode, context, text)
    A->>A: fix ScopeFolder + fresh TurnBudget
    A->>R: run_turn(instructions, history, mode tools)
    R-->>UI: text/reasoning/status events (via pump)
    R->>G: typed tool call at on_dispatch
    G-->>R: allow / require decision / refuse
    alt approval needed
        G-->>UI: ApprovalNeeded(card, decision id)
        UI->>G: user decision event
    end
    R->>S: approved typed ToolRequest
    S->>E: Vfs command or queued plan operation
    E-->>S: typed result, final KeepBoth names included
    S-->>R: ToolResult
    R->>R: feed result to model and continue
    R-->>A: final reply / typed failure / cancelled
    A-->>UI: TurnEnded and save outcome
```

The real provider adapter builds one `rig_agent::AgentRunner` per Morph turn with
`tool_concurrency(1)`, Morph's dynamic tools and a `GateHook`. The hook parses the tool's
JSON into the tool-specific Rust argument type before policy. Malformed arguments are a
failed tool result, never a call to the Shell. `on_dispatch` asks `PermissionGate`; a denied
call becomes a typed refusal result. The dynamic tool callback performs the already-decided
request through `ToolEnvironment`. The agent stream is translated immediately to
`ProviderEvent` values. Dropping/aborting the runner stream cancels the provider request.

Rig controls the mechanical model-call/tool-result loop. Morph's `AgentLoop` controls all
product policy around it: mode-specific tools, scope, approvals, budgets, cancellation,
step records, privacy records, repair counts and persistence. `FakeModel` implements the
same `ProviderClient` contract without Rig or network and replays scripted events.

### Panel layout

The body is refactored into a fixed sidebar and one responsive content slot:

```text
normal / docked
┌ toolbar ──────────────────────────── Assistant ┐
├ path bar ──────────────────────────────────────┤
├ sidebar ┆ view region     ┆ assistant panel ──┤
│         ┆ notifications  ┆                    │
│         ┆ diagnostics    ┆                    │
├ status bar ────────────────────────────────────┤

small / overlay
├ sidebar ┆ view region                          │
│         ┆ notifications left of ┌ assistant ┐ │
│         ┆ diagnostics below     │ overlay   │ │
│         ┆                       └───────────┘ │
```

A pure `panel_layout(window, sidebar, stored)` function returns exactly one of:

```rust
enum PanelLayout {
    Closed,
    Docked { width: u16 },
    Overlay { width: u16 },
}
```

The calculation clamps stored width to 300..=640. Let `available = window - sidebar` and
`max_docked = available - 320`. If `max_docked >= 300`, the result is docked at
`min(stored, max_docked).clamp(300, 640)`. Otherwise it is a 300-pixel overlay. The
calculation uses saturating arithmetic. It never changes the stored width. Resizing above
the threshold recomputes `Docked` using the stored width.

The view region owns its diagnostics layer. Notifications receive a right inset equal to
the rendered panel width while the panel is open, including overlay mode. Thus the panel
never covers notifications, the diagnostics drawer is still clipped to the view region,
and the toolbar/path/sidebar/status geometry does not move. The panel's left divider is a
one-pixel rule with the existing six-pixel drag hit target; overlay mode adds a token-based
shadow.

### Shared-file and MOR-26 overlap budget

Panel code lives under `frame/assistant/`. Shared frame changes are mechanical hooks:

| Shared file | Exact change |
|---|---|
| `crates/view-host/src/frame/mod.rs` | declare and re-export the `assistant` module |
| `frame/ui.rs` | one body-slot hook that asks `assistant::body(...)` to compose the view region and panel |
| `frame/state.rs` | one `pub assistant: PanelState` field, initialised from default |
| `frame/toolbar.rs` | append the Assistant control after Settings and expose pressed state |
| `frame/keymap.rs` | define/test the exact Ctrl+Shift+A chord helper; the assistant interceptor consumes it |
| `frame/message.rs` | one `FrameMessage::Assistant(PanelMessage)` wrapping variant |
| `view-model/src/icon.rs` and icon assets | add the `Assistant` icon mapping |

`frame/reduce.rs` is not changed. `app/src/assistant/update.rs` intercepts the wrapping
message, Assistant toolbar control and shortcut before delegating every other frame message
to the existing reducer. It calls `view_host::frame::assistant::reduce`. The panel's own
focus member represents the fourth region while open; when focus leaves it, the existing
`FrameState.focus` again represents Sidebar, Path bar or View area. Panel reducer methods
maintain the invariant that panel focus and a non-panel region are never both visually
active.

MOR-26 overlap is limited to:

- `app/src/update/views.rs`: after a runtime-added plugin's load result, apply the returned
  `ViewChosen`/offered list through the existing path. No alternate switcher is added.
- The existing `HostUpdate::Views` and `Session_View_Choice` flow: reused unchanged.
- `docs/specs/view.md`, `docs/specs/plugin.md` and `README.md`: MOR-27 edits separate
  assistant/runtime paragraphs and never README's "Project status".

No file under `plugins/` is modified.

## User-interface state machines

### Top-level panel and focus

```mermaid
stateDiagram-v2
    [*] --> Closed
    Closed --> Open: toolbar or Ctrl+Shift+A
    Open --> Closed: toolbar or Close
    state Open {
        [*] --> Empty
        Empty --> Setup
        Setup --> Chat
        Chat --> History
        History --> Chat
        Chat --> Settings
        Settings --> Chat
    }
```

Opening restores the retained `PanelState.screen`, scroll anchor and composer. If no
connection is active, the rendered screen is Empty regardless of a stale Chat screen.
Opening from the toggle or entering the panel by Tab focuses the composer when Chat is
shown; otherwise it focuses the first enabled control. Closing moves focus to the view
area. While a modal frame dialog is open, the panel emits no message.

The panel intercepts Tab only while open. Forward order is Sidebar -> Path bar -> View area
-> Panel -> Sidebar; reverse order mirrors it. Ctrl+Shift+A fires in text controls and never
repeats. The text-focus query includes every panel editor id, so existing text-wins commands
edit text. Escape closes an assistant popover first, then returns History/Settings to Chat,
and otherwise does nothing; it does not cancel a turn or close the panel.

### Empty and connection setup

```mermaid
stateDiagram-v2
    [*] --> Empty
    Empty --> Provider: Connect
    Provider --> Empty: Cancel
    Provider --> Credentials: choose provider
    Credentials --> Provider: Back
    Credentials --> Testing: Test connection
    Testing --> Credentials: failure or timeout
    Testing --> Model: success
    Model --> Credentials: Back
    Model --> Saving: Save
    Saving --> Model: key/store/settings failure
    Saving --> Chat: success
```

- **Empty:** exact title, local-key sentence and Connect button. It has no implicit
  network or keychain action.
- **Provider:** the eleven providers appear in Requirement 7.2 order with local badges.
- **Credentials:** label, masked key with show/hide, and conditional base URL. Validation
  is pure and updates inline on each edit. Test is disabled with an explicit reason.
- **Testing:** the same screen remains visible; its button becomes a progress indicator.
  A 15-second timeout wraps the complete list/verify request. A generation id drops a
  result from a cancelled or edited setup.
- **Model:** listed models are substring-filtered locally. If listing is unsupported after
  an authenticated request, a model-id field replaces the list. Catalog facts are joined
  by provider and exact model id; unknown values are blank. Save is disabled without a
  model id.
- **Saving:** keychain storage happens first. Settings are committed only after it
  succeeds. If a settings write then fails, the Shell deletes the newly written key when
  this was a new connection, restores the old key when editing, and reports the failure,
  so criterion 7.13 remains "save nothing". A Linux memory-only store is labelled before
  Save. Setup clears the typed key on Save, Cancel or successful completion.

Edit connection enters Credentials with stored non-secret values and an empty key field.
An empty key preserves the existing key. Remove asks for confirmation before deleting key
then settings. Key deletion failure leaves the connection in settings and shows an error,
so no orphaned saved connection silently loses its credential.

### Chat

The Chat is a fixed vertical composition:

```text
header: [Assist|Plugin] [connection · model ▾] [New] [History] [Settings] [Close]
plugin banner (Plugin only)
context: last/two/path · n selected
scrolling transcript
  user message
  ▸ 4 steps · 3.2 s
  assistant Markdown
  approval / success / error cards in chronological order
status line for current step…
composer (1..8 lines)                                      [Send|Stop]
```

The Shell rebuilds `TurnContext` in the same update that changes Location or Selection.
It contains display path, mode, platform and the first 50 selected display names. Starting
a turn copies that value and the engine `ScopeFolder`; later navigation does not mutate the
turn. Transcript autoscroll stays on while the viewport is at the bottom and turns off
when the user scrolls up; a "new messages" affordance returns to bottom.

Enter submits trimmed non-empty text only with no running turn. Shift+Enter inserts a
newline. During a turn, Stop replaces Send; composer input is retained and Enter does not
submit. Stop sets the cancellation token, denies a waiting approval, and signals a running
operation task. Partial text stays with `Stopped` and no error card.

Changing mode in an empty conversation mutates it. Changing mode in a non-empty
conversation first saves it and creates a new conversation. Plugin mode adds its banner,
plugin skills and plugin tools; Assist mode has no plugin write and Plugin mode has no file
mutation plan. New Chat preserves the currently displayed mode. The model dropdown changes
the active connection for the next turn, never an in-flight one.

### Steps and reasoning

Each tool call creates one Step before dispatch. The current Step label is the model label
only if its Unicode scalar count is 1..=60; otherwise Morph derives it from tool and target.
Only one status line is rendered. On completion it becomes a summary with count and elapsed
time rounded to one decimal.

Summary expansion shows label, duration and failure mark. Step expansion shows redacted
input, output/error and reasoning, truncating displayed output to 4 KiB without truncating
the result sent to the model. Reasoning is never rendered outside expanded steps. Reasoning
after the final tool is kept in a synthetic `Thinking` step. Approval, success and error
cards are separate transcript items and never hidden by step collapse.

### Approval cards and plans

A read outside scope creates a one-target card. A modification creates one Plan card with
the parsed operations in order. Cards display only typed operations, not model prose. The
only messages that resolve a card are button events carrying its `DecisionId`; stale or
replayed events do nothing.

Approve runs once. Session/folder approval records the grant before execution, then runs.
Deny returns the refusal and runs nothing. Stop is equivalent to denial plus turn
cancellation. Once decided, buttons are replaced by the decision; operation outcomes fill
in as they arrive. A plan stops at its first failed operation and marks later operations
not run. A granted plan still shows a noninteractive audit card.

### History and settings

History loads lazily when first opened. It sorts valid and damaged chat records newest
first, and supports Open, Rename, confirmed Delete and confirmed Clear All. A damaged file
has only Delete. Opening replaces the current conversation after saving it. Rename is
trimmed, non-empty and capped at 60 characters.

Panel Settings has three sections:

- **Connections:** list, active marker, Add, Edit, Remove and Set active.
- **Permissions:** session and folder grants with folder, capabilities and Revoke.
- **Privacy:** current-session sends newest first and total bytes.

Escape and Back return to Chat without closing the panel. A setting change that requires
persistence updates memory first and emits one settings command; failure rolls the value
back and shows an inline error.

### Provider failures and retry

The provider adapter maps errors before they reach UI. Failure cards and controls follow
Requirement 23 exactly. Retry starts a new provider run over the conversation state before
the incomplete assistant item; completed steps and operation outcomes stay in history and
are not dispatched again. There is no automatic retry. A context error offers New Chat; a
tool-support error offers Change Model. Raw bodies and credentials are dropped at the
adapter.

### Plugin-mode install flow

```mermaid
stateDiagram-v2
    [*] --> Reading: Plugin turn
    Reading --> Proposed: propose_plugin validates
    Proposed --> Denied: Deny
    Proposed --> Writing: Approve
    Writing --> Preparing: files written CreateNew
    Preparing --> Loading: prepared plugin added to Runtime
    Loading --> Success: Loaded and views registered
    Loading --> Repair: manifest/load/no-view failure
    Repair --> Writing: corrected propose_plugin / Replace
    Repair --> Failed: third repair still fails
    Success --> Chosen: Switch to this view
```

`propose_plugin` first validates id, allowed relative paths, count, per-package bytes,
manifest/view declarations and duplicate/path existence. Invalid proposals return a tool
result without a card. Approval fixes an immutable `PluginInstallPermit` containing the id,
root, exact allowed files and a digest of each initial content. First writes use
`CreateNew`. Repair proposals may change only those allowed package paths plus newly
proposed `views/<name>.lua` within the same approved folder; total limits are rechecked and
writes use `Replace`. There is no grant button.

After writes, a blocking `prepare_plugin` validates one directory. The pure runtime
`add_plugin` registers it and sends Load. The existing plugin response pump feeds the load
response through `Runtime::observe`, which emits `LocationEvent::PluginAdded` and, after
matching, the ordinary `ViewChosen` offered list. Success requires at least one registered
view. The success card marks offered views with buttons and score-zero views as unavailable.
Buttons call the existing `choose_view` path.

Load diagnostics become the next tool result. The same turn may repair at most three times.
A view failure from a plugin installed by the open conversation gets a Send Diagnostics
button; ownership is checked by conversation id and install record before starting a repair
turn. Files remain after final failure so the path can be inspected externally.

## Components and Interfaces

### `ai-host` public boundary

The following are contract sketches; names may be adjusted during implementation, but no
Rig type may appear in any public signature.

```rust
#[async_trait]
pub trait ProviderClient: Send + Sync {
    async fn test_connection(&self, connection: &ConnectionSecret)
        -> Result<ModelDiscovery, ProviderError>;

    fn run_turn(
        &self,
        request: ProviderTurn,
        tools: Vec<ToolSpec>,
        environment: Arc<dyn ToolEnvironment>,
        cancellation: TurnCancellation,
    ) -> ProviderStream;
}

pub trait ProviderStream: Send {
    fn into_events(self: Box<Self>) -> BoxStream<'static, ProviderEvent>;
}

#[async_trait]
pub trait ToolEnvironment: Send + Sync {
    async fn execute(&self, request: ToolRequest) -> ToolResult;
    async fn decide(&self, request: ApprovalRequest) -> ApprovalDecision;
}

pub struct AssistantHandle { /* request channel only */ }
pub type AssistantEvents = tokio::sync::mpsc::UnboundedReceiver<AssistantEvent>;
```

`ProviderEvent` has text, reasoning, step start/result, usage, final and typed failure
variants. `ProviderError` distinguishes unreachable, refused host, timeout,
authentication, rate limit with optional retry seconds, context overflow, unsupported tool
calls, incomplete stream and other safe message. Its `Display` never includes a response
body or API key.

`ToolSpec` contains Morph's name, description, canonical schema bytes and Capability. Equal
specs serialize byte-for-byte equally because schemas are canonicalized recursively by
sorting object keys before serialization. Tool arguments are deserialized into a distinct
struct per tool with unknown fields denied. The provider adapter converts `ToolSpec` to
Rig `DynamicTool` privately.

### Rig provider adapter

`providers/rig.rs` is the only module permitted to import a `rig_*` crate. A source test
scans `crates/ai-host/src` and fails if `rig_core`, `rig_agent` or `rig_` appears outside
that file. Catalog lookups and Rig's baseline secret detection are private helpers in the
same adapter and export only Morph `ModelOption` values or redacted text.

Provider construction uses:

- direct Anthropic and Gemini wires;
- OpenAI dialects for OpenAI, OpenRouter, Groq, DeepSeek, Mistral and xAI;
- Ollama's client for Ollama;
- OpenAI's configurable base URL for LM Studio and Custom.

Every one receives the same caller-built same-origin-only HTTP client. A connection's
origin is parsed once with `url`; any redirect whose `(scheme, host, effective_port)` differs
is refused. Streaming and tool calling are checked before the first turn using model
capabilities when known; a provider refusal during the call is mapped to
`ToolsUnsupported`.

The adapter sets tool concurrency to one because plan order, status lines and budgets are
sequential product contracts. `GateHook::on_dispatch` is the final pre-handler check. Tool
handlers carry a non-forgeable `AllowedCall` minted by the gate; `ToolEnvironment::execute`
accepts only that token internally, preventing a future handler from accidentally calling
the Shell before policy.

### Permission gate

```rust
pub enum GateDecision {
    Allow(AllowedCall),
    Ask(ApprovalRequest),
    Refuse(Refusal),
}

pub struct PermissionGate {
    session_grants: Vec<Grant>,
    folder_grants: Vec<Grant>,
}
```

Containment uses `VfsPath::is_within`, which compares provider and normalized path
components, not strings. A different provider, sibling prefix, path that failed to
normalize, symlink content read or ungranted hidden content is outside/approval-required.
The turn scope is immutable. Grants match capability and require every request target to be
within the grant folder. `WritePlugin` never matches a grant.

Mode is checked before grants: Assist refuses `WritePlugin`; Plugin refuses
`ModifyFiles`. `DeletePermanently` is rejected during Plan parsing, before a card. Plan
approval stores the exact normalized operation vector in `ApprovedPlan`; execution accepts
that value rather than the model's original JSON. This is the mechanism behind the
"exactly listed operations" property.

### Budget and cancellation

`TurnBudget` counts model/tool boundaries, provider-reported input plus output tokens, and
bytes of file content actually sent back to the provider. Unknown usage is charged as
`ceil(chars / 4)`. A tool call reserves one call before dispatch; content bytes are charged
before sending the result. A reservation that would exceed a limit is rejected without
execution and ends the turn. Counters use checked/saturating arithmetic, so overflow cannot
reset a limit.

`TurnCancellation` is a watch token selected alongside provider and tool futures. Stop
aborts the stream, prevents another dispatch and asks the Shell bridge to cancel a running
`OperationHandle`. Approval waits also select cancellation. Completion always emits one
terminal event, so the panel cannot remain in Running.

### Tool execution bridge

Read tools map to existing bounded VFS calls:

| Tool | Shell execution |
|---|---|
| `list_folder` | paged `Vfs::list` over the whole folder (scan cap 20,000), sorted by name, size or modified time, returned as one page with the folder's totals |
| `stat` | `Vfs::stat` |
| `read_file` | one `Vfs::read` at the requested offset, max 64 KiB; binary detection before text |
| `find` | breadth-first walk, depth 8, visited 100,000, 20 s; matches are sorted, then cut to the page size (default 100, max 500) |
| `summarize` | the same walk with depth 32, visited 500,000, 20 s; totals files, folders and file bytes, optionally grouped by extension, kind or child folder |
| `disk_space` | `Vfs::disk_space`: `statvfs` on Linux, `GetDiskFreeSpaceExW` on Windows; free is what the user can write |
| `search_text` | the `find` walk selects files, then `Vfs::read` of at most 1 MiB each (64 MiB total); the returned lines are content for the budget and Privacy |
| selected images and PDFs | `view_model::attachment::plan` decides per selected entry (the panel shows it, the Shell obeys it); the runner reads each file with `Vfs::read`, the adapter sends it as image or document content on the newest user message only |
| `propose_plan` | immutable approved plan; direct create folder, `write_file` with `CreateNew`, rename, and queued copy/move/trash |
| `propose_plugin` | immutable install permit; engine create/write, prepare, runtime add |

`find` does not follow links. Hidden filtering uses the turn's captured show-hidden flag.
Paths are resolved relative to scope through `VfsPath::resolve`; absolute native paths are
parsed with the scope provider. Invalid or cross-provider values are typed errors. User
file content is sent to the model only as a tool result and creates a privacy record at that
moment, not merely when read.

A Plan executor runs one item at a time. `create_dir` and `rename` return directly. Copy,
move and Trash enqueue one existing `OperationRequest` and await its final summary; no
permanent-delete fallback is constructed. Stop signals the operation task. The first
failure ends the plan and later rows become NotRun.

### Key store

```rust
#[async_trait]
pub trait KeyStore: Send + Sync {
    async fn get(&self, id: &ConnectionId) -> Result<Option<SecretString>, KeyStoreError>;
    async fn set(&self, id: &ConnectionId, secret: SecretString) -> Result<KeyPersistence, KeyStoreError>;
    async fn delete(&self, id: &ConnectionId) -> Result<(), KeyStoreError>;
}
```

`OsKeyStore` uses service `morph`, account `connection/<uuid>`. Secret values use a wrapper
with redacted `Debug` and `Display`. On Linux, unavailable Secret Service at initialization
selects a process-memory map for the whole session and returns
`KeyPersistence::SessionOnly`; other access failures, including a locked store, remain
errors. Windows never falls back to plaintext or memory silently. The key store is not
opened at app startup.

### Stores and redaction

`ChatStore` owns `<DataDirectory>/chats`; `ToolLog` owns the two JSON Lines files. Both
validate that every joined path remains below their configured root and never accept a
model-provided path. Writes use same-directory temporary files and rename. Chat listing
parses each file independently. Tool-log rotation renames the current file to `.1`,
replacing its previous `.1`, before opening a new current file.

`Redactor` first replaces every active saved key by exact match, longest key first, then
runs the adapter's Rig-backed baseline detector, then Morph's additional OpenRouter,
Groq, xAI and provider-prefix patterns. It ignores candidates shorter than 16 characters.
Replacements are always the same literal `[redacted]`, making the operation idempotent.
`providers/rig.rs` exposes that detector to `Redactor` through a crate-private Rig-free
callback installed at construction; no Rig name enters the Redactor module or public API.

### Markdown parser and renderer

`view-model::markdown` is a deterministic, total parser for the stated subset. It first
recognizes block constructs line by line with explicit depth/row/column limits, then parses
inline emphasis, code and links with a non-recursive bounded scanner. Unsupported blocks
and inline forms become `Literal` nodes containing source text. HTML, images and footnotes
are never interpreted. An unclosed fence, delimiter, table or link is literal text.

`parse_bytes` uses UTF-8 lossy conversion only for a stream fragment cut inside a code
point; normal provider Strings use `parse`. The printer escapes delimiter characters that
would otherwise change node meaning and emits one canonical spelling. Parser/printer share
one `SUPPORTED_CONSTRUCTS` constant, and the compiled Agents Instructions embed that list
from build-time source. A test compares both.

`view-host` renders the tree with tokens. HTTP/HTTPS links emit an opener request. Other
schemes become plain text. Relative inline-code paths are only marked as file links when the
Shell has resolved them against the turn scope; click performs a fresh stat before navigate
and select.

### Engine file-write capability (OD-1)

OD-1 selects one method and one mode enum:

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteMode { CreateNew, Replace }

#[async_trait]
pub trait Vfs {
    async fn write_file(
        &self,
        parent: &VfsPath,
        name: &str,
        bytes: &[u8],
        mode: WriteMode,
    ) -> Result<Entry> {
        Err(EngineError::unsupported("write_file"))
    }
}
```

`EngineError` gains a domain-neutral `TooLarge { operation, limit, actual }` variant and
stable code. Validation checks provider scope, 1 MiB limit and platform name rules before
filesystem work. The portable provider performs blocking work through its existing helper.

- CreateNew calls `PlatformFs::create_new`, writes every chunk, finishes durably and stats
  the new file. Failure removes only the file this call created.
- Replace lstat-checks the target as a regular file, creates an unpredictable create-new
  temporary sibling, writes and durably finishes it, then calls a new
  `PlatformFs::replace_file(temp, target)` primitive that replaces the directory entry
  without following the final link. It removes the temporary on every pre-replace failure.
  Linux implements same-directory atomic rename. Windows uses its atomic replacement API
  in the already-approved filesystem interop module. The provider stats the result.

A same-parent temporary is essential: a rename across filesystems is not atomic. The old
or new directory entry is visible, never a partially written target. Platform contract
cases cover link/folder refusal, size/name validation before calls, cleanup and old-content
preservation on injected failures. FakePlatform implements both modes in memory.

### Runtime plugin addition (OD-5)

Plugin discovery gains a blocking one-directory function:

```rust
pub fn prepare_plugin(dir: &Path) -> Result<PreparedPlugin, Vec<Diagnostic>>;
pub fn add_plugin(&mut self, plugin: PreparedPlugin) -> Result<Seq, RuntimeError>;
```

`PreparedPlugin` is plain validated manifest, directory and warnings; it holds no open file
or Lua state. `prepare_plugin` reuses the existing bounded manifest/entry checks and runs on
a blocking worker. `add_plugin` performs no filesystem call and no wait. It records
metadata, spawns one worker, sends Load and records the returned sequence as an addition.

OD-5 selects **LocationEvent (option B)**. The ordinary worker `Response` still travels on
`Responses`. `Runtime::observe` recognizes the recorded add sequence and emits:

```rust
LocationEvent::PluginAdded {
    plugin: PluginId,
    result: Result<Vec<ViewInfo>, RuntimeError>,
    diagnostics: Vec<Diagnostic>,
}
```

On success it immediately starts `matches` for that plugin when the open location sample is
ready. When scoring completes, the existing `ViewChosen` event contains the expanded
offered list while preserving the current active view. No second view-switcher update path
is created.

Each worker has an internal generation. Replacing a failed runtime-added plugin increments
the generation, sends Shutdown to the old worker, moves its join handle to a retired-worker
list, and spawns the replacement without waiting. Shared status/view writes and responses
from a non-current generation are ignored. Bounded shutdown includes active and retired
handles. Startup plugins and Loading/Loaded runtime plugins reject duplicate ids; only a
Failed runtime-added plugin is replaceable. This prevents a late old worker from clearing
new views or setting the new plugin Stopped.

## Data Models

### Identity and connection data

Bare strings are not used for identities:

```rust
pub struct ConnectionId([u8; 16]);
pub struct ConversationId([u8; 16]);
pub struct TurnId([u8; 16]);
pub struct StepId([u8; 16]);
pub struct DecisionId([u8; 16]);
pub struct PlanId([u8; 16]);
pub struct InstallId([u8; 16]);

pub enum Provider {
    OpenAi, Anthropic, Gemini, OpenRouter, Groq, DeepSeek,
    Mistral, Xai, Ollama, LmStudio, CustomOpenAi,
}

pub struct Connection {
    pub id: ConnectionId,
    pub label: String,
    pub provider: Provider,
    pub base_url: Url,
    pub model_id: String,
}
```

`Connection` has no key field. Identity newtypes that cross through `view-model` hold
16 raw bytes so that crate gains no `uuid` dependency; `ai-host` uses `uuid` only to mint
random bytes and to print/parse their canonical text form for settings and filenames. The
settings representation stores URL as text and validates on load. `ConnectionSecret` exists
only for the duration of a connection test or turn and contains `SecretString`, whose debug
and display output is `[redacted]`.

### Conversation and transcript

Plain UI-facing types live in `view-model::assistant` and derive no serialization traits:

```rust
pub enum Mode { Assist, Plugin }
pub enum MessageStatus { Streaming, Complete, Stopped, Incomplete }
pub enum MessageRole { User, Assistant }

pub struct Conversation {
    pub id: ConversationId,
    pub title: String,
    pub mode: Mode,
    pub messages: Vec<Message>,
    pub timeline: Vec<TimelineItem>,
    pub created_at_ms: i64,
    pub changed_at_ms: i64,
}

pub enum TimelineItem {
    Message(Message),
    StepSummary(StepSummary),
    Approval(ApprovalCard),
    Success(SuccessCard),
    Error(ErrorCard),
    Warning(String),
}

pub struct Step {
    pub id: StepId,
    pub tool: String,
    pub label: String,
    pub input: String,
    pub outcome: StepOutcome,
    pub reasoning: String,
    pub duration_ms: u64,
}
```

The saved `ChatFileV1` is a private serde representation in `ai-host`. Conversion applies
redaction and replaces content-bearing read results with a `ContentOmitted { name, bytes }`
record before serialization. Loading converts back to the view-model types. A version field
allows future migration. Damaged metadata keeps path and modification time but not untrusted
content in a UI error.

### Markdown data

```rust
pub struct MarkdownDoc { pub blocks: Vec<MarkdownBlock> }
pub enum MarkdownBlock {
    Heading { level: u8, content: Vec<Inline> },
    Paragraph(Vec<Inline>),
    CodeBlock { language: Option<String>, code: String },
    List { ordered: bool, items: Vec<ListItem> },
    Table { header: Vec<Vec<Inline>>, rows: Vec<Vec<Vec<Inline>>> },
    Literal(String),
}
pub enum Inline {
    Text(String), Bold(Vec<Inline>), Italic(Vec<Inline>), Code(String),
    Link { label: Vec<Inline>, target: String }, Literal(String),
}
```

Constructors enforce heading 1..=3, list depth <=3, table columns <=8 and rows <=50. The
parser turns excess structure into Literal nodes rather than truncating it silently.

### Permission and plan data

```rust
pub enum Capability { ReadListing, ReadContents, ModifyFiles, WritePlugin }
pub enum GrantLifetime { Session, Folder }
pub struct Grant {
    pub lifetime: GrantLifetime,
    pub capability: Capability,
    pub folder: VfsPath,
}

pub enum PlanOperation {
    CreateFolder { parent: VfsPath, name: String },
    Rename { source: VfsPath, new_name: String },
    Move { source: VfsPath, destination: VfsPath },
    Copy { source: VfsPath, destination: VfsPath },
    Trash { source: VfsPath },
}

pub struct ApprovedPlan {
    pub id: PlanId,
    pub scope: VfsPath,
    pub operations: Vec<PlanOperation>,
    pub decision: ApprovalDecision,
}
```

There is no permanent-delete variant. Outside-scope marking is display metadata computed
from normalized operations and cannot affect execution. `ApprovedPlan` can only be built by
`PermissionGate::approve(decision_id, user_event)`.

### Turn and budget data

```rust
pub struct TurnContext {
    pub scope: VfsPath,
    pub display_path: String,
    pub mode: Mode,
    pub platform: Platform,
    pub selected_names: Vec<String>,
    pub show_hidden: bool,
}

pub struct TurnBudget {
    pub tool_calls: u16,
    pub tokens: u64,
    pub content_bytes: u64,
}

pub enum TurnPhase {
    Starting, Streaming, WaitingApproval(DecisionId), RunningTool(StepId),
    Finishing, Ended(TurnEnd),
}
```

Limits are constants: 32 calls, 200,000 tokens and 512 KiB content. Turn state owns at most
one waiting decision and, because tool concurrency is one, at most one running Step.

### Panel state

```rust
pub struct PanelState {
    pub open: bool,
    pub stored_width: u16,
    pub screen: PanelScreen,
    pub focus: PanelFocus,
    pub popover: Option<PanelPopover>,
    pub composer: String,
    pub transcript_scroll: ScrollState,
    pub setup: Option<SetupState>,
    pub history: HistoryState,
    pub settings: PanelSettingsState,
}

pub enum PanelScreen { Empty, Setup, Chat, History, Settings }
pub enum SetupStep { Provider, Credentials, Testing, Model, Saving }
pub enum PanelFocus { Outside, Header, Context, Transcript, Composer, Card(DecisionId) }
```

`PanelState` remains allocated while closed. Setup stores a secret draft in a dedicated
`SecretDraft` that clears on drop and is explicitly replaced when setup ends. The panel
state passed to view-host contains only a masked/non-secret projection; the actual secret
draft stays in `app` and is never part of `FrameState`.

### Settings data

```toml
[assistant]
open = false
width = 380
active_connection = "..." # optional

[[assistant.connections]]
id = "..."
label = "OpenAI"
provider = "open_ai"
base_url = "https://api.openai.com/v1"
model_id = "..."

[[assistant.folder_grants]]
capability = "modify_files"
provider = "local"
path = "/home/ana/receipts"
```

`AssistantSettings` defaults each field, ignores unknown keys and clamps width. API keys,
session grants and privacy records never serialize. A FolderGrant stores a `PersistedVfsPath`
with provider id, host encoding (`unix_bytes` or `windows_wide`) and lowercase hexadecimal
native units. The Shell converts with `std::os::unix::ffi::OsStrExt` or
`std::os::windows::ffi::OsStrExt` behind `cfg`, then reconstructs and validates `VfsPath`
on the same platform. This losslessly preserves non-UTF-8 Linux names and unpaired Windows
UTF-16 units; the lossy display path is never used as an engine handle. A grant encoded for
a different host platform is retained in settings but disabled and shown as unavailable.

## Requirements traceability

| Requirement | Primary design components |
|---|---|
| 1 | Research summary, docs write-back table, decisions |
| 2 | Crate layout, dependency graph/test, Rig confinement |
| 3-5 | Panel layout, panel/focus state machines, frame hooks |
| 6-8 | Empty/setup states, ProviderClient, KeyStore, settings |
| 9-12 | Chat, turn flow, steps/reasoning, transcript models |
| 13-14 | Markdown parser/printer, compiled instructions |
| 15 | typed tools, ToolEnvironment, engine/queue bridge |
| 16-19 | PermissionGate, normalized scope, immutable approvals, grants |
| 20-21 | PrivacyLog, ToolLog, Redactor |
| 22-23 | TurnBudget, cancellation, provider error mapping |
| 24 | PluginInstall state machine, write/prepare/add/repair |
| 25 | `Vfs::write_file`, `WriteMode`, platform replace contract |
| 26 | `prepare_plugin`, `Runtime::add_plugin`, `PluginAdded` event |
| 27-28 | ChatStore and Redactor |
| 29 | ProviderClient implementations and FakeModel |
| 30 | AssistantSettings and settings round trip |
| 31 | runtime/channel boundaries and RecordingVfs scenario |
| 32 | shared-file and MOR-26 overlap budget |
| 33 | properties and testing strategy |

## Open decisions resolved

| ID | Decision | Rationale |
|---|---|---|
| OD-1 | **A: one `Vfs::write_file(parent, name, bytes, mode)` method** | One validation and contract path covers both modes; mode makes replacement explicit without duplicating name/size/link rules. |
| OD-2 | **A: `keyring =4.2.0` default `v1` feature** | It selects the required maintained Windows Credential Manager and Linux Secret Service backends and supplies typed missing-store errors; direct platform APIs would duplicate security-sensitive integration. |
| OD-3 | **A: hand-written parser/printer in `view-model`** | Keeps the exact small subset, literal fallback and round trip while preserving `view-model`'s dependency contract. Iced's optional Markdown parser is broader and one-way. |
| OD-4 | **A: `ToolEnvironment` trait implemented by a channel bridge in the Shell** | All user-file effects stay in the Shell and existing queue; `ai-host` stays testable with a fake and never gains app/plugin dependencies. Direct VFS reads in ai-host would split policy and make UI-thread coordination harder. |
| OD-5 | **B: `LocationEvent::PluginAdded` returned by `Runtime::observe`** | The normal Responses pump remains the single ordering point, and matching can emit the existing `ViewChosen` path without a parallel response channel. |

## Proposed defaults finalised

All proposed defaults PD-1 through PD-21 are kept. Research confirmed the icon, local base
URLs and library support. The width, limits, permission defaults, plan behavior and repair
count remain conservative and internally consistent. They become design decisions as
follows:

| IDs | Final values |
|---|---|
| PD-1..4 | Tabler sparkles; width 380/300/640; 320-pixel docked view; Ctrl+Shift+A |
| PD-5..8 | Ollama/LM Studio URLs; 15-second test; Linux session-only fallback; opt-in real keychain tests |
| PD-9..12 | 50 selected names; mode change starts chat; stated Markdown subset; 16 KiB user instructions |
| PD-13..16 | stop plan on failure; 2,000/8/20,000/64 KiB tool bounds; hidden read approval; 200 plan ops |
| PD-17..21 | four plan decisions and two plugin decisions; 5 MiB log; stated turn limits; plugin/write limits; 3 repairs |

Two clarifications do not change the values: the 15-second connection timeout covers the
whole verify/list request, and "3 Repair_Attempts" means three rewrites after the initial
approved write (four total load attempts).

## Correctness Properties

> *The statements below describe characteristics or behaviors that must hold across all valid executions of the system. They bridge human-readable specifications and machine-verifiable correctness guarantees.*

Generated-input testing applies because this feature contains pure parsers, serializers,
path and permission classifiers, numeric layout/budget functions and state machines over
large input spaces. Rendering, OS keychains, network adapters and filesystem effects remain
example or integration tests. The properties below reflect the prework analysis; related
criteria are consolidated so each property adds distinct validation value.

### Property 1: Tool schemas and requests serialize deterministically

*For any* valid typed tool arguments, tool schema or provider request, serializing equal
values twice, including equivalent maps built in different insertion orders, produces
byte-equal canonical JSON, and deserializing valid generated arguments returns the original
typed value.

**Validates: Requirements 2.10, 15.1**

### Property 2: Panel layout is total, bounded and preserves stored width

*For all* window widths at least 900, sidebar widths from 160 through 360 and stored widths
of any `u16`, `panel_layout` returns `Docked` with width 300 through 640 and leaves at least
320 pixels for the view exactly when that is possible, otherwise returns
`Overlay { width: 300 }`; drag widths clamp to 300 through 640, toggling the Panel changes
none of the toolbar, path bar, sidebar or status-bar geometry, and no calculation changes
the stored width.

**Validates: Requirements 3.10, 4.2, 4.5, 4.6, 4.7, 4.8**

### Property 3: Closing and reopening retains panel work

*For any* valid `PanelState`, closing and reopening it preserves its screen, setup state,
conversation, transcript expansion state, scroll anchor and composer text, changing only
the open and focus projections.

**Validates: Requirements 3.12**

### Property 4: Panel focus cycles exactly once through each region

*For any* starting focus region and either Tab direction, repeated traversal while the Panel
is open visits Sidebar, Path bar, View area and Panel once before returning to the start in
the stated order, while traversal with it closed visits only the existing three regions;
for any panel text field and text-editing command, the command produces no Selection or
file-operation effect.

**Validates: Requirements 5.2, 5.3, 5.5**

### Property 5: Setup fields and validation follow the provider model

*For any* Provider, label, key text and base-URL text, the credentials projection shows,
requires or hides key/base fields according to that Provider, and enables Test Connection
if and only if every required field is nonempty and the base URL parses as HTTP or HTTPS.

**Validates: Requirements 7.3, 7.5, 7.6**

### Property 6: Model filtering is case-insensitive substring filtering

*For any* model-id list and query, model search returns, in input order, exactly the ids
whose Unicode-lowercased form contains the Unicode-lowercased query, and returns every id
for an empty query.

**Validates: Requirements 7.9**

### Property 7: Setup secrets never enter panel or persisted data

*For any* API key and any Setup exit path (Save success, Save failure, Cancel, connection
removal or panel teardown), the key is absent from `PanelState`, Settings, ChatFile,
ToolLog, diagnostics and formatted errors; when Setup ends, its in-memory draft contains no
key bytes.

**Validates: Requirements 7.14, 8.2**

### Property 8: Connection state has at most one valid active id

*For any* sequence of add, edit, activate and remove connection mutations, the active id is
absent or identifies exactly one connection still in the list, and selecting a connection
during a running turn does not alter that turn's fixed connection.

**Validates: Requirements 8.5, 8.6**

### Property 9: Context projection and turn scope are exact snapshots

*For any* Location, platform, mode and Selection, the context bar and next `ProviderTurn`
contain the same display path, mode and platform and exactly the first 50 selected names;
after the turn starts, any sequence of navigation, selection or show-hidden changes leaves
its `ScopeFolder`, context and filtering flag unchanged.

**Validates: Requirements 9.4, 9.6, 11.1, 11.7**

### Property 10: Composer submission is enabled exactly for valid idle input

*For any* composer string and turn phase, Send is enabled and Enter submits exactly when no
turn runs and trimming the string is nonempty; submission sends the trimmed content and
clears the composer, while every other case leaves the draft and starts no turn.

**Validates: Requirements 9.9, 9.12**

### Property 11: Mode selects the exact allowed tool set before grants

*For any* Mode, tool capability and set of Grants, Assist exposes no WritePlugin tool and
always refuses WritePlugin calls, Plugin exposes no ModifyFiles tool and always refuses
ModifyFiles calls, and a Grant never changes either refusal.

**Validates: Requirements 10.6, 10.7, 10.9**

### Property 12: Streaming accumulation is prefix-correct

*For any* sequence of valid text and reasoning chunks, after each chunk the stored assistant
text equals the concatenation of all text chunks so far, the rendered `MarkdownDoc` equals
parsing that prefix, and reasoning is visible only inside an expanded owning Step or the
expanded Thinking row.

**Validates: Requirements 11.2, 12.6**

### Property 13: Step status and summaries are consistent

*For any* valid sequence of sequential Step starts, results and turn completion, at most one
StatusLine exists and it names the latest running Step; the completed summary count equals
the number of Steps, duration is total milliseconds rounded to one decimal second, valid
1-through-60-character model labels are preserved and every other label uses the bounded
deterministic fallback.

**Validates: Requirements 12.1, 12.2, 12.3**

### Property 14: Expanded Step output obeys its display bound

*For any* UTF-8 tool output, its expanded display contains at most 4 KiB of complete UTF-8
text and reports exactly the number of omitted bytes, while the ToolResult sent to the
Provider remains unchanged.

**Validates: Requirements 12.8**

### Property 15: Markdown printing and parsing round trip

*For any* valid `MarkdownDoc` within heading, nesting and table bounds, parsing its canonical
printed text returns an equal `MarkdownDoc`.

**Validates: Requirements 13.1, 13.3, 13.4**

### Property 16: Markdown parsing is total and unsupported syntax stays literal

*For any* byte string, including every generated truncation inside a UTF-8 code point or
inside an unfinished delimiter, fence, link, list or table, `parse_bytes` returns a bounded
`MarkdownDoc` without panic; any construct outside `SUPPORTED_CONSTRUCTS` is represented by
Literal nodes that preserve its source text after lossy UTF-8 conversion.

**Validates: Requirements 13.2, 13.5**

### Property 17: Only safe web schemes become openable links

*For any* link target string, the Markdown projection emits an Opener request if and only if
the target parses as an HTTP or HTTPS URL; every other scheme or invalid URL is plain text.

**Validates: Requirements 13.6**

### Property 18: User instructions are bounded and cannot change policy

*For any* user-instruction bytes and typed tool call, the assembled instructions append no
more than the first 16 KiB after the built-ins, and varying those bytes while holding Mode,
Scope, Grants and typed arguments fixed never changes the PermissionGate decision.

**Validates: Requirements 14.6, 14.7, 19.1**

### Property 19: Tool path and data bounds are enforced

*For any* generated entry set, directory tree, bytes and path input: listing includes hidden
entries exactly when the captured flag is true and returns at most 2,000; find descends at
most eight levels, visits at most 20,000 and returns at most 2,000; read returns at most
64 KiB and emits content only for NUL-free valid UTF-8; and path resolution returns a
normalized `VfsPath` or a typed InvalidPath without dispatching a call.

**Validates: Requirements 15.8, 15.9, 15.10, 15.12**

### Property 20: Plans stop at the first failure

*For any* valid ordered Plan and any optional failure index, the executor runs operations in
Plan order through the failing operation or all operations when none fails, never runs a
later operation after failure, and marks exactly the unattempted suffix NotRun.

**Validates: Requirements 15.6**

### Property 21: Scope containment uses normalized components, never string prefixes

*For any* ScopeFolder and target path, the target is inside Scope if and only if provider ids
match and Scope's normalized components are a prefix of the target's normalized components;
a sibling sharing a textual prefix, a different provider and an input that escapes through
`..` are never inside.

**Validates: Requirements 16.2, 16.7**

### Property 22: Permission and grant classification is complete

*For any* typed request, immutable turn scope, entry kind/hidden state and Grant set, the
PermissionGate returns exactly one of Allow, Ask or Refuse: in-scope ordinary reads Allow;
out-of-scope, symlink-content and ungranted hidden-content reads Ask; writes Allow only via
an approved Plan or matching eligible Grant; a Grant matches if and only if capability
matches and every target lies within its folder; WritePlugin never matches a Grant; and
Mode refusals take precedence over all Grants.

**Validates: Requirements 16.1, 16.3, 16.4, 16.5, 16.6, 18.3, 18.5**

### Property 23: Approval executes exactly the immutable typed plan

*For any* valid proposed Plan and arbitrary surrounding model prose, the ApprovalCard rows
equal the parsed operations in order. Approve produces an execution trace equal to that
same vector until an execution failure; Deny produces the fixed denial result and an empty
trace; no operation absent from the card runs, and model prose changes neither card nor
trace.

**Validates: Requirements 17.2, 17.4, 17.5, 17.6, 17.9**

### Property 24: Plan and Grant limits are enforced at their boundaries

*For any* candidate operation vector, parsing succeeds if and only if it has at most 200
items and every item is create-folder, rename, move, copy or Trash; outside-scope items are
exactly those marked outside, and choosing Always for This Folder records only the fixed
ScopeFolder, never an outside target.

**Validates: Requirements 17.1, 17.10**

### Property 25: Untrusted content and non-user events cannot authorize effects

*For any* scripted model replies, file contents, instruction text and sequence of non-user
events, a FakeModel turn runs no ModifyFiles or WritePlugin operation and records no Grant
unless a matching user decision event or pre-existing matching Grant exists; only the
matching live `DecisionId` resolves an ApprovalCard.

**Validates: Requirements 19.1, 19.3, 19.4**

### Property 26: Privacy records correspond exactly to sent content

*For any* sequence of tool results and provider sends, the PrivacyLog contains one record
for each and only each content-bearing result actually sent, with matching path, byte count,
connection and conversation; its settings projection is newest first and total bytes equal
the saturating sum.

**Validates: Requirements 20.2, 20.3**

### Property 27: Tool-log lines are redacted metadata only

*For any* Tool call, decision and outcome containing arbitrary arguments, file content and
saved keys, the parsed JSON Lines record has the required metadata, contains no file
content or saved key, and remains valid one-line JSON.

**Validates: Requirements 21.1**

### Property 28: Turn budgets never dispatch beyond a limit

*For any* sequence of tool-call, token and content-byte charges, a dispatch occurs if and
only if reserving it keeps all counters at or below 32 calls, 200,000 tokens and 512 KiB;
the first over-limit reservation executes nothing further, reports the reached limit and
ends the turn, and Continue starts counters at zero.

**Validates: Requirements 22.1, 22.2**

### Property 29: Unknown token usage uses ceiling division

*For any* character count, fallback usage is `(count + 3) / 4` computed without overflow,
including zero, and reported provider usage replaces rather than adds this estimate for the
same response.

**Validates: Requirements 22.3**

### Property 30: Stop is terminal from every live turn phase

*For any* non-ended `TurnPhase`, applying Stop makes cancellation observable, runs no later
Tool call, resolves a waiting Approval as denied, requests cancellation of a running engine
operation when one exists, and eventually emits exactly one Ended(Stopped) event.

**Validates: Requirements 11.5, 22.4**

### Property 31: Retry preserves completed work without replaying it

*For any* failed Turn with user text, completed Steps, completed operations and incomplete
assistant text, Retry builds a request that contains the user message and completed Step
records, excludes the incomplete assistant text, and cannot dispatch an operation whose
completed outcome is already recorded.

**Validates: Requirements 23.9**

### Property 32: Error presentation never exposes secrets or raw bodies

*For any* ProviderError, connection key and raw response body, user-facing error mapping is
total, includes retry-after seconds exactly when supplied for a rate limit, and contains no
occurrence of the key or raw body.

**Validates: Requirements 7.8, 23.4, 23.11, 29.3**

### Property 33: Plugin packages accept only the approved bounded shape

*For any* candidate plugin id and file map, the proposal is accepted if and only if the id
matches plugin.md §5.2, is neither known nor present, every path is exactly `plugin.toml`,
`init.lua`, `README.md` or one normalized `views/<name>.lua`, the file count is at most 32
and total bytes at most 256 KiB; the resulting card lists exactly those files, sizes and
views.

**Validates: Requirements 24.2, 24.3, 24.4**

### Property 34: Plugin writes are confined to one approved install

*For any* approved install, candidate target, conversation ownership and install phase,
WritePlugin is allowed if and only if the target is an allowed relative file inside that
install's UserPluginDirectory/id and the install belongs to the open Conversation; first
writes use CreateNew and only a RepairAttempt for that same install uses Replace.

**Validates: Requirements 24.6, 24.16, 25.7**

### Property 35: Plugin repair attempts are bounded

*For any* sequence of plugin load successes and failures, a PluginInstall performs no more
than three RepairAttempts after the initial write, stops at the first success, and after the
third failed repair leaves files in place and emits exactly one terminal error card.

**Validates: Requirements 24.12**

### Property 36: Runtime duplicate policy follows plugin origin and status

*For any* existing plugin origin and `LoadStatus`, adding the same id is accepted only when
the existing plugin was added at runtime and is Failed; every startup plugin and every
Loading or Loaded runtime plugin rejects the duplicate.

**Validates: Requirements 26.5**

### Property 37: CreateNew writes exactly once or changes nothing

*For any* valid parent/name and byte vector no larger than 1 MiB, CreateNew on an absent
name creates one regular file whose bytes equal the input and returns its Entry, while
CreateNew on any existing entry returns AlreadyExists and leaves provider state byte-equal
to its initial state.

**Validates: Requirements 25.2**

### Property 38: Write validation precedes platform effects

*For any* invalid platform name or byte vector larger than 1 MiB, `write_file` returns
InvalidName or TooLarge respectively and makes zero `PlatformFs` calls.

**Validates: Requirements 25.4**

### Property 39: Chat persistence round trips its canonical safe form

*For any* Conversation, saving and loading its ChatFile returns a value equal to the
redacted, content-free canonical form: all required messages, steps, plan decisions, cards,
mode, title and times remain; every file-content result becomes an omission note; no saved
key remains.

**Validates: Requirements 11.8, 27.3, 27.4, 27.5, 27.9**

### Property 40: Conversation titles are bounded at a word boundary

*For any* first user message, title generation is deterministic, contains at most 60
Unicode scalar values, equals the trimmed message when it fits, and otherwise cuts at the
last available word boundary within 60 or at 60 when no boundary exists.

**Validates: Requirements 27.7**

### Property 41: Store paths never escape the DataDirectory

*For any* ConversationId and store operation, every ChatStore and ToolLog path produced is
a normalized descendant of the configured DataDirectory, and no conversation is sent over
a provider transport outside an active Turn.

**Validates: Requirements 27.12**

### Property 42: Redaction is complete and idempotent

*For any* text, active key of at least 16 characters and supported provider-key form,
redaction leaves no occurrence of the key or recognized form and applying redaction again
returns the same text.

**Validates: Requirements 28.1, 28.2, 28.4**

### Property 43: Every persisted or logged sink applies redaction

*For any* generated secret placed in any Conversation, Step, Tool argument, outcome or
assistant log field, the bytes produced by ChatFile, ToolLog and AssistantHost log
formatters contain no occurrence of that secret.

**Validates: Requirements 28.3**

### Property 44: Assistant settings round trip with safe defaults

*For any* valid Settings value including assistant open state, clamped width, Connections,
active id and FolderGrants, parsing the printed TOML returns an equal value; removing any
assistant field supplies its documented default, and adding arbitrary unknown keys changes
no known value.

**Validates: Requirements 3.9, 4.3, 30.2, 30.3, 30.4**

## Error Handling

No public `ai-host` function panics on provider, filesystem, tool or user input. The crate
uses `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]` and returns
`AssistantError`, `ProviderError`, `ToolError`, `PermissionError`, `KeyStoreError` or
`StoreError` as appropriate. User messages are selected from typed variants; raw external
text is redacted and logged only where allowed.

- **Provider construction and connection.** Invalid HTTP/HTTPS URL is a validation error
  before network. Refused local connection maps to provider-specific Ollama/LM Studio text;
  no route, timeout, 401/403 and other status map to Requirement 7.8. The typed key remains
  in the setup draft until success/cancel and is never included in the error.
- **Provider turns.** Unreachable, auth, 429/retry-after, context overflow, unsupported
  tools and incomplete stream map to Requirement 23 cards. The adapter retains no raw body
  after classification. No automatic retry occurs. Failure after chunks marks the message
  Incomplete; cancellation marks it Stopped and is not an error.
- **Malformed or unknown tool calls.** Unknown name, non-object arguments, unknown fields,
  invalid paths and exceeded argument limits become failed ToolResults and Steps. They do
  not reach the PermissionGate or Shell. A budget breach ends the turn before another
  model or tool dispatch.
- **Permission failures.** Mode violation and permanent-delete attempts are Refuse.
  Outside/hidden/symlink reads are Ask. A stale DecisionId is ignored and recorded as no
  decision. Denial returns a short result to the model and executes nothing.
- **Engine failures.** Typed `EngineError` codes become bounded ToolResults. Trash
  Unsupported maps to `This location has no Trash` with no permanent-delete fallback.
  Plan execution stops at the failed row. A cancelled operation ends Stopped rather than
  failed when Stop caused it.
- **Plugin installation.** Proposal validation errors return to the model before approval.
  A first-write partial package stays on disk with diagnostics, but no file outside the
  approved root can be written. Prepare/load/no-view failures consume a RepairAttempt;
  after the limit, the path and redacted diagnostics are shown. Stale worker generations
  cannot change current plugin state.
- **Engine write failures.** CreateNew cleans only a file it created. Replace removes its
  temporary sibling on failure and leaves the previous target. Folder/link targets are
  typed errors. Disk full, read-only and permission failures retain engine classifications.
- **Key store.** Missing credential produces the Enter Key card. Linux no default Secret
  Service selects explicit session-only mode. Locked/inaccessible stores remain errors;
  save/remove transactions do not silently alter Settings.
- **Settings.** Missing assistant fields default. Invalid assistant values are sanitized
  where safe (width) or reject the settings load with the app-shell `.bad` recovery for
  malformed TOML. Failed writes roll back the in-memory assistant mutation and show a
  warning.
- **Chat and logs.** One damaged ChatFile does not block others. Chat atomic-write failure
  keeps the old file. ToolLog failure emits one warning and does not fail the Turn. Rotation
  failure keeps appending to the current log when possible; otherwise it disables logging
  for that Turn and warns.
- **Stale asynchronous results.** Setup tests, turns, approvals, tool requests and plugin
  installs carry generation/identity values. The reducer drops a result whose identity is
  no longer live, preventing an old test or Turn from overwriting current UI.

## Testing Strategy

### Dual approach

Property tests cover the pure universal rules above. Example-based unit tests cover fixed
state transitions and wording. Integration tests cover Iced layout, channels, the engine,
OS keychain, HTTP adapters, stores and plugin workers. No test relies on operating-system
enumeration order; it sorts before comparing.

### Property-based tests

The workspace already pins `proptest = "1.12"`. Each property above is implemented by one
property test with at least 100 cases, normally 256. Every test carries the required tag:

```rust
// Feature: ai-panel, Property 22: Permission and grant classification is complete
proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn permission_classification_is_complete(case in permission_case()) { /* ... */ }
}
```

Tests are placed with the pure owner:

| Properties | Test package |
|---|---|
| 2-6, 9-17 | `view-host` or `view-model` |
| 1, 7-8, 18-35, 39-43 | `ai-host` |
| 36 | `plugin-host` |
| 37-38 | `engine-fs-local` shared contract/FakePlatform |
| 44 | `app` settings tests, extending the existing app-shell property |

Generated path tests use `VfsPath` strategies for Linux- and Windows-shaped native paths,
not string-prefix stand-ins. Security properties compare the implementation to small
reference models and record every environment execution. Markdown generators produce the
abstract tree first for round trips and arbitrary bytes first for totality. Regression
seeds are committed under each package's `proptest-regressions` directory when a failure is
found.

### Unit tests

`ai-host` unit tests use `FakeModel`, `MemoryKeyStore`, a recording `ToolEnvironment`, paused
Tokio time and temporary stores. They cover:

- every Setup transition, provider field matrix, error wording and transaction rollback;
- streaming text/reasoning, Stop in each phase and all TurnBudget limits;
- every Requirement 23 failure card and Retry control;
- card decision identities, grant revocation and mode changes;
- tool schema parity, label fallback, content omission, log rotation/failure and redaction;
- plugin proposal diagnostics, RepairAttempts and ownership;
- `FakeModel` scripts only; no unit test can construct a real HTTP adapter.

`view-host` reducer tests drive `PanelMessage` without a window through Empty -> Setup ->
Testing -> Model -> Chat, Chat -> History/Settings -> Chat, composer keys, popovers,
collapsed/expanded Steps and cards. `iced_test` checks representative docked/overlay
bounds, notification inset, diagnostics clipping, focus traversal and keyboard reachability.

`view-model` tests cover each supported Markdown example, unsupported literal examples,
incomplete fences/emphasis/tables and the machine-readable supported-construct set.

### Engine file-write tests

The shared `engine-fs-local` contract adds cases for both modes, invalid names, 1 MiB and
1 MiB+1, existing file/folder/link, no link following, exact returned Entry, injected writer
failure, finish failure, replace failure, temporary cleanup and old-content preservation.
The suite runs against FakePlatform and the host LocalFs implementation. Platform-specific
integration tests cover Linux atomic rename and Windows atomic replacement. They never
assert on temporary names, only that no temporary remains.

No Trash-gated Windows run is needed for file-write-only changes. If implementation also
touches Windows Trash code named in `AGENTS.md`, the developer is told before the separate
`--trash` group runs.

### Plugin-host runtime-add tests

`crates/plugin-host/tests/add_plugin.rs` covers preparation success/failure, duplicate
origin/status matrix, nonblocking add behind a gated load, success and diagnostics through
Responses/observe, open-location rescoring with unchanged active view, stale-generation
isolation, replacement after Failed, reload, budgets, sandbox, bounded shutdown including
retired workers, and restart discovery from the user root. A fixture with score >0 proves
its view appears in `offered_views` without restart.

### Provider adapter tests

Provider adapters use scripted HTTP transports, never live services. One contract per
provider family verifies URL, authentication placement, model listing, text/reasoning/tool
stream translation, usage and typed errors. Same-origin redirect tests generate changed
schemes, hosts and ports. A small compile test proves all concrete adapters erase behind
`Arc<dyn ProviderClient>` and public rustdoc JSON contains no Rig path.

The real KeyStore suite runs only with `MORPH_KEYCHAIN_TESTS=1`. Normal Linux and Windows
jobs use `MemoryKeyStore`; an unavailable-backend fake covers session-only Linux fallback.

### Headless end-to-end scenarios

The existing `crates/app/tests/e2e/` target gains an assistant module and reuses
`HeadlessDriver` and `RecordingVfs`:

| Scenario | Assertions |
|---|---|
| Panel placement/toggle | Open/close, retained state, stored width, focus and no filesystem call |
| Setup | Fake provider test/list/save, active connection and no key in Settings |
| Assist read | Location context, bounded read, privacy line/log and streamed answer |
| Assist Plan | Card exactness, denial executes none, approval uses existing queue in order |
| Stop | Provider, approval and running operation cancellation all end Stopped |
| History | save/reopen/rename/delete; content omitted and redacted |
| Plugin install | approve, CreateNew writes, prepare/add, offered view and choose-view button |
| Plugin repair | failed load, Replace writes, successful add replacement without new card |
| Failures | unreachable/auth/rate/context/tools/incomplete cards and manual Retry only |
| Threading | every VFS/store/key/provider call records a thread other than Update_Function |

The FakeProvider and temporary directories make these deterministic. The plugin-install
scenario uses fixture source created by the test outside repository `plugins/`.

### Platform, manual and quality validation

Linux runs the complete workspace and real local-filesystem write tests. Windows validation
follows `AGENTS.md`: commit/push, then
`node tests/windows/windows-test.mjs test`; use the provisioned VM only when the Windows
machine is unavailable. The keychain suite remains opt-in on both platforms.

A final manual Linux run uses a local or hosted provider to connect, stream one Assist turn,
approve one reversible Plan, install a generated plugin and switch to its offered view. The
observed result, provider type and any limitation are recorded in Jira MOR-27; no success is
claimed before observation.

Before the story is done, run and report the actual results of:

```text
cargo fmt --all
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

on Linux and the Windows machine (VM fallback). This design phase does not claim those
implementation gates have run.

## Design-level decisions

| ID | Decision | Rationale / rejected alternative |
|---|---|---|
| D-AI-1 | The Panel is host-owned and only the view slot loses width | Plugins own only the view area; overlaying the entire frame would cover host navigation. |
| D-AI-2 | `ai-host` owns policy; `view-host` owns rendering; `app` owns effects | This keeps Rig and Iced apart and leaves one filesystem execution boundary. |
| D-AI-3 | A channel-backed `ToolEnvironment` is the only user-file tool path | Direct VFS use in ai-host would bypass the operation queue and split threading policy. |
| D-AI-4 | Rig's `AgentRunner` provides mechanical looping behind `ProviderClient`; Morph's AgentLoop owns policy | Reimplementing provider/tool-turn mechanics adds risk; delegating policy to hooks alone would hide product state. |
| D-AI-5 | Tool concurrency is one | Plans, status lines, cancellation and operation queue ordering are sequential contracts. |
| D-AI-6 | Permission checks use typed arguments and immutable snapshots | Prompt text and mutable UI state cannot authorize an effect. |
| D-AI-7 | `ApprovedPlan` and `PluginInstallPermit` are capability values minted only from user events | Execution cannot accidentally return to untrusted model JSON after approval. |
| D-AI-8 | The Panel overlays only when 300 pixels cannot coexist with a 320-pixel view | Keeps the 900-pixel minimum window and both areas usable. |
| D-AI-9 | Panel-local focus is kept inside `PanelState` and intercepted before the existing frame reducer | Meets four-region behavior while avoiding MOR-26 conflict in `frame/reduce.rs`. |
| D-AI-10 | Markdown is a canonical bounded AST in view-model | Exact subset, literal fallback, streaming totality and round trip matter more than broad CommonMark compatibility. |
| D-AI-11 | Keyring v1 is used with explicit Linux session-only fallback | It supplies the required native stores; plaintext fallback is forbidden. |
| D-AI-12 | Same-origin redirects are refused, not followed with stripped credentials | Requirement 15.11 is clearer and safer than relying on transport header behavior. |
| D-AI-13 | ChatFile stores the safe canonical conversation, not raw provider history | Reopened chats work while file contents and secrets are not duplicated. |
| D-AI-14 | Engine writing is one method with CreateNew/Replace and same-parent atomic replacement | Centralizes validation and makes repair overwrite explicit. |
| D-AI-15 | Runtime add reports through `Runtime::observe` and ordinary LocationEvents | Preserves one response ordering point and one view-switcher path. |
| D-AI-16 | Runtime-added failed workers use generations and retired joins | Replacement stays nonblocking without stale workers corrupting current state. |
| D-AI-17 | Three repairs means three rewrites after the initial install | Matches the card wording and bounds total load attempts at four. |
| D-AI-18 | Internal chat/log storage may use bounded std filesystem calls off-thread; user-file tools may not | Internal app data has no VFS contract, while user data must pass engine policy. |
| D-AI-19 | The workspace Rust version becomes 1.97.1 | Rig 0.47.1 requires it; keeping 1.91 would state an MSRV the workspace cannot meet. |
| D-AI-20 | The Permission_Gate runs in a wrapped `ToolEnvironment`, and the adapter's `GateHook` keeps only the typed-decode check (revises D-AI-4) | `ProviderClient::run_turn` has two implementations, the Rig adapter and `FakeModel`; only one has Rig hooks, so a gate in the hook could not serve Requirements 19.4 and 33.2. Both providers cross the environment boundary, so policy sits there and `AllowedCall` stays unconstructible. See integration.md §15.6. |
| D-AI-21 | An approved Plan runs one operation at a time through `Vfs::start` on the Async_Runtime instead of the interactive Operation_Queue (revises task 15.2) | The queue's state machine is owned by the `Update_Function` and driven by operation replies; awaiting it from a `oneshot`-answered tool call would put assistant plan state inside `update/operations.rs`, a file shared with MOR-26 and out of scope. `Vfs::start` is the same engine entry point, so ordering, stop-at-first-failure, outcomes and cancellation hold; only the status bar's progress display is lost. See integration.md §15.6. |
| D-AI-22 | The privacy record and its Settings list are kept, but the `Sent <name> (<size>) to <Provider>` line is not written inside the Step row (part of Requirement 20.1 unmet) | 20.2 to 20.4 are met. The Step text is built by the adapter from the tool result before the Shell knows the byte count, so the line would need a second assistant-specific mutation path into the adapter's event stream. See integration.md §15.6. |

## Documentation write-back

| Document | Required update |
|---|---|
| `docs/specs/view.md` §4 | Frame diagram with right Panel; Assistant control after Settings; body/docked/overlay width rule; notification inset; diagnostics scope; panel focus region; Ctrl+Shift+A row 20 and Escape behavior |
| `docs/specs/plugin.md` §5.3 | A valid plugin added to the user plugin directory can be prepared and discovered at runtime without restart |
| `docs/specs/plugin.md` §13 | `prepare_plugin`, `Runtime::add_plugin`, worker generations, `PluginAdded`/rescore flow, duplicate/replacement and shutdown behavior |
| `docs/specs/engine.md` DTO/error/interface/filename sections | `WriteMode`, `TooLarge`, `Vfs::write_file`, CreateNew and atomic Replace semantics, no-link and 1 MiB rules, platform SPI and contract matrix |
| `docs/specs/integration.md` | ai-host dependency and channels; Assistant requests/events/tool bridge; thread ownership; DataDirectory and startup `--data-dir`; settings/key/store lifecycle; plugin-install sequence |
| `README.md` | Separate Assistant section: optional provider setup, safety/approval model and Plugin mode; do not edit MOR-26's Project status |
| Jira MOR-27 | Manual Linux result only after observation |

## What to remember

- The model may propose; only typed policy plus a user event or existing eligible grant can authorize.
- `ai-host` never performs a user-file effect. The Shell's channel bridge and engine remain the only path.
- Correct layout, end-to-end provider/tool/plugin flow and cancellation come before visual polish.
