return {
    views = {
        {
            id = "cards",
            title = "Cards",
            icon = "grid",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.cards {
                    title = "name",
                    fields = {
                        { field = "size", label = "Size" },
                        { field = "modified", label = "Modified" },
                    },
                }
            end,
        },
    },
}
