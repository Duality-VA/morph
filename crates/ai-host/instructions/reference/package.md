# Package

A plugin is a folder whose name is its id: `[a-z0-9-]`, 1–64 characters, no
leading or trailing `-`. It contains:

- `plugin.toml`, the manifest (see `manifest`);
- `init.lua`, the entry module that returns the plugin table;
- `README.md`, optional;
- `views/<name>.lua`, optional view modules required from `init.lua`;
- `assets/<name>.svg`, optional icons and images. Asset names may use lowercase
  letters, digits, `_`, `.` and `-`; a view icon or a per-entry icon may name
  one.

`init.lua` returns `{ views = { ... } }`. Each view has `id`, `title`,
`matches`, `init` and `render`, and optionally `icon` and `scrape`. The plugin
folder name and the manifest id must match; a view id is its own name inside
the plugin. See `view`.

Require a view module by its plugin-relative path:

```lua
local table_view = require("views.table")
```

The host names every chunk `@<plugin-relative path>`, so an error reads
`views/table.lua:42: ...`. Only literals can be checked statically; a computed
`require` is reported when the module loads.
