# Package, manifest and lifecycle

## Folder layout

```text
<plugin-id>/
  plugin.toml     manifest (required)
  init.lua        entry script; returns { views = { ... } }
  views/*.lua     optional modules, loaded with require("views.<name>")
  assets/*.svg    optional icons (view icon, ui.icon, per-entry icons)
  README.md       what the plugin does (recommended)
```

`require("views.bill")` loads `views/bill.lua`. Module names use ASCII letters,
digits, `_` and `-`, separated by dots; no `..`, no absolute paths, no C
modules, and the letter case must match the file on disk.

## plugin.toml

```toml
id = "bills"                 # equals the folder name; [a-z0-9-], at most 64 characters
name = "Bills"               # shown in the plugin list; non-empty
version = "1.0.0"            # SemVer 2.0.0
api_version = "1"            # the host's API major; currently "1"
entry = "init.lua"           # relative, no "..", a regular file inside the folder
description = "Excel bills as cards and a table"   # optional
permissions = ["hidden_entries"]                    # optional
```

- A missing required field, invalid TOML, an `id` that differs from the folder
  name, or another `api_version` major skips the plugin with a diagnostic.
  Startup continues.
- Unknown keys only warn.
- The only permission is `hidden_entries`. It lets `fs.list`, `fs.find` and
  `fs.stat` take `include_hidden = true`, and lets `fs.*` and `doc.read` use the
  hidden entries they return. `git.status` needs it, because `.git` is hidden.
  A bundled plugin's permission is granted on discovery; a user plugin's must
  be granted by the user (see [workflow](workflow.md)). Without the grant those
  calls return `nil, { code = "NotGranted" }`.

## The plugin table

`init.lua` returns `{ views = { view1, view2, ... } }`. `views` must be a
non-empty sequence. Each view:

```lua
local view = {
    id = "bill-cards",          -- [a-z0-9-], 1-64 chars, unique in the plugin
    title = "Bill cards",       -- shown in the view switcher; 1-128 chars
    icon = "spreadsheet",       -- host icon name or "assets/<name>.svg"; optional

    matches = function(ctx) return 80 end,            -- required
    init = function(ctx) return { grouping = "amount" } end,  -- required
    render = function(state, data) return ui.cards { ... } end,  -- required
    update = function(state, action, data) return state end,  -- optional
    scrape = { version = 1, fields = { ... }, wants = ..., run = ... },  -- optional
}
```

The host addresses a view as `<plugin-id>.<view-id>`. A duplicate view id keeps
the first. An unknown view `icon` falls back to `views` with a warning.

## How a folder becomes a view

1. The host lists the folder page by page, drops hidden entries (unless the
   user turned on Show hidden), applies the path-bar filter, and gives every
   entry a session id.
2. Every view's `matches(ctx)` scores the folder: a number 0-100 (clamped), or
   `true` (1) / `false` (0). 0 means "not offered here". A raising or slow
   `matches` scores 0.
3. The view shown is the user's remembered choice for this folder if it still
   scores above 0, else the highest score (ties by address order). The default
   explorer's views score 1, so any specialised view that matches wins.
4. `init(ctx)` returns the view state.
5. `render(state, data)` returns the first frame.
6. Scrapers run in batches of 25 and fields arrive progressively; the host
   calls `render` again (at most 10 times per second).
7. User input delivers actions to `update(state, action, data)`, which returns
   the next state; the host then renders again.
8. A watched change updates entries in place, rescrapes changed files and
   renders again.

Choosing a view in the switcher remembers it for that folder.

Score guide: 1 is the default explorer. 50 is what the starters use. Specialised
views in the examples use 70-80 and return 0 when the folder does not fit, so
they never appear where they make no sense.

## ctx (matches and init)

| Field | Content |
|---|---|
| `ctx.location` | `{ id, name, display_path }` of the open folder |
| `ctx.sample` | Up to 200 entry tables from the start of the listing, without `fields` |
| `ctx.platform` | `"linux"` or `"windows"` |

## data (render and update)

| Field | Content |
|---|---|
| `data.entries` | Entry tables of the folder in listing order, hidden and filter rules applied |
| `data.children` | `{ [dir_id] = { entries } }` for folders expanded in a tree |
| `data.selection` | `{ [id] = true }` |
| `data.location` | As in `ctx` |
| `data.loading` | `true` while pages are still arriving |
| `data.scrape` | `{ done = n, total = m }` |
| `data.now` | Epoch milliseconds, fixed for one render |

`data` is read-only. The host patches these tables in place, so anything you
write into them may be overwritten.

## Entry table

| Field | Type | Notes |
|---|---|---|
| `id` | string | Session id; the only handle for API calls |
| `name` | string | Display name |
| `kind` | string | `"file"`, `"dir"`, `"link"`, `"other"` |
| `ext` | string | Lowercase last extension without the dot, `""` when none; folders have none |
| `size` | integer or nil | Files only |
| `modified`, `created`, `accessed` | integer or nil | Epoch ms |
| `hidden`, `readonly` | boolean | |
| `link_target` | string or nil | Display hint only |
| `mode`, `mode_octal`, `owner`, `group` | string or nil | `nil` on Windows |
| `system`, `archive` | boolean or nil | Windows attributes; `nil` on Linux |
| `fields` | table | Scraped values; empty until scraped |

## State and reload

- State is any Lua value you return from `init` and `update`. `update` returning
  `nil` keeps the previous state; an error keeps it and logs a diagnostic.
- Navigating to another folder creates a new view instance and calls `init`
  again.
- Reloading a plugin discards its Lua state (module locals included) and runs
  `init.lua` again. Host-held template state (sort, scroll, expanded folders)
  survives.
