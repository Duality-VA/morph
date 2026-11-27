# View Specification — Window Frame, Templates, and Primitives

**Status:** Draft v0.1  
**Scope:** `view-host`, the new `view-model` crate, design tokens, and the fixed window frame  
**Platforms:** Linux and Windows  
**Last updated:** 2026-11-27

---

## 1. Purpose

This spec defines everything Morph draws. The window has two zones:

1. **The frame**: toolbar, path bar, places sidebar, status bar, dialogs. It is
   fixed, host-owned, and identical whatever view is active. It is what makes
   Morph recognisably a file explorer.
2. **The view area**: the region where the active plugin presents the folder.
   The plugin chooses what goes there, but only from the **templates** and
   **primitives** defined here, styled with the **tokens** defined here. That is
   how every view keeps one design language.

What a plugin may do with the view area is in [`plugin.md`](plugin.md). The data
under it is in [`engine.md`](engine.md). Wiring all three together (the app
state, the clipboard, settings storage, launching files) belongs to the
Integration epic.

## 2. Scope

### In scope

- The frame: layout, every region, dialogs, notifications, keyboard shortcuts
- Design tokens (colour, type, spacing, radius, icons) and user display settings
- The view-area states the host owns: loading, empty, error, failed view, no views
- Templates: table, tree, grid
- Primitives: the building blocks plugins assemble
- The `ViewNode` schema, shared through the `view-model` crate
- Rendering performance for large folders

### Out of scope (v1)

- Plugins changing the frame, adding toolbar buttons, or binding keys
- Raw colours, pixel sizes, or fonts from plugins
- Drag and drop, tabs, split panes, multiple windows
- Inline file previews beyond what a plugin builds from primitives
- Accessibility beyond full keyboard operation and token-level contrast (§12)

## 3. Design language

### 3.1 Tokens

All styling goes through named tokens. The frame uses them directly; plugins
name them (`tone = "muted"`) and never see the values.

| Group | Tokens | Values |
|---|---|---|
| Colour (semantic) | `background`, `surface`, `surface_alt`, `border`, `text`, `text_muted`, `accent`, `on_accent`, `selection`, `on_selection`, `danger`, `warning`, `success` | Light and dark palettes in `assets/themes/light.toml` and `dark.toml` |
| Tone (for plugins) | `default`, `muted`, `accent`, `danger`, `warning`, `success` | Map to the colours above |
| Text size | `xs` 11, `sm` 12, `md` 13 (base), `lg` 15, `xl` 18 | Logical pixels at 100 %, rounded half up; each is multiplied by the font-scale setting; line height is 1.3× |
| Weight | `regular`, `bold` | |
| Spacing | `xs` 4, `sm` 8, `md` 12, `lg` 16, `xl` 24 | Pixels, on a 4 px grid |
| Radius | `sm` 4, `md` 6 | Pixels |
| Row height | compact 24, comfortable 32 | Pixels, from the density setting |

The light and dark palette values are:

| Token | Light | Dark |
|---|---|---|
| `background` | `#FFFFFF` | `#17191C` |
| `surface` | `#F5F6F8` | `#1F2226` |
| `surface_alt` | `#E8EBEF` | `#2B2F35` |
| `border` | `#D0D4DB` | `#3A3F46` |
| `text` | `#1B1F24` | `#E6E8EB` |
| `text_muted` | `#596170` | `#A3AAB5` |
| `accent` | `#1F5FBF` | `#6EA8FE` |
| `on_accent` | `#FFFFFF` | `#0B1220` |
| `selection` | `#D3E3FA` | `#1E3A5F` |
| `on_selection` | `#0B1F3F` | `#E6EEF9` |
| `danger` | `#B42318` | `#F97066` |
| `warning` | `#8A5300` | `#F5B83D` |
| `success` | `#1A7431` | `#47CD89` |

Text sizes scale as `(base × percent + 50) / 100`; spacing, radius, row heights
and frame metrics do not scale.

Contrast target: WCAG 2.x AA, 4.5:1 for text tokens on every fill they use and
3:1 for the focus ring and text-field border. Dividers and disabled controls are
exempt.

**Font.** Inter 4.1, static Regular and Bold TTFs, SIL Open Font License 1.1,
bundled under `assets/fonts/Inter/` with the licence as `OFL.txt`.

**Icons.** Tabler Icons 3.53.0, outline style, MIT, bundled under
`assets/icons/`; the frame and plugins use the same icons by name (§5.3).

### 3.2 User display settings

