-- A table with a Row_Button_Column that opens a row's entry in the editor.
return {
    views = {
        {
            id = "table",
            title = "Buttons",
            icon = "folder",
            matches = function(ctx) return 100 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table({
                    columns = {
                        { field = "name", label = "Name" },
                        { label = "", button = { label = "Open in editor", open_with = "editor" } },
                    },
                })
            end,
        },
    },
}
