return {
    views = {
        {
            id = "other",
            title = "Other",
            matches = function(ctx) return 1 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "second" }) end,
        },
    },
}
