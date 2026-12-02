return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table({ columns = { { field = "name" }, { field = "fields.poster" } } })
            end,
            update = function(state, action, data)
                return state
            end,
            scrape = {
                version = 1,
                fields = { poster = "file", hidden_name = "text" },
                wants = function(entry) return entry.kind == "dir" end,
                run = function(entry)
                    local found = fs.find(entry.id, ".poster.png", {
                        max_depth = 1,
                        limit = 1,
                        include_hidden = true,
                    })
                    if found == nil or found.entries[1] == nil then
                        return nil
                    end
                    return {
                        poster = found.entries[1].id,
                        hidden_name = found.entries[1].name,
                    }
                end,
            },
        },
    },
}
