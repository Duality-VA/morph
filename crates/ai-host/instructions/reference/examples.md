# Examples

Each block below is complete, working code tagged with its name.

## Folder item count

`example: folder-item-count`

`init.lua`:

```lua
local folder_items = require("views.folder_items")

return {
  id = "folder-items",
  title = "Folders with item counts",
  icon = "folder",
  matches = function(ctx) return 50 end,
  init = function(ctx) return {} end,
  render = function(state, data) return folder_items.render(data) end,
}
```

`views/folder_items.lua`:

```lua
local M = {}

function M.render(data)
  local rows = {}
  for _, entry in ipairs(data.entries) do
    local count = ""
    if entry.kind == "folder" then
      count = tostring(M.count(entry.id))
    end
    table.insert(rows, { entry.name, entry.kind, count })
  end
  return ui.table {
    columns = {
      { label = "Name", field = "name" },
      { label = "Kind", field = "kind" },
      { label = "Items", field = "fields.items" },
    },
  }
end

function M.count(folder_id)
  local total = 0
  local offset = 0
  while true do
    local page, err = fs.list(folder_id, { offset = offset, limit = 1000 })
    if not page then return 0 end
    total = total + #page.entries
    if not page.cursor or page.cursor == offset then return total end
    offset = page.cursor
  end
end

M.scrape = {
  version = 1,
  fields = { items = "number" },
  wants = function(entry) return entry.kind == "folder" end,
  run = function(entry) return { items = M.count(entry.id) } end,
}

return M
```
