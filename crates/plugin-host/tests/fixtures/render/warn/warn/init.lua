return {
    views = {
        {
            id = "warn",
            title = "Warn",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return { type = "text", value = "x", future = 1 }
            end,
            update = function(state, action, data) return state end,
        },
    },
}
