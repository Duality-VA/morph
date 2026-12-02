local function wrap(value, err)
    if value == nil and err ~= nil then
        return { code = err.code, message = err.message }
    end
    return { value = value }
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
    list = function(id, opts)
        return wrap(fs.list(id, opts))
    end,
    stat = function(id)
        return wrap(fs.stat(id))
    end,
    read = function(id, opts)
        local bytes, eof = fs.read(id, opts)
        if bytes == nil then
            return wrap(nil, eof)
        end
        return { bytes = bytes, eof = eof }
    end,
    count = function(id, opts)
        return wrap(fs.count(id, opts))
    end,
    missing = function()
        return fs.not_a_function
    end,
}
