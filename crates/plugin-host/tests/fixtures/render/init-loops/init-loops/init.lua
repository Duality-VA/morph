-- init busy-loops past its 50 ms wall-clock budget.
return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 100 end,
            init = function(ctx)
                local total = 0
                for index = 1, 400000000 do
                    total = total + index
                end
                return { total = total }
            end,
            render = function(state, data)
                return ui.text({ value = "x" })
            end,
        },
    },
}
