# Worked examples

Both plugins are real, working plugins that ship with the repository in
`plugins/` (paths below are relative to the repository root). To change one,
copy its folder to the user plugin directory under a new id, or use **Fork to
edit** in the Plugin panel. Sample data for Bills is in `examples/bills/`.

## Project (`plugins/project/`)

A software-project workspace: a folder tree with Material file icons on the
left (70%), a card on the right (30%) with the git branch, last commit, a
one-line clean or changed state, separate Tracked and Untracked lists (the
Untracked section is left out when empty), the README summary and an **Open
project** button. About and Open project always sit at the bottom; when there
are no change lists the free height goes above them and About shows up to three
README paragraphs instead of one. Colour is kept to the branch pill and the state line.

Files: `init.lua` (the view), `views/icons.lua` (name/extension → icon asset),
`views/readme.lua` (README summary parser). `plugin.toml` declares
`permissions = ["hidden_entries"]` because `git.status` reads `.git`.

**Assets.** `plugins/project/assets/` holds the SVGs from the Material Icon
Theme pack (MIT; its licence file sits beside them), each as
`assets/<name>.svg`: `folder-base`, `folder-git`, the other `folder-*` names in
`views/icons.lua`, the file-type names (`rust`, `lua`, `markdown`, `toml`, …,
`document`), and two monochrome glyphs written with `currentColor`:
`branch` and `commit`. A missing asset only warns and draws the default icon.

### Patterns

**Score by marker files.** `matches` adds points for `Cargo.toml`,
`package.json`, `README.md` and similar names in `ctx.sample`, and returns 70
at 3 points or more, else 0.

**Load once in `init`, refresh on demand.** `init` may use `fs` and `git`, so
the view reads everything up front and keeps it in state:

```lua
local function load(location_id, entries)
    local info = { git = git.status(location_id) }
    for _, e in ipairs(entries) do
        if e.kind == "file" and string.lower(e.name) == "readme.md" then
            info.readme = readme.summary(fs.read(e.id, { max_bytes = 16 * 1024 }))
            break
        end
    end
    return info
end

init = function(ctx) return { info = load(ctx.location.id, ctx.sample) } end,
update = function(state, act, data)
    if act.type == "refresh" then state.info = load(data.location.id, data.entries) end
    return state
end,
```

`render` only reads `state.info`, so it stays pure and fast.

**Template beside a card.** The root is a row split 3:2 with portions. The tree
sits in a container so it can take a portion; the card is a `card`-tone
container:

```lua
return ui.row {
    width = "fill", height = "fill", gap = "lg", padding = "sm",
    ui.container {
        width = { portion = 3 }, height = "fill",
        ui.tree {
            icon = "fields.icon",
            columns = {
                { field = "name", label = "Name", width = 5 },
                { field = "modified", label = "Modified", format = "relative", width = 2 },
            },
        },
    },
    card(state, data),   -- ui.container { tone = "card", padding = "lg", width = { portion = 2 }, height = "fill", ... }
}
```

**Per-entry icons from a scraper.** No I/O is needed: the icon follows from the
name. Every entry is wanted, and the field is a plugin asset path:

```lua
scrape = {
    version = 2,
    fields = { icon = "text" },
    wants = function(entry) return true end,
    run = function(entry) return { icon = icons.for_entry(entry) } end,
},
```

`icon = "fields.icon"` on the tree draws it in place of the host icon, also for
expanded children. Multi-colour Material SVGs keep their colours.

**One-line state.** A `check` icon and `tone = "success"` text when `g.clean`, a
`warning` icon and text with the counts when not, and muted text for "Not a git
repository". Colour is spent only here and on the branch pill, so the lists
stay quiet; only a deleted or conflicted file gets a coloured letter.

**Two scrolling sections.** Tracked and Untracked are each a `column` with a
label and count over its own `scrollable` (with an `id` so the offset survives
renders). The column takes a `height = { portion = n }` share of the card (3
for Tracked, 2 for Untracked), so the lists split the free height. Untracked is
only added to the card when `g.untracked` is non-empty. Rows are capped at 120
with an "and N more" line using the exact counts from `git.status`; each row
uses `icons.for_path(path)` to pick an asset from a `/`-separated path.

**Untracked files read like tracked ones.** `git.status` lists the files inside a
new folder (like `git status -uall`), so Untracked rows use the same
`change_row`: file icon, name, then its folder in muted text, without a status
letter. The list is bounded (`untracked_partial` says when the walk stopped
early), so the label adds "or beyond" when it did.

