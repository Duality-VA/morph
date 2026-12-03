-- The table view: name, size, kind (labelled Type), and modified.
local details = {
    id = "details",
    title = "Details",
    icon = "rows",

    matches = function(ctx) return 1 end,

    init = function(ctx) return {} end,

    render = function(state, data)
        return ui.table {
            columns = {
                { field = "name", align = "start" },
                { field = "size", align = "center", folders = "size" },
                { field = "kind", label = "Type", align = "center" },
                { field = "modified", align = "center" },
            },
        }
    end,
}

return details
