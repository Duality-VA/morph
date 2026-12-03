# ui.* elements, tokens and layout

Every `ui.<name> { ... }` call returns a plain table with `type = "<name>"`.
The host converts the tree after `render` returns. The accepted property list
for each element is `fn properties` in
`crates/plugin-host/src/convert/elements.rs`.

How the converter reacts:

- An unknown element type rejects the whole definition.
- An unknown property warns and is ignored.
- On the **primitives' own token properties** (`gap`, `padding`, `align`,
  `tone`, `size`, `weight`, `style`, `direction`, `icon` on a button) a value
  outside its token set **rejects** the definition. So does a wrong value
  type (a number for `label`) or a missing required property.
- The newer layout properties (`width`, `height`, `align_x`, `align_y`,
  `max_width`, `radius`) and the template upgrades warn and drop a bad value.
- `ui.tooltip` does not exist yet; calling it raises `ui.tooltip is not defined`.

## Element reference

Children of `column`, `row`, `container` and `scrollable` are the positional
entries of the table; a `children = { ... }` table also works.

| Element | Properties | Notes |
|---|---|---|
| `column`, `row` | `gap`, `padding`, `align`, `width`, `height`, `align_x`, `align_y`, `max_width`, `children` | `align` (start/center/end, default start) is the cross axis: horizontal in a column, vertical in a row. `align_x` on a column or `align_y` on a row replaces it (and `align` then warns) |
| `container` | `padding`, `tone`, `border`, `width`, `height`, `align_x`, `align_y`, `max_width`, `radius`, `children` | Exactly one child. `tone` is a surface tone (below), default `none`. `border = true` adds a hairline to `surface`/`raised`/`none` |
| `scrollable` | `id`, `direction`, `width`, `height`, `children` | Exactly one child. `direction` `vertical` (default) or `horizontal`. Fills its parent unless sized. Give it an `id` to keep its scroll offset across renders |
| `spacer` | `grow` | `grow = true` takes the remaining space; otherwise one `md` gap along the parent's axis. `ui.spacer()` with no table works |
| `divider` | — | A hairline. `ui.divider()` |
| `text` | `value` (required), `size`, `tone`, `weight`, `wrap`, `width`, `height` | `wrap` defaults to `true`. At most 4 KiB |
| `icon` | `name` (required), `tone`, `size` | `name` is a host icon or `assets/<name>.svg`. An unknown name warns and draws `views`. `size` uses text sizes |
| `badge` | `label` (required), `tone` | A small pill |
| `progress` | `value` (required, 0-1, clamped), `tone` | Default tone `accent` |
| `image` | `entry`, `size`, `width`, `height` | One image or spreadsheet entry by id, through the thumbnail path. `size` `sm` 64, `md` 128, `lg` 256 px box |
| `button` | `label`, `icon`, `style`, `on_press`, `width`, `height` | Needs `label` or `icon`. `icon` is a **host icon name only**; an asset path rejects the definition. `style` `primary`, `secondary` (default), `ghost` |
| `input` | `id` (required), `value`, `placeholder`, `on_change`, `on_submit` | Both actions receive `value` (the text) |
| `toggle` | `id` (required), `label` (required), `value`, `on_toggle` | `on_toggle` receives `value` (boolean) |
| `select` | `id` (required), `options` (required), `value`, `on_select` | `options = { { value = "a", label = "A" }, ... }`; `label` defaults to `value`. A `value` matching no option warns and shows nothing chosen. `on_select` receives `value` |
| `table`, `tree`, `grid`, `cards` | see [templates](templates.md) | At most one per definition |

Element `id`s are 1-64 bytes and unique within a definition (a duplicate
rejects it). An element with an `id` keeps its focus, cursor and scroll
position across renders.

## Tokens

From `crates/view-model/src/tokens.rs`.

