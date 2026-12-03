# Diagnostics

Every check returns lines in the form `<where>: <what>: <reason>`. A **warning**
does not stop the view; an **error** replaces that view with the host failure
state. Fix errors first, then warnings that change what the person sees.

## Read the shape first

- `views must be a table, got nil` — `init.lua` returned the wrong root.
  Return `{ views = { ... } }`; put the view's `id` inside an entry of that
  sequence, not at the root. See `view`.
- `views must not be empty` / `views must be a sequence with keys 1 to n` —
  the `views` table mixed named keys with entries. Keep it a plain array.
- `view N (id): key 'render' must be a function` — a required key is missing
  or misspelled. A view needs `id`, `title`, `matches`, `init` and `render`.

## Unknown properties

`<path>: '<key>': unknown property` means the key is not part of that node and
was ignored. Remove it or use the documented spelling from `primitives`:

- Layout children are positional (`ui.column { ui.text { ... } }`); a
  `children = { ... }` table is also accepted.
- `ui.text` has `value`, not `text`.
- A column has `gap`, `padding`, `align`, `width`, `height`, `align_x`,
  `align_y`, `max_width`. A container has `padding`, `tone`, `border`, `width`,
  `height`, `align_x`, `align_y`, `max_width`, `radius`.

A value outside its token set warns `a value outside its token set was ignored`
and keeps the default. Use a documented token, not a number, for `size`,
`weight`, `tone`, `padding`, `gap`, `width` and `height`.

## Icons and templates

- `view N (id): unknown icon "name"; using "views"` — pick a host icon name
  from `package`/`view`, or omit `icon`.
- `a Definition may hold at most one template Element` — a view has two
  `ui.table`/`ui.tree`/`ui.grid`/`ui.cards` nodes. Keep one template and wrap
  it in a layout.
- `a container needs exactly one child` / `a scrollable needs exactly one
  child` — give the container or scrollable one child, usually a `column`.
- `the name column cannot be hidden` — add a visible `name` column; the host
  moves or inserts it first.

## Folders and columns

- `folders` applies only to a `size` column. On any other field it warns and
  is ignored. Use `folders = "size"` for a folder's recursive size,
  `folders = "count"` for its item count.
- `field` and computed `key`/`from` are alternatives. A computed column's
  `rules` read `from`, not `field`.
- A cell rule needs exactly one condition and one effect (`tone`, `text` or
  `badge`). More than 8 rules, or more than 16 `one_of` values, drops the
  extra ones.
- `a cell rule was dropped` names a rule with no effect, no condition, more
  than one condition key, an unknown `field`, or `all`/`any`/`not` nested too
  deep. `all` and `any` hold a list of tests; `not` holds one test. A nested
  test can name its own `field`.

## Actions

- `the host action must come from its action function in the same render and
  was dropped` — build it in the render that draws the button:
  `on_press = action.open("entry", entry.id)`. Do not store it or rebuild the
  table by hand.
- `the action is over the 4,096-byte limit and was dropped` — send ids, not
  whole entries.

## Lua and budgets

- `views/x.lua:42: ...` is a Lua error at that file and line. Read the file and
  fix that statement; `validate_plugin` catches syntax and `require` errors
  before render.
- A budget diagnostic means the view was too large or too slow. The limits are
  in `budgets`; reduce nodes, depth, text, entries or `fs` calls rather than
  retrying the same shape.

## Working a loop out

1. Run `get_diagnostics`. Compare the message with the draft you just wrote.
2. Change the one line or key the message names; do not rewrite the whole file.
3. Re-run `get_diagnostics` or `validate_plugin`.
4. If the same message survives two fixes, ask `api_reference` for the topic
   it names (`view`, `templates`, `primitives`, `actions`, `fs`) and read the
   rule before editing again.
