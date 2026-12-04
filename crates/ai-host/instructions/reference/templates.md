# Templates

A template is a top-level `ui.*` container that draws entries. In `render`,
return one of `ui.table`, `ui.tree`, `ui.grid` or `ui.cards`; a Definition may
hold one template.

```lua
ui.table {
  columns = {
    { label = "Name", field = "name", width = 3 },
    { label = "Size", field = "size", align = "end", folders = "size" },
    { label = "Items", field = "child_count", align = "end" },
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
- `rules` is a list of `{ field?, condition, tone = ..., badge = true, text = ... }`.
  Conditions: `equals`, `one_of`, `lt`, `lte`, `gt`, `gte`, `before_now`,
  `after_now`, `empty`, `contains`, plus `all`, `any` and `not` over nested
  tests. The first matching rule wins. `field` tests another field instead of
  the column's own; `text = ""` clears the cell.
- A folder's item count is `child_count`: it draws `4 items` for a folder and
  leaves a file row blank. Do not scrape for it and do not borrow the size
  column. `format = "count"` on the same field draws the bare number `4`.
- `visible = false` keeps the column for sorting but does not draw it. The
  `name` column cannot be hidden.
- `align` is `start`, `center` or `end`; the header follows it.
- `width` is a weight from 1 to 12; larger columns take more of the row.
- `folders = "count"` on a `size` column is the older spelling of the same
  Items column: folders show `1 item`, `12 items` or `10,000+ items`, and files
  stay blank. Prefer `field = "child_count"`.
- `folders = "size"` on a `size` column shows the folder's recursive size;
  files keep their own size. It uses the host's lazy folder-size cache, so no
  `fs` calls and no scraper are needed. `folders = "default"` leaves a folder
  cell empty.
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

## Conditional cells

A rule tests its own column unless it names another `field`. `kind` is
`Folder`, `File`, `Link` or `Other`. This draws a warning tone only on files,
and clears the cell for folders:

```lua
{ label = "Note", field = "fields.note",
  rules = {
    { field = "kind", equals = "File", tone = "danger" },
    { field = "kind", equals = "Folder", text = "" },
  } }
```

A rule can also use `empty`, `contains`, numeric bounds or `before_now`. Only
the first match applies, so the list is an `if` / `elseif` / `else`: put the
most specific rule first and the fallback last. The host evaluates rules, so
they cost no Lua budget.

`all`, `any` and `not` combine several tests into one condition. Each nested
test may name its own `field`; a test without one reads its parent's field:

```lua
-- A folder that has items: warn only when both tests hold.
{ label = "Items", field = "child_count",
  rules = {
    { all = {
        { field = "kind", equals = "Folder" },
        { field = "child_count", gt = 0 },
      }, tone = "success" },
    { field = "kind", equals = "File", text = "" },
  } }

-- Anything but a folder: clear it.
{ label = "Items", field = "child_count",
  rules = { { not = { field = "kind", equals = "Folder" }, text = "" } } }
```

Use `all` for AND, `any` for OR and `not` for negation; nest them up to 8 deep,
with at most 16 tests in one `all` or `any`. The same rule language works on
any column, card field or summary `where` — it is not tied to the count field.

For a whole node or a whole column, write ordinary Lua in `render`:

```lua
local columns = {
  { label = "Name", field = "name" },
  { label = "Size", field = "size", align = "end", folders = "size" },
}
if data.location.name ~= "Trash" then
  table.insert(columns, { label = "Items", field = "child_count" })
else
  table.insert(columns, { label = "Deleted at", field = "modified", format = "date" })
