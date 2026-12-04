# Scrape

```lua
return {
  views = {
    {
      id = "bills",
      title = "Bills",
      matches = function(ctx) return 50 end,
      init = function(ctx) return {} end,
      render = function(state, data)
        return ui.table { columns = { { label = "Vendor", field = "fields.vendor" } } }
      end,
      scrape = {
        version = 1,
        fields = { vendor = "text", amount = "number" },
        wants = function(entry) return entry.ext == "xlsx" end,
        run = function(entry)
          local bytes, err = fs.read(entry.id, { max_bytes = 65536 })
          if not bytes then return nil end
          return { vendor = "Acme", amount = 120.5 }
        end,
      },
    },
  },
}
```

- Field types: `text`, `number`, `bool`, `time` (epoch ms), `list` and `file`.
  A `file` value is a Session_Id of the scraped entry itself or of an entry
  below it; anything else is dropped.
- `wants` receives every entry, folders included: check `entry.kind`. It is a
  cheap filter and performs no IO.
- `run` may call `fs.read`, `fs.list`, `fs.find` and `doc.read`; it returns a
  table of declared fields, or `nil` for "no fields for this entry".
- A value of the wrong type, an undeclared field and an oversize value are
  dropped with a diagnostic.
- Scraping runs in batches after the first frame; the view never waits for it.

<!-- limit: field.text_bytes -->1024
<!-- limit: field.list_items -->32
<!-- limit: view.max_fields -->16
<!-- limit: scrape.entry_ms -->20
<!-- limit: scrape.max_entries -->5000
<!-- limit: scrape.max_entries -->5000

A folder entry can be scraped too: `wants` receives it like any entry, and `run`
can page its children with `fs.list` or search them with `fs.find`.

## The folder scraper

A Folder_Scraper accepts folders and derives one row from the files inside:

```lua
scrape = {
    version = 1,
    fields = { title = "text", poster = "file" },
    wants = function(entry) return entry.kind == "dir" end,
    run = function(entry)
        local out = {}
        local found = fs.find(entry.id, "poster.*", { max_depth = 1, limit = 1 })
        if found ~= nil and found.entries[1] ~= nil then
            out.poster = found.entries[1].id
        end
        local info = fs.find(entry.id, "info.json", { max_depth = 1, limit = 1 })
        if info ~= nil and info.entries[1] ~= nil then
            local doc = doc.read(info.entries[1].id, { max_text = 4096 })
            if doc ~= nil and doc.kind == "json" and doc.meta.fields ~= nil then
                out.title = doc.meta.fields.title
            end
        end
        return out
    end,
}
```

A folder's cache key is its modified time and size. Adding, removing or
renaming a direct child changes that time; editing a file in place does not.
A scraper whose output depends on deeper levels, or on file contents in place,
must raise `scrape.version` (or the user's Refresh re-lists the folder).

To find a cover or icon without assuming one filename, loop over a few shallow
candidates: `poster.*`, `cover.*`, `icon.*`, `*.ico`. Use
`fs.find(entry.id, pattern, { max_depth = 1, limit = 1 })`, take the first hit
and return its id as a `file` field for `ui.cards { image = "fields.<name>" }`.
Fall back to the largest shallow image and return `nil` when nothing matches.
Keep the loop bounded. The host has no PE/exe icon reader: do not parse
executable bytes looking for an embedded icon; only real image files can be
used as covers.