**Title and pill.** The title is `size = "xxl", weight = "bold"`; the branch is
an `accent`-tone container with `radius = "md"` holding a `currentColor` branch
icon with `tone = "accent"`.

**Open in the editor.** `action.open_with(data.location.id, "editor")` on a
full-width primary button. The first press asks the user to confirm.

## Bills (`plugins/bills/`, sample data in `examples/bills/`)

A folder of Excel bills shown two ways: **Bill cards** (sheet-preview cards
grouped by amount, status, category or month) and **Bill table** (every field,
sortable, with rules).

Files: `init.lua` (both views, the header, grouping) and `views/bill.lua` (the
shared scraper, rules and totals).

### Patterns

**One scraper, two views.** `views/bill.lua` exports `FIELDS`, `wants` and
`read`, and both views use the same table:

```lua
local scrape = { version = 3, fields = bill.FIELDS, wants = bill.wants, run = bill.read }
```

`bill.wants` returns a boolean: `entry.kind == "file" and (entry.ext == "xlsx" or ...)`.

**Reading a workbook with `doc.read`.** `bill.read` calls
`doc.read(entry.id, { max_rows = 80 })`, walks `sheet.tables[1].rows`, finds
labelled cells (`Invoice No`, `Due Date`, `Total`, …) case-insensitively and
takes the next non-empty cell to the right. Dates go through
`doc.parse_date`, amounts through a tolerant `number_of`. It returns `nil` for
a workbook that is not a bill, and a reduced `{ vendor, status = "Needs review" }`
when the total is missing.

**Matches by name and folder.** `bills_score` counts spreadsheets in the sample
and returns `true` when half of them are named like bills or the folder name
contains "bill"; the views turn that into 80 (cards) and 75 (table), so cards
are the default and the table is one click away.

**A bottom bar computed in `render`.** `bill.totals(data.entries, data.now)`
adds up `e.fields` (guarding `e.fields or {}`) and counts overdue bills against
`data.now`. The result is one muted line ("16 bills · ₹16,47,709.52 billed · …"),
or "Reading bills… 3 of 16" until `data.scrape.done == total`. It is the last child of the column, under the template and a divider, like a status bar, in a row
of two `container`s with `{ portion = 3 }` and `{ portion = 1 }` widths, so the
grouping select takes a quarter of the row instead of stretching across it.

**Cards with sheet previews.** `image = "entry"` makes the host draw a preview
of each workbook's first sheet; the plugin does nothing else.

```lua
local spec = {
    title = "fields.vendor", subtitle = "fields.invoice",
    image = "entry", tile = "lg",
    sort = { by = "fields.total", dir = "asc" },
    fields = {
        { field = "fields.status", label = "Status", rules = bill.STATUS_RULES },
        { field = "fields.total", label = "Amount", format = "money", currency = "INR" },
        { field = "fields.balance", label = "Balance", format = "money", currency = "INR",
          rules = bill.BALANCE_RULES },
        { field = "fields.due", label = "Due", format = "day", rules = { bill.OVERDUE_RULE } },
    },
}
```

**A select that switches grouping.** The select's `on_select = { type = "group" }`
arrives in `update` with `value` added; `update` stores it and `render` picks:

```lua
if state.grouping == "category" then
    spec.group_by = "fields.category"                         -- host-built groups
elseif state.grouping == "month" then
    spec.group_by = { field = "fields.date", bucket = "month" }
else
    spec.groups = groups_for(state.grouping, data.entries, data.now)   -- explicit, ordered groups
end
```

Explicit `groups` are used where the order matters (amount bands lowest
first, statuses in a fixed order); empty groups are left out, and unscraped
entries land in `Other`.

**Rules with a computed status, and colour used sparingly.** `STATUS_RULES`
styles the status as plain text. An `all` of `fields.due before_now` and
`fields.balance gt 0` makes it a red *Overdue* and replaces the text, even
though the workbook says "Unpaid"; every other status shows the workbook's own
word in the normal tone. (A cards `badge` is always a pill over the preview, so
the cards view lists the status as an ordinary field instead.) `OVERDUE_RULE` reuses the same test to colour a due date red,
and `BALANCE_RULES` shows `Settled` in muted text for a zero balance. A file
explorer view should be quiet: amounts and counts stay in the default tone, and
colour marks the one thing that needs attention.
