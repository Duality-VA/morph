-- A view whose render always raises, so the view-failed card shows while the
-- Frame keeps responding (Requirement 26.12).
return {
    views = {
        {
            id = "raising",
            title = "Raising",
            icon = "file",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data) error("render exploded") end,
        },
    },
}
