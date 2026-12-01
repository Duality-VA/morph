-- The tree view: the same columns, indented by folder depth.
local tree = {
    id = "tree",
    title = "Tree",
    icon = "folder",

    matches = function(ctx) return 1 end,

    init = function(ctx) return {} end,

    render = function(state, data)
        return ui.tree {
            columns = {
                { field = "name" },
                { field = "size", align = "end" },
                { field = "kind", label = "Type" },
                { field = "modified" },
            },
        }
    end,
}

return tree
