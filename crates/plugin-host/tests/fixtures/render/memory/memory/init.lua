return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                local s = string.rep("x", 70 * 1024 * 1024)
                return ui.text({ value = s })
            end,
        },
    },
}
