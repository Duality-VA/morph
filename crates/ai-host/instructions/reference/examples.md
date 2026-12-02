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
