local act = { type = "notes.open", id = "e1" }

local defs = {
    min_column = function() return ui.column({}) end,
    min_row = function() return ui.row({}) end,
    min_container = function() return ui.container({ [1] = ui.divider() }) end,
    min_scrollable = function() return ui.scrollable({ [1] = ui.divider() }) end,
    min_spacer = function() return ui.spacer() end,
    min_divider = function() return ui.divider() end,
    min_text = function() return ui.text({ value = "hi" }) end,
    min_icon = function() return ui.icon({ name = "folder" }) end,
    min_badge = function() return ui.badge({ label = "3" }) end,
    min_progress = function() return ui.progress({ value = 0.5 }) end,
    min_button = function() return ui.button({ label = "Go" }) end,
    min_input = function() return ui.input({ id = "search" }) end,
    min_toggle = function() return ui.toggle({ id = "t", label = "Show" }) end,
    min_select = function() return ui.select({ id = "s", options = {} }) end,
    min_table = function() return ui.table({}) end,
    min_tree = function() return ui.tree({}) end,
    min_grid = function() return ui.grid({}) end,

    full_column = function()
        return ui.column({ gap = "sm", padding = "xs", align = "center", [1] = ui.divider(), [2] = ui.spacer({ grow = true }) })
    end,
    full_row = function()
        return ui.row({ gap = "md", padding = "lg", align = "end", [1] = ui.divider() })
    end,
    full_container = function()
        return ui.container({ padding = "xl", tone = "raised", border = true, [1] = ui.spacer() })
    end,
    full_scrollable = function()
        return ui.scrollable({ id = "scroll", direction = "horizontal", [1] = ui.divider() })
    end,
    full_spacer = function() return { type = "spacer", grow = true } end,
    full_divider = function() return ui.divider() end,
    full_text = function()
        return ui.text({ value = "hi", size = "xl", tone = "success", weight = "bold", wrap = false })
    end,
    full_icon = function() return ui.icon({ name = "folder-open", tone = "danger", size = "xs" }) end,
    full_badge = function() return ui.badge({ label = "3", tone = "warning" }) end,
    full_progress = function() return ui.progress({ value = 0.5, tone = "muted" }) end,
    full_button = function()
        return ui.button({ label = "Go", icon = "folder", style = "primary", on_press = act })
    end,
    full_input = function()
        return ui.input({ id = "search", value = "q", placeholder = "type", on_change = act, on_submit = act })
    end,
    full_toggle = function()
        return ui.toggle({ id = "t", label = "Show", value = true, on_toggle = act })
    end,
    full_select = function()
        return ui.select({
            id = "s",
            options = { { value = "a", label = "A" }, { value = "b" } },
            value = "b",
            on_select = act,
        })
    end,
    full_table = function()
        return ui.table({
            columns = { { field = "name", label = "Name", width = 2, align = "end" } },
            sort = { by = "size", dir = "desc" },
            groups = { { id = "g", title = "Group", ids = { "e1" } } },
            folders_first = false,
        })
    end,
    full_tree = function()
        return ui.tree({
            columns = { { field = "name" } },
            sort = { by = "name" },
            groups = {},
        })
    end,
    full_grid = function()
        return ui.grid({
            title = "fields.title",
            subtitle = "size",
            badges = "fields.badge",
            tile = "lg",
            sort = { by = "name" },
            groups = {},
            folders_first = false,
        })
    end,

    unknown_type = function() return { type = "Column" } end,
    unknown_property = function() return { type = "text", value = "x", future = function() end } end,
    two_templates = function() return ui.column({ [1] = ui.table({}), [2] = ui.grid({}) }) end,
    duplicate_id = function()
        return ui.column({ [1] = ui.input({ id = "same" }), [2] = ui.input({ id = "same" }) })
    end,
    nodes_5000 = function()
        local children = {}
        for index = 1, 4999 do children[index] = ui.divider() end
        return ui.column(children)
    end,
    nodes_5001 = function()
        local children = {}
        for index = 1, 5000 do children[index] = ui.divider() end
        return ui.column(children)
    end,
    depth_32 = function()
        local node = ui.divider()
        for _ = 1, 30 do node = ui.column({ [1] = node }) end
        return ui.column({ [1] = node })
    end,
    depth_33 = function()
        local node = ui.divider()
        for _ = 1, 31 do node = ui.column({ [1] = node }) end
        return ui.column({ [1] = node })
    end,
    cyclic = function()
        local node = { type = "column" }
        node[1] = node
        return node
    end,
    text_4096 = function() return ui.text({ value = string.rep("a", 4096) }) end,
    text_4097 = function() return ui.text({ value = string.rep("a", 4097) }) end,

    -- PR-13 review probes: nested-entry messages, the inserted name column,
    -- integral-float widths and oversized `type` strings.
    name_column_inserted = function()
        return ui.table({ columns = { { field = "size" } } })
    end,
    width_float_huge = function()
        return ui.table({ columns = { { field = "size", width = 1e300 } } })
    end,
    width_string = function()
        return ui.table({ columns = { { field = "size", width = "3" } } })
    end,
    width_nonintegral = function()
        return ui.table({ columns = { { field = "size", width = 1.5 } } })
    end,
    option_value_wrong_type = function()
        return ui.select({ id = "s", options = { { value = "a" }, { value = 5 } } })
    end,
    column_label_wrong_type = function()
        return ui.table({ columns = { { field = "name", label = 5 } } })
    end,
    group_title_wrong_type = function()
        return ui.table({ groups = { { id = "g", title = 5, ids = {} } } })
    end,
    sort_by_wrong_type = function()
        return ui.table({ sort = { by = 5 } })
    end,
    huge_type = function()
        return { type = string.rep("x", 5000) }
    end,
    huge_child_type = function()
        return { type = "column", [1] = { type = string.rep("y", 5000) } }
    end,
}

local exported = {
    views = {
        {
            id = "convert",
            title = "Convert",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data) return ui.text({ value = "x" }) end,
        },
    },
}
for name, value in pairs(defs) do
    exported[name] = value
end
return exported
