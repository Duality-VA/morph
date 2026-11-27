-- run busy-loops past its 20 ms budget; wants answers fast.
return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 90 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "x" }) end,
            scrape = {
                version = 1,
                fields = { title = "text" },
                wants = function(entry) return true end,
                run = function(entry)
                    local total = 0
                    for index = 1, 400000000 do
                        total = total + index
                    end
                    return { title = tostring(total) }
                end,
            },
        },
    },
}
