---
inclusion: fileMatch
fileMatchPattern: ["plugins/**/*.lua", "crates/plugin-host/**/*.rs", "crates/view-host/**/*.rs"]
---

# Plugin authoring and the plugin boundary

## The rule the whole product rests on

The default explorer has no private access. If the first-party plugin can call an API, a third-party plugin can call the same API. When the default view needs something new, the capability is added to the public surface — never bypassed.

## Plugin layout

```text
plugins/<plugin-id>/
  plugin.toml      # manifest: id, name, version, api_version, entry
  init.lua         # registration: returns the plugin table with its views
  views/*.lua      # optional; view modules required from init.lua
  README.md        # what it does, how it is loaded
```

- The directory name must equal the manifest `id`.
- `api_version` is checked by the host. An unknown major version means the plugin is skipped with a diagnostic, not crashed on.
- Plugins never read files directly. All filesystem access goes through the host API (`fs.list`, `fs.stat`, `fs.read`) so the engine keeps one permission and path-validation boundary.

## View definition contract

A view is a pure function of state:

```lua
local tree = {
  id = "tree",
  title = "Explorer",
  matches = function(ctx) return true end,          -- may a folder use this view?
  init = function(ctx) return { expanded = {} } end, -- view-local state
  render = function(state, data)                    -- returns a UI tree, never side effects
    return ui.column {
      ui.input { id = "filter", placeholder = "Filter…", value = state.filter or "" },
      ui.list {
        id = "entries",
        items = map_entries(data.entries, state),
        on_activate = function(id) return { type = "open", id = id } end,
      },
    }
  end,
  update = function(state, action, data)             -- apply an action, return the next state
    return state
  end,
}
return tree
```

- `render` must be pure. No I/O, no globals, no time reads; the engine may call it on every frame batch.
- `render` receives data the host already fetched. If a view needs more, it declares that in a `needs` table so the host can batch the fetch.
- Actions are plain tables with a `type` field. Unknown action types are ignored and logged, never fatal.
- Never return engine-internal handles. Use `EntryId` strings and display names.

## Failure behaviour

- A raising `render` marks the view as failed and shows a diagnostic panel instead of taking down the app.
- A plugin must survive being reloaded: no state outside its returned state table, no reliance on module-level mutable globals during a reload.
- `print` is captured into the plugin log, not stdout.

## Lua style

- Lua 5.4, four-space indent, `local` everywhere by default.
- `snake_case` identifiers, `UPPER_SNAKE` for constants.
- Avoid metatable magic in plugins that ship as examples — they are also the documentation.
- Every public helper in a plugin gets a one-line comment above it.
