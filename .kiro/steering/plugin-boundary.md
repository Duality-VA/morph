---
inclusion: fileMatch
fileMatchPattern: ["plugins/**/*.lua", "crates/plugin-host/**/*.rs", "crates/view-host/**/*.rs"]
---

# Plugin authoring and the plugin boundary

Source of truth: [`docs/specs/plugin.md`](../../docs/specs/plugin.md) (Draft v0.1). Where this file and `plugin.md` disagree, `plugin.md` wins. Its decisions D1–D12 (§21) are settled. Items marked *(pending A-n)* come from the "Additions to plugin.md" table in `.kiro/specs/plugin-runtime/requirements.md`: the host enforces them, but `plugin.md` does not state them yet.

## The rule the product rests on

The default explorer uses only the public API of §11 and has no private path (§1, P-017). A third-party plugin can do everything it does. When a view lacks a capability, add the capability to the public API. Never bypass the boundary.

## View area only

A plugin owns the view area and nothing else (§1, D1). The toolbar, path bar, places sidebar, and status bar belong to the host. A broken plugin costs one view, never the window. Plugins are read-only (D2): there is no write API.

## Package and manifest (§5)

```text
plugins/<plugin-id>/
  plugin.toml   manifest
  init.lua      entry script; returns the plugin table
  views/*.lua   optional modules, loaded with require("views.<name>")
  README.md     what the plugin does
```

- Manifest fields: `id`, `name`, `version`, `api_version`, `entry`, `description` (§5.2).
- `id` equals the directory name and uses `[a-z0-9-]`, at most 64 characters.
- The `api_version` major must equal the host's API major, `"1"` (§16).
- An invalid manifest skips that plugin with a diagnostic, and startup continues. Unknown keys only warn.
- The host enforces: every field except `description` is required and `name` is non-empty (pending A-1); `version` is SemVer 2.0.0 (pending A-2); `api_version` is ASCII digits without a leading zero (pending A-3); `entry` is relative, has no `..`, and resolves to a regular file inside the plugin directory (pending A-4); `entry` and `require` names match the on-disk letter case (pending A-20).

## Module shape (§6)

```lua
local cards = {
    id = "cards",
    title = "Cards",
    icon = "note",
    matches = function(ctx) return 60 end,               -- score 0–100 (§8)
    init = function(ctx) return { group = "tag" } end,   -- view state
    render = function(state, data)                       -- pure view definition
        return ui.column {
            ui.button { label = "By tag", on_press = { type = "group", by = "tag" } },
            ui.grid { title = "fields.title", groups = group_entries(data.entries, state.group) },
        }
    end,
    update = function(state, action, data)               -- optional; returns the next state
        if action.type == "group" then state.group = action.by end
        return state
    end,
    -- scrape = { version, fields, wants, run }          -- optional (§9)
}

return { views = { cards } }
```

- `matches`, `init`, and `render` are required; `update` and `scrape` are optional.
- A view `id` is unique within its plugin. The host addresses it as `<plugin-id>.<view-id>`.
- Functions stay in the plugin's Lua state as registry references. Nothing about them is serialised.
- The host supplies all data (§7). A view table has only the fields above.

## Data access (§7, D6)

- Entries are plain tables (§7.1) identified by a session `id`. Native paths never reach Lua; pass only ids the host gave you.
- `ctx` for `matches` and `init`: `location`, `sample` (up to 200 entries, without fields), `platform` (§7.2).
- `data` for `render` and `update`: `entries`, `children`, `selection`, `location`, `loading`, `scrape`, `now` (§7.3). Hidden entries and the name filter are already applied. `data` is read-only by contract (pending B-14): a change a plugin makes may be overwritten by the next update.
- `fs.list(dir_id, opts)`, `fs.stat(id)`, `fs.read(id, opts)` and `fs.count(dir_id, opts)` are read-only and id-scoped. An id the host did not issue returns `OutOfScope`.
- `fs.find(dir_id, pattern, opts)` walks at most three levels and 2,000 folders, returns at most 200 matches sorted by natural path, and sets `partial` instead of failing when it stops early. Its ids work with `fs.read` and `doc.read`.
- A scraper `fields` entry may be `file`: a Session_Id of the scraped entry or of an entry below it, used by cards' `image` and by image columns.
- `doc.read(id, opts)` is allowed in `update` and `scrape.run` only, at most twice per entry, and reads at most 20 MiB. It returns generic structure; the plugin names the fields. A folder id gives `IsDirectory`; an unknown id or a link gives `OutOfScope`.
- `doc.parse_date`, `hash.*` and `zlib.*` are pure functions. `hash` reads at most 4 MiB per call and 16 MiB per phase call; `zlib` output is capped by `max_out` and `max_ratio`.

