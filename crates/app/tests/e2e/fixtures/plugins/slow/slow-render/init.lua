-- Requires a module only while rendering, so the worker is blocked by a hung
-- module read after `Runtime::start` returned (Requirement 3.7). Loading this
-- file itself does no read of `slow.lua`.
return {
    views = {
        {
            id = "slow",
            title = "Slow",
            icon = "folder",
            matches = function(ctx) return 10 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                local _ = require("slow")
                return ui.table({
                    columns = {
                        { field = "name", label = "Name" },
                    },
                })
            end,
        },
    },
}
