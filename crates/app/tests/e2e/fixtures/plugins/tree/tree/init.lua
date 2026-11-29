-- A tree, so the template offers chevrons for folders (Requirement 13).
return {
    views = {
        {
            id = "tree",
            title = "Tree",
            icon = "folder",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.tree({
                    columns = {
                        { field = "name", label = "Name" },
                    },
                })
            end,
        },
    },
}
