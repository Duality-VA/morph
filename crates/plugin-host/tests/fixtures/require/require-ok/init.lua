local first = require("views.cards")
local second = require("views.cards")
log.info("ok=" .. tostring(first == second) .. " loads=" .. tostring(_G.__cards_loads))
return {
    views = {
        {
            id = "default",
            title = "Default",
            matches = function(ctx) return 0 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
}