# `fs`

The read-only file API. Paths and ids come from `ctx` or `data`; a plugin never
builds a native path.

`fs.*` is available in `init`, `update` and `scrape.run`; it is not available
in `matches` or `render`. `init(ctx)` receives `ctx.location.id`, so it can list
the open folder and read its `.git`, README or other root files once per view.
`render` stays pure: return the values from `init` in the view state.

## `fs.list(folder_id, options)`

Pages a folder's entries. Options: `cursor`, `limit` (default 500, maximum
1,000).

Returns `{ entries = { ... }, cursor = nil or a token }`, or `nil` and an error
table.

<!-- limit: fs.list.default_limit -->500
<!-- limit: fs.list.max_limit -->1000

## `fs.find(folder_id, pattern, options)`

Searches below a folder and returns matches. Options: `max_depth` (1 to 3,
default 1), `limit` (1 to 200, default 50).

```lua
local found = fs.find(entry.id, "poster.*", { max_depth = 1, limit = 1 })
-- found = { entries = { ... }, partial = false }
```

The pattern is case-insensitive. `*` matches any run and `?` one character,
and the whole name must match; a pattern without either is a plain word that
matches anywhere. Every other character is literal. Results are sorted by
path in natural order. A link is matched by name but never descended into.
`partial` is `true` when the limit or the read budget stopped the walk early.
The returned ids work with `fs.read` and `doc.read`.

<!-- limit: fs.find.default_limit -->50
<!-- limit: fs.find.max_limit -->200
<!-- limit: fs.find.max_depth -->3
<!-- limit: fs.find.pattern_bytes -->128
<!-- limit: fs.find.max_folders -->2000

`fs.list`, `fs.find` and `fs.stat` also take `include_hidden = true`, which
needs the `hidden_entries` Permission (see `permissions`). Without the grant a
call returns `nil` and `{ code = "NotGranted" }`. A hidden entry is flagged
`hidden = true`.

## `fs.stat(entry_id)`

Returns one entry's fields, or `nil` and an error table. The optional second
argument takes `include_hidden = true`.

## `fs.read(entry_id, options)`

Reads bytes. Options: `offset`, `max_bytes` (default and maximum 1 MiB). Returns
a Lua string, or `nil` and an error table.

<!-- limit: fs.read.max_bytes -->1048576
<!-- limit: fs.call_ms -->2000

Every `fs.*` call counts against the scrape read budget and the per-call time.
A folder id passed to `fs.list` must name a folder; a folder entry itself can be
listed even when it is a folder.

## `fs.count(folder_id, options)`

Counts a folder's entries without issuing ids. `max` is 1 to 10,000 (default
10,000). Returns `{ count = n, cut = bool }`, or `nil` and an error table. A link
is `OutOfScope` and a file is `NotDirectory`. On timeout there is no partial
count.

<!-- limit: fs.count.max -->10000

<!-- limit: scrape.read_bytes -->4194304
