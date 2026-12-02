-- Counts the entries of each folder with the hidden ones included. Without the
-- hidden_entries grant every call answers NotGranted, so the field is missing.
return {
    views = {
        {
            id = "hidden",
            title = "Hidden",
            icon = "folder",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table({
                    columns = {
                        { field = "name", label = "Name" },
                        { field = "fields.hidden_count", label = "Hidden" },
                    },
                })
            end,
            scrape = {
                version = 1,
                fields = { hidden_count = "text" },
                wants = function(entry) return entry.kind == "dir" end,
                run = function(entry)
                    local page = fs.list(entry.id, { include_hidden = true, limit = 100 })
                    if page == nil then
                        return {}
                    end
                    local hidden = 0
                    for _, child in ipairs(page.entries) do
                        if child.hidden then
                            hidden = hidden + 1
                        end
                    end
                    return { hidden_count = tostring(hidden) }
                end,
            },
        },
    },
}
