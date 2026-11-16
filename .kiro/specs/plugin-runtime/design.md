# Design Document — Plugin Runtime

## Overview

The runtime is three cooperating parts with one rule between them: **the UI thread never runs Lua, and Lua never touches the filesystem.**

```text
             Iced UI thread
                  │  ViewMsg / Action            ViewNode / Diagnostics
                  ▼                                        ▲
             view-host  ◄──────────  ViewNode  ────────────┘
                  │
                  │  PluginRequest (std::sync::mpsc)
                  ▼
         plugin-worker thread  ──  owns mlua::Lua for one plugin
                  │                        ▲
                  │  DataRequest           │  DataResponse
                  ▼                        │
            engine service (async)  ───────┘
                  │
                  ▼
        FileSystemProvider  ──►  engine-fs-local  ──►  PlatformFs
```

Each plugin gets its own `mlua::Lua` on its own thread. That buys three things that a single shared Lua state cannot: independent reload, independent memory limits, and a crash in one plugin that cannot corrupt another. It costs cross-plugin calls, which the product does not want anyway.

## Goals and non-goals

**Goals**

- Load Lua plugins from `plugins/`, validate manifests, register views.
- Serve folder data through a typed, read-only, root-scoped API.
- Translate validated view definitions into Iced elements without the plugin knowing Iced exists.
- Keep one public API: the default explorer is a plugin like any other.

**Non-goals**

- Plugin-to-plugin calls or shared mutable globals across plugins.
- Hot-reloading Rust code.
- Writing files, clipboard, drag-and-drop targets, or OS shell integration.
- A marketplace, signatures, or network distribution.

## Components

| Component | Crate | Responsibility |
|---|---|---|
| Manifest and discovery | `plugin-host` | Scan `plugins/`, parse `plugin.toml`, enforce IDs and API major version |
| Worker actor | `plugin-host` | One thread per plugin owning `mlua::Lua`; request loop with timeout and memory limits |
| API surface | `plugin-host` | `fs`, `ui`, `log`, `session` tables injected into the Lua globals |
| Schema validator | `plugin-host` | Convert Lua tables into a typed `ViewNode` tree with depth/size budgets |
| Data bridge | `plugin-host` | Translate plugin data requests into `FileSystemProvider` calls on the async runtime |
| Registry | `plugin-host` | Plugin ID + view ID → worker handle, predicate, metadata |
| Renderer | `view-host` | `ViewNode` → `iced::Element`, theme mapping, focus and scroll preservation |
| Action router | `view-host` + `plugin-host` | Widget callback → `Action` → owning worker's `update` |
| Diagnostics | `plugin-host` | Ring buffer per plugin; surfaced by the shell |

## Plugin lifecycle

1. **Discover** — read `plugins/*/plugin.toml`. Invalid manifests are recorded and skipped, never fatal.
2. **Validate** — required fields present, `id` matches the directory name, `api_version` major matches.
3. **Spawn** — start a worker thread, create `Lua`, set memory limit and instruction hook, install the API tables, load `entry`.
4. **Register** — the entry returns a plugin table; each view's `id`, `title`, `matches`, and optional `needs` are registered. Functions are held as registry references, not serialised.
5. **Serve** — the worker loop blocks on a request channel: `Render`, `Update`, `Reload`, `Shutdown`.
6. **Fail** — any uncaught error marks the affected view failed, keeps the thread alive for a retry, and appends a diagnostic.

## Manifest

```toml
id = "default-explorer"        # must equal the directory name
name = "Default Explorer"
version = "0.1.0"
api_version = "1"              # major must match the host
entry = "init.lua"
description = "Tree view with the conventional file-explorer layout"
```

## Plugin module shape

```lua
local tree = {
  id = "tree",
  title = "Explorer",
  needs = { entries = { limit = 500 } },
  matches = function(ctx) return true end,
  init = function(ctx) return { filter = "", expanded = {} } end,
  render = function(state, data) return ui.column { --[[ ... ]] } end,
  update = function(state, action, data) return state end,
}

return { id = "default-explorer", views = { tree } }
```

`ctx` carries the session root, current path, and capabilities. `data` carries only what `needs` requested, already paged.

## Host API surface (v1)

| Namespace | Functions | Notes |
|---|---|---|
| `fs` | `list(path, opts)`, `stat(path)`, `read(path, offset, max_bytes)` | Root-scoped, typed errors, bounded reads |
| `ui` | `column`, `row`, `list`, `text`, `button`, `input`, `spacer`, `divider`, `badge`, `image` | Return tables with `type` and props; validated by the schema |
| `log` | `info`, `warn`, `error` | Captured into the diagnostic buffer, not stdout |
| `session` | `root()`, `path()`, `capabilities()` | Read-only facts about the open session |

Every call that can fail returns `nil, err` where `err` is `{ code = "NotFound", message = "..." }`. Undefined API functions raise a catchable Lua error naming the function.

## View definition schema

```rust
pub enum ViewNode {
    Column { gap: u16, children: Vec<ViewNode> },
    Row { gap: u16, children: Vec<ViewNode> },
    Text { value: String, size: TextSize, tone: Tone },
    List { id: String, items: Vec<ListItem>, selected: Option<String>, on_activate: Option<Action> },
    Button { label: String, on_press: Action },
    Input { id: String, value: String, placeholder: Option<String>, on_change: Action },
    Badge { label: String, tone: Tone },
    Image { entry: String, size: u16 },
    Spacer { grow: bool },
    Divider,
}
```

Validation rules:

