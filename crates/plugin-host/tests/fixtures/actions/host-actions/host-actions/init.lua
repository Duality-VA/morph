return {
    views = {
        {
            id = "host",
            title = "Host actions",
            matches = function(ctx) return 100 end,
            init = function(ctx)
                return {
                    stale_uri = { type = "host.open_uri", uri = "https://example.org/stale" },
                    stale_with = { type = "host.open_with", id = "e1", role = "editor" },
                }
            end,
            render = function(state, data)
                return ui.column({
                    [1] = ui.button({
                        label = "fresh-uri",
                        on_press = action.open_uri("https://example.org/fresh"),
                    }),
                    [2] = ui.button({
                        label = "hand-uri",
                        on_press = { type = "host.open_uri", uri = "https://example.org/hand" },
                    }),
                    [3] = ui.button({ label = "stale-uri", on_press = state.stale_uri }),
                    [4] = ui.button({
                        label = "fresh-with",
                        on_press = action.open_with("e1", "editor"),
                    }),
                    [5] = ui.button({
                        label = "hand-with",
                        on_press = { type = "host.open_with", id = "e1", role = "editor" },
                    }),
                    [6] = ui.button({ label = "stale-with", on_press = state.stale_with }),
                })
            end,
            update = function(state, action, data)
                return state
            end,
        },
    },
}