| Setting | Values | Default |
|---|---|---|
| Theme | `system`, `light`, `dark` | `system` where the platform theme can be detected, else `light` |
| Font scale | 90 % – 130 % in steps of 10 | 100 % |
| Density | `compact`, `comfortable` | `comfortable` |
| Show hidden files | on / off | off |
| Sidebar width | 160 – 360 px, by dragging the divider | 220 px |

Settings apply immediately to the frame and the view area without reloading any
plugin. They are stored by the shell (Integration).

The theme, font scale and density are edited in a popover opened from the
toolbar's Settings control; sidebar width is set by dragging the divider. A
`system` theme with no platform preference resolves to light. The frame holds and
toggles show-hidden and sends `ShowHiddenChanged`; the host applies it to listings
and stores it (Integration).

**Theme packages (Should).** A plugin directory may contain a data-only
`theme.toml` that overrides colour tokens, the default font scale, and density.
The user picks at most one active theme. The host clamps every value to the
ranges above; layout and positions do not change. No Lua runs for a theme.

## 4. The frame

```text
┌────────────────────────────────────────────────────────────────────────┐
│ ← → ↑ ⟳ │ ＋Folder │ ✂ Cut ⧉ Copy 📋 Paste │ ✎ Rename 🗑 Delete │ View ▾ 👁 ⚙ │  toolbar     44 px
├────────────────────────────────────────────────────────────────────────┤
│ Home › projects › morph › docs                          [ Filter…   ] │  path bar    36 px
├──────────────┬─────────────────────────────────────────────────────────┤
│ PLACES       │                                                         │
│  ⌂ Home      │                                                         │
│ DEVICES      │                 VIEW AREA (§5–§7)                       │
│  🖴 /         │                                                         │
│  🖴 C:  Data  │                                                         │
│  🖫 USB       │                                                         │
├──────────────┴─────────────────────────────────────────────────────────┤
│ 42 items · 3 selected · 12.4 MB         Copying 3 items 45 % ✕  ● Live │  status bar  28 px
└────────────────────────────────────────────────────────────────────────┘
  sidebar 220 px                                    minimum window 900 × 560
```

The toolbar is 44 logical pixels high, the path bar 36 and the status bar 28.
The default window is 1200 × 760; the minimum is 900 × 560. These frame metrics
do not scale; the density setting changes row heights only.

### 4.1 Toolbar

| Group | Controls | Enabled when |
|---|---|---|
| Navigation | Back, Forward, Up, Refresh | Back/Forward: history exists. Up: not at a root |
| Create | New folder | The location is writable (not known to be read-only) |
| Clipboard | Cut, Copy, Paste | Cut/Copy: ≥ 1 selected. Paste: Morph's clipboard is not empty |
| Organise | Rename, Delete | Rename: exactly 1 selected. Delete: ≥ 1 selected |
| View | View switcher, Show hidden, Settings | Always |

- The **view switcher** lists the views offered for this folder, highest score
  first (`plugin.md` §8), each with its icon and title. The active view is checked.
- Every button has a tooltip naming its keyboard shortcut (§4.7).
- Disabled buttons stay visible, so the toolbar never shifts.
- With no location yet, Up, Refresh and New folder are disabled.
- When the labelled controls do not fit, every label drops together to icon-only;
  icons and tooltips remain.
- Delete is Trash. Permanent delete is Shift+Delete only.
- The host owns the navigable history; Back and Forward follow it.

### 4.2 Path bar

- **Breadcrumbs** from the root of the location to the folder itself. A path
  under the home directory starts at "Home"
  (`/home/ana/projects` → `Home › projects`). Each segment navigates when clicked.
- When segments do not fit, the middle ones collapse into a `…` menu. The first
  and the last two segments always stay visible.
- Clicking blank space in the bar, or Ctrl+L, turns it into a text field with
  the full path. Enter navigates; a path that does not exist or is not a folder
  shows an inline error and keeps the text; Esc restores the breadcrumbs.
- The **filter field** at the right narrows the current location by
  case-insensitive substring match on the name. It is host-owned and applies to
  every view: the host filters entries before they reach the plugin, without
  listing the folder again. Navigating clears it.
- Collapse hides the smallest leftmost middle range that makes the rest fit; the
  first crumb and the last two always stay. A crumb's width is estimated as
  characters × 0.58 × text size + 16 px padding, plus 20 px for the Home or root
  icon.
