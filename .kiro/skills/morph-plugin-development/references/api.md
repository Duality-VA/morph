# Host API (api_version "1")

All namespaces are global tables. They are locked: assigning to them raises,
and calling a function that does not exist raises `fs.nope is not defined`.

## Phases

The host runs plugin code in named phases: **Load** (running `init.lua` and its
`require`s at module level), `matches`, `init`, `render`, `update`,
`scrape.wants` and `scrape.run`.

| | Load | `matches` | `init` | `render` | `update` | `scrape.wants` | `scrape.run` |
|---|---|---|---|---|---|---|---|
| `fs.*` | — | — | ✓ | — | ✓ | — | ✓ |
| `git.status` | — | — | ✓ | — | ✓ | — | ✓ |
| `doc.read` | — | — | — | — | ✓ | — | ✓ |
| `doc.parse_date`, `hash.*`, `zlib.*`, `fmt.*` | — | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |
| `ui.*`, `action.*` | — | — | — | ✓ | — | — | — |
| `log.*`, `host.*`, `print` | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ | ✓ |

The code decides this: `phase_allows` in `crates/plugin-host/src/fs_api.rs`
(init, update, scrape.run), the phase check at the top of `read` in
`doc_api.rs` (update, scrape.run only), and `in_render` in `ui_api.rs`.
`docs/specs/plugin.md` §11 still says `fs` is unavailable in `init`; the code
is newer.

A call in a phase that does not allow it returns `nil, { code = "NotAvailable" }`
instead of raising. `git.status` outside its phases does not raise either: its
`fs` calls fail, so it answers `{ is_repo = false, dirty = "?" }`.

## Errors

Fallible calls return `nil, err` with `err = { code = "...", message = "..." }`.
Codes: the engine error names (`NotFound`, `PermissionDenied`, `NotDirectory`,
`IsDirectory`, …) plus `OutOfScope` (an id the host did not issue, a link, or a
stale cursor), `TooLarge`, `Timeout`, `Corrupt`, `Unsupported`, `NotAvailable`
and `NotGranted` (a hidden entry without the `hidden_entries` grant).

Wrong argument types (for example `fs.read(42)`) raise a Lua error. Those are
programming errors. Messages never contain native paths.

```lua
local bytes, err = fs.read(entry.id, { max_bytes = 8192 })
if not bytes then
    log.warn("cannot read " .. entry.name .. ": " .. err.code)
    return nil
end
```

## fs: read-only, id-scoped

| Call | Returns | Notes |
|---|---|---|
| `fs.list(dir_id, { limit, cursor, include_hidden })` | `{ entries = {...}, cursor = token or nil }` | `limit` 1-1,000, default 500. Loop until `cursor` is nil. Refuses links |
| `fs.stat(id, { include_hidden })` | one entry table | |
| `fs.read(id, { offset, max_bytes })` | `bytes, eof` | At most 1 MiB per call; asking for more is `TooLarge`. Default `max_bytes` is 1 MiB. Refuses links |
| `fs.count(dir_id, { max })` | `{ count, cut }` | `max` 1-10,000 (default 10,000). Issues no ids |
| `fs.find(dir_id, pattern, { max_depth, limit, include_hidden })` | `{ entries, partial }` | Case-insensitive name match: a substring, or a whole-name glob when the pattern has `*` or `?`. `max_depth` 1-3 (default 1), `limit` 1-200 (default 50), at most 2,000 folders walked. Results sorted by path in natural order; never descends into links. Pattern 1-128 bytes |

- Entries returned by `fs.list`/`fs.find`/`fs.stat` get fresh session ids that
  work with `fs.*` and `doc.read`. They never join `data.entries`.
- `include_hidden = true` requires the granted `hidden_entries` permission.
  Without the option, listing follows the user's Show hidden setting.
- Each `fs.*` call may block for 2 s at most (`Timeout`), and one phase call
  may spend 2 s blocked in `fs.*` in total. Blocked time does not count
  against the phase's 50 ms or 20 ms wall-clock budget.
