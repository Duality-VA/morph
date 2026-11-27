return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "x" }) end,
            update = function(state, action, data) while true do end end,
        },
    },
}