- The first crumb is `/`, `C:` or `\\server\share`. A leading `\\?\` is dropped
  and `\\?\UNC\` becomes `\\`.
- The filter trims the query and compares per-character lowercase substrings; an
  empty trimmed query matches everything.

### 4.3 Places sidebar

| Section | Content | Source |
|---|---|---|
| Places | Home | `roots()` entries of kind `Home` |
| Devices | `/` and mounted filesystems on Linux; drive letters with volume labels on Windows; removable and network roots with their own icons | Every other `roots()` entry, in the engine's order |

- The place containing the current location (longest matching prefix) is highlighted.
- Clicking a place navigates to it.
- Roots are re-read when the window regains focus, so a USB drive plugged in
  meanwhile appears (Should: re-read every 5 s).
- Pinned folders are out of scope for v1.

### 4.4 Status bar

| Position | Content |
|---|---|
| Left | `42 items` (after the hidden and filter rules); with a selection, `3 selected · 12.4 MB`. Size sums the selected **files**; selected folders are counted by name (`· 2 folders`), not sized, because sizing a folder means reading everything inside it |
| Right | Operation progress with Cancel (§4.5) · scrape progress (`Reading notes 120 / 400`) · plugin issues badge (`2 issues`, opens the diagnostics panel) · watch state (`● Live`, or `Not live` with a tooltip when watching is unsupported for the location) |

The left text starts with `count(item_count, "item")`. With a selection it appends
` · N selected`, then the selected files' size when files are selected, then
` · count(folders, "folder")` when folders are selected. Operation progress uses
floor(bytes_done × 100 / bytes_total), or floor(items_done × 100 / items_total)
when bytes total is zero, clamped to 0–100 and omitted when both totals are zero;
` · +N queued` follows it. The Retry control also cites `plugin.md` §15.

**Diagnostics panel.** A drawer that slides up over the bottom 40 % of the view
area. It draws at most the 500 newest rows and says `<k> older diagnostics not
shown` when more exist; messages longer than 1,000 characters are cut for
layout, with the full text kept in the row. Rows show plugin, view, phase,
message, and time, newest first, with ties broken by later arrival first. Above
the rows sits one `Retry <plugin>` button per distinct plugin, in the order of
each plugin's newest row; the buttons reload the plugin (`plugin.md` §13). With
no rows the drawer says `No diagnostics`.

### 4.5 File operations in the frame

| Command | Shortcut | Behaviour |
|---|---|---|
| New folder | Ctrl+Shift+N | Dialog with a name field, prefilled `New folder` (or `New folder (2)`, …, if taken). Name errors show inline |
| Rename | F2 | Dialog with the current name, the part before the extension preselected. Errors show inline, using the engine's `NameRule` as the message ("Names can't contain `:` on Windows") |
| Copy / Cut | Ctrl+C / Ctrl+X | Put the selection on **Morph's own clipboard**. Cut entries are drawn dimmed until pasted or the clipboard changes. The system clipboard is not used in v1 |
| Paste | Ctrl+V | Copy or move the clipboard into the current location, with "keep both" naming. A cut clipboard is cleared after a successful move. The pasted entries become the selection |
| Delete | Delete | Move the selection to the Trash with **no confirmation**, then a notification: `Moved 3 items to Trash` |
| Delete permanently | Shift+Delete | Confirmation dialog naming the count and the first names; the confirm button uses the `danger` tone |
| Delete where there is no Trash | Delete | The engine returns `Unsupported("trash")`; a confirmation offers a permanent delete instead |

- **One operation at a time.** Further requests queue; the status bar shows
  `+1 queued`. Progress shows the kind, the item count, a percentage from bytes,
  and Cancel.
- **Result notification.** The text is `<verb> <count(completed, "item")>`,
  with ` to Trash` for the Trash kind, then `, <f> failed`, `, <s> skipped` and
  `, cancelled` in that order when they apply. The tone is `success` when
  nothing failed, was skipped or was cancelled, `danger` when nothing completed
  and at least one failed, and `warning` otherwise. A Details button lists each
  failed and then each skipped path with its short reason.
- **Wording.** Name errors use the dialog's own table: `Enter a name`,
  `"." and ".." can't be used as names`, `Names can't contain "/"` (or
  `Names can't contain "/" or "\"` on Windows), `Names can't contain a NUL
  character`, `Names can't contain "c" on Windows` (a control character shown
  as `U+00XX`), `This name is reserved by Windows`, `Names can't end with a dot
  or a space on Windows`, `This name is too long`, and `This name can't be
  used` for later rules. `AlreadyExists` shows `An item with this name already
  exists`; other errors use the short-reason table (`It no longer exists`,
  `Permission denied`, `The disk is full`, …). No message contains a path or the
  engine's raw error text.
