# Plugin API summary

`init.lua` returns `{ views = { ... } }`. Each entry is one view:
`{ id, title, icon?, matches(ctx), init(ctx), render(state, data), scrape? }`.
`icon` is a host icon name or `assets/<name>.svg` from the plugin.

`render(state, data)` returns one layout: `ui.column`, `ui.row`, `ui.container`
or `ui.scrollable`. A layout holds primitives and at most one template,
`ui.table`, `ui.tree`, `ui.grid` or `ui.cards`. That is how a view splits its
area or draws a poster wall; with no template it uses only primitives.

`data.entries` have `id`, `name`, `path`, `kind`, `ext`, `size`,
`modified`, `created`, `accessed`, `readonly`, `hidden`, `link_target`, `mode`,
`mode_octal`, `owner`, `group`, `system`, `archive`. `kind` is `file`,
`dir` or `link`.

## Functions

- `fs.list(folder_id, { offset, limit, sort, descending })` — any phase after Load; returns `{ entries, cursor }`; limit 500 default, 1,000 maximum.
- `fs.stat(entry_id)` — any phase after Load; one entry.
- `fs.read(entry_id, { offset, max_bytes })` — any phase after Load; a Lua string, at most 1 MiB per call.
- `fs.count(folder_id, { max })` — `update` or `scrape.run`; `{ count, cut }`, max 1 to 10,000.
- `ui.column/row/container/scrollable/spacer/divider/text/icon/badge/progress/button/input/toggle/select/table/tree/grid/cards` — `render` only; build one node.
- `action.open(kind, id)` and `action.select(ids)` — `render` only; run from a user press.
- `fmt.size(bytes)`, `fmt.date(ms)`, `fmt.relative(ms, now)`, `fmt.count(n, noun)`, `fmt.number(value, decimals)`, `fmt.money(value, currency)`, `fmt.percent(value)` — `render`, `matches` or `init`.
- `doc.read(entry_id, { sheets, max_rows, max_text, pages })` — `update` or
  `scrape.run`; a table with `kind`, `meta`, `text`, `tables` and `truncated`;
  at most 2 per entry.
- `doc.parse_date(text)` — any phase after Load; epoch milliseconds or nil.
- `hash.sha1(bytes)`, `hash.sha256(bytes)`, `hash.md5(bytes)` — lowercase hex; 4 MiB per call, 16 MiB per phase call.
- `zlib.inflate(bytes, { max_out, max_ratio })` and `zlib.inflate_raw(...)` — the decompressed bytes and the input bytes used.
- `log.info(value)`, `log.warn(value)`, `log.error(value)` — any phase.
- `host.api_version`, `host.platform` — values, not calls.

## Field types

`text` (at most 1 KiB), `number`, `bool`, `time` (epoch ms), `list` (at most 32
texts). At most 16 fields per view.

## Limits

`matches` 10 ms; `init`/`render` 50 ms; `scrape.run` 20 ms per entry; `fs.read`
1 MiB per call; `fs.*` 2 s; `fs.list` limit 1 to 1,000; `fs.count` max 10,000;
Lua memory 64 MiB; view 5,000 nodes, depth 32, 4 KiB text; action payload 4 KiB.

Columns take `field` or computed `key`/`from`, `label`, `width`, `align`,
`format`, `decimals`, `currency`, `rules` (at most 8, `one_of` at most 16
values), `visible` and `folders = "count" | "size"` on a `size` column.
`folders = "size"` shows the folder's recursive size, `"count"` its item count.
Templates take `group_by` (at most 200 groups), `summary` (at most 6 items) and
layout props. Cards take at most 6 fields.

<!-- limit: fs.count.max -->10000
<!-- limit: view.rules_per_column -->8
<!-- limit: view.one_of_values -->16
<!-- limit: view.card_fields -->6
<!-- limit: view.summary_items -->6
<!-- limit: view.groups_max -->200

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
