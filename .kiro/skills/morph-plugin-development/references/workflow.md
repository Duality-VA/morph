# Creating, forking, installing and testing

## Where plugins live

Morph searches these directories in order and keeps the first plugin found for
each id (`crates/app/src/config.rs`, `README.md` "Where plugins are looked up"):

1. `plugins/` next to the executable (`target/debug/plugins` in a local build).
2. The repository's `plugins/` directory, in debug builds only. This holds the
   bundled `default-explorer`.
3. The user plugin directory: `~/.config/morph/plugins/<id>/` on Linux
   (`$XDG_CONFIG_HOME/morph/plugins` when set), `%APPDATA%\morph\plugins\<id>\`
   on Windows.

A user plugin whose id repeats a bundled id is ignored. Put your own plugins in
the user plugin directory, not in the repository's `plugins/`.

In the app, the plugin list shows **Built-in plugins** (bundled, read-only, for
example Default Explorer) and **My plugins** (the user plugin directory). The
"No views available" state links to the user plugin directory.

## Create a new view

1. Pick an id: `[a-z0-9-]`, at most 64 characters, not used by a bundled plugin.
2. Copy a starting point to `~/.config/morph/plugins/<id>/`:
   - `examples/minimal/` in this skill (title, summary line, table, toggle),
   - `crates/app/starters/<table|tree|grid|cards|blank|projects>/` from the
     repository (their `plugin.toml` ids are `starter-*`; change them),
   - `plugins/project/` or `plugins/bills/` in the repository for a richer layout.
3. Set `id` in `plugin.toml` to the folder name. Change `name`, `description`
   and the view `id`/`title`.
4. Write `matches` so the view scores above 0 only for folders it suits.
5. Build `render` (see [elements](elements.md), [templates](templates.md)).

## Modify or fork an existing plugin

Bundled plugins (`plugins/default-explorer/`) are part of the product and the
proof that the default explorer uses only the public API. Do not edit them to
get a personal view. Instead:

1. Copy the plugin folder to `~/.config/morph/plugins/<new-id>/`.
2. Change `id` in `plugin.toml` to `<new-id>` (the folder name) and give it a new
   `name`. Keeping the bundled id makes Morph ignore the copy.
3. Raise `matches` above 1 (for example 2) so the fork wins over the original,
   or pick it in the view switcher.

To change one of your own plugins, edit its files in place.

## Check before running

From the plugin folder:

```bash
luac -p init.lua views/*.lua          # or luac5.4 -p; syntax only
lua5.4 <skill>/scripts/check.lua <plugin-dir> [entry names ...]
```

`scripts/check.lua` loads the plugin with stand-ins for the host API, calls
`matches`, `init`, `scrape.wants` and `render` on a fake folder (names on the
command line; a trailing `/` marks a folder), and checks the definition the way
the host's converter does: element types, property names, tokens, required
properties, ids, one template, the node and depth limits. It cannot run
scrapers' `run`, `git.status` or file reads, and its `fmt` output is
approximate. It exits non-zero on errors. Morph's own diagnostics stay the
final word.

`luac` is not part of the repository; install Lua 5.4 if it is missing. Both
tools run the same on Linux and Windows.

## Run it

From the repository root:

```bash
make run          # cargo run -p morph: debug build, finds plugins/ and the user plugin directory
```

Or start an installed Morph. Do **not** use `make run-fresh` to test a user
plugin: it starts with an empty temporary config directory, so
`~/.config/morph/plugins` is not searched. To test in isolation, run
`cargo run -p morph -- --config-dir <dir>` and put the plugin in
`<dir>/plugins/<id>/`.

Then:

1. Open a folder your `matches` should accept (path bar, Ctrl+L, or the places
   sidebar).
2. If another view is shown, open the **view switcher**: the button at the
   bottom-right corner of the status bar, wearing the active view's icon. It
   lists every view scoring above 0, highest first. Choosing one remembers it
   for that folder.
3. Watch the status bar: scrape progress (`Reading … 120 / 400`) and the
   **issues badge** (`2 issues`). The badge opens the diagnostics drawer: one
   row per diagnostic (plugin, view, phase, message, time, Lua traceback) and a
   `Retry <plugin>` button per plugin.

## Edit, reload, repeat

- **Retry** (in the diagnostics drawer, or on a failed view's card) reloads the
  plugin from disk: it discards the Lua state, runs `init.lua` again and
  re-initialises the view. Template sort, scroll and expanded folders survive.
  `plugin.toml` is not re-read on Retry; restart Morph after changing it.
- A failed view shows a card with Retry, **Use default explorer** and Details.
- A new plugin folder: `docs/specs/plugin.md` §5.3 says a valid plugin added to
  the user plugin directory while Morph runs is picked up without a restart.
  If the view does not appear in the switcher, restart Morph.
- `log.info(...)` and `print(...)` go to the diagnostics drawer, not the
  terminal. Use them to inspect values.

## Permissions

A user plugin that declares `permissions = ["hidden_entries"]` (needed for
`git.status`, or to list dotfiles) starts without the grant. Grant it from the
plugin list in the Assistant panel (toolbar Assistant button or Ctrl+Shift+A,
then the **Plugin** mode): the plugin's row says `Asks to: …` with a **Grant**
button, and **Revoke** once granted. Revoking drops the plugin's scrape cache.

Grants are stored in `<data dir>/morph/plugin-grants.json`
(`~/.local/share/morph/` on Linux, `%APPDATA%\morph\` on Windows):

```json
{
  "version": 1,
  "grants": [
    { "plugin": "project", "permission": "hidden_entries", "source": "user", "granted_at_ms": 1796305240456 }
  ]
}
```

Without the grant, `include_hidden = true` and calls on hidden entries return
`nil, { code = "NotGranted" }`, and `git.status` reports `is_repo = false`.

## Read diagnostics like the host

| Message shape | Meaning |
|---|---|
| `unknown Element type "x"` | Typo in `ui.x` or a hand-built `type`; the whole definition is rejected |
| `property \`gap\` is not a Space token: "huge"` | A token outside its set on a primitive; rejected |
| `unknown key` / `UnknownKey` warning | Property not accepted by that element; ignored |
| `a Definition may hold at most one template Element` | Two templates; rejected |
| `a container needs exactly one child` | Wrap several children in a `column` or `row` |
| `NotAvailable` | An API called in a phase that does not allow it |
| `The view is too large to draw` | Over 5,000 nodes or depth 32 |
| Budget breach in `render`/`update` | More than 50 ms of Lua work; move work to a scraper or `init` |
| `` `wants` failed, breached its budget or returned a non-boolean `` | `wants` must return `true` or `false` cheaply |

## Cross-platform

Plugins never see paths: every file is a session id, so the same plugin runs
unchanged on Linux and Windows. Do not parse `ctx.location.display_path`; it
is for display. Paths inside scraped data (such as `git.status` changes) use
`/`. `entry.mode`, `owner` and `group` are nil on Windows; `system` and
`archive` are nil on Linux. `host.platform` and `ctx.platform` say which.
