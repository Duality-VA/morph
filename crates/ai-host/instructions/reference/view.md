# View module

The table returned by `init.lua`:

| Key | Meaning |
|---|---|
| `id` | Equals the plugin id. |
| `title` | The switcher title, 1–128 characters. |
| `icon` | A host icon name. |
| `matches(ctx)` | A score; 0 means the view is not offered. Return 50 for a view that fits every folder. |
| `scrape` | Optional; see `scrape`. |
| `init(ctx)` | Optional per-location state handed to `render`. |
| `render(state, data)` | Returns the view definition. Runs for every render. |

`render` is pure: it reads `state` and `data` and builds `ui.*` tables. It does
not read files and does not keep state between calls. `update` is reserved for
a later checkpoint.

The view contract: `render` must return one supported `ui.*` container whose
children use only supported keys. An invalid definition is replaced by the
host's failure state and reported as a diagnostic.
