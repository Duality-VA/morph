local function probe(f)
    local ok, a, b = pcall(f)
    if not ok then
        return { raised = tostring(a) }
    end
    return {
        first_type = type(a),
        second_type = type(b),
        code = type(b) == "table" and b.code or nil,
        message = type(b) == "table" and b.message or nil,
        value = type(a) == "string" and a or nil,
    }
end

local function probe_table(f)
    local ok, a, b = pcall(f)
    if not ok then
        return { raised = tostring(a) }
    end
    return {
        first_type = type(a),
        second_type = type(b),
        code = type(b) == "table" and b.code or nil,
        message = type(b) == "table" and b.message or nil,
        is_table = type(a) == "table",
    }
end

return {
    views = {
        {
            id = "probe",
            title = "Probe",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "x" }) end,
        },
    },
    ui_button = function() return probe_table(function() return ui.button({ label = "x" }) end) end,
    ui_wrong = function() return probe_table(function() return ui.button("not a table") end) end,
    ui_divider = function() return probe_table(function() return ui.divider() end) end,
    ui_image = function() return probe_table(function() return ui.image end) end,
    ui_unknown = function() return probe_table(function() return ui.waveform end) end,
    action_open = function() return probe_table(function() return action.open("e1") end) end,
    action_select = function() return probe_table(function() return action.select({ "e1", "e2" }) end) end,
    fmt_size = function(bytes) return probe(function() return fmt.size(bytes) end) end,
    fmt_date = function(ms) return probe(function() return fmt.date(ms) end) end,
    fmt_relative = function(ms, now) return probe(function() return fmt.relative(ms, now) end) end,
    fmt_count = function(n, noun) return probe(function() return fmt.count(n, noun) end) end,
    fmt_number = function(value, decimals) return probe(function() return fmt.number(value, decimals) end) end,
    fmt_money = function(value, currency) return probe(function() return fmt.money(value, currency) end) end,
    fmt_percent = function(value) return probe(function() return fmt.percent(value) end) end,
}
