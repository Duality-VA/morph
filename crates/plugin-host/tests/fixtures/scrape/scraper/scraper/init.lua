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
                    },
                })
            end,
            update = function(state, action, data)
                return state
            end,
            scrape = {
                version = 1,
                fields = { title = "text", count = "number" },
                wants = function(entry)
                    return entry.name ~= "skip.txt"
                end,
                run = function(entry)
                    if entry.name == "fail.txt" then
                        error("scrape exploded")
                    end
                    if entry.name == "nil.txt" then
                        return nil
                    end
                    return {
                        title = "T:" .. entry.name,
                        count = 3,
                        undeclared = "x",
                    }
                end,
            },
        },
    },
}
