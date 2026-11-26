return {
    views = {
        {
            id = "kept",
            title = "Kept",
            bogus = true,
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
}
