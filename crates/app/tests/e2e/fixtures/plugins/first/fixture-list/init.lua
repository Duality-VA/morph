return {
    views = {
        {
            id = "list",
            title = "List",
            icon = "folder",
            matches = function(ctx) return 10 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
}