- In `scrape.run`, `fs.read` may return 4 MiB in total per entry.

## doc: structured document reading

`doc.read(id, { sheets, max_rows, max_text, pages })` returns:

```lua
{
    kind = "spreadsheet" | "pdf" | "docx" | "image" | "text" | "json" | "archive" | "unknown",
    meta = { key = value, ... },      -- reader metadata (title, author, sizes, ...)
    text = "..." or nil,              -- extracted text, cut at max_text
    tables = {                        -- sheets or delimited data
        { name = "Sheet1", columns = 8,
          rows = { { "Vendor", nil, 1250.5, true }, ... },   -- cells: string, integer, number, boolean; empty cells are nil
          header = { ... } or nil, records = { { col = value }, ... } or nil },
    },
    truncated = false,
}
```

- Options: `sheets` (up to 8 names or 1-based indexes), `max_rows` 1-1,000
  (default 200), `max_text` 1-65,536 bytes (default 16 KiB), `pages` 1-20
  (default 3).
- Input at most 20 MiB, output at most 256 KiB (cut with `truncated = true`).
- At most 2 calls per `scrape.run` entry. A folder gives `IsDirectory`.
- `doc.parse_date(text)` returns epoch ms (UTC) or nil for `YYYY-MM-DD`,
  `YYYY-MM-DDTHH:MM[:SS][Z]`, `DD.MM.YYYY` and `MM/DD/YYYY`.

## git: repository status from git's own files

`git.status(folder_id)` reads `.git/HEAD`, refs, packed-refs, `logs/HEAD`, the
index and the ignore files through `fs` and `hash`. No git program runs. The
plugin needs `permissions = ["hidden_entries"]`, granted, because `.git` is
hidden. Source: `crates/plugin-host/src/git_api.lua`.

| Key | Value |
|---|---|
| `is_repo` | `true` when the folder has a `.git` folder or a `gitdir:` file pointing inside it |
| `branch` | Branch name, or `"detached abc1234"` |
| `commit` | 7-character commit, or `"—"` |
| `last_time` | Epoch ms of the last `logs/HEAD` entry, or nil |
| `last_message` | That entry's message (at most 200 bytes), or nil |
| `dirty` | `"no"`, `"yes"` or `"?"` (could not be sure) |
| `changed` | Exact count of changed tracked files |
| `files` | Their paths (`/`-separated, relative to the folder) |
| `changes` | `{ { path, status } }`, status `"modified"`, `"deleted"`, `"conflict"` or `"type"` |
| `untracked` | Untracked file paths, one each; the files inside a new folder are listed individually (like `git status -uall`). Git's ignore files and `.git/info/exclude` are honoured; folders holding no file are not listed |
| `untracked_count` | The number of untracked files found |
| `untracked_partial` | `true` when the walk of new folders stopped at its bound (120 listings), so the count may be low |
| `clean` | `true` only when `dirty == "no"` and nothing is untracked |

Lists hold at most 200 items; the counts stay exact. When the folder is not a
repository only `is_repo` and `dirty` are set. When git's files cannot be read,
`is_repo = true, dirty = "?"` and the rest is absent. Treat every key as
optional (`g.changed or 0`).

It walks the working tree, so call it in `init` or on a user action in
`update`, store the result in state, and render from state.

## hash and zlib

- `hash.sha1(s)`, `hash.sha256(s)`, `hash.md5(s)` return lowercase hex. At most
  4 MiB per call and 16 MiB per phase call (`TooLarge`).
- `zlib.inflate(bytes, { max_out, max_ratio })` (zlib stream) and
  `zlib.inflate_raw(...)` (raw deflate) return `bytes, used`. `max_out` 1-16 MiB
  (default 1 MiB), `max_ratio` 1-1,032 (default 200). Damaged input is
  `Corrupt`; a cap is `TooLarge`.

