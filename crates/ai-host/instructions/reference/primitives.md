## Logging and host values

`log.info(value)`, `log.warn(value)` and `log.error(value)` write one diagnostic
from any phase. `host.api_version` and `host.platform` are values, not calls.

# Primitives

Every primitive takes one table. The common keys are `title`, `tooltip` and
`on_press` where the primitive can be pressed.

| Constructor | Keys |
|---|---|
| `ui.column { ... }` | `children`, `spacing`, `width`, `align` |
| `ui.row { ... }` | `children`, `spacing`, `width`, `align` |
| `ui.container { ... }` | `child`, `padding`, `tone`, `border` |
| `ui.scrollable { ... }` | `child`, `direction` |
| `ui.spacer { ... }` | `grow` |
| `ui.divider()` | none |
| `ui.text { ... }` | `text`, `size`, `tone`, `weight` |
| `ui.icon { ... }` | `name`, `size`, `tone` |
| `ui.badge { ... }` | `text`, `tone` |
| `ui.progress { ... }` | `value` |
| `ui.button { ... }` | `label`, `kind`, `on_press` |
| `ui.input { ... }` | `id`, `value`, `placeholder` |
| `ui.toggle { ... }` | `id`, `label`, `value` |
| `ui.select { ... }` | `id`, `options`, `value` |
| `ui.table { ... }` | see `templates` |
| `ui.tree { ... }` | see `templates` |
| `ui.grid { ... }` | see `templates` |

`children` is a list of primitives. A `tone` is one of `default`, `muted`,
`accent`, `success`, `warning`, `danger` or `info`.
