return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 90 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "beta" }) end,
            scrape = {
                version = 1,
                fields = { title = "text" },
                wants = function(entry) return true end,
                run = function(entry) return { title = "beta:" .. entry.name } end,
            },
        },
    },
}
