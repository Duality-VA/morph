# Plugin Specification — Lua View Plugins

**Status:** Draft v0.1  
**Scope:** `plugin-host`, the plugin API, and the plugins Morph ships  
**Platforms:** Linux and Windows  
**Last updated:** 2026-11-23

---

## 1. Purpose

A plugin decides **how the contents of a folder are shown**. It does that inside
one region of the window, the **view area**, and nowhere else. The window frame
around it (toolbar, path bar, places sidebar, status bar) belongs to the host
and looks the same whatever plugin is active. The frame and the view area's
building blocks are specified in [`view.md`](view.md).

```text
┌──────────────────────────────────────────────┐
│ toolbar                               (host) │
│ path bar                              (host) │
├────────┬─────────────────────────────────────┤
│ places │            VIEW AREA                │
│ (host) │    owned by the active plugin       │
├────────┴─────────────────────────────────────┤
│ status bar                            (host) │
└──────────────────────────────────────────────┘
```

This narrows the earlier "the whole UI is a plugin" model. The narrowing is
deliberate: a plugin that misbehaves can break the view area, and only the view
area. The user can always navigate away, switch views, and keep working.

The product claim from `product.md` still holds, and this spec exists to keep it
true: **the default explorer is itself a plugin**, it uses only the API in §11,
and a third-party plugin can do everything it does.

This document supersedes `.kiro/specs/plugin-runtime/` where the two conflict.

## 2. Scope

### In scope

- Discovering, validating, loading, reloading, and isolating Lua plugins
- Choosing a view for a folder
- Giving plugins read-only access to the current folder's entries and bytes
- **Scrapers:** plugin code that extracts extra fields from files
- Turning a plugin's view definition into a validated `ViewNode` tree
- Routing user actions back to the plugin
- Execution budgets, sandboxing, and diagnostics
- The plugins Morph ships (§17)

### Out of scope (v1)

- Any write access: plugins cannot create, rename, move, copy, or delete. File
  operations belong to the host frame (`engine.md` D13)
