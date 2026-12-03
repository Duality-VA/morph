---
name: morph-plugin-development
description: Create, modify, fork and debug Morph view plugins written in Lua (plugin.toml, init.lua, views/*.lua, ui.* view definitions, table/tree/grid/cards templates, scrapers, actions, and the fs, doc, git, hash, zlib and fmt host APIs). Use when building a new Morph view for a kind of folder, changing an existing plugin's layout or data, adding a scraper, installing and testing a plugin, or deciding whether a layout needs a new core capability instead.
metadata:
  project: morph
  api_version: "1"
---

# Morph plugin development

Morph is a file explorer in which every view is a Lua plugin, the default
explorer included. This skill lets any coding agent write those plugins from
the repository alone: no in-app assistant, no API key.

## How Morph runs a plugin

- The Rust host owns the window frame (toolbar, path bar, places, status bar),
  the filesystem, selection, navigation and opening files. A plugin owns only
  the **view area**, and it is read-only: there is no write API.
- Each plugin gets one OS thread and one sandboxed Lua 5.4 state. Nothing is
  shared between plugins.
- A view is data. `render(state, data)` returns a tree of `ui.*` tables; the
  host validates it and draws it with Iced. Plugins never touch widgets.
- **Templates** (`ui.table`, `ui.tree`, `ui.grid`, `ui.cards`) are bound to the
  host's entry list, so they handle any folder size, sorting, selection and
  keyboard navigation. A definition holds **at most one** template.
- **Primitives** (`column`, `row`, `container`, `text`, `button`, …) compose
  the layout around it.
- Lua never sees a path. Every file is a short session id (`entry.id`).

## Workflow

1. **Decide the shape.** Which folders should the view win (`matches` score),
   which template shows the entries, what extra data a scraper must read, and
   what custom layout surrounds the template.
2. **Start from something that works.** Copy `examples/minimal/`, a starter
   from `crates/app/starters/<name>/`, or a worked example in the repository's `plugins/` folder (`project`, `bills`).
   To change a bundled plugin, fork it under a new id (see
   [workflow](references/workflow.md)); never edit `plugins/default-explorer/`
   to make a personal view.
3. **Write the package** as described in
   [package and lifecycle](references/package-and-lifecycle.md).
4. **Build the view definition** from [elements](references/elements.md) and
   [templates](references/templates.md). Read data with the
   [host API](references/api.md); read file contents in a
   [scraper](references/scrapers.md).
5. **Check offline**: `luac -p init.lua views/*.lua` (or `luac5.4 -p`) for
   syntax, then `lua5.4 scripts/check.lua <plugin-dir>` from this skill folder.
   The script calls `matches`, `init`, `scrape.wants` and `render` on a fake
   folder and checks the definition the way the host's converter does.
6. **Install and try it**: put the folder in the user plugin directory
   (`~/.config/morph/plugins/<id>/` on Linux, `%APPDATA%\morph\plugins\<id>\`
   on Windows), run `make run` from the repository, open a matching folder,
   pick the view in the view switcher (bottom-right corner of the status bar),
   and read problems from the status bar's issues badge. Details and the
   reload loop are in [workflow](references/workflow.md).
7. **Fix every diagnostic**, including warnings: an unknown property is
   ignored silently apart from its warning.

## Hard rules

- `matches`, `init` and `render` are required; `update` and `scrape` are optional.
- `render` is pure: no `fs`/`doc`/`git` calls, no clock other than `data.now`.
  Load data in `init` (`fs`, `git`), `update` or `scrape.run` (both also
  `doc.read`) and keep it in state or scraped fields.
- `ui.*` and `action.*` work only inside `render`. `fmt`, `hash`, `zlib` and
  `doc.parse_date` do not work at module top level (the Load phase).
- One template per definition. A second one rejects the whole definition.
- Tokens only: `tone = "muted"`, `size = "lg"`, `gap = "md"`. No colours, pixels
  or fonts. A misspelled token on a primitive rejects the definition.
- Actions come only from user presses. `update` returns state, never actions.
- Pass only ids the host gave you. Never build paths; there is no path API.
- Stay inside budgets: 50 ms for `init`/`render`/`update`, 10 ms for
  `matches`, 20 ms per `scrape.run` entry, 5,000 nodes, depth 32.
- Domain knowledge stays in the plugin. If a layout needs something the API
  lacks, add a reusable, domain-neutral capability to the core instead of a
  special case (see [extending the platform](references/extending-the-platform.md)).
- `plugin.toml`'s `id` equals the folder name. A user plugin whose id repeats a
  bundled one is ignored.

## Reference files

| File | Read it for |
|---|---|
| [references/package-and-lifecycle.md](references/package-and-lifecycle.md) | Folder layout, `plugin.toml`, permissions, the view table, `ctx` and `data`, how a view is chosen |
| [references/api.md](references/api.md) | Every host namespace, the phase table, error shape, budgets, sandbox |
| [references/elements.md](references/elements.md) | Every `ui.*` element and its properties, tokens, layout properties, icons, actions on widgets |
| [references/templates.md](references/templates.md) | Table, tree, grid and cards options: columns, formats, rules, computed columns, groups, `group_by`, summary, row buttons |
| [references/scrapers.md](references/scrapers.md) | `scrape = { version, fields, wants, run }`, field types, caching, how `render` sees fields |
| [references/workflow.md](references/workflow.md) | Creating, forking, installing, permissions, running, diagnostics, reloading |
| [references/examples.md](references/examples.md) | Walkthroughs of the Project and Bills plugins in `plugins/` |
| [references/gotchas.md](references/gotchas.md) | Limits and mistakes that reject or silently change a view |
| [references/extending-the-platform.md](references/extending-the-platform.md) | Adding a new primitive, property or API to the Rust core |
| [scripts/check.lua](scripts/check.lua) | Offline smoke check of a plugin with a stock Lua 5.4 |
| [examples/](examples/) | `minimal/`, a starting point. The real plugins are `plugins/project/` and `plugins/bills/` in the repository |

## Sources of truth

When this skill and the code disagree, the code wins. The authoritative files:
`docs/specs/plugin.md`, `docs/specs/view.md`, `.kiro/steering/plugin-boundary.md`,
`crates/plugin-host/src/convert/elements.rs` (`fn properties` lists what each
element accepts), `crates/plugin-host/src/convert/template_props.rs`,
`crates/view-model/src/tokens.rs`, `crates/view-model/src/icon.rs`,
`crates/plugin-host/src/git_api.lua`, `crates/plugin-host/src/fs_api.rs`,
`crates/plugin-host/src/doc_api.rs` and `crates/plugin-host/src/budget.rs`.
