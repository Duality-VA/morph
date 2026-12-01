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

Actions run only from a user press. A plugin cannot run one while it renders;
`action.*` outside `render` returns `nil` and a `NotAvailable` table. A payload
is at most 4 KiB; a larger one is dropped with a diagnostic.
