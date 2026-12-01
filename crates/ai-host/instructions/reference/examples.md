# Examples

Each block below is complete, working code tagged with its name.

## Folder item count

`example: folder-item-count`

```lua
local function count(folder_id)
    local total = 0
    local offset = 0
    while true do
        local page = fs.list(folder_id, { offset = offset, limit = 1000 })
        if not page then return 0 end
        total = total + #page.entries
        if page.cursor == nil or page.cursor == offset then return total end
        offset = page.cursor
    end
end

return {
    views = {
        {
            id = "folder-items",
            title = "Folders with item counts",
            icon = "folder",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                local rows = {}
                for _, entry in ipairs(data.entries) do
                    local items = ""
                    if entry.kind == "folder" then
                        items = tostring(count(entry.id))
                    end
                    table.insert(rows, { entry.name, entry.kind, items })
                end
                return ui.table {
                    columns = {
                        { label = "Name", field = "name" },
                        { label = "Kind", field = "kind" },
                        { label = "Items", field = "fields.items" },
                    },
                }
            end,
        },
    },
}
```
