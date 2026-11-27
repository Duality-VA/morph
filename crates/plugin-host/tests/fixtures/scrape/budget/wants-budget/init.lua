-- wants busy-loops past its 100,000-instruction budget; run never runs.
return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "x" }) end,
            scrape = {
                version = 1,
                fields = { title = "text" },
                wants = function(entry)
                    local total = 0
                    for index = 1, 400000000 do
                        total = total + index
                    end
                    return total > 0
                end,
                run = function(entry) return { title = entry.name } end,
            },
        },
    },
}
