return {
    views = {
        {
            id = "tree",
            title = "Tree",
            icon = "tree",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.tree {
                    columns = {
                        { label = "Name", field = "name" },
                        { label = "Size", field = "size" },
                        { label = "Kind", field = "kind" },
                        { label = "Modified", field = "modified" },
                    },
                }
            end,
        },
    },
}
