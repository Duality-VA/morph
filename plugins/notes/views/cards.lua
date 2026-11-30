-- The notes cards view: Markdown files as cards, grouped by their first tag.
local front_matter = require("views.front_matter")

-- The tag an entry is grouped under: its first tag in ascending byte order.
local function group_tag(entry)
    local fields = entry.fields
    if type(fields) ~= "table" then
        return nil
    end
    local tags = fields.tags
    if type(tags) ~= "table" then
        return nil
    end
    local first = nil
    for _, tag in ipairs(tags) do
        if type(tag) == "string" and tag ~= "" then
            if first == nil or tag < first then
                first = tag
            end
        end
    end
    return first
end

-- Builds the grid groups, one per tag, in ascending tag order.
local function tag_groups(entries)
    local by_tag = {}
    local order = {}
    for _, entry in ipairs(entries) do
        local tag = group_tag(entry)
        if tag ~= nil then
            local group = by_tag[tag]
            if group == nil then
                group = { id = tag, title = tag, ids = {} }
                by_tag[tag] = group
                order[#order + 1] = tag
            end
            group.ids[#group.ids + 1] = entry.id
        end
    end
    table.sort(order)
    local groups = {}
    for _, tag in ipairs(order) do
        groups[#groups + 1] = by_tag[tag]
    end
    return groups
end

local cards = {
    id = "cards",
    title = "Notes",
    icon = "note",

    matches = function(ctx)
        local total = #ctx.sample
        if total == 0 then
            return 0
        end
        local md = 0
        for _, entry in ipairs(ctx.sample) do
            if entry.ext == "md" then
                md = md + 1
            end
        end
        if md * 2 >= total then
            return 60
        end
        return 0
    end,

    init = function(ctx) return { group = "tag" } end,

    render = function(state, data)
        local by_tag = state.group == "tag"
        local grid = ui.grid {
            title = "fields.title",
            subtitle = "fields.excerpt",
            badges = "fields.tags",
        }
        if by_tag then
            grid.groups = tag_groups(data.entries)
        end
        return ui.column {
            ui.row {
                ui.button {
                    label = "by tag",
                    style = by_tag and "primary" or "secondary",
                    on_press = { type = "group", by = "tag" },
                },
                ui.button {
                    label = "no grouping",
                    style = by_tag and "secondary" or "primary",
                    on_press = { type = "group", by = "none" },
                },
            },
            grid,
        }
    end,

    update = function(state, action, data)
        state.group = action.by
        return state
    end,

    scrape = {
        version = 1,
        fields = { title = "text", tags = "list", excerpt = "text" },
        wants = function(entry)
            return entry.kind == "file" and entry.ext == "md"
        end,
        run = function(entry)
            local bytes = fs.read(entry.id, { max_bytes = 8192 })
            if bytes == nil then
                return nil
            end
            local ok, fields = pcall(front_matter.parse, bytes)
            if not ok then
                return nil
            end
            return fields
        end,
    },
}

return cards
