## Logging and host values

`log.info(value)`, `log.warn(value)` and `log.error(value)` write one diagnostic
from any phase. `host.api_version` and `host.platform` are values, not calls.

# Primitives

Every primitive takes one table. A Definition may hold one template.

| Constructor | Keys |
|---|---|
| `ui.column { ... }` | `gap`, `padding`, `align`, `width`, `height`, `align_x`, `align_y`, `max_width` |
| `ui.row { ... }` | the same keys as `column` |
| `ui.container { ... }` | `padding`, `tone`, `border`, `width`, `height`, `align_x`, `align_y`, `max_width`, `radius` |
| `ui.scrollable { ... }` | `id`, `direction`, `width`, `height` |
| `ui.spacer { ... }` | `grow` |
| `ui.divider()` | none |
| `ui.text { ... }` | `value`, `size`, `tone`, `weight`, `wrap`, `width`, `height` |
| `ui.icon { ... }` | `name`, `size`, `tone`; `name` is a host icon or `assets/<name>.svg` |
| `ui.badge { ... }` | `label`, `tone` |
| `ui.progress { ... }` | `value`, `tone` |
| `ui.button { ... }` | `label`, `icon`, `style`, `on_press`, `width`, `height` |
| `ui.input { ... }` | `id`, `value`, `placeholder`, `on_change`, `on_submit` |
| `ui.toggle { ... }` | `id`, `label`, `value`, `on_toggle` |
| `ui.select { ... }` | `id`, `options`, `value`, `on_select` |
| `ui.image { ... }` | `entry` (a Session_Id), `size` (`sm`, `md`, `lg`), `width`, `height` |
| `ui.table { ... }`, `ui.tree { ... }`, `ui.grid { ... }`, `ui.cards { ... }` | see `templates` |

Children are the sequence part of a `column`, `row`, `container` or
`scrollable`: write them positionally. An explicit `children = { ... }` table is
also accepted, and the two forms may be combined.

Tones are `default`, `muted`, `accent`, `success`, `warning`, `danger` and
`info`.

## Custom layouts

A view is not limited to the built-in templates. `render` may return a layout
that composes primitives and wraps at most one template:

```lua
render = function(state, data)
    return ui.column {
        ui.text { value = data.location.name, size = "lg", weight = "bold" },
        ui.table {
            columns = {
                { label = "Name", field = "name", width = 4 },
                { label = "Size", field = "size", align = "end", folders = "size" },
            },
        },
    }
end
```

Use `ui.row` with `width = { portion = ... }` for side-by-side panes (a tree
and a preview), and `ui.container` for a padded card around one pane. A layout
without a template is valid too; draw the whole view from primitives.

## Layout props

`width` and `height` are `"fill"`, `"shrink"` or `{ portion = 1..12 }`.
`align_x` and `align_y` are `"start"`, `"center"` or `"end"`. `max_width` is
`"sm"` (320), `"md"` (480), `"lg"` (640) or `"xl"` (960) logical pixels.
`radius` is `"none"`, `"sm"` (4) or `"md"` (6).

A value outside its set warns and is ignored; it never rejects the view. `align`
on a column or row is the cross axis, and an explicit `align_x` on a column or
`align_y` on a row wins over it.
