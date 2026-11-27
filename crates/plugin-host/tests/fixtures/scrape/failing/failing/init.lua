return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "x" }) end,
            scrape = {
                version = 1,
                fields = { title = "text" },
                wants = function(entry) return true end,
                run = function(entry) error("always fails") end,
            },
        },
    },
}
