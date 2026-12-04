# Templates: table, tree, grid, cards

A template shows the folder's entries straight from host state. The plugin
passes configuration, never rows. Sorting, selection (click, Ctrl/Shift-click,
arrows, type-ahead), double-click/Enter to open, virtual scrolling and
host-held sort/scroll/expanded state come for free. One template per
definition.

Accepted properties (`fn properties` in `convert/elements.rs`):

| Template | Properties |
|---|---|
| `ui.table` | `columns`, `sort`, `groups`, `group_by`, `summary`, `folders_first`, `icon` |
| `ui.tree` | `columns`, `sort`, `groups`, `summary`, `folders_first`, `icon` (no `group_by`) |
| `ui.grid` | `title`, `subtitle`, `badges`, `tile`, `sort`, `groups`, `group_by`, `summary`, `folders_first` |
| `ui.cards` | `title`, `subtitle`, `fields`, `badge`, `image`, `tile`, `sort`, `group_by`, `groups`, `summary`, `folders_first` |

## Field references

Strings naming a value of each entry:

- Built-in: `name`, `size`, `modified`, `created`, `accessed`, `mode`, `owner`,
  `group`, `attributes`, `kind` (shown as `Folder`, `PDF file`, …), `ext`,
  `child_count` (a folder's item count, `…` while counting).
- `fields.<name>`: a scraped field (`<name>` matches `[a-z][a-z0-9_]*`, at most
  64 bytes). A missing value shows nothing.
- `computed.<key>`: a computed column of the same table or tree.

## Shared options

- `sort = { by = "<field ref>", dir = "asc" | "desc" }`. A bad `by` rejects the
  definition. The user's header click wins until the plugin changes `sort`.
  Missing values sort last in both directions; names sort naturally
  (`file2` before `file10`).
- `folders_first` (default `true`).
- `groups = { { id = "g1", title = "Rust", ids = { id1, id2 } }, ... }`: explicit
  groups in your order (`table`, `tree` top level, `grid`, `cards`). Entries in
  no group go to a trailing `Other` group, so no entry can disappear. An id in
  two groups shows in the first. Empty groups are hidden. `id`, `title` and
  `ids` are required.
- `group_by` (table, grid, cards): the host builds groups itself.
  - `group_by = "fields.category"`: one group per value, ascending (text in
    natural order, numbers numerically, booleans No then Yes, times by day).
  - `group_by = { field = "fields.date", bucket = "month" }`. Buckets:
    `month`, `year`, `first_letter`, `relative_date` (`Today`, `Yesterday`,
    `Earlier this week`, `Last week`, `Earlier this month`, `Last month`,
    `Earlier this year`, `A long time ago`).
  - At most 200 groups; the rest and entries without a value go to `Other`.
  - When both `groups` and `group_by` are set, `groups` wins with a warning.
- `summary`: up to 6 items in a strip above the template, over the displayed
  entries.

  ```lua
  summary = {
      { label = "Bills", aggregate = "count" },
      { label = "Billed", aggregate = "sum", field = "fields.total", format = "money", currency = "INR" },
      { label = "Overdue", aggregate = "count",
        where = { field = "fields.due", before_now = true } },
  }
  ```

  `aggregate` is `count`, `sum`, `min`, `max` or `avg`. Every aggregate except
  `count` needs `field`; a `count` with a `where` needs the `where` to name a
  `field`. `label` at most 64 bytes. `–` means no entry contributed; `…`
  while scraping.

## Table and tree

```lua
ui.table {
    columns = {
        { field = "name", label = "Bill", width = 3 },
        { field = "fields.total", label = "Amount", format = "money", currency = "INR",
          align = "end", rules = { { gte = 0, tone = "accent" } } },
        { field = "size", folders = "size" },
        { field = "modified", format = "relative" },
    },
    sort = { by = "fields.date", dir = "desc" },
    icon = "fields.icon",
}
```

Column keys: `field`, `label`, `width`, `align`, `format`, `decimals`,
`currency`, `rules`, `visible`, `folders`, plus `key`, `from`, `default` for a
computed column.

- **The name column is always first.** Without one, the host inserts a
  width-3 `name` column; a misplaced one is moved to the front. Each warns.
- No `columns` gives name, size, kind, modified. An empty list rejects.
- `width` is a relative weight, an integer 1-65,535 (default 1; name 3). Each
  column gets at least `width × 120` px. A fraction or out-of-range number
  rejects the definition.
- `align` is `start`, `center` or `end` (default `end` for `size`, `start`
  otherwise). Another value rejects.
- `visible = false` keeps the column for sorting but hides it. The name column
  cannot be hidden.
- `folders = "size"` (recursive folder size, measured lazily, `≥ 12.3 MB` when
  cut) or `folders = "count"` (`n items`). Only on the `size` column.
- `icon = "fields.<name>"` (table and tree): a per-entry icon from a scraped
  text field holding a host icon name or `assets/<name>.svg`. A missing value
  or asset keeps the normal icon. It works when the template is nested inside
  rows, columns and containers. Only `fields.*` references are accepted.

A tree has the same columns; the first is indented with an expand chevron.
Expanded folders are listed by the host and appear in `data.children`;
they are scraped like other entries. Depth goes to 16.

### Formats

`format` on a column, card field or summary item:

| Format | Shows |
|---|---|
| `text` | The plain value |
| `size` | `1.2 MB` |
| `count` | Grouped integer |
| `date` | `2026-11-04 14:05` |
| `day` | `4 Nov 2026` (date without the time) |
| `relative` | `5 minutes ago` |
| `number` | Grouped, `decimals` 0-6 (default 2) |
| `money` | Two decimals; `currency = "INR"` etc. (`$`, `€`, `£`, `¥`, `₹` with Indian grouping; other codes trail: `1,234.50 CHF`) |
| `percent` | `0.125` → `12.5%` |

Without `format`, values are shown by type (sizes like `fmt.size`, times like
`fmt.date`, lists as tags, booleans as a check mark). A format that does not
fit the value shows plain text and notes it once. `decimals` and `currency`
on another format warn and are ignored.

### Rules

`rules` is an ordered list; the **first** matching rule styles the cell
(at most 8 rules per column). Each rule has exactly one condition and at least
one effect.

```lua
rules = {
    { equals = "Paid", tone = "success", badge = true },
    { all = { { field = "fields.due", before_now = true },
              { field = "fields.balance", gt = 0 } },
      tone = "danger", badge = true, text = "Overdue" },
    { lte = 0, tone = "success", text = "Settled" },
}
```

- A rule tests its own column's value unless it names `field = "<field ref>"`.
- Conditions: `equals` (string, number or boolean), `one_of` (up to 16 values),
  `lt`, `lte`, `gt`, `gte` (numbers), `before_now`, `after_now` (time fields;
  `true` or `false`), `empty` (`true`: no value or empty text/list; `false`:
  has a value), `contains` (case-insensitive substring), and `all`, `any`
  (up to 16 nested tests) and `not` (one nested test), nested up to 8 deep.
  Nested tests are `{ field = ..., <condition> }` without effects.
- Effects: `tone` (a text tone), `badge = true` (draw as a pill), `text`
  (replace the shown text, at most 64 bytes).
- A rule with zero or two conditions, or no effect, is dropped with a warning.

### Computed columns

A column with `from` (and usually `key`) has no stored value of its own. Its
rules read `from`, and `default` (an effect table) applies when none matches.
It sorts by `(rule index, from value)`.

```lua
-- In render: thresholds come from data.now, so render stays pure.
local week = 7 * 24 * 3600 * 1000
{ key = "freshness", from = "modified", label = "Freshness",
  rules = {
      { gte = data.now - week, text = "This week", tone = "success" },
      { gte = data.now - 4 * week, text = "This month" },
  },
  default = { text = "Older", tone = "muted" } }
```

Sort by it with `sort = { by = "computed.freshness" }`. A computed column
without rules warns. A `computed.<key>` naming no computed column is dropped.
Computed references are not allowed in cards.

### Row buttons

A column may draw one small button per row instead of a value. Such a column
takes only `label` (the header, may be empty) and `button`:

```lua
{ label = "", button = { label = "Edit", open_with = "editor" } }
{ label = "", button = { label = "Website", open_uri = "fields.url" } }
{ label = "", button = { label = "Open", open = true } }
```

Exactly one of `open_with` (role `editor`), `open_uri` (a field reference
holding the URI) or `open = true`. The host builds the action from the row's
entry. Any other key drops the column.

## Grid

```lua
ui.grid { title = "name", subtitle = "fields.excerpt", badges = "fields.tags", tile = "md" }
```

- `title` (default `name`; a tile without a title value shows the name),
  `subtitle`, `badges` (a list field) are field references; an invalid one
  rejects.
- `tile`: `sm`, `md` (default), `lg` or `xl`. Another value rejects.
- Image files and spreadsheets show a thumbnail instead of the icon.

## Cards

```lua
ui.cards {
    title = "fields.vendor",                 -- default "name"
    subtitle = "fields.invoice",
    image = "entry",                         -- or "fields.<file field>"
    tile = "lg",                             -- sm | md | lg | xl
    title_align = "center",                  -- start (default) | center | end
    surface = "plain",                       -- card (default) | plain
    gap = "sm",                              -- xs | sm | md | lg | xl, image-to-title space
    badge = { field = "fields.status", rules = STATUS_RULES },   -- or "fields.status"
    fields = {                               -- up to 6 "label  value" lines
        { field = "fields.total", label = "Amount", format = "money", currency = "INR" },
        { field = "fields.due", label = "Due", format = "day" },
    },
    sort = { by = "fields.total", dir = "asc" },
    group_by = "fields.category",
}
```

- A card draws, top to bottom: the image slot with the badge over its top-right
  corner, the title, the subtitle and one line per field.
- `title_align` centres or end-aligns the title line; the default is `start`.
- `surface = "plain"` removes the card's background and border, leaving the
  content on the view surface. Selection and focus feedback still draw. The
  default `card` keeps the raised surface.
- `tile = "xl"` gives the largest cards (440 px wide, 192 px image slot at
  comfortable density); `lg` is 320 px with a 128 px slot.
- `gap` puts a space token between the image slot and the title, and grows the
  card so the title is not clipped.
- `image = "entry"` draws the entry itself through the thumbnail path: images
  (PNG, JPEG, GIF, WebP, BMP, TIFF, ICO, SVG) and spreadsheets. For `xlsx`,
  `xlsm`, `xlsb`, `xls`, `ods`, `csv` and `tsv` the host draws a preview page of
  the first sheet's first rows and columns, built off the UI thread and cached
  on disk. The plugin does nothing else.
- `image = "fields.cover"` draws a `file` field: an entry at or below the card's
  entry, found by the scraper (for example a cover image inside a folder).
- Card fields take `field`, `label`, `format` (+ `decimals`/`currency`) and
  `rules`. Bad card properties warn and drop instead of rejecting.

## Thumbnails in general

Grid tiles, cards with `image`, and `ui.image` share one thumbnail cache:
decoded off the UI thread, at most 20 MiB read per file, cached in memory and
under the data directory. A broken file draws the entry icon.
