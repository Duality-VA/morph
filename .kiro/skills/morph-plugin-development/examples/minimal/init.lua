-- A minimal Morph view: a header above a table, with one custom action.
-- Copy this folder to the user plugin directory, rename it and change `id`
-- in plugin.toml to match the new folder name.

-- Counts the files and folders among the entries.
local function tally(entries)
    local files, folders = 0, 0
    for _, e in ipairs(entries) do
        if e.kind == "dir" then folders = folders + 1 else files = files + 1 end
    end
    return files, folders
end

local view = {
    id = "main",
    title = "My view",
    icon = "rows",

    -- 50 beats the default explorer (1); return 0 for folders this view does not suit.
    matches = function(ctx) return 50 end,

    init = function(ctx) return { newest_first = false } end,

    update = function(state, act, data)
        if act.type == "toggle-order" then state.newest_first = act.value end
        return state
    end,

    render = function(state, data)
        local files, folders = tally(data.entries)
        return ui.column {
            gap = "md", padding = "sm", width = "fill", height = "fill",
            ui.row {
                align = "center", gap = "sm", width = "fill",
                ui.text { value = data.location.name, size = "xxl", weight = "bold" },
                ui.spacer { grow = true },
                ui.toggle {
                    id = "order", label = "Newest first", value = state.newest_first,
                    on_toggle = { type = "toggle-order" },
                },
            },
            ui.text {
                value = fmt.count(files, "file") .. " · " .. fmt.count(folders, "folder"),
                size = "sm", tone = "muted",
            },
            ui.table {
                sort = state.newest_first and { by = "modified", dir = "desc" } or nil,
                columns = {
                    { field = "name", width = 4 },
                    { field = "size", folders = "count" },
                    { field = "modified", label = "Modified", format = "relative", width = 2 },
                },
            },
        }
    end,
}

return { views = { view } }
