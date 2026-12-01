# Package

A plugin is a folder whose name is its id: `[a-z0-9-]`, 1–64 characters, no
leading or trailing `-`. It contains:

- `plugin.toml`, the manifest (see `manifest`);
- `init.lua`, the entry module that returns the plugin table;
- `README.md`, optional;
- `views/<name>.lua`, optional view modules required from `init.lua`.

`init.lua` returns a table with `id`, `title`, `icon`, `matches`, optional
`scrape` and `init`, and `render`. `id` must equal the folder name and the
manifest id.

Require a view module by its plugin-relative path:

```lua
local table_view = require("views.table")
```

The host names every chunk `@<plugin-relative path>`, so an error reads
`views/table.lua:42: ...`. Only literals can be checked statically; a computed
`require` is reported when the module loads.
