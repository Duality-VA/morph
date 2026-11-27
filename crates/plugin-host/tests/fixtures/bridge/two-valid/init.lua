return {
    views = {
        {
            id = "beta",
            title = "Beta",
            icon = "folder",
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
        {
            id = "alpha",
            title = "Alpha",
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
}
