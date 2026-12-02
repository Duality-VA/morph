# Examples

Each block below is complete, working code tagged with its name.

## Folder item count

`example: folder-item-count`

```lua
return {
    views = {
        {
            id = "folder-items",
            title = "Folders with item counts",
            icon = "folder",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table {
                    columns = {
                        { label = "Name", field = "name" },
                        { label = "Size", field = "size", folders = "count" },
                        { label = "Items", field = "child_count" },
                    },
                    summary = {
                        { label = "Folders", aggregate = "count" },
                    },
                }
            end,
        },
    },
}
```

## Computed status and cards

`example: computed-status-cards`

```lua
return {
    views = {
        {
            id = "status",
            title = "Overdue notes",
            icon = "table",
            matches = function(ctx) return 40 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table {
                    columns = {
                        { label = "Name", field = "name" },
                        { label = "Due", field = "fields.due", format = "date" },
                        { key = "status", label = "Status", from = "fields.due",
                          rules = {
                              { before_now = true, text = "Overdue", tone = "danger" },
                          },
                          default = { text = "Open", tone = "muted" } },
                    },
                    sort = { by = "computed.status", dir = "asc" },
                }
            end,
        },
        {
            id = "cards",
            title = "Notes as cards",
            icon = "grid",
            matches = function(ctx) return 30 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.cards {
                    title = "name",
                    fields = {
                        { field = "fields.tag", label = "Tag" },
                        { field = "modified", label = "Modified", format = "date" },
                    },
                }
            end,
        },
    },
}
```

## A scraped spreadsheet column

`example: scraped-spreadsheet`

```lua
return {
    views = {
        {
            id = "bills",
            title = "Bills",
            icon = "table",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table {
                    columns = {
                        { label = "Vendor", field = "fields.vendor" },
                        { label = "Amount", field = "fields.amount", format = "money" },
                        { label = "Due", field = "fields.due", format = "date" },
                    },
                    summary = {
                        { label = "Total", aggregate = "sum", field = "fields.amount",
                          format = "money" },
                    },
                }
            end,
            scrape = {
                version = 1,
                fields = { vendor = "text", amount = "number", due = "time" },
                wants = function(entry)
                    local ext = string.lower(entry.ext or "")
                    return ext == "xlsx" or ext == "xls" or ext == "ods"
                end,
                run = function(entry)
                    local result = doc.read(entry.id, { sheets = { 1 }, max_rows = 60 })
                    if result == nil or result.kind ~= "spreadsheet" then
                        return nil
                    end
                    local sheet = result.tables[1]
                    if sheet == nil then return nil end
                    local values = {}
                    for _, row in ipairs(sheet.rows) do
                        for c = 1, sheet.columns - 1 do
                            local cell = row[c]
                            if type(cell) == "string" then
                                local label = string.lower(cell)
                                if label == "vendor" or label == "supplier" then
                                    values.vendor = row[c + 1]
                                elseif label == "amount due" or label == "total due" then
                                    values.amount = tonumber(row[c + 1]) or values.amount
                                elseif label == "due date" then
                                    values.due = doc.parse_date(row[c + 1])
                                end
                            end
                        end
                    end
                    return values
                end,
            },
        },
    },
}
```

## A games view with a Launch button

`example: games-launch`

```lua
local function selected_entry(data)
    for _, entry in ipairs(data.entries) do
        if data.selection[entry.id] then return entry end
    end
    return nil
end

local function detail(entry)
    local fields = entry.fields or {}
    local items = {}
    if type(fields.poster) == "string" then
        items[#items + 1] = ui.image { entry = fields.poster, size = "sm" }
    end
    items[#items + 1] = ui.text { value = fields.title or entry.name, size = "lg", weight = "bold" }
    if type(fields.uri) == "string" then
        items[#items + 1] = ui.button {
            label = "Launch",
            on_press = action.open_uri(fields.uri),
        }
    end
    return ui.row { gap = "md", align_y = "center", table.unpack(items) }
end

return {
    views = {
        {
            id = "games",
            title = "Games",
            icon = "image",
            matches = function(ctx) return 40 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                local cards = ui.cards {
                    title = "fields.title",
                    subtitle = "fields.creator",
                    image = "fields.poster",
                    fields = { { field = "fields.year", label = "Year" } },
                }
                local entry = selected_entry(data)
                if entry == nil then return cards end
                return ui.column {
                    gap = "md",
                    cards,
                    ui.container { padding = "md", detail(entry) },
                }
            end,
        },
    },
}
```

## A table with a row button

`example: projects-row-button`

```lua
return {
    views = {
        {
            id = "projects",
            title = "Projects",
            icon = "folder",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table {
                    columns = {
                        { field = "name", label = "Name", width = 3 },
                        { field = "fields.branch", label = "Branch", width = 2 },
                        { field = "fields.commit", label = "Commit" },
                        { label = "", button = {
                            label = "Open in editor",
                            open_with = "editor",
                        } },
                    },
                    folders_first = true,
                }
            end,
        },
    },
}
```

## The Projects_Example

The `projects` Starter is the largest Folder_Scraper: `wants` accepts folders,
`run` reads `HEAD`, `refs`, `packed-refs`, `logs/HEAD` and the index through
`fs` and confirms suspicious entries with `hash.sha1`, and the view shows
Branch, Commit, Last commit and Dirty. Its `Dirty` column says `yes`, `no` or
`?`, and says `no` only when every tracked entry matched. It declares
`hidden_entries` because `.git` is hidden. The package is
`crates/app/starters/projects/`.

## A folder scraper with posters

`example: games-folder-scraper`

```lua
return {
    views = {
        {
            id = "games",
            title = "Games",
            icon = "grid",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.cards {
                    title = "name",
                    subtitle = "fields.creator",
                    image = "fields.poster",
                    fields = {
                        { field = "fields.year", label = "Year", format = "count" },
                    },
                }
            end,
            scrape = {
                version = 1,
                fields = { creator = "text", year = "text", poster = "file" },
                wants = function(entry) return entry.kind == "dir" end,
                run = function(entry)
                    local out = {}
                    local poster = fs.find(entry.id, "poster.*", { max_depth = 1, limit = 1 })
                    if poster ~= nil and poster.entries[1] ~= nil then
                        out.poster = poster.entries[1].id
                    end
                    local info = fs.find(entry.id, "info.json", { max_depth = 1, limit = 1 })
                    if info ~= nil and info.entries[1] ~= nil then
                        local descriptor = doc.read(info.entries[1].id, { max_text = 4096 })
                        if descriptor ~= nil and descriptor.kind == "json"
                            and descriptor.meta.fields ~= nil then
                            local fields = descriptor.meta.fields
                            out.creator = fields.creator
                            out.year = fields.year
                        end
                    end
                    return out
                end,
            },
        },
    },
}
```
