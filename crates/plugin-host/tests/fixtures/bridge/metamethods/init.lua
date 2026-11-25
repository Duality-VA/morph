local calls = 0

local view = {
    id = "guarded",
    title = "Guarded",
    matches = function(ctx) return 0 end,
    init = function(ctx) return {} end,
    render = function(state, data) return nil end,
}

setmetatable(view, {
    __index = function(_, key)
        calls = calls + 1
        return nil
    end,
    __pairs = function()
        calls = calls + 1
        return function() return nil end
    end,
})

return {
    views = { view },
    get_metamethod_calls = function() return calls end,
}
