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

- Field types: `text`, `number`, `bool`, `time` (epoch ms) and `list`.
- `wants` is a cheap filter and performs no IO.
- `run` may call `fs.read`; it returns a table of declared fields, or `nil` for
  "no fields for this entry".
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
can page its children with `fs.list`.
