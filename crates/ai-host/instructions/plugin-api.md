# Plugin API

A Morph plugin is a directory in the User_Plugin_Directory with a `plugin.toml`
manifest, an `init.lua` entry script and optional `views/*.lua` modules. A
valid plugin does not need a restart: the Shell prepares it and adds it to the
running Plugin_Runtime, and its views join the offered list.

## Package

```text
<id>/
  plugin.toml   manifest
  init.lua      entry script returning { views = { ... } }
  README.md     what the plugin does
  views/*.lua   optional modules for require("views.<name>")
```

- `id` matches `[a-z0-9-]`, is at most 64 characters and equals the directory
  name.
- `plugin.toml` has `id`, `name`, `version`, `api_version = "1"`,
  `entry = "init.lua"` and `description`.
- Every view has a unique id matching `[a-z0-9-]` (1–64 characters), a
  non-empty `title` of at most 128 characters, and a host icon name in `icon`.
- `matches`, `init` and `render` are required; `scrape` and `update` are
  optional.

## Host functions

Only these names are registered by the host; a plugin cannot call anything
else:

- `fs.list(id, { limit = 2000, cursor })` lists one folder.
- `fs.stat(id)` returns one entry's metadata.
- `fs.read(id, { offset = 0, max_bytes = 8192 })` reads one file's bytes. The
  result is bounded and binary files are refused.
- `ui.column`, `ui.row`, `ui.container`, `ui.scrollable`, `ui.spacer`,
  `ui.divider`, `ui.text`, `ui.icon`, `ui.badge`, `ui.progress`, `ui.button`,
  `ui.input`, `ui.toggle`, `ui.select`, `ui.table`, `ui.tree`, `ui.grid` build
  view nodes.
- `action.open(id)` navigates into a folder or opens a file.
- `action.select(ids)` replaces the selection with entries that still exist.
- `fmt.size(bytes)`, `fmt.date(ms)`, `fmt.relative(ms, now)` and
  `fmt.count(n, noun)` format values.
- `log.info(value)`, `log.warn(value)` and `log.error(value)` write to the
  plugin diagnostics.
- `require("views.<name>")` loads a module inside the same plugin directory.

`host.api_version` and `host.platform` are read-only values.

## Views

`matches(ctx)` returns a score from 0 to 100; 0 means the view is not offered
for this folder. `render(state, data)` returns a view definition and must be
pure. `update(state, action, data)` returns the next state. The host reads the
plugin table without invoking metamethods, so validation runs no plugin code.

## Errors

A manifest, entry or Load failure produces diagnostics and no partial view. The
plugin folder stays on disk so the person can inspect it. The host never
permanently deletes a plugin.

## How to build one

The documentation you need is in this message. Do not search the person's
files for plugin documentation or for other plugins: it is not there, and every
search costs a step. Look at the person's folder only when the request depends
on what is in it. Then call `propose_plugin` once with every file.

A working plugin that lists the folder as a detailed table, with Name, Size,
Kind and Modified columns:

`plugin.toml`

```toml
id = "detailed-list"
name = "Detailed list"
version = "0.1.0"
api_version = "1"
entry = "init.lua"
description = "Lists the files of a folder in a detailed table."
```

`init.lua`

```lua
-- One view that offers itself for every folder.
return {
    views = {
        {
            id = "details",
            title = "Details",
            icon = "text",
            matches = function(ctx) return 50 end,
            init = function(ctx) return {} end,
            render = function(state, data)
                return ui.table({
                    columns = {
                        { field = "name", label = "Name" },
                        { field = "size", label = "Size", align = "end" },
                        { field = "kind", label = "Kind" },
                        { field = "modified", label = "Modified" },
                    },
                    sort = { by = "name", dir = "asc" },
                })
            end,
        },
    },
}
```

The host fills a table, tree or grid with the folder's entries. `render` only
describes the layout. Use `ui.table`, `ui.tree` or `ui.grid` for a list of
files, and `ui.column`, `ui.row` and `ui.text` around them.
