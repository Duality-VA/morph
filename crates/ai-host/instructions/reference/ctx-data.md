# `ctx` and `data`

`matches(ctx)` and `init(ctx)` receive:

| Field | Value |
|---|---|
| `ctx.folder` | The current folder's path. |
| `ctx.name` | The folder's display name. |
| `ctx.count` | The number of visible entries. |
| `ctx.sample` | Up to 100 entries from the folder. |
| `ctx.now` | The render time in epoch milliseconds. |

`render(state, data)` receives `data`:

| Field | Value |
|---|---|
| `data.entries` | The visible entries, at most 100,000. |
| `data.fields` | `fields[id]` holds the scraped fields of that entry. |
| `data.groups` | Host-built groups, when the template has `group_by`. |
| `data.sort` | The active sort, `{ by = "...", desc = bool }`. |
| `data.now` | The render time in epoch milliseconds. |

An entry has `id`, `name`, `path`, `kind` (`file`, `folder` or `link`), `ext`,
`size`, `modified`, `created`, `read_only`, `hidden` and `is_link`.

Use `entry.id` with `fs.*` and with `action.open` / `action.select`; use
`entry.path` only for display.