- **Keyboard.** Enter confirms every dialog, including the permanent delete; Esc
  cancels. A rename submitted with trimmed text equal to the current name
  closes without a request.
- Notifications stack at the bottom right above the status bar: at most 5 at
  once, oldest first, each with a close button, and they close after 5 s unless
  they hold a Details button. Adding a sixth removes the oldest notification
  without details, or the oldest when every one has details. Details expand
  inline in a scrollable area at most 240 px high.
- While a dialog is open, the frame and the view ignore input except the dialog.

### 4.6 Context menu (Should)

Right-clicking an entry or empty space opens a host menu: Open, Cut, Copy, Paste,
Rename, Delete, New folder, with the same enablement as the toolbar. Templates
report the click; plugins cannot add entries in v1.

### 4.7 Keyboard

**Frame shortcuts.** These work whatever has focus, except inside a text field,
where text editing keys win.

| # | Keys | Action | Inside a text field | Repeats |
|---|---|---|---|---|
| 1 | Alt+Left | Back | Fires | yes |
| 2 | Alt+Right | Forward | Fires | yes |
| 3 | Alt+Up | Up | Fires | yes |
| 4 | Backspace | Up | Text wins | yes |
| 5 | F5 | Refresh | Fires | no |
| 6 | Ctrl+L | Edit path | Fires | no |
| 7 | Ctrl+F | Focus filter | Fires | no |
| 8 | Ctrl+H | Show / hide hidden | Fires | no |
| 9 | Ctrl+A | Select all entries | Text wins | no |
| 10 | Ctrl+C | Copy | Text wins | no |
| 11 | Ctrl+X | Cut | Text wins | no |
| 12 | Ctrl+V | Paste | Text wins | no |
| 13 | F2 | Rename | Text wins | no |
| 14 | Delete | Trash | Text wins | no |
| 15 | Shift+Delete | Delete permanently | Text wins | no |
| 16 | Ctrl+Shift+N | New folder | Fires | no |
| 17 | Esc | Esc cascade | Fires | no |
| 18 | Tab | Focus next region | Fires (leaves the field) | yes |
| 19 | Shift+Tab | Focus previous region | Fires | yes |

Matching is exact on the key and all four modifiers (Ctrl, Alt, Shift and the
logo/Windows key). Character keys use Iced's logical key, lowercased. Selection
and clipboard commands never fire while a text field has focus; navigation and
frame-wide commands do. Auto-repeat applies only to the navigation and Tab rows.

Esc closes the open popover, else cancels path editing, else clears the filter,
else clears the selection. Tab cycles Sidebar → Path bar → View area → Sidebar
and leaves a focused text field; the focused region also follows path-bar presses
and uncaptured presses in the sidebar or view area. When a text-wins key is not
captured, the shell asks whether the filter (and the path editor, when active)
has focus; no answer means a text field is considered focused.

**Template keys** (§6.1) work inside the view area.

## 5. The view area

### 5.1 Bounds

- Plugin content is clipped to the view area. A plugin cannot draw over the
  frame, open dialogs, or show notifications.
- If the definition is taller than the area on its main axis, the outer element
  must be a scrollable or a template, which scroll themselves. Otherwise the
  content is clipped and a diagnostic suggests a scrollable. The diagnostic is
  produced at most once per Definition; it appears again only after a Definition
  whose content fits. Content that is only wider than the area is compressed or
  clipped without a diagnostic: wrapped text already fits by wrapping, and a
  bounded width would unwrap it, so the host cannot tell squeezing a fixed-width
  row from a wrapping one.

### 5.2 Host-owned states

These replace the plugin's content, so they look the same in every view:

| State | When | Shows |
|---|---|---|
| Loading | No page of the location has arrived yet, after 150 ms | A spinner. Before 150 ms nothing changes, so fast folders do not flicker |
| Empty | The location has no entries after the hidden and filter rules | `This folder is empty`, or `No items match "rep"` with a Clear filter button |
| Cannot open | Listing failed | The reason in plain words: `You don't have permission to open this folder`, `This folder no longer exists` (then navigate to the nearest existing parent), `The device is not ready` |
| View failed | `init`, `render`, or `update` raised or broke a budget | A card: plugin and view name, a one-line reason, **Retry** (reloads the plugin), **Use default explorer**, **Details** (opens the diagnostics panel) |
| No views | No view scores above 0, or no plugins loaded | `No views available for this folder`, with a link to the plugin directory's location |

