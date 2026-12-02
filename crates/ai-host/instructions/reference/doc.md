# `doc`

`doc.read(entry_id, opts)` returns one file's generic content. `doc.parse_date`
turns a date text into epoch milliseconds.

`doc.read` runs in `update` and `scrape.run`; every other phase returns
`nil, { code = "NotAvailable" }`. The id must be one the host issued for a file
in the open folder. A folder returns `IsDirectory`; an unknown id or a link
returns `OutOfScope`.

```lua
local result, err = doc.read(entry.id, { sheets = { 1 }, max_rows = 60 })
-- result.kind is "spreadsheet", "pdf", "docx", "image", "text", "json",
-- "archive" or "unknown".
-- result.meta is a table. result.text is a string or nil.
-- result.tables is an array of tables with name, columns, rows, header, records.
-- result.truncated says whether a bound cut the content.
```

Each table's `rows` is an array of row arrays. A cell is a string, number,
boolean or nil. `columns` is the width of the widest row; walk a row with
`for c = 1, sheet.columns do` because Lua's `#` and `ipairs` stop at the first
nil. When every cell of the first row is non-empty text, `header` holds those
texts and `records` holds one table per later row keyed by them.

Options:

- `sheets`: up to 8 sheet names or 1-based indexes. The default is the first sheet.
  An unknown name is skipped.
- `max_rows`: 1 to 1,000, default 200, per sheet.
- `max_text`: 1 to 65,536 bytes, default 16,384.
- `pages`: 1 to 20, default 3, for PDFs.

An option outside its range raises a Lua argument error.

A file larger than 20 MiB returns `TooLarge` before any parsing. At most 2
`doc.read` calls are allowed in one `scrape.run` call; the third returns
`TooLarge`. The read and the parse share the 2 s `fs.*` budget, and the result
counts against the 4 MiB read budget of `scrape.run`.

<!-- limit: doc.max_rows -->1000
<!-- limit: doc.max_text -->65536
<!-- limit: doc.max_pages -->20
<!-- limit: doc.max_bytes -->20971520
<!-- limit: doc.calls_per_entry -->2

Errors return `nil, { code, message }`. `code` is `TooLarge`, `Timeout`,
`Unsupported` (an encrypted document or a PDF filter that cannot be bounded),
`Corrupt` (a recognised file that does not parse), `Internal`, `NotAvailable`,
`OutOfScope`, `IsDirectory`, or an engine code such as `NotFound` or
`PermissionDenied`.

The kind is detected from the content first, so a misnamed file is read by its
real format. A file no reader recognises is not an error: `kind = "unknown"`
with `meta.size` and `meta.ext`.

`doc.parse_date(text)` is available in every phase except Load. It returns epoch
milliseconds or nil. It reads `YYYY-MM-DD`, `YYYY-MM-DDTHH:MM[:SS]` with an
optional `Z`, `DD.MM.YYYY` and `MM/DD/YYYY` as UTC. Impossible dates and any
other time zone return nil.

```lua
local due = doc.parse_date("2026-12-15")   -- 1797292800000
```

`peek_file` returns the same information as a bounded text form, at most 4 KiB.
Before writing a scraper for a kind of file, call `peek_file` on at least one
such file. When it returns `kind: unknown`, an error, or no text and no tables,
say which files could not be read and build the view from metadata only.
