return {
    views = {
        {
            title = "No id",
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
        {
            id = "no-title",
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
        {
            id = "no-matches",
            title = "No matches",
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
        {
            id = "no-init",
            title = "No init",
            matches = function(ctx) return 0 end,
            render = function(state, data) return nil end,
        },
        {
            id = "no-render",
            title = "No render",
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
        },
    },
}