## Rendering (§10.1, D3, D10)

- `render` returns a tree of `ui.*` templates (`table`, `tree`, `grid`) and primitives (`view.md` §6–§7).
- A definition contains at most one template.
- Style with tokens only (`tone = "muted"`, `size = "lg"`, `gap = "md"`). No raw colours, pixel sizes, or fonts. Container tones include `card` (raised panel) and the tinted `accent`, `success`, `warning`, `danger`; text sizes go up to `xxl`.
- `render` is pure: no `fs` calls, no state mutation that matters, and no time reads except `data.now`. The host may call it at any time.
- An unknown element type rejects the whole definition; an unknown property warns and is ignored.

## Actions (§10.2, D12)

- An action is a plain table computed in Lua and attached to a widget, such as `{ type = "group", by = "tag" }`. Values are strings, numbers, booleans, and nested tables of those, at most 4 KiB in total.
- `action.open(id)`, `action.select(ids)`, `action.open_uri(uri)` and
  `action.open_with(id, role)` build the only host actions, `host.open`,
  `host.select`, `host.open_uri` and `host.open_with`. Every other `type` is
  delivered to `update(state, action, data)`. The two URI actions are accepted
  only when the same `render` issued them, and only from a user press.
- The `host.` prefix is reserved. An unknown `host.*` action is dropped with a diagnostic.
- Actions originate only from user interaction. `update` returns state, never actions. Returning `nil` or raising keeps the previous state.

## Host API and phases (§11)

Namespaces: `fs`, `doc`, `git`, `hash`, `zlib`, `ui`, `action`, `fmt`, `log`, `host`. Fallible calls return `nil, { code = "...", message = "..." }`, where `code` is an `EngineError` variant name or `OutOfScope`, `TooLarge`, `Timeout`, `NotAvailable`. Calling a function that does not exist raises a catchable Lua error naming it.

Phase summary (full table in §11):

- `fs.*` and `git.status`: `init`, `update` and `scrape.run`. `doc.read`: `update` and `scrape.run`.
- `ui.*` and `action.*`: `render` only.
- `fmt.*`: every phase except Load.
- `log.*` and `host.*`: every phase, including Load (pending A-15).

A call in a phase that does not allow it returns `NotAvailable`.

## Sandbox (§12)

The sandbox is a real boundary enforced by the host, not advisory.

- Available: the base library without `dofile`, `loadfile`, and `load`; `string`, `table`, `math`, `utf8`.
- Absent: `io`, `os`, `debug`, `coroutine`, and `package.loadlib`. The host opens no `package` library at all (pending, design N6 — see proposal §1.2).
- `require` loads only Lua modules inside the plugin directory: `require("views.cards")` loads `views/cards.lua`. No `..`, no absolute paths, no C modules. Module name segments use ASCII letters, digits, `_`, and `-` (pending A-11).
- Also absent: `string.dump` and `collectgarbage` (pending A-18).

## Budgets (§14)

Summary; the full table with breach outcomes is in §14.

- `matches`: 1 M instructions, 10 ms. `init`, `render`, `update`: 50 ms wall clock. `scrape.run`: 20 ms and 4 MiB read per entry.
- `fs.read`: 1 MiB per call. Any `fs.*` call: 2 s.
- Lua memory: 64 MiB per plugin.
- View definition: 5,000 nodes, depth 32, 4 KiB per text. Action payload: 4 KiB. Scraped entries: 5,000 per location.
- Load: 10 M instructions, 250 ms wall clock, the 64 MiB state limit (pending A-9; values in `design.md`).

A breach produces a diagnostic and the §14 outcome for that call, such as a score of 0 or a failed view. It never crashes the host.

## Failure behaviour (§13, §15, `view.md` §5.2)

- A raising `render` fails that view instance, which shows the failure state. The app keeps running.
- Reload discards the plugin's Lua state and runs the entry script again. Module-level state and view state are lost; template state (sort, scroll, expanded folders) is host-held and survives.
- `print` goes to the plugin's diagnostic buffer, never to stdout.
- Host-side errors use the six `RuntimeError` variants of §15. Engine errors stay wrapped in `Data`.

## Lua style

- Lua 5.4, four-space indent, `local` everywhere.
- `snake_case` identifiers.
- No metatable magic in shipped examples; they are also the documentation.
- A one-line comment above every public helper.
