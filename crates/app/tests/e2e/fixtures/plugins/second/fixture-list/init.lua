return {
    views = {
        {
            id = "list",
            title = "Second list",
            icon = "folder",
            matches = function(ctx) return 20 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
}