- Changing the window frame, the theme, or keyboard shortcuts
- Scrapers in languages other than Lua, and running external programs (§20)
- Network access
- Native Rust or Iced plugins (the README's "native escape hatch", future scope)
- Plugin-to-plugin calls, shared state, or dependencies between plugins
- A marketplace, signing, or remote installation

## 3. Glossary

- **Host** — the Rust side: `plugin-host`, `view-host`, and the app shell.
- **Plugin** — a directory with a `plugin.toml` manifest and a Lua entry script.
- **View** — one way of presenting a folder. A plugin declares one or more.
- **Location** — the folder currently open in the window.
- **View instance** — one view showing one location. Navigating to another
  folder creates a new instance.
- **Entry table** — the Lua table describing one file or folder (§7.1).
- **Scraper** — a plugin function that reads a file and returns extra
  **fields** for it, such as a title or tags.
- **Template** — a ready-made, data-bound component (table, tree, grid) that the
  host renders efficiently for any number of entries (`view.md` §6).
- **Primitive** — a low-level building block (column, row, text, button, …)
  that a plugin assembles freely (`view.md` §7).
- **View definition** — what `render` returns: a tree of templates and primitives.
- **Action** — a plain data table attached to a widget and delivered when the
  user interacts with it.

## 4. How a folder becomes a view

```text
User opens /home/ana/notes
  1. Host       watches, then lists the folder page by page (engine §4.6 order)
  2. Host       drops hidden entries unless "show hidden" is on, and applies the name filter
  3. Host       gives each entry a session id and builds the entry tables
  4. Plugins    each view's matches(ctx) scores the folder          → §8
  5. Host       picks the view: remembered choice, else highest score
  6. Plugin     init(ctx) → view state
  7. Plugin     render(state, data) → view definition               → first frame
  8. Plugin     scrape.run(entry) for each wanted entry, in batches → §9
  9. Host       merges the scraped fields, calls render again (≤ 10 per second)
 10. User       clicks, types, selects → actions                     → §10
 11. Watch      a file changes → host updates entries, rescrapes it, renders
```

What each side owns:

| Concern | Owner | Why |
|---|---|---|
| Listing, paging, hidden filter, watching | Host | One correct implementation; a view cannot show stale or hidden entries by mistake |
| Selection | Host | The toolbar and status bar must always know what is selected |
| Navigation and opening files | Host | One implementation of "open", whatever the view |
| File operations | Host | Plugins have no write access |
| Sort, scroll, expanded folders inside a template | Host (`view-host`) | Template behaviour is identical in every plugin |
| Grouping, columns, which fields to show, layout | Plugin | This is what a view *is* |
| Extracting extra data from files | Plugin (scraper) | Content-specific knowledge stays out of the core (`product.md`) |

## 5. Plugin package

### 5.1 Layout

```text
plugins/<plugin-id>/
  plugin.toml        manifest
  init.lua           entry script; returns the plugin table
  views/*.lua        optional modules, loaded with require("views.<name>")
  assets/*.svg       optional icons and images
  README.md          what the plugin does
```

### 5.2 Manifest

```toml
id = "notes"                 # must equal the directory name; [a-z0-9-], ≤ 64 chars
name = "Notes"
version = "0.1.0"            # semantic version
api_version = "1"            # major must equal the host's API major
entry = "init.lua"           # relative path inside the plugin directory
description = "Markdown notes as cards, grouped by tag"
```

- Missing required fields, invalid TOML, an `id` that differs from the
  directory name, or an unsupported `api_version` major → the plugin is skipped
  with a diagnostic naming the path and the reason. Startup continues.
- Unknown keys produce a warning, not a failure, so later manifests stay
  loadable by older hosts.

### 5.3 Discovery

The app passes `plugin-host` an ordered list of plugin directories. The
Integration spec fixes the list; the expected order is:

1. Plugins bundled next to the executable (in development, the repository's `plugins/`)
2. The user plugin directory (`~/.config/morph/plugins`, `%APPDATA%\morph\plugins`)

The same `id` found twice: the first wins, the second gets a duplicate-id
diagnostic. Plugins load in sorted `id` order, so the result never depends on
directory enumeration order.

A valid plugin added to the User_Plugin_Directory while Morph is running is
prepared and discovered without a restart. `prepare_plugin` validates the one
directory with the same bounded manifest and entry checks, and the Shell adds the
prepared plugin to the open Plugin_Runtime (`§13`). On the next start the normal
scan of the User_Plugin_Directory finds the same plugin, so nothing about a
runtime addition is persisted separately.

## 6. Plugin module shape

`init.lua` returns a table:

```lua
local notes = {
    id = "cards",
    title = "Notes",                 -- shown in the view switcher
    icon = "note",                   -- a host icon name (view.md §5.3)

    matches = function(ctx)          -- §8: how well does this view fit?
        local md = 0
        for _, e in ipairs(ctx.sample) do
            if e.ext == "md" then md = md + 1 end
        end
        return (#ctx.sample > 0 and md * 2 >= #ctx.sample) and 60 or 0
    end,

    scrape = {                        -- §9: optional
        version = 1,
        fields = { title = "text", tags = "list", excerpt = "text" },
        wants = function(entry) return entry.ext == "md" end,
        run = function(entry)
            local bytes, err = fs.read(entry.id, { max_bytes = 8192 })
            if not bytes then return nil end
            return parse_front_matter(bytes)  -- { title = ..., tags = {...}, excerpt = ... }
        end,
    },

    init = function(ctx)              -- view state for this location
        return { group = "tag" }
    end,

    render = function(state, data)    -- pure: returns a view definition
        return ui.column {
            ui.row {
                ui.button { label = "By tag",    on_press = { type = "group", by = "tag" } },
                ui.button { label = "By folder", on_press = { type = "group", by = "none" } },
            },
            ui.grid {
                title = "fields.title",
                subtitle = "fields.excerpt",
                groups = group_entries(data.entries, state.group),
            },
        }
    end,

    update = function(state, action, data)  -- returns the next state
        if action.type == "group" then state.group = action.by end
        return state
    end,
}

return { views = { notes } }
```

- `id` is unique within the plugin. The host addresses a view as
  `<plugin-id>.<view-id>`; view ids match `[a-z0-9-]` and are 1–64 characters.
- `title` is required, non-empty, and at most 128 characters; `icon` is at
  most 64. A duplicate view id keeps the first and skips the later one.
- `matches`, `init`, `render` are required; `scrape` and `update` are optional.
- A missing, non-sequence, or empty `views` table fails the Load.
- Functions are kept as Lua registry references; nothing about them is serialised.
- The host reads the plugin and view tables without invoking Lua metamethods,
  so contract validation runs no plugin code.

## 7. Data handed to plugins

### 7.1 Entry table

Projected from the engine's `Entry` (`engine.md` §4.3). Plain values only, no userdata:

| Field | Lua type | Notes |
|---|---|---|
| `id` | string | Session id. The only way to refer to an entry in API calls |
| `name` | string | Display name (lossy UTF-8) |
| `kind` | string | `"file"`, `"dir"`, `"link"`, `"other"` |
| `ext` | string | Files and links only: lowercase last extension without the dot; `""` when none. `.bashrc` has none; a folder named `v1.2` has none |
| `size` | integer or nil | Files only; a table's `size` column can show folder sizes with `folders = "size"` |
| `modified`, `created`, `accessed` | integer or nil | Unix epoch milliseconds |
| `hidden`, `readonly` | boolean | |
| `link_target` | string or nil | Display hint only |
| `mode` | string or nil | Permission bits as `ls -l` prints them, for example `"rwxr-xr-x"`; `s`, `S`, `t` and `T` mark setuid, setgid and sticky. `nil` on Windows |
| `mode_octal` | string or nil | The same bits in octal, for example `"0755"`. `nil` on Windows |
| `owner`, `group` | string or nil | The name, or the number as text when no name resolves. `nil` on Windows, which has no group and whose owner Morph does not read |
| `system`, `archive` | boolean or nil | The Windows `SYSTEM` and `ARCHIVE` attributes. `nil` on Linux |
| `fields` | table | Scraped values (§9); empty until scraped |

Native paths and `VfsPath`s never cross into Lua. The host keeps a per-session
table from session id to `VfsPath`. A plugin can only pass ids the host gave it,
which scopes every API call to the current location and the folders under it
that the user expanded, without a separate path check.

Session ids are short ASCII tokens unrelated to entry names, and are never
reused: a stale id fails as `OutOfScope` instead of naming another file, and
ids leak nothing about the user's file names.

### 7.2 `ctx` (for `matches` and `init`)

| Field | Content |
|---|---|
| `ctx.location` | `{ id, name, display_path }` |
| `ctx.sample` | Up to 200 entry tables from the first 200 visible entries or the end of the listing, whichever comes first, without fields |
| `ctx.platform` | `"linux"` or `"windows"` |

### 7.3 `data` (for `render` and `update`)

| Field | Content |
|---|---|
| `data.entries` | Array of entry tables for the location, in listing order, with the hidden and name filters applied (`view.md` §4.2) |
| `data.children` | `{ [dir_id] = array }` for folders expanded in a tree template |
| `data.selection` | Set of selected ids: `{ [id] = true }` |
| `data.location` | As in `ctx` |
| `data.loading` | `true` while more pages are still arriving |
| `data.scrape` | `{ done = n, total = m }` |
| `data.now` | Milliseconds, fixed for one render, so `render` stays pure |

The entry tables live in the plugin's Lua state. The host applies changes to
them (new page, watch event, scraped fields) instead of rebuilding them for each
render, so a 10,000-entry folder is not copied into Lua on every frame.

Only the active view's plugin holds `data`; the host releases it when the
active view changes. `data` is read-only by contract: the host patches the
entry tables in place, so a change a plugin makes to them may be overwritten
by the next update.

The host's entry model keeps hidden entries too and applies the hidden rule
itself, so toggling show-hidden or changing the name filter recomputes the
visible entries without listing the folder again. The name filter is
`view-model::filter::name_matches`: the query is trimmed, then compared as a
per-character lowercase substring of the display name. `plugin-host` uses
`view_model::filter::name_matches`. Entry order is page order; an entry whose id is already present
replaces it in place, and a removal keeps the order of the rest. Child pages
upsert the same way: a re-sent page replaces matching entries in place instead
of duplicating them.

Children die with their folder: when an id dies — a Removed entry, or the old
id of a Renamed one — everything filed under it is dropped from
`data.children` together with its expanded marker, so no stale id stays
reachable. A renamed expanded folder stays expanded by re-listing it from its
new path — owned by MOR-25, which requires on-demand listing.

`data.entries` holds at most 100,000 entries (§14). Past the cap the host
withholds `data` and logs a diagnostic; a session that shrinks below the cap
gets its `data` back with a fresh snapshot.

## 8. Choosing a view

1. `matches(ctx)` returns a score from 0 to 100, or a boolean (`true` = 1,
   `false` = 0). A number outside the range is clamped to it; NaN and any
   other type score 0. 0 means "not offered for this folder".
2. The view switcher (`view.md` §4.1) lists every view scoring above 0, highest first.
3. The view shown on opening a folder is:
   1. the user's remembered choice for this folder, if that view still exists
      and still scores above 0;
   2. otherwise the highest score. Ties are broken by `<plugin-id>.<view-id>`
      in sorted order;
   3. otherwise the "No views available" state (`view.md` §5.2).
4. The default explorer's views return 1, so any specialised view that matches
   wins over it. **This is the "morph" moment:** open a notes folder and it
   appears as notes, with no configuration.
5. Choosing a view in the switcher remembers it for that folder. Remembering
   for the session is required; keeping it across restarts is a Should (§18),
   stored by the shell.
6. A `matches` that raises or exceeds its budget scores 0 and logs a diagnostic.
7. A remembered view that disappeared (plugin removed or failed) falls back
   through step 3; the status bar says which view was lost and why, and the
   memory keeps the entry so the choice returns if the view becomes
   available again.
8. After the host reloads the active view's plugin, it re-runs `matches` and
   re-sends a fresh `data` snapshot; the active view does not change unless
   its view disappeared.

## 9. Scrapers

A scraper turns files into **fields** a view can display, group, and sort:
the title from a note's front matter, the dimensions from a PNG header, the
page count of a PDF.

### 9.1 Shape

```lua
scrape = {
    version = 1,                        -- bump to discard cached results
    fields = { title = "text", width = "number", tags = "list" },
    wants = function(entry) ... end,    -- cheap filter, no I/O: should we scrape this?
    run = function(entry) ... end,      -- reads with fs.read, returns { field = value }
}
```

Field types: `text` (≤ 1 KiB), `number`, `bool`, `time` (epoch ms), `list` (≤ 32 texts)
and `file` (a Session_Id at or below the scraped entry). At most 16 fields per view.
`wants` receives every entry, folders included; check `entry.kind`.

### 9.2 Rules

1. **Lua only, in the sandbox.** A scraper reads bytes through `fs.read` and
   parses them with Lua 5.4's `string.unpack` and `utf8` libraries. It cannot
   start programs (§20).
2. **Progressive.** The first frame never waits for scraping. Entries render at
   once without fields, and fields appear as batches finish.
3. **Batched and interleaved.** The host sends 25 entries per scrape request.
   Render and update requests jump ahead of queued scrape batches, so the view
   stays responsive while a large folder is scraped.
4. **Validated.** Returned values are checked against the declared `fields`.
   Undeclared fields, wrong types, and oversize values are dropped with a
   diagnostic. Returning `nil` means "no fields for this entry".
5. **Cached.** Results are cached in memory by `(view, entry id, size, modified,
   scrape.version)`. A watch event that changes `size` or `modified` rescrapes
   the entry. There is no disk cache in v1. For a folder the key is the folder's
   own modified time, so adding, removing or renaming a direct child rescrapes
   it; an edit in place deeper down does not, unless `scrape.version` changes.
   A cached `file` value is re-issued as a current Session_Id on a hit, only
   while its path is still below the scraped entry.
6. **Bounded** by the budgets in §14: time per entry, bytes read per entry,
   and a cap of 5,000 scraped entries per location.
7. **Cancelled** when the user leaves the location.
8. **Fails per entry.** A raising `run` leaves that entry without fields and logs
   a diagnostic. After 20 consecutive failures, scraping stops for this view
   instance and the status bar says so.

Order: v1 scrapes in listing order. Scraping visible entries first is a Should (§18).

## 10. Rendering, actions, and the view contract

### 10.1 Render

- `render(state, data)` returns a view definition built from `ui.*` functions
  (`view.md` §6–§7). It must be pure: no `fs` calls, no state mutation that
  matters, and no time reads other than `data.now`. The host may call it at any
  time and discards results that arrive after newer ones.
- The host converts the returned tables into a typed `ViewNode` tree and
  validates it: unknown element types reject the whole definition with a
  diagnostic naming the element. Unknown properties warn and are ignored.
- A definition contains **at most one template** (table, tree, grid or cards).
  The template owns keyboard focus, selection gestures, and type-ahead for the
  view, so two templates would compete for them.
- Templates accept data-bound upgrades: column `format`, Cell_Rules (including
  `all`/`any`/`not` over nested tests), computed
  columns, `visible`, `folders = "count"` / `folders = "size"`, `group_by`,
  `summary`, `ui.cards`,
  `ui.image` and the Layout_Props. A malformed new property warns and is dropped; old
  properties keep their reject-on-fault behaviour.
- Plugins style with **tokens only**: `tone = "muted"`, `size = "lg"`,
  `gap = "md"`. There are no raw colours, pixel sizes, or fonts, so every view
  keeps Morph's design language (`view.md` §3).

### 10.2 Actions

An action is a plain table attached to a widget: `{ type = "group", by = "tag" }`.
Its values are strings, numbers, booleans, and nested tables of those, at most
4 KiB in total.

| Action | Handled by | Effect |
|---|---|---|
| `action.open(id)` → `{ type = "host.open", id = ... }` | Host | Folder: navigate into it. File: open it in its default application |
| `action.select(ids)` → `{ type = "host.select", ids = {...} }` | Host | Replace the selection; ids not in the location are dropped |
| `action.open_uri(uri)` → `{ type = "host.open_uri", uri = ... }` | Host | Open an allowlisted `steam`, `http` or `https` link after the first confirmation per plugin and scheme |
| `action.open_with(id, role)` → `{ type = "host.open_with", id = ..., role = "editor" }` | Host | Start the user's application for the role with the entry's path as its only argument, after the first confirmation per plugin and role. `id` may also be `ctx.location.id` or `data.location.id`, which opens the folder the view is showing |
| Any other `type` | Plugin | Delivered to `update(state, action, data)` |

- The `host.` prefix is reserved. A plugin action using it with an unknown name
  is dropped with a diagnostic.
- **Actions only originate from user interaction.** `update` returns state, not
  actions, so a plugin cannot open files or navigate on its own.
- `update` returning `nil` keeps the previous state. An error keeps the previous
  state and logs a diagnostic.
- Actions from a superseded render (an older sequence number) are dropped.

### 10.3 Rules every view follows

These are what keep the frame and the view consistent. Most are enforced by
construction rather than by asking plugins to behave:

| Rule | How it holds |
|---|---|
| The toolbar and status bar always know the selection | Selection is host state; templates update it, custom layouts use `action.select` |
| Hidden entries are hidden when the toggle is off | The host never gives hidden entries to the plugin |
| Opening is the same everywhere | Only `host.open` opens; the host implements it once |
| A template shows every entry | Entries not placed in any group go to a trailing "Other" group (`view.md` §6.4) |
| Views look like Morph | Tokens only, no raw styles (§10.1) |
| A slow or broken view cannot freeze the window | Budgets (§14) and the failure state (`view.md` §5.2) |
| A view cannot write to disk | There is no write API |

One rule is a guideline only: a layout built purely from primitives can choose
to show only some entries. The status bar's item count always comes from the
host, so the frame stays truthful even when the view is selective.

## 11. Host API (v1)

| Namespace | Functions | Notes |
|---|---|---|
| `fs` | `list(dir_id, { cursor, limit })`, `stat(id)`, `read(id, { offset, max_bytes })`, `count(dir_id, { max })`, `find(dir_id, pattern, { max_depth, limit })` | Read-only, id-scoped. `read` returns `bytes, eof`, at most 1 MiB per call. `list` takes `limit` (default 500, maximum 1,000) and a host-issued cursor bound to one folder; at most 1,024 cursor tokens exist per session, the oldest is evicted, and an evicted or foreign token gives `OutOfScope`. `list` and `read` refuse links with `OutOfScope`. `count` returns `{ count, cut }`, `max` 1 to 10,000, and issues no ids. `find` walks at most three levels and 2,000 folders, returns `{ entries, partial }` sorted by path in natural order, and issues ids only for the matches |
| `ui` | Templates `table`, `tree`, `grid`, `cards`; primitives in `view.md` §7, including `image` | Return plain tables; validated after `render` |
| `git` | `status(folder_id)` | Reads git's own files under the folder (no git program runs); needs `hidden_entries` to see `.git`. Returns `is_repo`, `branch`, `commit` (7 characters), `last_time`, `last_message`, `dirty` (`"no"`, `"yes"` or `"?"`), `changed`, `files`, `changes` (`{ path, status }`, status `modified`, `deleted`, `conflict` or `type`), `untracked` (the files not tracked and not ignored by the ignore files or `info/exclude`, one path each, the files inside a new folder included as `git status -uall` lists them; empty folders skipped), `untracked_count`, `untracked_partial` (the walk of new folders stopped at its bound) and `clean` (nothing changed and nothing untracked). Lists stop at 200 paths; counts stay exact |
| `action` | `open(id)`, `select(ids)` | Build reserved host actions |
| `fmt` | `size(bytes)`, `date(ms)`, `relative(ms, now)`, `count(n, noun)`, `number(value, decimals)`, `money(value, currency)`, `percent(value)` | Defined by `view-model::format` (G1), the same definitions the frame uses, so every view reads alike. `money` writes `USD`, `EUR`, `GBP`, `JPY` and `INR` with their symbol, `INR` in Indian grouping (`₹1,11,176.00`); other codes follow the amount (`1,234.50 CHF`) |
| `doc` | `read(id, { sheets, max_rows, max_text, pages })`, `parse_date(text)` | `read` returns `{ kind, meta, text, tables, truncated }` in `update` and `scrape.run`, at most 2 calls per entry; a folder gives `IsDirectory`. `parse_date` returns epoch milliseconds or nil |
| `hash` | `sha1`, `sha256`, `md5` | Lowercase hex of a Lua string; 4 MiB per call, 16 MiB per phase call |
| `zlib` | `inflate(bytes, { max_out, max_ratio })`, `inflate_raw(...)` | The decompressed bytes and the input bytes used, under the output and ratio caps |
| `log` | `info`, `warn`, `error` | To the plugin's diagnostic buffer. `print` is redirected here |
| `host` | `api_version`, `platform` | Read-only facts |

`hash.*` returns lowercase hex, accepts a Lua string of at most 4 MiB, and
counts against a 16 MiB total per phase call. `zlib.inflate` and
`zlib.inflate_raw` return `bytes, used`; `max_out` is 1 to 16 MiB and
`max_ratio` 1 to 1,032, with a 64 KiB grace. Damage gives `Corrupt`, and a cap
gives `TooLarge`. Both namespaces run in every phase but `Load`; their time
counts against the phase wall budget without a paused deadline.

`fs.list`, `fs.find` and `fs.stat` accept `include_hidden = true` only in
`update` and `scrape.run`, and only with the `hidden_entries` Permission. The
option sets `ListOptions.include_hidden`, marks each returned entry's `hidden`
flag, and issues ids only in the worker's IdTable; it never adds entries to
`data.entries`, `data.children` or `ctx.sample`. A hidden record is usable by
`fs.*` and `doc.read` only while the Permission is in effect or the user has
Show hidden on; otherwise the call returns `nil, { code = "NotGranted" }`.

Fallible calls return `nil, err` with `err = { code = "...", message = "..." }`.
Codes are the `EngineError` variant names (`NotFound`, `PermissionDenied`, …)
plus `OutOfScope` (an id the host did not issue), `TooLarge`, `Timeout`,
`Corrupt` (a recognised file that does not parse), `Unsupported` (an encrypted
document or a stream filter that cannot be bounded), and `NotAvailable` (a
function called in a phase that does not allow it). Calling
a function that does not exist raises a catchable Lua error naming it. So
does a call with arguments of the wrong type: those are programming errors,
not runtime conditions a plugin can handle. Error messages never contain
native paths (D6).

**What each phase may call:**

| | `matches` | `init` | `render` | `update` | `scrape.wants` | `scrape.run` |
|---|---|---|---|---|---|---|
| `fs.*`, `git.status` | — | ✓ | — | ✓ | — | ✓ |
| `doc.read` | — | — | — | ✓ | — | ✓ |
| `doc.parse_date`, `hash.*`, `zlib.*` | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `ui.*`, `action.*` | — | — | ✓ | — | — | — |
| `fmt.*`, `log.*`, `host.*` | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |

`fs` is allowed in `update` so a view can, for example, load a preview of the
clicked file into its state, and in `init` so a view can read the open folder
itself (a README, a repository's state) before its first frame. It blocks only
the plugin's own thread, and time blocked in `fs` does not count against the
phase's wall-clock budget.

## 12. Sandbox

| Lua library | Available |
|---|---|
| base | Yes, without `dofile`, `loadfile`, and `load` |
| `string`, `table`, `math`, `utf8` | Yes |
| `require` | Only modules inside the plugin directory: `require("views.cards")` → `views/cards.lua`. No `..`, no absolute paths, no C modules |
| `io`, `os`, `debug`, `package.loadlib` | No |
| `coroutine` | No in v1. Budgets are enforced by an instruction hook, and keeping one thread of execution per call keeps that enforcement simple to verify |

### 12.1 Permissions

A manifest declares `permissions = ["hidden_entries"]`. The Permission model is
per plugin id: a grant for that id covers its Draft and Saved_Plugin, and a fork
starts without one. The Grant_Store is
`<Data_Directory>/plugin-grants.json`, with entries sorted by plugin and
Permission and written by temporary file and rename; an unreadable file or
unknown version is kept as `.bad` and read as no grants. A bundled plugin's
declared Permission is granted on discovery. The draft card and the Save card
ask for the remaining ones, and the Plugin_Landing row has `Grant` and `Revoke`.
Revoking drops the plugin's scrape cache, forgets hidden ids and rescrapes.
Views never draw hidden entries while Show hidden is off.

## 13. Runtime model

- **One OS thread per plugin**, which owns that plugin's `mlua::Lua`. `Lua` is
  not `Send` (`tech.md`), so nothing else touches it.
- Requests go in over `std::sync::mpsc`: `Load`, `Matches`, `Init`, `Render`,
  `Update`, `Scrape(batch)`, `Reload`, `Shutdown`. Responses come back over
  `tokio::sync::mpsc` and carry the request's sequence number.
- One request is in flight per plugin. Render and update are prioritised over
  queued scrape batches (§9.2).
- One location session is open at a time in v1; opening a new one ends the
  previous. Every result the host reports for a location (scores, the active
  view, lost views) carries that location session's identifier, so the shell
  can discard results of a folder the user has already left.
- `fs.*` calls from Lua block the plugin thread while the engine works on the
  async runtime. They never block the UI thread.
- A panic on a plugin thread is caught at the thread boundary and reported for
  that plugin only.
- **Reload** discards the plugin's Lua state, runs its entry script again, and
  re-initialises its view instances. View state is lost; template state (sort,
  scroll, expanded folders) is host-held and survives. After reloading the
  active view's plugin, the host re-runs `matches` and re-sends a fresh `data`
  snapshot; the active view does not change unless its view disappeared.

### Adding a plugin at runtime

- **`prepare_plugin(dir)`** performs the blocking discovery work for one plugin
  directory: the bounded read of `plugin.toml`, the manifest checks, the
  directory-name check and the entry containment check. It returns a
  `PreparedPlugin` (validated manifest, directory, unknown-key warnings) or the
  manifest diagnostics. It holds no open file and no Lua state, and the caller
  runs it off the UI thread with the same read bounds as startup discovery.
- **`Runtime::add_plugin(plugin)`** registers the prepared plugin with origin
  `Runtime`, spawns exactly one worker for it, sends `Load`, and returns the
  `Load` sequence number without waiting and without a filesystem call. The
  worker is thereafter treated exactly like a worker found at start: the same
  sandbox, budgets, diagnostics, reload path and shutdown path.
- **Worker generations.** Each worker has an internal generation. A runtime
  worker that is replaced receives `Shutdown` and moves to a retired list; the
  replacement runs in the next generation. Status and view writes from a
  non-current generation are ignored, and so is every response whose sequence
  number belongs to a retired generation. This stops a late old worker from
  clearing the replacement's views or setting it `Stopped`.
- **The load result.** The ordinary `Load` response still arrives on Responses.
  `Runtime::observe` recognises the recorded addition sequence and emits
  `LocationEvent::PluginAdded { plugin, result, diagnostics }`, where `result` is
  the registered views or the load error. When the load succeeds and a
  Location_Session is open with its sample ready, the host immediately runs
  `matches` for the new plugin's views. Scoring then reports the expanded offered
  list through the ordinary `LocationEvent::ViewChosen`; the active view is kept,
  and no second view-switcher update path exists.
- **Duplicates and replacement.** A startup plugin's `id` is never replaceable,
  and neither is a runtime-added plugin whose status is `Loading`, `Loaded` or
  `Stopped`; both cases return a duplicate-id error. Only a runtime-added plugin
  whose status is `Failed` is replaceable: the old worker is stopped and the new
  prepared plugin replaces its metadata and worker. A Repair_Attempt may thus
  load corrected files, including a changed manifest, under the same `id`.
- **Shutdown.** Bounded shutdown and `Drop` send `Shutdown` to the active worker
  and join every worker handle, including the retired generations, within the
  deadline.

## 14. Budgets

| Limit | Default | On breach |
|---|---|---|
| `matches` | 1 M instructions, 10 ms | Scores 0 |
| `init`, `render`, `update` | 50 ms wall clock | View instance fails (`view.md` §5.2) |
| `scrape.run` per entry | 20 ms wall clock, 4 MiB read in total | That entry gets no fields |
| `fs.read` per call | 1 MiB | `TooLarge` |
| `fs.*` call duration | 2 s | `Timeout` |
| `doc.read` input | 20 MiB per call | `TooLarge` before parsing |
| `doc.read` output | 256 KiB per call | Cut, `truncated = true` |
| `doc.read` calls | 2 per `scrape.run` entry | `TooLarge` |
| Reader output | 64 MiB inflated per call | `TooLarge` |
| `hash.*` | 4 MiB per call, 16 MiB per phase call | `TooLarge` |
| `zlib.*` | `max_out` 1 to 16 MiB, `max_ratio` 1 to 1,032 | `TooLarge` |
| Lua memory per plugin | 64 MiB (`Lua::set_memory_limit`) | Current call fails; diagnostic |
| View definition | 5,000 nodes, depth 32, 4 KiB per text | Definition rejected |
| Action payload | 4 KiB | Action dropped |
| Scraped entries per location | 5,000 | Remaining entries stay unscraped; status bar says so |
| Visible entries in `data` | 100,000 | `data` is withheld with a diagnostic until the session shrinks (§7.3) |

Time is checked by an instruction-count hook every 10,000 instructions, which
also reads the wall clock. Every breach is a diagnostic, never a crash.

## 15. Errors and diagnostics

```rust
pub enum RuntimeError {
    Manifest { path: PathBuf, reason: String },
    Load { plugin: PluginId, message: String },
    Api { plugin: PluginId, function: String, message: String },
    Budget { plugin: PluginId, phase: Phase, kind: BudgetKind },
    Protocol { plugin: PluginId, message: String }, // invalid definition, action, or field
    Data(EngineError),
}
```

- Engine errors are wrapped, not flattened, so `PermissionDenied` stays
  distinguishable from a plugin bug.
- Each plugin has a ring buffer of 200 diagnostics: time, plugin, view, phase,
  message, and a Lua traceback where there is one. File contents are never logged.
- How failures look in the window (the failure card, Retry, "Use default
  explorer", the diagnostics panel) is in `view.md` §5.2 and §4.4.

## 16. Versioning

- `api_version` is a major version as a string. The host accepts only its own major.
- Additions within a major (new functions, new optional fields, new primitives)
  keep old plugins working.
- A deprecated function keeps working and logs a migration warning once per session.
- A breaking change bumps the major, is recorded in this document, and updates
  the shipped plugins in the same change.

## 17. Shipped plugins

| Plugin | Views | Demonstrates | Priority |
|---|---|---|---|
| `default-explorer` | `details` (table: name, size, `kind` labelled "Type", modified), `tree`, `icons` (grid) | The default experience, built only from the public API. `matches` returns 1 | Must |
| `timeline` | `months`: entries grouped by modified month, with a per-month density bar | Grouping without a scraper | Should |

Specialised views (a project workspace, a bills ledger) are user plugins in the
user plugin directory, written against the same API; the plugin development
skill in `.kiro/skills/morph-plugin-development/` documents them as worked
examples.

Removing `default-explorer` must leave a working window that shows "No views
available" in the view area (`view.md` §5.2). That is the proof that the
default explorer has no privileged path.

## 18. Requirements

| ID | Requirement | Priority |
|---|---|---|
| P-001 | Discover plugins from the app's ordered directories; skip invalid ones with a diagnostic | Must |
| P-002 | Validate manifests: required fields, id equals directory name, API major | Must |
| P-003 | Run each plugin on its own thread with the sandbox of §12 | Must |
| P-004 | Provide entry tables, `ctx`, and `data` as in §7, scoped by session ids | Must |
| P-005 | Choose views by remembered choice, then score, then fallback (§8) | Must |
| P-006 | Remember the chosen view per folder for the session | Must |
| P-007 | Persist the chosen view per folder across restarts | Should |
| P-008 | Convert and validate view definitions into `ViewNode` with the budgets of §14 | Must |
| P-009 | Route host actions to the host and other actions to `update` | Must |
| P-010 | Run scrapers progressively, batched, validated, cached, and cancellable (§9) | Must |
| P-011 | Scrape visible entries first | Should |
| P-012 | Enforce every budget in §14 as a recoverable diagnostic | Must |
| P-013 | Keep a diagnostic buffer per plugin and expose it to the shell | Must |
| P-014 | Reload one plugin without restarting the app | Must |
| P-015 | Reload a plugin automatically when its files change (development) | Should |
| P-016 | Warn once per session for deprecated API functions | Should |
| P-017 | Ship `default-explorer` using only the public API | Must |
| P-018 | Ship `timeline` | Should |

## 19. Testing

| Layer | What it proves |
|---|---|
| Manifest unit tests | Invalid TOML, missing fields, id mismatch, API major mismatch, unknown keys |
| Sandbox tests | `io`, `os`, `debug` absent; `require` cannot leave the plugin directory |
| Worker contract tests | Fixture plugins under `crates/plugin-host/tests/fixtures/` exercise every phase, errors, reload, and shutdown without leaked threads |
| Budget tests | Infinite loop, memory bomb, slow `fs` call, oversized definition: each yields a diagnostic and a live host |
| Scraper tests | Progressive delivery, validation, cache invalidation on change, consecutive-failure cut-off, cancellation on navigation |
| Property tests (`proptest`) | Arbitrary Lua values never panic the definition converter and yield a `ViewNode` or a `Protocol` error; arbitrary scraper results never panic field validation; generated manifests round-trip; arbitrary action payloads are accepted or dropped by the 4 KiB rule, never mis-routed |
| Golden tests | Each shipped view renders a fixture folder to an expected `ViewNode` JSON, so schema drift shows up as a diff |
| Boundary test | With `default-explorer` removed, the host starts and reports no views |

## 20. Implementation slices

| Slice | Deliverable | Depends on |
|---|---|---|
| P1 | Manifest, discovery, diagnostics buffer | — |
| P2 | Plugin thread, request protocol, sandbox, budgets | P1 |
| P3 | Data bridge: session ids, entry tables, `ctx`/`data`, `fs.*`, incremental entry updates | P2, engine v0.1 |
| P4 | View registry, `matches`, selection policy, session memory | P3 |
| P5 | `render`/`update`, definition → `ViewNode`, action routing | P4, `view-model` types (`view.md` §8) |
| P6 | Scrapers | P5 |
| P7 | `default-explorer` (Integration epic) | P5, view templates |
| P8 | Removed: the `notes` plugin no longer ships | — |
| P9 | `timeline` (Integration epic, Should) | P5 |

## 21. Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | Plugins own the view area only; the frame is host-owned | A broken plugin cannot take the window with it, and every view shares one look |
| D2 | Plugins are read-only in v1 | File operations are host frame actions, so no third-party code can destroy data |
| D3 | Plugins build views from templates and primitives, not native Iced code | Lua cannot construct Rust widget types. Host-checked data keeps plugins safe and keeps golden tests possible |
| D4 | Templates are data-bound to the host's entries | A 10,000-entry folder renders without 10,000 Lua-built nodes, and the node budget stays meaningful |
| D5 | Host-owned selection | The toolbar, status bar, and file operations work identically in every view |
| D6 | Session ids instead of paths in Lua | Scope is enforced by construction, and native paths (non-UTF-8 on Linux) never cross into Lua |
| D7 | Scrapers in Lua only for v1 | No arbitrary program execution; a judge's machine needs nothing installed |
| D8 | Progressive scraping | The first frame never waits on file contents |
| D9 | `matches` returns a score | Lets a specialised view take over automatically while the default explorer stays the fallback |
| D10 | Styling by tokens only | Plugins cannot drift from the design language |
| D11 | One Lua state and one OS thread per plugin | Isolation, per-plugin memory limits, independent reload |
| D12 | Actions only come from user interaction | A plugin cannot open files or navigate on its own |

## 22. Open questions

- External scrapers (Python and others): which permission model, and how is a
  missing interpreter reported? Deferred past v1.
- Should a view be able to declare a reduced set of entries (for example,
  images only), with the status bar showing "12 of 40 items"?
- Should scraped fields be cached on disk between sessions, and where?
- Should plugins contribute context-menu entries in a later API version?

## 19. Plugin mode properties

Plugin mode adds two correctness properties beside the view and runtime
properties above.

- **Property 12 (draft lifecycle).** A project takes only the designed
  transitions: create or open produces a Draft, edits make it `Unsaved
  changes`, Save makes it `Saved`, Revert returns it to the saved files and
  Discard removes only the Draft_Directory. Reopening the same project restores
  its conversation and continues the same Draft.
- **Property 5 extension (derived ids).** `derive_id` and `fork_id` always
  return a valid plugin id of at most 64 characters that is not already taken,
  for any display name and any source id.

CP3 adds these properties:

- **Property 13 (numeric formats).** `number`, `money` and `percent` round
  half away from zero, never print `-0`, and round-trip through
  `parse_grouped` below 10^15.
- **Property 14 (default formats).** A column without `format` reproduces
  today's `cell_text` for every field reference.
- **Property 15 (first rule wins).** A cell takes the effect of the minimum
  matching rule index, and a computed column sorts by `(rule index, from)`.
- **Property 16 (grouping).** Every displayed entry appears in exactly one
  `group_by` group, within the 200-group cap.
- **Property 17 (summary).** `count`, `sum`, `min`, `max` and `avg` equal a
  plain reference loop over the displayed entries.
- **Property 18 (Child_Counts).** At most four counts run, visible folders
  first, stale generations are dropped, and `cut` is set exactly at the cap.
- **Property 19 (layout props).** Tokens outside their set are warned and
  ignored; the renderer maps only `FillPortion(1..=12)` and the four
  `max_width` values.
- **Property 20 (converter totality).** Arbitrary new-property values never
  panic the converter; malformed ones warn and drop, and the shipped goldens
  convert unchanged.

CP4 adds these properties:

- **Property 21 (Reader totality).** For any bytes and any extension,
  `read_bytes` returns a result or a typed error without panicking, within the
  deadline plus 100 ms, with output under 256 KiB, text and rows within their
  options, a `text_form` under 4 KiB and stable kind detection.
- **Property 22 (zip limits).** Whatever a zip central directory declares, at
  most 10,000 members, a declared total under 64 MiB and a ratio of at most
  100 : 1 for members above 1 MiB pass, and everything else is `TooLarge`.
- **Property 23 (`parse_date`).** For years 1 to 9999 the four documented forms
  read as UTC and impossible dates return nil.

CP5 adds these properties:

- **Property 24 (`fs.find`).** For any tree, pattern, depth and limit, the
  results match the reference walk, are sorted by natural path, contain only
  entries below the folder, respect the hidden rule and never descend into a
  link, and `partial` says when the limit or the budget stopped the walk.
- **Property 25 (`file` field scoping).** A `file` value is kept only when it
  names the scraped entry or an entry below it; every other value is dropped.
- **Property 26 (thumbnail bounds).** A decode reads at most 20 MiB, refuses a
  header over 40 megapixels before decoding, returns at most 256 pixels on its
  longer side with the EXIF orientation applied, and the cache never holds more
  than 64 MiB of RGBA bytes.
- **Property 35 (hidden entries).** A hidden entry is listed or read only with
  an effective grant or the show-hidden toggle, and no hidden entry ever
  reaches what the view draws.
- **Property 27 (URI checks).** Only an allowlisted, well-formed URI built by
  `action.open_uri` in the render that draws the widget can open, and only
  after a user press.
- **Property 36 (process start).** An Open_With_Action starts at most the
  resolved application, with exactly one argument and no shell.
- **Property 37 (role resolution).** The Role_Resolver follows the fixed order
  and returns at most one application.
- **Property 38 (projects scraper).** A truncated or damaged index never raises
  from `parse_index` and never makes Dirty `no`.

## 23. Related documents

- [Engine specification](engine.md) — the data contract under the plugin API
- [View specification](view.md) — the frame, templates, primitives, and tokens
- [Steering: plugin boundary](../../.kiro/steering/plugin-boundary.md) — authoring rules (to be updated to match this spec)
- [Product steering](../../.kiro/steering/product.md)
