# View module

`init.lua` returns one table with a `views` sequence:

```lua
return {
    views = {
        {
            id = "details",
            title = "Details",
            icon = "table",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table { columns = { { label = "Name", field = "name" } } }
            end,
        },
    },
}
```

Each view table:

| Key | Meaning |
|---|---|
| `id` | The view id, 1–64 characters from `[a-z0-9-]`; unique in the plugin. |
| `title` | The switcher title, 1–128 characters. |
| `icon` | Optional host icon name, or `assets/<name>.svg` for the plugin's own icon. An unknown name or a missing asset warns and uses `views`. |
| `matches(ctx)` | A score; 0 means the view is not offered. Return 50 for a view that fits every folder. |
| `scrape` | Optional; see `scrape`. |
| `init(ctx)` | Optional per-location state handed to `render`. |
| `render(state, data)` | Returns the view definition. Runs for every render. |

`init(ctx)` may call `fs.*` on `ctx.location.id` to read the open folder once:
use it for the root `.git` (branch, commit, dirty), a README summary or similar
per-location values, and return them in the state `render` reads.

`render` is pure: it reads `state` and `data` and builds `ui.*` tables. It does
not read files and does not keep state between calls.

The view contract: `render` returns one layout (`ui.column`, `ui.row`,
`ui.container` or `ui.scrollable`, possibly nested) that holds primitives and at
most one template (`ui.table`, `ui.tree`, `ui.grid` or `ui.cards`). An invalid
definition is replaced by the host's failure state and reported as a diagnostic.
Use a layout to build a custom composition, such as a tree beside a preview or
a heading above a poster grid.

Host icon names include `folder`, `file`, `table`, `tree`, `grid`, `cards`,
`views`, `search`, `star`, `tag`, `calendar`, `document`, `image`, `code`,
`settings` and `plugin`. For anything else, ship an SVG in `assets/` and point
`icon` at it. Write it with `currentColor` strokes or fills so the host can tint
it; it may be at most 256 KiB.

## Project view pattern

`init(ctx)` can read the open folder through `ctx.location.id`; `render` cannot
read files. This skeleton puts a tree on the left and project state on the
right. The README description is written once while the plugin is built; it is
not an AI call at render time.

```lua
init = function(ctx)
    local root = ctx.location.id
    -- Read .git/HEAD, refs and README here with fs.list/fs.read.
    -- The projects starter has a full .git parser to copy.
    return { root = root, branch = "main", commit = "abc123" }
end,

render = function(state, data)
    local description = "A short description you wrote after reading README.md."
    return ui.row {
        ui.container {
            width = { portion = 2 },
            ui.tree {
                icon = "fields.icon",
                columns = {
                    { label = "Name", field = "name" },
                    { label = "Size", field = "size", align = "end", folders = "size" },
                },
            },
        },
        ui.column {
            ui.text { value = "Branch: " .. state.branch },
            ui.text { value = "Commit: " .. state.commit },
            ui.text { value = description, tone = "muted" },
            ui.spacer { grow = true },
            ui.button {
                label = "Open project",
                on_press = action.open_with(data.location.id, "editor"),
            },
        },
    }
end,
```