States resolve as a pure function of the listing phase, the active view, the
visible count, the filter and the current instant, checking these rules in
order: Cannot open; Blank while a pending listing is under 150 ms; Loading from
150 ms; View failed; No views; No matches; Empty; Content. `Empty` and
`No matches` wait for a **complete** listing, so an empty first page cannot
flash before later pages arrive. The loading indicator may be static in v1;
animation is integration polish.

While pages are still arriving (`data.loading`), the plugin's content is shown
with a thin, two-pixel accent progress line at the top of the view area.

### 5.3 Icons for entries

The host chooses an entry's icon from its kind and extension, so every view
agrees on what a PDF looks like:

| Icon name | Used for |
|---|---|
| `folder`, `folder-open` | Directories (open: expanded in a tree) |
| `file` | Anything unrecognised |
| `link` | Links, as an overlay on the target kind when known |
| `image`, `video`, `audio`, `archive`, `code`, `document`, `spreadsheet`, `presentation`, `pdf`, `note`, `text` | By extension, from a table in `view-host` |
| `drive`, `removable`, `network`, `home` | Places |

Plugins can name any of these icons plus the frame's UI icons (`search`,
`star`, `tag`, `calendar`, `chevron-*`, …). `view-model::IconName` is the closed
set of 45 names; `assets/icons/manifest.toml` maps each to its Tabler source.

## 6. Templates

Templates are what make a view feel like a real file explorer: native
selection, keyboard navigation, sorting, and smooth scrolling over any number of
entries. A plugin configures one; the host does the work.

### 6.1 Shared behaviour

**Data binding.** A template shows the location's entries (and, for a tree,
expanded children) straight from host state. The plugin passes configuration,
never rows, so a 10,000-entry folder costs the plugin nothing per entry.

**Field references.** Strings naming what to show: `name`, `size`, `modified`,
`created`, `kind`, `ext`, or `fields.<name>` for a scraped field, where `<name>`
matches `[a-z][a-z0-9_]*` and is at most 64 bytes. Values are
formatted by type: sizes like `fmt.size`, times like `fmt.date`, lists as tags,
booleans as a check mark. A missing scraped value shows nothing, not an error.

**Sorting.**

- Folders come first unless the plugin sets `folders_first = false`.
- Names sort in natural order, case-insensitively: `file2` before `file10`,
  `Apple` next to `apple`.
- Ties break by name, then by id, so the order is deterministic and never
  depends on the order the OS listed entries in (engine D5).
- The table and tree sort by clicking a column header; clicking again reverses.
  The plugin sets the initial `sort = { by = "modified", dir = "desc" }`.
- Sorting a scraped field puts unscraped entries last.

**Selection.**

| Gesture | Effect |
|---|---|
| Click | Select only this entry |
| Ctrl+click | Toggle this entry |
| Shift+click | Select the range from the anchor, in display order |
| Click empty space | Clear the selection |
| Double-click, Enter | `host.open` on the focused entry |
| ↑ ↓ (and ← → in a grid) | Move focus and select |
| Shift+arrow | Extend the range |
| Ctrl+arrow, then Ctrl+Space | Move focus without selecting, then toggle |
| Home / End, PgUp / PgDn | Jump |
| Typing letters | Type-ahead: focus the next entry whose name starts with the typed text; the text resets after 1 s without typing |

The template reports every change to the host, which owns the selection
(`plugin.md` §4). When a watch event removes an entry, it leaves the selection;
a renamed entry stays selected (engine `Renamed`).

**Virtualisation.** Rows (or tiles) have a fixed height from the density
setting. Only the visible rows plus 10 above and below are built, with spacers
standing in for the rest, so scrolling cost depends on the window size, not the
folder size.

**State the host keeps per view instance:** sort, scroll offset, focused entry,
anchor, and expanded folders. It survives re-renders and plugin reloads, and is
discarded when the user navigates away.

### 6.2 Table

```lua
ui.table {
    columns = {
        { field = "name" },                                  -- always first; shows the icon
        { field = "fields.title", label = "Title", width = 3 },
        { field = "size", align = "end" },
        { field = "modified" },
    },
    sort = { by = "name", dir = "asc" },
    groups = nil,                                            -- §6.4
}
```

- `columns` defaults to name, size, kind, modified. `width` is a relative
  weight (default 1; name defaults to 3). `label` defaults to the field's name.
