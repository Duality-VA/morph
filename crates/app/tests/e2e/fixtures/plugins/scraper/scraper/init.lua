-- Scrapes one field into the listing. Names starting with "fail-" raise, so a
-- folder of them reaches the 20-failure stop (Requirement 21.3).
return {
    views = {
        {
            id = "charts",
            title = "Charts",
            icon = "folder",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table({
                    columns = {
                        { field = "name", label = "Name" },
                        { field = "fields.title", label = "Title" },
                    },
                })
            end,
            scrape = {
                version = 1,
                fields = { title = "text" },
                wants = function(entry) return true end,
                run = function(entry)
                    if string.sub(entry.name, 1, 5) == "fail-" then
                        error("scrape exploded")
                    end
                    return { title = "T:" .. entry.name }
                end,
            },
        },
    },
}
