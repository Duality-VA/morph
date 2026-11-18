---
name: morph-view-plugin
description: Write or change a Morph Lua view plugin. Use when authoring plugins/*/init.lua, adding a view definition, or wiring ui.* primitives, actions, and the needs table.
---

# Writing a Morph view plugin

A view is a pure function of state. The plugin returns data; the engine renders it.

## Folder shape

```text
plugins/<plugin-id>/
  plugin.toml      # id, name, version, api_version, entry, description
  init.lua         # returns the plugin table with its views
```

`id` in the manifest must equal the directory name. `api_version` major must match
the host, or the plugin is skipped with a diagnostic.

## Plugin module

```lua
local tree = {
  id = "tree",
  title = "Explorer",
  needs = { entries = { limit = 500 } },
  matches = function(ctx) return true end,
  init = function(ctx) return { filter = "", expanded = {} } end,
  render = function(state, data) return ui.column { --[[ ... ]] } end,
  update = function(state, action, data) return state end,
}

return { id = "default-explorer", views = { tree } }
```

## Rules the host enforces

- `render` must be pure: no I/O, no globals, no time reads. It may be called on
  every frame batch.
- Ask for data through `needs`; do not call `fs.*` from inside `render`.
- Actions are plain tables with a string `type`. Unknown types are ignored and
  logged, never fatal.
- Return `EntryId` strings, never native paths or handles.
- No state outside the table `init` returns. Reload must work.

## Failure behaviour

A raising `render` marks the view failed and shows a diagnostic panel instead of
taking the app down. `print` goes to the plugin log, not stdout.

## Checklist before calling it done

1. `match` returns true only for folders the view genuinely suits.
2. Every list entry has a stable `id`, so selection and scroll survive a re-render.
3. `update` returns a new state table, never mutates and returns nothing.
4. No file counts assumed: page sizes come from `needs`.
5. Tested by opening a real folder, not by reasoning about the code.