- The header stays visible while scrolling.
- Column resizing by dragging is a Should.

### 6.3 Tree

`ui.tree` takes the same properties as a table. The first column is indented by
depth and has an expand chevron on folders.

- → expands, ← collapses or moves to the parent; clicking the chevron toggles.
- Expanding lists the child folder through the host, paged, with the hidden and
  filter rules applied. The children appear in `data.children` for the plugin and
  are scraped like other entries.
- Up to 16 levels deep.
- v1 watches only the location itself. Expanded subfolders refresh on F5 or when
  collapsed and expanded again. Watching expanded folders, up to 16, is a Should.

### 6.4 Grid

```lua
ui.grid {
    title = "name",                  -- field reference
    subtitle = "fields.excerpt",     -- optional
    badges = "fields.tags",          -- optional list field
    tile = "md",                     -- sm | md | lg
    sort = { by = "name", dir = "asc" },
    groups = {
        { id = "rust", title = "rust", ids = { "e1", "e7" } },
        { id = "lua",  title = "lua",  ids = { "e2" } },
    },
}
```

- Tiles show the entry icon, the title, and optional subtitle and badges.
- **Thumbnails (Should).** For image files, a thumbnail replaces the icon. The
  host decodes files up to 20 MiB off the UI thread, scales them to 256 px, and
  caches them in memory.

**Groups** apply to the table, tree (top level only), and grid:

- Groups render in the order given, each with a header showing its title and count.
- Within a group, the template's sort applies.
- Ids the host does not know are ignored. An id in two groups appears in the
  first only, with a diagnostic.
- **Every entry appears.** Entries that are in no group are collected into a
  trailing `Other` group. A plugin bug can misplace an entry, but it cannot make
  it invisible.
- Empty groups are not shown.

## 7. Primitives

Primitives let a plugin build its own layout around, or instead of, a template.

| Category | Primitive | Key properties |
|---|---|---|
| Layout | `column`, `row` | `gap`, `align`, `padding`, children |
| | `container` | `padding`, `tone` (`surface`, `raised`, `none`, a `SurfaceTone`), `border` (bool), one child |
| | `scrollable` | `id`, `direction` (`vertical`, `horizontal`), one child |
| | `spacer` | `grow` (bool) |
| | `divider` | — |
| Content | `text` | `value`, `size`, `tone`, `weight`, `wrap` |
| | `icon` | `name`, `tone`, `size` |
| | `badge` | `label`, `tone` |
| | `progress` | `value` 0–1, `tone`. Doubles as a bar in charts such as `timeline`'s density bars |
| | `image` (Should) | `entry` (id), `size`: an image file shown through the thumbnail path |
| Input | `button` | `label`, `icon`, `style` (`primary`, `secondary`, `ghost`), `on_press` |
| | `input` | `id`, `value`, `placeholder`, `on_change`, `on_submit` |
| | `toggle` | `id`, `label`, `value`, `on_toggle` |
| | `select` | `id`, `options`, `value`, `on_select` |
| | `tooltip` (Should) | `text`, one child |
| Templates | `table`, `tree`, `grid` | §6 |

A container's `tone` is `SurfaceTone` (`surface`, `raised`, `none`), a different
set from the text and icon `Tone` values (`default`, `muted`, `accent`, `danger`,
`warning`, `success`).

- `on_*` properties take an **action table** (`plugin.md` §10.2). For `input`,
  `toggle`, and `select`, the host adds the new `value` to a copy of the action
  before delivering it.
- An element with an `id` keeps its focus, cursor, and scroll position across
  re-renders while the id stays at the same position in the tree. Widget ids are
  `morph.view.<id>`, so frame and view ids never collide. Ids are unique within
  a definition; the first occurrence in depth-first order owns an id, later
  duplicates draw without it and produce one diagnostic per duplicated id.
- When an id moves to a different position, the host restores it: a focused
  input is focused again with its cursor at the end, and a scrollable returns to
  its last recorded offset. A scrollable that reappears after being absent also
  returns to its recorded offset. Starting a new location or view forgets every
  offset and the focused input.
- **Drafts.** For `input`, `toggle`, and `select`, the host shows the value the
  user produced until the plugin catches up. A Definition value equal to the
  draft drops the draft; a stale echo of a value the host emitted since the
  draft began keeps it; a value equal to the previous Definition keeps it too
  (the plugin ignored the input); any other value wins and drops the draft. For
  `select`, an absent value never equals a chosen option, so a plugin that
  clears its select wins. At most 32 emitted values are remembered per draft.
