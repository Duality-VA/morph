return {
    views = {
        {
            id = "games",
            title = "Games",
            icon = "grid",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.cards({
                    title = "name",
                    subtitle = "fields.creator",
                    image = "fields.poster",
                    fields = {
                        { field = "fields.year", label = "Year" },
                    },
                })
            end,
            update = function(state, action, data)
                return state
            end,
            scrape = {
                version = 1,
                fields = { creator = "text", year = "text", poster = "file" },
                wants = function(entry) return entry.kind == "dir" end,
                run = function(entry)
                    local out = {}
                    local poster = fs.find(entry.id, "poster.*", { max_depth = 1, limit = 1 })
                    if poster ~= nil and poster.entries[1] ~= nil then
                        out.poster = poster.entries[1].id
                    end
                    local info = fs.find(entry.id, "info.json", { max_depth = 1, limit = 1 })
                    if info ~= nil and info.entries[1] ~= nil then
                        local descriptor = doc.read(info.entries[1].id, { max_text = 4096 })
                        if descriptor ~= nil and descriptor.kind == "json"
                            and descriptor.meta.fields ~= nil then
                            local fields = descriptor.meta.fields
                            out.creator = fields.creator
                            out.year = fields.year
                        end
                    end
                    return out
                end,
            },
        },
    },
}
