return {
    views = {
        {
            id = "cards",
            title = "Cards",
            icon = "grid",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.grid { title = "name" }
            end,
        },
    },
}
