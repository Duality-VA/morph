-- The table view: name, size, kind (labelled Type), and modified.
local details = {
    id = "details",
    title = "Details",
    icon = "views",

    matches = function(ctx) return 1 end,

    init = function(ctx) return {} end,

    render = function(state, data)
        return ui.table {
            columns = {
                { field = "name" },
                { field = "size", align = "end" },
                { field = "kind", label = "Type" },
                { field = "modified" },
            },
        }
    end,
}

return details
