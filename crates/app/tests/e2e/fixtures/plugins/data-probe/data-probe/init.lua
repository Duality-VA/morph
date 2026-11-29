-- Receives `data.entries` and `data.children`; the test reads them back with
-- `Runtime::test_data` to compare them with the Shell's Entry_Store
-- (Requirement 9.8).
return {
    views = {
        {
            id = "probe",
            title = "Probe",
            icon = "folder",
            matches = function(ctx) return 10 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table({
                    columns = {
                        { field = "name", label = "Name" },
                    },
                    folders_first = true,
                })
            end,
        },
    },
}