- A non-growing `spacer` takes the `md` spacing along its parent's main axis and
  zero across it (both axes when the parent is neither a row nor a column).
  `progress` with tone `default` draws in `accent`.
- Budgets: 5,000 nodes, depth 32, 4 KiB per text value (`plugin.md` §14). A
  Definition over either limit is not rendered: it resolves **View failed** with
  `The view is too large to draw` and produces one diagnostic naming the limit.
- An element the renderer cannot honour exactly (a property combination with no
  Iced equivalent) renders as the nearest supported form and produces a
  diagnostic naming the substitution:

  | Requested | Drawn | Why |
  |---|---|---|
  | `button` with neither `label` nor `icon` | A button with an empty label at the standard height | Iced has no content-less button with a hit area |
  | `select` whose `value` matches no option | The select with nothing chosen | `pick_list` can only show an option it has |
  | `spacer { grow = true }` on an enclosing `scrollable`'s scroll axis | Zero size on that axis | A scroll axis is unbounded, so there is nothing to fill |
  | `text { wrap = true }` inside a horizontal `scrollable` | One line | Width is unbounded, so there is no wrap point |

## 8. Rendering architecture

```text
plugin-host ── ViewNode tree ──▶ view-host ── iced::Element ──▶ window
     ▲                              │
     └────────── Action ────────────┘
                 (via the app)
```

- **`view-model` crate (new).** Pure data, with no Iced and no Lua: `ViewNode`,
  template specs, field references, tokens, `Action`, selection types, the shared
  formatters and the host-owned name filter. `plugin-host` builds these types from
  Lua; `view-host` renders them. `view-model` depends on no workspace crate, Iced,
  Lua or `tokio`; `view-host` depends on it, and `plugin-host` may depend on it
  once MOR-21 adds that edge. Neither host depends on the other, so
  `plugin-host` builds without Iced and `view-host` builds without Lua. The
  dependency direction from `tech.md` holds: `app` → `view-host` / `plugin-host`
  → `engine-core`, with `view-host` → `view-model`. The dependency-direction test
  enforces this. This spec is the "spec that names it" required by
  `structure.md`.
- **`view-host`** exposes the frame and the view area as functions from app
  state to `iced::Element`. It does no I/O. Themes are embedded with
  `include_str!` and parsed once at startup; long work (listing, scraping,
  thumbnails, operations) happens elsewhere and arrives as messages.
- **Last good definition.** The view area always shows the newest definition
  that passed validation. A rejected definition switches to the View failed
  state (§5.2). It is not silently ignored, so plugin authors see their errors.
- **Theme changes** re-render from the same `ViewNode` tree. Plugins are not
  called again.
- **Iced** is `iced` 0.14.0, with its default features plus `tokio` and `svg`.
  The `image` feature is deferred to V-019 (thumbnails).

### 8.1 Performance targets

| Target | Budget |
|---|---|
| First content after the first page arrives | ≤ 100 ms |
| Scrolling a 10,000-entry table | ≤ 16 ms per frame on the reference machine |
| Keystroke in the filter to updated list | Within one frame; no relisting |
| Theme or font-scale change | Within one frame |

## 9. Requirements

| ID | Requirement | Priority |
|---|---|---|
| V-001 | Frame layout with toolbar, path bar, places, view area, status bar (§4) | Must |
| V-002 | Toolbar controls with the enablement rules of §4.1 | Must |
| V-003 | Breadcrumbs with overflow and editable path (§4.2) | Must |
| V-004 | Host-owned name filter (§4.2) | Must |
| V-005 | Places sidebar from `roots()`, with current-place highlight (§4.3) | Must |
| V-006 | Status bar counts, selection size, operation progress, watch state (§4.4) | Must |
| V-007 | Diagnostics panel with Retry per plugin (§4.4) | Must |
| V-008 | Dialogs, notifications, and the operation queue for file operations (§4.5) | Must |
| V-009 | Frame keyboard shortcuts (§4.7) | Must |
| V-010 | Host-owned view-area states (§5.2) | Must |
| V-011 | Table template with sorting, selection, keyboard, type-ahead, virtualisation (§6.1–6.2) | Must |
| V-012 | Tree template (§6.3) | Must |
| V-013 | Grid template and groups with the `Other` catch-all (§6.4) | Must |
| V-014 | Primitives of §7 marked without "Should" | Must |
| V-015 | Tokens, light and dark themes, bundled font and icons (§3.1) | Must |
| V-016 | Display settings: theme, font scale, density, sidebar width (§3.2) | Must |
| V-017 | `view-model` crate shared by both hosts (§8) | Must |
| V-018 | Context menu (§4.6) | Should |
| V-019 | Thumbnails and the `image` primitive (§6.4, §7) | Should |
| V-020 | Theme packages (§3.2) | Should |
| V-021 | Column resizing; watching expanded tree folders; periodic roots refresh | Should |

