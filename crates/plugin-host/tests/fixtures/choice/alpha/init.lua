local function view(id, matches)
    return {
        id = id,
        title = id,
        matches = matches,
        init = function(ctx) return {} end,
        render = function(state, data) return nil end,
    }
end

return {
    views = {
        view("slow", function(ctx)
            local sum = 0
            for index = 1, 20000 do sum = sum + index end
            return 50
        end),
        view("boom", function(ctx) error("boom") end),
        view("nan", function(ctx) return 0 / 0 end),
        view("other", function(ctx) return "not a score" end),
        view("high", function(ctx) return 150 end),
    },
}
