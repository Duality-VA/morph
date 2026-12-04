# Scrapers

A scraper turns file contents into **fields** that templates can show, sort,
group and style, and that `render` can read. It runs on the plugin thread in
the background; the first frame never waits for it.

## Shape

```lua
scrape = {
    version = 1,                                -- non-negative integer; bump to discard cached results
    fields = { title = "text", width = "number", tags = "list" },
    wants = function(entry)                     -- cheap filter, no I/O
        return entry.kind == "file" and entry.ext == "md"
    end,
    run = function(entry)                       -- read and parse; return a table or nil
        local bytes = fs.read(entry.id, { max_bytes = 8192 })
        if not bytes then return nil end
        return { title = string.match(bytes, "^#%s+([^\n]+)") }
    end,
},
```

- `fields` declares 1 to 16 fields. Names match `[a-z][a-z0-9_]*`.
- `wants` receives every entry, folders included; check `entry.kind`. It runs
  under a tight budget (100,000 instructions, 2 ms) and cannot read files. It
  must return a **boolean**: `nil` or any other value counts as "not wanted"
  with a warning. `return entry.ext == "md"` is fine;
  `return entry.fields and ...` is not.
- `run` returns `{ field = value }` or `nil` ("no fields for this entry"). It
  may call `fs.*`, `doc.read` (twice per entry), `git.status`, `hash`, `zlib`
  and `doc.parse_date`.

## Field types

| Type | Lua value | Limit |
|---|---|---|
| `text` | string | 1 KiB |
| `number` | number | finite |
| `bool` | boolean | |
| `time` | integer epoch ms | use `doc.parse_date` or `string.unpack` |
| `list` | sequence of strings | 32 items |
| `file` | a session id at or below the scraped entry | e.g. a cover image found with `fs.find` |

Undeclared fields, wrong types and oversized values are dropped with a
diagnostic; the rest of the entry's fields are kept.

## How it runs

- Entries are sent in batches of 25, in listing order. Render and update jump
  ahead of queued batches, so the view stays responsive.
- `run` has 20 ms of wall-clock time per entry (time blocked in `fs.*` does not
  count) and may read 4 MiB in total per entry. Over budget: that entry gets
  no fields.
- At most 5,000 entries are scraped per folder.
- After 20 consecutive failures, scraping stops for the view instance and the
  status bar says so.
- Leaving the folder cancels scraping.
- Results are cached in memory by `(view, entry, size, modified, version)`. A
  file whose size or modified time changes is rescraped. For a folder the key
  is the folder's own modified time, so a change deeper inside does not
  rescrape it unless `version` changes. There is no disk cache; restarting
  Morph scrapes again.
- The status bar shows scrape progress, and `data.scrape = { done, total }`
  lets the view show it too.

## How render sees fields

Scraped values land in `entry.fields.<name>` in `data.entries` (and
`data.children`), and templates reference them as `"fields.<name>"`. They arrive
progressively, so always guard:

```lua
for _, e in ipairs(data.entries) do
    local f = e.fields or {}
    if f.total then total = total + f.total end
end
```

Use templates for per-entry display (they handle thousands of entries without
Lua cost) and compute only aggregates or groups in `render`.

## Sharing one scraper between views

Two views of one plugin can point at the same `scrape` table (the Bills
example does). The cache is keyed per view, so each view scrapes once.

## Patterns

- **Binary headers:** `string.unpack(">I4I4", bytes, 17)` reads a PNG's width
  and height from the first 24 bytes. Ask `fs.read` only for what you need.
- **Spreadsheets, PDFs, DOCX:** `doc.read(entry.id, { max_rows = 80 })` and walk
  `tables[1].rows` or `text`.
- **Zipped formats you parse yourself:** `fs.read` the bytes, find the member,
  `zlib.inflate_raw` it with a `max_out`.
- **Per-entry icons:** a `text` field holding a host icon name or
  `assets/<name>.svg`, chosen from `entry.name`/`entry.ext` without any I/O,
  then `icon = "fields.icon"` on the table or tree (see the Project example).
- **Folder summaries:** `wants` returns true for `kind == "dir"`, and `run` uses
  `fs.count` or `fs.find` on `entry.id`.
- **Cover or icon candidates:** do not hard-code one filename. In a folder
  scraper, loop over a short list of patterns — `poster.*`, `cover.*`,
  `icon.*`, `*.ico` — with `fs.find(entry.id, pattern,
  { max_depth = 1, limit = 1 })`, take the first hit and return its id as a
  `file` field. Fall back to the largest shallow image. Return `nil` when
  nothing matches. The host has no PE/exe icon reader, so do not parse
  executable bytes; only real image files can become covers.