## fmt: the host's formatters

The same functions the frame uses, so every view reads alike.

| Call | Example |
|---|---|
| `fmt.size(bytes)` | `1.2 MB` |
| `fmt.date(ms)` | `2026-11-04 14:05` (local time) |
| `fmt.relative(ms, now)` | `5 minutes ago`, `in 2 days`; pass `data.now` |
| `fmt.count(n, noun)` | `1 item`, `3 bills`, `2 cities` (English plurals) |
| `fmt.number(value, decimals)` | Grouped digits, `decimals` 0-6 |
| `fmt.money(value, currency)` | Two decimals. `USD` `$1,234.50`, `EUR` `€`, `GBP` `£`, `JPY` `¥`, `INR` `₹1,11,176.00` (Indian grouping); other codes `1,234.50 CHF`; no code, plain number. Currency is three uppercase letters |
| `fmt.percent(fraction)` | `0.125` → `12.5%` |

`number`, `money` and `percent` return nil for non-finite values or
magnitudes of 10^15 and above, so write `fmt.money(x, "INR") or "–"`. There is
no `fmt.day`; the `day` format exists only as a column/card format
([templates](templates.md)).

## action: host actions

Build these only in `render` and attach them to widgets.

| Call | Effect when pressed |
|---|---|
| `action.open(id)` | Folder: navigate into it. File: open it in its default application |
| `action.select(ids)` | Replace the selection with `ids` (a sequence); unknown ids are dropped |
| `action.open_uri(uri)` | Open an `http`, `https` or `steam` link, after a confirmation the first time per plugin and scheme |
| `action.open_with(id, "editor")` | Start the user's editor with the entry's path as its only argument, after a first-time confirmation. `"editor"` is the only role. `id` may be an entry id or `ctx.location.id` / `data.location.id` to open the folder itself |

Any other table with a string `type` is a custom action delivered to `update`.
The `host.` prefix is reserved. Host actions built outside the same `render`
are dropped.

## log and host

- `log.info(msg)`, `log.warn(msg)`, `log.error(msg)` write to the plugin's
  diagnostic buffer (200 rows). `print` goes there too, never to stdout.
- `host.api_version` (`"1"`) and `host.platform` (`"linux"`, `"windows"`, …).

## Budgets

| Phase or limit | Budget | On breach |
|---|---|---|
| Load | 10 M instructions, 250 ms | Plugin fails to load |
| `matches` | 1 M instructions, 10 ms | Scores 0 |
| `init`, `render`, `update` | 50 ms wall clock, minus time blocked in `fs.*` | View instance fails (failure card) |
| `scrape.wants` | 100,000 instructions, 2 ms | Entry not scraped |
| `scrape.run` | 20 ms per entry, minus time blocked in `fs.*`; 4 MiB read | That entry gets no fields |
| Lua memory | 64 MiB per plugin | Current call fails |
| View definition | 5,000 nodes, depth 32, 4 KiB per string | Definition rejected ("The view is too large to draw") |
| Action payload | 4 KiB | Action dropped |
| Scraped entries | 5,000 per folder | The rest stay unscraped |
| `data.entries` | 100,000 | `data` withheld |

Values are in `crates/plugin-host/src/budget.rs` and `limits.rs`. A debug
build compiles the Lua runtime optimised (`[profile.dev.package.mlua*]
opt-level = 3` in `Cargo.toml`), so `make run` measures budgets close to a
release build.

## Sandbox

- Available: the base library without `dofile`, `loadfile`, `load`,
  `collectgarbage`, `rawset`, `rawget` and `warn`; `string` (without
  `string.dump`), `table`, `math`, `utf8`. `pcall`/`xpcall` work.
- Absent: `io`, `os`, `debug`, `coroutine`, `package`. There is no clock: use
  `data.now`.
- `require` loads only `.lua` modules inside the plugin folder.
- No network, no processes, no writes.
