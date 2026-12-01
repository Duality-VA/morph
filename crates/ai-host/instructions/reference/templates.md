# Templates

A template is a top-level `ui.*` container that draws entries. In `render`,
return one of:

```lua
ui.table {
  columns = {
    { label = "Name", field = "name", width = 240 },
    { label = "Size", field = "size", align = "end" },
  },
}

ui.tree {
  columns = { { label = "Name", field = "name" } },
}

ui.grid {
  title = "fields.title",
  image = "fields.poster",
  tile_size = "medium",
}
```

- `columns` lists `{ label, field, width, align }`.
- `field` is a built-in entry field (`name`, `size`, `modified`, `created`,
  `kind`, `ext`) or a scraped field (`fields.<name>`).
- `grid` shows `title` as the tile caption and `image` in the image slot when
  the checkpoint that adds images is present.
- `sort` and `group_by` are host-built; the model sets them on the template and
  must not sort inside Lua.
