return {
    views = {
        {
            id = "cards",
            title = "Cards",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.column({
                    gap = "sm",
                    align = "start",
                    [1] = ui.text({ value = "Golden", size = "lg", weight = "bold" }),
                    [2] = ui.divider(),
                    [3] = ui.table({
                        columns = {
                            { field = "name", label = "Name", width = 3 },
                            { field = "size", width = 1, align = "end" },
                        },
                        folders_first = true,
                    }),
                    [4] = ui.row({
                        align = "center",
                        [1] = ui.icon({ name = "folder" }),
                        [2] = ui.badge({ label = "3", tone = "warning" }),
                    }),
                    [5] = ui.progress({ value = 0.25 }),
                    [6] = ui.button({
                        label = "Open",
                        style = "primary",
                        on_press = { type = "notes.open", id = "e1" },
                    }),
                    [7] = ui.select({
                        id = "sort",
                        options = { { value = "name" }, { value = "size", label = "Size" } },
                        value = "name",
                    }),
                    [8] = ui.input({ id = "search", value = "", placeholder = "Type" }),
                    [9] = ui.toggle({ id = "hidden", label = "Show hidden", value = false }),
                    [10] = ui.container({ [1] = ui.spacer() }),
                })
            end,
        },
    },
}
