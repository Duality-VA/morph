return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table({
                    columns = {
                        { field = "name" },
                        { field = "fields.title" },
                        { field = "fields.poster" },
                    },
                })
            end,
            update = function(state, action, data)
                return state
            end,
            scrape = {
                version = 1,
                fields = { title = "text", poster = "file" },
                wants = function(entry) return entry.kind == "dir" end,
                run = function(entry)
                    local out = { title = entry.name .. ":" .. tostring(entry.modified) }
                    local found, err = fs.find(entry.id, "poster.*", { max_depth = 1, limit = 1 })
                    if found == nil then
                        return nil, err
                    end
                    if found.entries[1] ~= nil then
                        out.poster = found.entries[1].id
                    end
                    return out
                end,
            },
        },
    },
}
