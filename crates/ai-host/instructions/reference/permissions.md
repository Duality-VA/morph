# Permissions

A plugin declares capabilities in its manifest, and the user grants them to that
plugin id. The only Permission in v1 is `hidden_entries`.

```toml
permissions = ["hidden_entries"]
```

`hidden_entries` lets a plugin list and read hidden files and folders inside the
folders you open, such as `.git`. It is the description the approval cards show:

> Read hidden files and folders, such as .git, inside the folders you open

## Declaring it from a Tool

```lua
set_manifest { permissions = { "hidden_entries" } }
```

`set_manifest` refuses an unknown name and lists the known ones. It replaces
the list; `permissions = {}` declares none.

## Using it

`fs.list`, `fs.find` and `fs.stat` take `include_hidden = true`:

```lua
local page = fs.list(entry.id, { include_hidden = true, limit = 1000 })
local found = fs.find(entry.id, "config", { include_hidden = true, max_depth = 2 })
```

Without the grant the call returns `nil` and `{ code = "NotGranted" }`. Hidden
entries are flagged `hidden = true`, and their ids work with `fs.read` and
`doc.read` while the grant is in effect or the user has Show hidden on.

A hidden entry never reaches what the view draws: a `file` field that names one
is dropped while Show hidden is off, and a `ui.image` for it draws an empty box.

## What happens after asking

The user sees an approval card and decides. If a call returns `NotGranted`,
declare the permission, tell the user that Morph will ask them to allow it, and
wait. Never work around a missing permission. The grant lasts for that plugin
id on this machine, and the user can revoke it from the plugin's row.
