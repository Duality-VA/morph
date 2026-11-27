local function many(id, count)
    local out = {}
    for index = 1, count do
        local value, err = fs.stat(id)
        out[index] = err and err.code or "ok"
    end
    return out
end

return {
    views = {
        {
            id = "probe",
            title = "Probe",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data) return nil end,
        },
    },
    three_stats = function(id) return many(id, 3) end,
    stats = function(id, count) return many(id, count) end,
}
