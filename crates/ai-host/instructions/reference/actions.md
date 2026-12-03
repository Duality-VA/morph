# Actions

An action is a plain table on `on_press`:

```lua
ui.button {
  label = "Open",
  on_press = action.open("entry", entry.id),
}

ui.button {
  label = "Select",
  on_press = action.select({ entry.id }),
}
```

- `action.open(kind, id)` opens an entry or a folder. `kind` is `"entry"` or
  `"folder"`.
- `action.select(ids)` replaces the selection with the listed entry ids.
- `action.open_uri(uri)` opens a link. `uri` is a string of 1 to 2,048 bytes.
- `action.open_with(id, role)` opens one entry with the user's application for
  a role. The only role in v1 is `"editor"`; `"terminal"` is refused.

Actions run only from a user press. A plugin cannot run one while it renders;
`action.*` outside `render` returns `nil` and a `NotAvailable` table. A payload
is at most 4 KiB; a larger one is dropped with a diagnostic.

## Same-render rule

The host.open_uri and host.open_with tables are accepted only when
`action.open_uri` or `action.open_with` built them in the render that draws the
widget. A table built by hand, kept from an earlier render, or returned from
`update` is dropped with "host.open_uri must come from action.open_uri in the
same render" (or the host.open_with form). Write the call in the render that
draws the button.

## Links and the allowlist

The Shell allows `steam`, `http` and `https` only. A link must be non-empty, at
most 2,048 bytes, contain no control character or whitespace, and an `http` or
`https` link needs a host. The Lua side does not check the scheme. On the first
press per plugin and scheme, Morph asks for confirmation; `Cancel` opens
nothing. A refused link records `action.open_uri: <reason>` in the plugin's
diagnostics and opens nothing.

## Opening with the user's editor

`action.open_with(entry.id, "editor")` names an entry, never a program, command
or path. The Shell resolves the user's editor, asks once per plugin and role,
and starts that one application with the entry's path as its only argument. If
no editor resolves, Morph says `No application is configured for editor` and
starts nothing.

The open folder itself is available in `render` as `data.location.id`, so a
project view can use:

```lua
ui.button {
  label = "Open project",
  on_press = action.open_with(data.location.id, "editor"),
}
```