## 10. Testing

| Layer | What it proves |
|---|---|
| `view-model` unit tests | Field references, token parsing, group resolution, the `Other` catch-all |
| Property tests (`proptest`) | Natural-order sorting is a total order and ties break deterministically. For any groups input, every entry appears exactly once. Virtualisation ranges never skip or duplicate a row for any scroll offset, viewport, and row count. Selection range math matches a simple model for any click sequence |
| `view-host` state tests | Toolbar enablement, breadcrumb collapse, status bar text, and the keyboard map, as pure functions of app state |
| Widget tests | Headless interaction tests using `iced_test` 0.14's `Simulator`. The frame builds at 900 × 560 in both themes and every font scale, finds Home and the status item count, and distinguishes an enabled toolbar click from a disabled one. These pass on Windows. The CI test steps set `ICED_TEST_BACKEND=tiny-skia` so the headless renderer runs without a GPU; the first CI result is recorded in the story's `tasks.md`. Pure state tests remain the primary evidence |
| Performance check | A 10,000-entry fixture: first content and scroll frame times recorded against §8.1 |

## 11. Implementation slices

| Slice | Deliverable | Depends on |
|---|---|---|
| V1 | `view-model` crate, tokens, theme files, bundled font and icons, Iced dependency and features | — |
| V2 | Frame skeleton on static data: toolbar, path bar, places, status bar, view area placeholder, keyboard map | V1 |
| V3 | Table template: binding, sorting, selection, keyboard, type-ahead, virtualisation | V1 |
| V4 | Tree and grid templates, groups | V3 |
| V5 | Primitives, id-based state preservation, substitutions | V1 |
| V6 | View-area states, dialogs, notifications, operation progress, diagnostics panel | V2 |
| V7 | Display settings | V2 |
| V8 | Shoulds: context menu, thumbnails, theme packages, column resizing | V3–V7 |

Wiring the frame to real engine data and real plugins is the Integration epic.

## 12. Decisions

| # | Decision | Rationale |
|---|---|---|
| D1 | The frame is fixed and host-owned | Every view sits in a recognisable, working file explorer, and a broken plugin cannot remove navigation |
| D2 | Plugins style by tokens only | One design language. Themes change values in one place |
| D3 | Templates are data-bound and virtualised | Large folders stay smooth, and plugins never build per-row nodes |
| D4 | At most one template per view | One owner for focus, selection gestures, and type-ahead |
| D5 | Host-owned name filter | One filter for every view, applied before data reaches the plugin, with no relisting |
| D6 | Groups always show every entry (`Other` catch-all) | A plugin bug cannot hide files |
| D7 | Delete moves to Trash without confirmation; permanent delete confirms | Matches desktop conventions, and the destructive path always asks |
| D8 | Morph's own clipboard in v1 | The system clipboard's file formats differ per OS and are a listed non-goal. Cost: no pasting into other applications |
| D9 | New `view-model` crate | Keeps Iced out of `plugin-host` and Lua out of `view-host`, so each builds and tests alone |
| D10 | Dialogs for rename and new folder, not inline editing | Simpler focus handling for the POC; inline rename can replace it later |
| D11 | Natural, case-insensitive name order with folders first | What users expect from Explorer and GNOME Files |

## 13. Open questions

- Font and icons: Inter 4.1 and Tabler Icons 3.53.0, both bundled with their
  licences.
- Windows theme detection: `iced_winit` 0.14 reads the winit system theme on
  Windows; Linux uses the default `linux-theme-detection` feature. A `system`
  theme with no preference resolves to light.
- Should Paste with exactly one folder selected paste *into* that folder?
  Explorer pastes into the current folder; v1 does the same.
- Should the status bar show the total size of the files in the folder when
  nothing is selected?

## 14. Related documents

- [Engine specification](engine.md)
- [Plugin specification](plugin.md)
- [Product steering](../../.kiro/steering/product.md)
- [Structure steering](../../.kiro/steering/structure.md)
