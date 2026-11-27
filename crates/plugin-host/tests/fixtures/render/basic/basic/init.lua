return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 100 end,
            init = function(ctx) return { count = 0 } end,
            render = function(state, data)
                return ui.column({
                    align = "start",
                    [1] = ui.text({ value = "Hello" }),
                    [2] = ui.button({
                        label = "Go",
                        on_press = { type = "notes.open", id = "x" },
                    }),
                })
            end,
            update = function(state, action, data)
                state.count = state.count + 1
                state.last = action.type
                return state
            end,
        },
    },
}
