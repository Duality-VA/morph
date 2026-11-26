return {
    views = {
        {
            id = "loop",
            title = "Loop",
            matches = function(ctx)
                while true do end
            end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
}
