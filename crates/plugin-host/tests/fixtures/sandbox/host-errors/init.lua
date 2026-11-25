local ok1, e1 = pcall(function() return host.nope end)
local ok2, e2 = pcall(function() host.x = 1 end)
local ok3, e3 = pcall(function() log.nope() end)
log.info(tostring(ok1) .. ":" .. tostring(e1))
log.info(tostring(ok2) .. ":" .. tostring(e2))
log.info(tostring(ok3) .. ":" .. tostring(e3))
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