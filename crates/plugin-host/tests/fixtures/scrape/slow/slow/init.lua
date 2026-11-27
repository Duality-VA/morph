return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "x" }) end,
            update = function(state, action, data) return state end,
            scrape = {
                version = 1,
                fields = { title = "text" },
                wants = function(entry) return true end,
                run = function(entry)
                    local bytes = fs.read(entry.id, { max_bytes = 1 })
                    if bytes == nil then return nil end
                    return { title = entry.name }
                end,
            },
        },
    },
}
