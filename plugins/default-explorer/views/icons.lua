-- The icon grid: one tile per entry, titled by name.
local icons = {
    id = "icons",
    title = "Icons",
    icon = "image",

    matches = function(ctx) return 1 end,

    init = function(ctx) return {} end,

    render = function(state, data)
        return ui.grid {
            title = "name",
        }
    end,
}

return icons