- Depth ≤ 32, total nodes ≤ 5,000, text ≤ 4 KiB per node.
- `id` values are unique within one definition; duplicates are a validation error, not a silent merge.
- Unknown element types produce a diagnostic naming the element and the plugin, and the view fails rather than rendering partially.
- Actions are `{ type = <string>, ... }`; `type` is required and must be a string.

## Threading and message flow

```mermaid
sequenceDiagram
    participant UI as Iced UI
    participant VH as view-host
    participant PH as plugin worker (Lua)
    participant ES as engine service
    UI->>VH: Action { view, element, payload }
    VH->>PH: Update(state, action)
    PH->>ES: fs.list(path, cursor)
    ES-->>PH: DataResponse(entries | error)
    PH->>PH: render(state, data)
    PH-->>VH: ViewNode tree
    VH-->>UI: Element + preserved focus/scroll
```

- Channels: `std::sync::mpsc` into a worker, `tokio::sync::mpsc` back to the async side. Worker threads are OS threads because `mlua::Lua` is not `Send`.
- A worker blocks on `fs.*` calls with a bounded timeout. If the engine does not answer in time, the call returns `Timeout` to Lua instead of hanging the render.
- Only one in-flight request per plugin at a time. Rendering is idempotent; the router drops stale responses by sequence number.
- The UI keeps the last good `ViewNode` and applies it; it never mutates Lua state.

## Execution budgets

| Limit | Default | Mechanism |
|---|---|---|
| Instructions per call | 50M | `Lua::set_hook` checked every 10k instructions, plus wall-clock check |
| Wall clock per render | 50 ms | Hook checks elapsed time and aborts |
| Lua memory | 64 MiB | `Lua::set_memory_limit` |
| Definition size | 5,000 nodes / depth 32 | Validator |
| `fs.read` | 1 MiB per call, configurable | Host API |

A budget breach is a diagnostic, not a crash: the call unwinds as a Lua error, the view is marked failed, the app keeps running.

## Error handling

```rust
pub enum RuntimeError {
    Manifest { path: PathBuf, reason: String },
    Load { plugin: PluginId, message: String },
    Api { plugin: PluginId, function: String, message: String },
    Budget { plugin: PluginId, kind: BudgetKind },
    Protocol { plugin: PluginId, message: String },
    Data(EngineError),
    Cancelled,
}
```

- `RuntimeError` never reaches the UI as a string to parse; the shell matches on the variant to choose the diagnostic presentation.
- Errors from `engine-core` are wrapped, not flattened, so a `PermissionDenied` stays distinguishable from a plugin bug.
- A worker that panics is caught at the thread boundary with `std::panic::catch_unwind` at the join point and reported as `Load`/`Protocol` for that plugin only.

## Testing strategy

| Layer | What it proves |
|---|---|
| Manifest unit tests | Invalid TOML, missing fields, ID mismatch, API major mismatch |
| Schema property tests (`proptest`) | Arbitrary Lua table shapes never panic the validator; depth/size budgets always reject before allocation blows up |
| Worker contract tests | Scripted Lua plugins exercise `render`, `update`, `fs` error paths, budget breach, reload |
| Golden view tests | A fixture plugin renders to an expected `ViewNode` JSON document; diffing catches accidental schema drift |
| Renderer tests | `ViewNode` → element mapping with headless snapshot of the computed layout |
| Integration test | Launch with `plugins/default-explorer`, open `tests/fixtures/`, assert entries render and actions route |
| Cross-platform CI | Same suite on Linux and Windows, including non-UTF-8 names and long paths |

Property-based testing earns its place here: the plugin boundary accepts arbitrary third-party tables, so "any input, no panic, always a typed error" is a real invariant rather than a formality.

## Performance

- Entries cross into Lua as a plain array of tables with primitive fields only; no userdata per entry.
- Views declare `needs` so the host fetches once per render pass instead of per element.
- Large folders page at 500 entries by default; the second page is prefetched when the list scrolls past 80%.
- `ViewNode` reuse: unchanged subtrees with equal `id` are skipped during diffing in the renderer.

## Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | One Lua state per plugin, one OS thread each | Isolation, per-plugin memory limits, independent reload; cross-plugin calls are undesirable |
| D2 | Plugin returns data, host renders | Keeps Iced out of plugin code and keeps the core in control of the event loop |
| D3 | `needs`-driven prefetch plus synchronous `fs` calls | One fetch per frame for the common case, escape hatch for rare cases, both root-scoped |
| D4 | Typed `ViewNode` after validation | A schema keeps third-party views safe and makes golden tests possible |
| D5 | Deprecated API calls warn instead of failing | Lets the v1 API grow without breaking shipped plugins |
| D6 | Budgets as recoverable errors | A slow plugin degrades one view, never the application |
| D7 | TOML manifests | Matches Rust tooling, trivially parseable, human-editable |
| D8 | Default explorer ships as a normal plugin | The extensibility claim must be verifiable, not rhetorical |

## Open questions

- Should the plugin API expose a `ui.table` primitive, or is `ui.list` with column definitions enough for tabular views?
- Do view predicates need folder sampling (reading the first N entries) to decide matching, and if so, how is that budgeted?
- Should plugin preferences persist next to the plugin directory or in a per-user app-data path?
- Is a Wasmtime provider worth adding behind the same runtime trait later, or does it fragment the API?
- How much of the renderer's theme should be exposed to plugins: tokens only, or full style overrides?

## Related documents

- [Engine specification](../../../docs/specs/engine.md) — the data-layer contract this runtime depends on
- [Project README](../../../README.md) — product vision and scope
- [Steering: plugin boundary](../steering/plugin-boundary.md) — authoring rules enforced by this design