| Token set | Values | Used by |
|---|---|---|
| Tone | `default`, `muted`, `accent`, `danger`, `warning`, `success` | `text`, `icon`, `badge`, `progress`, rule effects |
| Surface tone | `surface`, `raised`, `none`, `card`, `accent`, `success`, `warning`, `danger` | `container.tone` only |
| Text size | `xs` 11, `sm` 12, `md` 13 (default), `lg` 15, `xl` 18, `xxl` 22 px | `text.size`, `icon.size` |
| Weight | `regular` (default), `bold` | `text.weight` |
| Space | `xs` 4, `sm` 8, `md` 12, `lg` 16, `xl` 24 px | `gap`, `padding` |
| Radius | `none` 0, `sm` 4, `md` 6 px | `container.radius` |
| Max width | `sm` 320, `md` 480, `lg` 640, `xl` 960 px | `max_width` |
| Align | `start`, `center`, `end` | `align`, `align_x`, `align_y` |

Surface tones:

- `surface`: the normal panel fill. `raised`: a slightly darker fill, good for
  stat tiles. `none`: no fill (default).
- `card`: the surface fill, a hairline border, the `md` radius and a soft
  shadow. Use it for a side panel that should read as lifted off the view.
- `accent`, `success`, `warning`, `danger`: a light wash of that colour with a
  hairline of the same colour and the `md` radius. Use them for status banners
  and pills. Pair the content with the same text tone
  (`tone = "warning"` text inside a `tone = "warning"` container).

Use `xxl` bold text for a view's title, `xs` bold muted text for section labels.

## Layout properties

| Property | Values | Applies to |
|---|---|---|
| `width`, `height` | `"fill"`, `"shrink"` (default for most), `{ portion = 1..12 }` | `column`, `row`, `container`, `scrollable`, `text`, `button`, `image` |
| `max_width` | `sm`, `md`, `lg`, `xl` | `column`, `row`, `container` |
| `align_x`, `align_y` | `start`, `center`, `end` | `column`, `row`, `container` |
| `padding`, `gap` | space tokens | `column`, `row` (`gap`, `padding`); `container` (`padding`) |

- A portion shares the parent's main axis: `width = { portion = 3 }` inside a
  `row`, `height = { portion = 1 }` inside a `column`. Elsewhere it acts as
  `fill`. Two siblings with portions 3 and 2 split the row 60/40.
- `fill` on a scrollable's scroll axis becomes `shrink`, because that axis is
  unbounded.
- If the content is taller than the view area, make the outer element a
  `scrollable` or a template; otherwise it is clipped and a diagnostic suggests
  a scrollable.

## Icons

Host icon names (`crates/view-model/src/icon.rs`):

```text
folder folder-open file link image video audio archive code document
spreadsheet presentation pdf note text drive removable network home
back forward up refresh new-folder cut copy paste rename trash eye eye-off
settings assistant views rows desktop download save plugin stop search star
tag calendar chevron-down chevron-right chevron-left chevron-up close more
warning check plus history new-chat
```

There is no `grid`, `table` or `tree` icon. The shipped starters use those as
view icons; they fall back to `views` with a warning.

Plugin SVGs: `assets/<name>.svg` (path segments of ASCII letters, digits, `-`,
`_`, `.`; at most 256 KiB; must stay inside the plugin folder). They work as:

- a view's `icon` in the view table,
- `ui.icon { name = "assets/x.svg" }`,
- a per-entry icon (`icon = "fields.<name>"` on a table or tree, see
  [templates](templates.md)).

Not on `ui.button`. An SVG keeps its own colours. It takes the element's
`tone` only when it uses `currentColor` or names no colour (no `#hex` and no
`rgb(...)`). So a multi-colour icon pack such as Material Icon Theme looks
right, and a monochrome glyph written with `currentColor` follows the tone.

## Actions on widgets

`on_press`, `on_change`, `on_submit`, `on_toggle` and `on_select` take an
action table:

```lua
ui.button { label = "Refresh", icon = "refresh", on_press = { type = "refresh" } }
ui.select { id = "grouping", value = state.grouping, options = GROUPINGS,
            on_select = { type = "group" } }      -- update gets { type = "group", value = "month" }
ui.button { label = "Open", on_press = action.open(entry.id) }
```

- Values are strings, numbers, booleans and nested tables of those; 4 KiB in
  total. A larger action is dropped with a warning.
- For `input`, `toggle` and `select` the host copies the action and adds
  `value`.
- The host shows the user's typed or chosen value until the next definition
  catches up, so echo it back from state: store `action.value` in `update`
  and pass it as `value` in `render`.
- Host actions are covered in [api](api.md#action-host-actions).
