# `fs`

The read-only file API. Paths and ids come from `ctx` or `data`; a plugin never
builds a native path.

## `fs.list(folder_id, options)`

Pages a folder's entries. Options: `offset`, `limit` (default 500, maximum
1,000), `sort` (`name`, `size`, `modified`), `descending`.

Returns `{ entries = { ... }, cursor = next_offset }`, or `nil` and an error
table.

<!-- limit: fs.list.default_limit -->500
<!-- limit: fs.list.max_limit -->1000

## `fs.stat(entry_id)`

Returns one entry's fields, or `nil` and an error table.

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
