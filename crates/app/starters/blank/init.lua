return {
    views = {
        {
            id = "blank",
            title = "Blank",
            icon = "plugin",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.column {
                    children = {
                        ui.text {
                            value = "This is your new view. Ask the assistant to change it.",
                        },
                    },
                }
            end,
        },
    },
}
