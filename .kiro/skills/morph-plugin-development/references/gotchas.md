# Limitations and gotchas

## Things that reject the whole definition

- An unknown element type, or a child that is not a table.
- **A second template** (`table`, `tree`, `grid`, `cards`) anywhere in the tree.
- A token outside its set on a primitive's own property: `gap = "huge"`,
  `tone = "red"`, `size = "xxxl"`, `style = "link"`.
- `ui.button { icon = "assets/x.svg" }`: buttons take host icon names only.
- A `container` or `scrollable` with zero or several children.
- A missing required property: `text.value`, `icon.name`, `badge.label`,
  `progress.value`, `input.id`, `toggle.id`/`label`, `select.id`/`options`,
  a button with neither `label` nor `icon`.
- A duplicate element `id`.
- Template structure: a bad `sort.by`, a column without `field` (and without
  `from`/`button`), a non-integer or zero column `width`, a bad column
  `align`, a bad grid `tile`, malformed explicit `groups`, an empty `columns`.
- More than 5,000 nodes, depth over 32, or a string over 4 KiB.

Rejected means the view shows the failure card until a good definition
arrives. Run `scripts/check.lua` to catch these before starting Morph.

## Things that are silently weakened (a warning only)

- Unknown properties, including misspellings (`colour`, `on_click`,
  `fieldss`). The property simply does nothing.
- Bad layout properties (`width = 300`, `max_width = "huge"`, `radius = "lg"`).
- Bad template upgrades: unknown `format`, rules with zero or two conditions,
  rules without an effect, more than 8 rules, more than 6 card fields or
  summary items, `decimals`/`currency` on the wrong format, `folders` on a
  column other than `size`, `icon` on a table that is not `fields.<name>`.
- A `select` value that matches no option.
- A `group_by` together with `groups` (`groups` wins). `group_by` on a tree is
  an unknown property.
- An unknown view icon or `ui.icon` name draws `views`. The starters' icons
  `grid`, `table` and `tree` are not host icons.

Read the diagnostics drawer after every change, not only when the view fails.

## Purity and phases

- `render` must be pure. `fs`, `doc` and `git` return `NotAvailable` there.
  Load data in `init` (fs and git, not `doc.read`), `update` or a scraper.
- Use `data.now` for time; there is no `os`. Compute thresholds from it in
  `render` (for example rule bounds `gte = data.now - week`).
- `ui.*` and `action.*` return `nil, err` outside `render`, so building
  elements in `init` or caching them in state does not work.
- Module top level (Load) cannot call `fmt`, `hash`, `zlib` or
  `doc.parse_date`. Define tables and functions there; call later.
- `update` cannot open files or navigate: actions come only from user presses.
  Host actions (`action.open`, …) must be built in the same `render` that draws
  the widget.

## Layout

- One template per definition. A second list is a primitive layout
  (`column` of `row`s) built in Lua, which costs nodes: keep it to a few hundred
  rows and cap it, as the Project example does.
- A template inside a vertical `scrollable` gets a fixed height of 24 rows
  (and 640 px wide in a horizontal one). Put the template directly in a
  `column`/`row`/`container` with `height = "fill"` instead, and scroll only
  the primitive parts.
- `width = "fill"` and portions do nothing along a scrollable's scroll axis.
- A portion works only along the parent's main axis (width in a `row`,
  height in a `column`); elsewhere it acts as `fill`.
- Content taller than the view area is clipped unless the outer element is a
  `scrollable` or a template.
- The name column is always the first column of a table or tree; the host
  moves or inserts it. It cannot be hidden.
- Templates always show every entry: entries in no group go to `Other`.

## Styling

- Tokens only: no colours, pixel sizes or fonts. Text tone and surface tone are
  different sets: `tone = "muted"` is valid on text, not on a container;
  `tone = "card"` is valid on a container, not on text.
- A plugin SVG takes the `tone` only when it uses `currentColor` or names no
  colour. A multi-colour SVG ignores the tone.

## Data

- Scraped fields arrive progressively: `e.fields.total` is nil at first.
  Guard with `local f = e.fields or {}`.
- `data` is read-only; writes may be overwritten.
- `ctx.sample` holds at most 200 entries and no fields. Base `matches` on names
  and extensions.
- `scrape.wants` must return a boolean, cheaply; `nil` counts as not wanted.
- A scraper result is cached until the file's size or modified time changes.
  Bump `scrape.version` when you change what `run` returns.
- `fs.read` defaults to 1 MiB; ask for only what you need (`max_bytes`).
- Session ids are only valid for the open folder. Do not store them across
  folders or rely on their format.

## Limits at a glance

| Limit | Value |
|---|---|
| Nodes per definition | 5,000 |
| Depth | 32 |
| String property | 4 KiB |
| Action payload | 4 KiB |
| Rules per column / card field | 8 |
| `one_of` values, `all`/`any` terms | 16 |
| Condition nesting | 8 |
| Rule effect text, summary label | 64 bytes |
| Card fields, summary items | 6 |
| `group_by` groups | 200 |
| Scraped fields per view | 16 |
| Text field / list field | 1 KiB / 32 items |
| `init`/`render`/`update` | 50 ms |
| `matches` | 10 ms, 1 M instructions |
| `scrape.run` | 20 ms, 4 MiB read per entry |
| Lua memory | 64 MiB per plugin |

## Lua 5.4 notes

- Integers and floats differ: `math.type(3) == "integer"`. Column `width` must
  be an integer; `3.0` passes, `2.5` rejects.
- A numeric `for` loop variable is a fresh local each iteration; reading or
  shadowing it is fine, but do not assign to it to change the iteration
  (it has no effect on the loop).
- `#t` is only reliable on sequences; build child lists with `table.insert`.
- `goto` and integer division `//` are available; bit operators work on
  integers.
- `string.unpack` raises on short input; wrap binary parsing in `pcall`.

- A `ui.spacer { grow = true }` takes the free space along its parent's axis, but
  only inside a `row` or `column` that itself has room: give the parent
  `width = "fill"` (row) or `height = "fill"` (column). A spacer in a shrinking
  parent has nothing to take.
