# Plugin API summary

`init.lua` returns `{ id, title, icon, matches, scrape?, init?, render }`.
`render(state, data)` returns one template: `ui.table`, `ui.tree` or `ui.grid`.

`data.entries` have `id`, `name`, `path`, `kind`, `ext`, `size`,
`modified`, `created`, `read_only`, `hidden`, `is_link`. `kind` is `file`,
`dir` or `link`.

## Functions

- `fs.list(folder_id, { offset, limit, sort, descending })` — any phase after Load; returns `{ entries, cursor }`; limit 500 default, 1,000 maximum.
- `fs.stat(entry_id)` — any phase after Load; one entry.
- `fs.read(entry_id, { offset, max_bytes })` — any phase after Load; a Lua string, at most 1 MiB per call.
- `ui.column/row/container/scrollable/spacer/divider/text/icon/badge/progress/button/input/toggle/select/table/tree/grid` — `render` only; build one node.
- `action.open(kind, id)` and `action.select(ids)` — `render` only; run from a user press.
- `fmt.size(bytes)`, `fmt.date(ms)`, `fmt.relative(ms, now)`, `fmt.count(n, noun)` — `render`, `matches` or `init`.
- `log.info(value)`, `log.warn(value)`, `log.error(value)` — any phase.
- `host.api_version`, `host.platform` — values, not calls.

## Field types

`text` (at most 1 KiB), `number`, `bool`, `time` (epoch ms), `list` (at most 32
texts). At most 16 fields per view.

## Limits

`matches` 10 ms; `init`/`render` 50 ms; `scrape.run` 20 ms per entry; `fs.read`
1 MiB per call; `fs.*` 2 s; `fs.list` limit 1 to 1,000; Lua memory 64 MiB;
view 5,000 nodes, depth 32, 4 KiB text; action payload 4 KiB.

<!-- limit: fs.list.default_limit -->500
<!-- limit: fs.list.max_limit -->1000
<!-- limit: fs.read.max_bytes -->1048576
<!-- limit: fs.call_ms -->2000
<!-- limit: scrape.read_bytes -->4194304
<!-- limit: field.text_bytes -->1024
<!-- limit: field.list_items -->32
<!-- limit: view.max_fields -->16
<!-- limit: definition.max_nodes -->5000
<!-- limit: definition.max_depth -->32
<!-- limit: definition.text_bytes -->4096
