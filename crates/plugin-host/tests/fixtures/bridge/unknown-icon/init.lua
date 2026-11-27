return {
    views = {
        {
            id = "bad-icon",
            title = "Bad icon",
            icon = "not-an-icon",
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
}
