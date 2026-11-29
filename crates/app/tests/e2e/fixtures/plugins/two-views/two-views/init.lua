-- Two views that score differently, so the first choice is deterministic, plus
-- a broken one used to reach the failure card and the deliver_action error
-- path (Requirements 10.5, 11.2, 12.4, 12.11).
local function body()
    return ui.column({
        gap = "sm",
        [1] = ui.button({
            label = "Act",
            on_press = { type = "host.bogus" },
        }),
        [2] = ui.table({
            columns = {
                { field = "name", label = "Name" },
                { field = "size", width = 1, align = "end" },
            },
        }),
    })
end

return {
    views = {
        {
            id = "alpha",
            title = "Alpha",
            icon = "folder",
            matches = function(ctx) return 30 end,
            init = function(ctx) return {} end,
            render = function(state, data) return body() end,
            update = function(state, action, data) error("update exploded") end,
        },
        {
            id = "beta",
            title = "Beta",
            icon = "file",
            matches = function(ctx) return 10 end,
            init = function(ctx) return {} end,
            render = function(state, data) return body() end,
        },
        {
            id = "broken",
            title = "Broken",
            icon = "file",
            matches = function(ctx) return 5 end,
            init = function(ctx) return {} end,
            render = function(state, data) error("render exploded") end,
        },
        {
            -- Renders once, then raises on the next Definition, so an
            -- instance can fail after a successful render (Requirement 12.11).
            id = "fragile",
            title = "Fragile",
            icon = "file",
            matches = function(ctx) return 7 end,
            init = function(ctx) return {} end,
            render = (function()
                local calls = 0
                return function(state, data)
                    calls = calls + 1
                    if calls > 1 then
                        error("render exploded")
                    end
                    return body()
                end
            end)(),
            update = function(state, action, data) return state end,
        },
    },
}