end
return ui.table { columns = columns }
```

`if`/`elseif`/`else` chooses what to draw; a rule chooses how one cell of a
drawn template looks. Use the first for structure, the second for cells.

## Grouping, summary and folders

- `group_by` is a field string, or `{ field = ..., bucket = "month" | "year" |
  "first_letter" | "relative_date" }`. It builds groups in ascending key order;
  entries the bucket cannot classify, and keys past the cap, go to `Other`.
  `relative_date` is for a time field and produces the Windows-style order:
  `Today`, `Yesterday`, `Earlier this week`, `Last week`, `Earlier this month`,
  `Last month`, `Earlier this year`, `A long time ago`.
- `groups` (explicit session-id groups) wins over `group_by` when both are set.
  Its order is kept exactly, which is how you give scraper-derived groups a
  custom order instead of natural text order.
- `ui.table`, `ui.grid` and `ui.cards` all take `group_by` and `groups`; a tree
  does not.
- `summary` holds at most six `{ label, aggregate, field, format, where }`
  items. `aggregate` is `count`, `sum`, `min`, `max` or `avg`; `sum`, `min`,
  `max` and `avg` need `field`. `where` is one condition in the rule form.
- `folders_first` defaults to `true`.
- A tree takes no `group_by`; a cards template takes the keys below.

## Per-entry icons

`ui.table` and `ui.tree` take an optional `icon` field. It names a scraped
`text` field whose value is a host icon name or a plugin asset:

```lua
ui.tree {
  icon = "fields.icon",
  columns = {
    { label = "Name", field = "name" },
    { label = "Size", field = "size", align = "end", folders = "size" },
  },
}
```

Fill the field in the scraper. There is no separate pattern property: `run` is
plain Lua, so `string.match` is the regex step. Match in this order — exact
name, then a name pattern, then extension — so `package.json` can be npm while
`data.json` stays json. Folders match by name, with patterns when one icon
covers a family. Compare lowercased names for case-insensitive matching:

```lua
scrape = {
  fields = { icon = "text" },
  wants = function(entry) return true end,
  run = function(entry)
    local name = string.lower(entry.name)
    local ext = string.lower(entry.ext or "")
    local exact = { ["package.json"] = "npm", ["cargo.toml"] = "rust" }
    local patterns = {
      { "^next%.", "next" },      -- next.config.mjs
      { "^readme", "readme" },    -- README.md
      { "^license", "license" },
    }
    local folders = {
      src = "folder-src", source = "folder-src",
      tests = "folder-test", docs = "folder-docs",
      [".next"] = "folder-next",
    }
    local files = {
      rs = "rust", lua = "lua", md = "markdown", toml = "toml_light",
      ts = "typescript", tsx = "react_ts",
    }
    local icon
    if entry.kind == "dir" then
      icon = folders[name]
    else
      icon = exact[name]
      for _, rule in ipairs(patterns) do
        if icon == nil and string.match(name, rule[1]) then icon = rule[2] end
      end
      icon = icon or files[ext]
    end
    return { icon = icon and ("assets/" .. icon .. ".svg") or nil }
  end,
}
```

Patterns are Lua patterns, not PCRE: `%.` is a literal dot, `^` anchors the
start, and `.-` is a non-greedy run. Prefer a small table of patterns to one
clever expression. A nil value keeps the host's normal folder or file icon.

A missing or invalid asset is a warning and the normal entry icon is used. The
same asset path may be used by `ui.icon { name = "assets/rust.svg" }`.

<!-- limit: view.summary_items -->6
<!-- limit: view.groups_max -->200

## Grid and cards

```lua
ui.grid { title = "name", subtitle = "size", badges = "ext", tile = "md" }

-- A poster wall grouped like Explorer's Date modified view.
ui.grid {
  title = "name",
  subtitle = "modified",
  group_by = { field = "modified", bucket = "relative_date" },
  sort = { by = "modified", dir = "desc" },
}

-- A wall grouped by a scraper field. Text groups use natural order; use
-- explicit `groups` when the topics need a particular order.
ui.grid {
  title = "name",
  subtitle = "fields.topic",
  group_by = "fields.topic",
  sort = { by = "name", dir = "asc" },
}
```

Any template's `groups` can be built in `render` from `data.entries`, so a
custom bucket (a topic rank, a date window, a folder rule) needs no new layout:

```lua
local groups = {}
local index = {}
for _, entry in ipairs(data.entries) do
  local topic = entry.fields.topic or "Other"
  local at = index[topic]
  if not at then
    at = #groups + 1
    index[topic] = at
    groups[at] = { id = "topic-" .. at, title = topic, ids = {} }
  end
  table.insert(groups[at].ids, entry.id)
end
return ui.grid { title = "name", groups = groups }
```

Amount ranges show the same mechanism. Empty ranges are omitted, the groups
keep this order, and entries with no amount fall into the final group:

```lua
local by_range = {}
local ranges = {}
local other = { id = "other", title = "Other", ids = {} }

for _, entry in ipairs(data.entries) do
  local amount = entry.fields.amount
  if type(amount) ~= "number" then
    table.insert(other.ids, entry.id)
  else
    local index = math.floor(amount / 50000)
    local group = by_range[index]
    if not group then
      local low = index * 50000
      group = {
        id = "amount-" .. index,
        title = fmt.money(low, "INR") .. " – " .. fmt.money(low + 49999, "INR"),
        ids = {},
      }
      by_range[index] = group
      table.insert(ranges, index)
    end
    table.insert(group.ids, entry.id)
  end
end

table.sort(ranges)
local groups = {}
for _, index in ipairs(ranges) do
  table.insert(groups, by_range[index])
end
if #other.ids > 0 then table.insert(groups, other) end

return ui.grid {
  title = "name",
  subtitle = "fields.amount",
  groups = groups,
  sort = { by = "fields.amount", dir = "asc" },
}
```

`other` may be titled `PDF` or split further by `entry.ext`; it is just another
group in the list. A grid has no per-subtitle `format` key, so for a formatted
amount expose a `text` scraper field (for example `amount_text`) and use
`subtitle = "fields.amount_text"`.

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
  title_align = "center",
  surface = "plain",
  gap = "sm",
  sort = { by = "fields.due", dir = "asc" },
}
```

`tile` is `sm`, `md`, `lg` or `xl` (`xl` gives the largest cards). `title_align`
is `start` (default), `center` or `end`. `surface` is `card` (default) or
`plain`; plain removes the background and border while keeping selection
feedback. `gap` (`xs`, `sm`, `md`, `lg`, `xl`) adds space between the poster and
the title. A card field may carry `format` and `rules`, but not a
`computed.<key>` reference. `badge` also accepts a plain field string.
`image = "entry"` draws the entry icon until thumbnails arrive.

<!-- limit: view.card_fields -->6
