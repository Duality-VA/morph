# Templates

A template is a top-level `ui.*` container that draws entries. In `render`,
return one of `ui.table`, `ui.tree`, `ui.grid` or `ui.cards`; a Definition may
hold one template.

```lua
ui.table {
  columns = {
    { label = "Name", field = "name", width = 3 },
    { label = "Size", field = "size", align = "end", folders = "count" },
    { label = "Amount", field = "fields.amount", format = "money", currency = "EUR",
      rules = { { lt = 0, tone = "danger" } } },
  },
  sort = { by = "modified", dir = "desc" },
  group_by = { field = "modified", bucket = "month" },
  summary = {
    { label = "Items", aggregate = "count" },
    { label = "Total", aggregate = "sum", field = "fields.amount", format = "money" },
  },
  folders_first = true,
}
```

## Columns

- `field` is `name`, `size`, `modified`, `created`, `accessed`, `kind`, `ext`,
  `child_count`, `mode` (permissions such as `rwxr-xr-x`), `owner`, `group`,
  `attributes` (Windows, `RHSA`), `fields.<name>` or `computed.<key>`.
- `format` is `text`, `size`, `count`, `date`, `relative`, `number` with
  `decimals` 0 to 6, `money` with an optional three-letter `currency`, or
  `percent`. Without it, the field's default format is used.
- `rules` is a list of `{ condition, tone = ..., badge = true, text = ... }`.
  Conditions: `equals`, `one_of`, `lt`, `lte`, `gt`, `gte`, `before_now`,
  `after_now`, `empty`, `contains`. The first matching rule wins.
- `visible = false` keeps the column for sorting but does not draw it. The
  `name` column cannot be hidden.
- `folders = "count"` on a `size` column shows `1 item`, `12 items` or
  `10,000+ items` for folders.
- A column with `key` and `from` instead of `field` is a computed column: its
  rules read `from`, and `default = { text = ..., tone = ... }` is shown when no
  rule matches. `sort = { by = "computed.<key>" }` sorts by rule index, then by
  the `from` value.
- A column with `button` instead of `field` draws one button per row:
  `{ label = "Open in editor", button = { label = "Open in editor", open_with = "editor" } }`,
  `button = { label = "Launch", open_uri = "fields.uri" }`, or
  `button = { label = "Open", open = true }`. Exactly one action key is
  required. A press carries no action data: the host builds it from the column
  and that row's entry.

<!-- limit: view.rules_per_column -->8
<!-- limit: view.one_of_values -->16

## Grouping, summary and folders

- `group_by` is a field string, or `{ field = ..., bucket = "month" | "year" |
  "first_letter" }`. It builds groups in ascending key order; entries the bucket
  cannot classify, and keys past the cap, go to `Other`.
- `groups` (explicit session-id groups) wins over `group_by` when both are set.
- `summary` holds at most six `{ label, aggregate, field, format, where }`
  items. `aggregate` is `count`, `sum`, `min`, `max` or `avg`; `sum`, `min`,
  `max` and `avg` need `field`. `where` is one condition in the rule form.
- `folders_first` defaults to `true`.
- A tree takes no `group_by`; a cards template takes the keys below.

<!-- limit: view.summary_items -->6
<!-- limit: view.groups_max -->200

## Grid and cards

```lua
ui.grid { title = "name", subtitle = "size", badges = "ext", tile = "md" }

ui.cards {
  title = "fields.vendor",
  subtitle = "fields.invoice",
  fields = {
    { field = "fields.amount", label = "Amount", format = "money", currency = "EUR" },
    { field = "fields.due", label = "Due", format = "date",
      rules = { { before_now = true, tone = "danger" } } },
  },
  badge = { field = "fields.paid",
            rules = { { equals = true, text = "Paid", tone = "success" } } },
  image = "entry",
  tile = "md",
  sort = { by = "fields.due", dir = "asc" },
}
```

`tile` is `sm`, `md` or `lg`. A card field may carry `format` and `rules`, but
not a `computed.<key>` reference. `badge` also accepts a plain field string.
`image = "entry"` draws the entry icon until thumbnails arrive.

<!-- limit: view.card_fields -->6
