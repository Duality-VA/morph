# View Specification — Window Frame, Templates, and Primitives

**Status:** Draft v0.1  
**Scope:** `view-host`, the new `view-model` crate, design tokens, and the fixed window frame  
**Platforms:** Linux and Windows  
**Last updated:** 2026-11-28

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
| Text size | `xs` 11, `sm` 12, `md` 13 (base), `lg` 15, `xl` 18, `xxl` 22 (a view's title) | Logical pixels at 100 %, rounded half up; each is multiplied by the font-scale setting; line height is 1.3× |
| Weight | `regular`, `bold` | |
| Spacing | `xs` 4, `sm` 8, `md` 12, `lg` 16, `xl` 24 | Pixels, on a 4 px grid |
| Radius | `none` 0, `sm` 4, `md` 6 | Pixels |
| Max width | `sm` 320, `md` 480, `lg` 640, `xl` 960 | Logical pixels, not scaled by font scale |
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
│ ← → ↑ ⟳ │ ＋Folder │ ✂ Cut ⧉ Copy 📋 Paste │ ✎ Rename 🗑 Delete │ View ▾ 👁 ⚙ ✨ Assistant │  toolbar     44 px
├────────────────────────────────────────────────────────────────────────┤
│ Home › projects › morph › docs                          [ Filter…   ] │  path bar    36 px
├──────────────┬─────────────────────────────────────────────────────────┤
│ PLACES       │                                                         │
│  ⌂ Home      │                                                         │
│ DEVICES      │                 VIEW AREA (§5–§7)                       │
│  🖴 /         │                                    ┆  ASSISTANT PANEL    │
│  🖴 C:  Data  │                                    ┆  (§4.8)             │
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
| View | View switcher, Show hidden, Settings, Assistant | Always |

- The **view switcher** lists the views offered for this folder, highest score
  first (`plugin.md` §8), each with its icon and title. The active view is checked.
- Every button has a tooltip naming its keyboard shortcut (§4.7).
- Disabled buttons stay visible, so the toolbar never shifts.
- With no location yet, Up, Refresh and New folder are disabled.
- When the labelled controls do not fit, every label drops together to icon-only;
  icons and tooltips remain.
- Delete is Trash. Permanent delete is Shift+Delete only.
- The host owns the navigable history; Back and Forward follow it.
- The **Assistant** control sits after Settings at the right end of the View
  group. Its icon is `assistant` (Tabler `sparkles`), its label is `Assistant`,
  and its tooltip names Ctrl+Shift+A. It is drawn pressed while the panel is open.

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
each plugin's newest row; the buttons reload the plugin (`plugin.md` §13). A
**Clear** button forgets every recorded diagnostic and leaves the drawer open;
new diagnostics are recorded normally afterwards. With no rows the drawer says
`No diagnostics`.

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
| 20 | Ctrl+Shift+A | Toggle the Assistant panel | Fires | no |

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

### 4.8 Assistant panel

The Assistant is a host-owned panel on the right of the body. It is not a plugin
and cannot draw outside its own rectangle.

```text
docked                                   overlay (window too narrow)
┌ sidebar ┆ view region        ┆ panel ┐ ┌ sidebar ┆ view region ┌ panel ┐ ┐
│         ┆ notifications      ┆       │ │         ┆ notifications│ 300 px│ │
│         ┆ diagnostics        ┆       │ │         ┆ diagnostics  └───────┘ │
└─────────┴────────────────────┴───────┘ └─────────┴───────────────────────┘
```

- The body is a fixed sidebar plus one responsive content slot. The panel's
  width is a stored value clamped to 300..=640; the default is 380.
- With `available = window - sidebar`, `max_docked = available - 320`. When
  `max_docked >= 300` the panel docks at `min(stored, max_docked)`; otherwise it
  overlays the view area's right side at 300 px with a token shadow on its left
  edge. Resizing recomputes the mode from the stored width, which never changes.
- The docked panel sits between the path bar and the status bar with a one-pixel
  divider and the existing six-pixel drag target. The overlay is drawn above the
  view area and below dialogs.
- Notifications are inset on the right by the rendered panel width, docked or
  overlay, so the panel never covers them. The diagnostics drawer stays clipped
  to the view region.
- Toolbar, path bar, sidebar and status-bar geometry do not change when the
  panel opens, closes or resizes. The minimum window stays 900 × 560.
- The panel is the fourth focus region. While open, Tab cycles Sidebar → Path
  bar → View area → Panel; when it closes, focus moves to the view area. Panel
  focus and a non-panel region are never both drawn active.
- Escape closes an assistant popover first, then returns History or Panel
  Settings to Chat, and otherwise does nothing. It never stops a Turn and never
  closes the panel.
- While a modal frame dialog is open, the panel emits no message.
- The panel's work is retained while it is closed: its screen, composer,
  transcript scroll anchor and expanded Steps stay allocated.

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
set; `assets/icons/manifest.toml` maps each to its Tabler source.

A plugin SVG keeps its own colours when it names them, so a multi-colour icon
pack stays recognisable; it takes the requested tone only when it is written in
`currentColor` or names no colour at all. Host icons are always tinted.

A view's `icon` may instead be an SVG in the plugin's own package, written as
`assets/<name>.svg`. The host reads it once at load, bounds it to 256 KiB, keeps
it inside the plugin directory and reports a warning with the `views` fallback
when the file is missing or not an SVG. Inline `ui.icon` nodes still take a host
icon name.

The extension table maps `png jpg jpeg gif bmp webp svg tiff ico heic` to
`image`; `mp4 mkv mov avi webm wmv flv m4v` to `video`; `mp3 wav flac ogg m4a aac
opus` to `audio`; `zip tar gz bz2 xz 7z rar zst` to `archive`; source and config
extensions to `code`; `doc docx odt rtf` to `document`; `xls xlsx ods csv tsv` to
`spreadsheet`; `ppt pptx odp` to `presentation`; `pdf` to `pdf`; `md markdown` to
`note`; `txt log text` to `text`. A directory is `folder`, or `folder-open` when it
is expanded in a tree; `other` is `file`; a file with no row is `file`.

A link uses its **own** lowercased extension: when that extension has a table row
the link gets that row's icon with a small `link` overlay, and otherwise it gets
the plain `link` icon with no overlay. No link target is resolved, so the overlay
depends only on the `Store_Entry`'s own kind and extension.

### 5.4 Links and Open With

A widget whose action is a Uri_Action shows its full URI in a tooltip. The
first allowed press per plugin and scheme opens `Open link?` with the plugin
name, the URI in selectable wrapping text, and `Open` / `Cancel`; Escape
cancels. A row button or widget whose action is an Open_With_Action shows
`Open in <display>`, or `No editor configured` when the role resolves to
nothing. A `button` with such an action also draws the application's name after its label (`Open project · Kiro`), so it is visible without hovering; a role that resolves to nothing draws no name. Its first press per plugin and role opens `Open in <display>?` with the
plugin, the entry name and the program path. After a launch the status bar shows
`Opening <entry name> in <display>` for five seconds.

## 6. Templates

Templates are what make a view feel like a real file explorer: native
selection, keyboard navigation, sorting, and smooth scrolling over any number of
entries. A plugin configures one; the host does the work.

### 6.1 Shared behaviour

**Data binding.** A template shows the location's entries (and, for a tree,
expanded children) straight from host state. The plugin passes configuration,
never rows, so a 10,000-entry folder costs the plugin nothing per entry.

The Application applies the hidden and name-filter rules before the entries reach
the template's `Entry_Store`, exactly as it does for `data.entries`. The store
resolves any held id, including the children of an expanded folder, and each
`Session_Id` shows in at most one `Entry_Row`: every Template_Kind keeps the first
occurrence in the Display_Order, so a faulty store cannot duplicate a row.

**Field references.** Strings naming what to show: `name`, `size`, `modified`,
`created`, `accessed`, `mode`, `owner`, `group`, `attributes`, `kind`, `ext`,
`child_count`, `fields.<name>` for a scraped field, or
`computed.<key>` for a computed column of the same template. `<name>` matches
`[a-z][a-z0-9_]*` and is at most 64 bytes. Values are
formatted by type: sizes like `fmt.size`, times like `fmt.date`, lists as tags,
booleans as a check mark. A missing scraped value shows nothing, not an error.
`child_count` shows a folder's item count as `n items` and is blank for a file;
a folder whose count is still loading reads `…`.

**Per-entry icons (F3).** A table or tree may take `icon = "fields.<name>"`.
The field is a scraped text value: a host icon name or a plugin-relative
`assets/<name>.svg`. The host resolves the value for every visible entry and
draws it in place of the normal folder/file icon; a missing value or a missing
asset leaves that entry on the normal icon and files a warning. The template and
its layout both carry the same field. The template may sit anywhere in the
layout (inside rows, columns or containers); its icons are resolved the same way.

**Formats, rules and visibility (F3).** A column takes `format` (`text`, `size`,
`count`, `date`, `day` (the date without the time, `4 Nov 2026`), `relative`, `number(decimals)`, `money(currency)`, `percent`),
`rules`, `visible` and `folders`. The first matching rule supplies the
tone, an optional badge and optional text; a mismatched format shows the plain
text and files one Render_Note. A rule tests its own field unless it names one;
`all`, `any` and `not` compose nested tests, so the list is an
`if`/`elseif`/`else` over the entry, not a fixed set of comparisons. `visible = false` keeps the column in the spec
for sorting but drops it from the header and cells. `folders = "count"` replaces
a folder's size with `1 item`, `n items` or `10,000+ items`, and leaves a file
cell blank; the size column then sorts folders by count and files by size in two
runs. `folders = "size"` replaces a folder's size with the recursive size,
measured lazily by the host (visible rows first, cached by the folder's modified
time); a walk cut at the entry limit reads `≥ 12.3 MB`, and a file keeps its own
size. Both options apply only to the `size` column.

**Computed columns (F3).** A column with `key` and `from` is computed. Its rules
read `from`, and `default` is shown when none matches. Sorting uses
`(rule index, from value)` and is precomputed once per entry.

**Host groups (F3).** `group_by = "fields.vendor"` or
`group_by = { field = "modified", bucket = "month" }` builds groups in ascending
key order: text by natural order, numbers numerically, booleans `No` then `Yes`,
times by day, `month` or `year`, or `relative_date` for the fixed Windows-style
windows `Today`, `Yesterday`, `Earlier this week`, `Last week`,
`Earlier this month`, `Last month`, `Earlier this year`, `A long time ago`.
Entries that do not fit the bucket and keys past the 200-group cap go to a
trailing `Other` group. Explicit `groups` wins when both are set and keeps the
plugin's order. A changed `group_by` or new store revision rebuilds the groups
without a `render` call. Table, grid and cards all take these properties; a
tree does not.

**Summary strip (F3).** `summary` holds at most six items over the displayed
entries: `count`, `sum`, `min`, `max` or `avg`, with an optional `format` and a
`where` condition. `–` means no entry contributed; a scraped item shows `…`
while scraping. The strip sits above the header and takes no height when empty.

**Sorting.**

- Folders come first unless the plugin sets `folders_first = false`, in both sort
  directions.
- Names sort in natural order, case-insensitively: `file2` before `file10`,
  `Apple` next to `apple`. A maximal digit run compares by numeric value at any
  length, per-character Unicode lowercasing folds case, a digit run sorts before
  a non-digit character (`2fast` before `alpha`), and a proper prefix sorts first
  (`file` before `file2`).
- Ties break by name bytes, then by session id, so the order is deterministic and
  never depends on the order the OS listed entries in (engine D5); `02` precedes
  `2` through the byte tie-break.
- Missing values sort last in both directions, for built-in and scraped fields.
  A descending sort reverses each partition exactly, tie-breaks included, so the
  partitions keep their places.
- The `kind` field sorts by its label (`Folder` before `PDF file` before
  `ZIP file`), and a list compares item by item.
- The table and tree sort by clicking a column header; clicking again reverses.
  A changed plugin `sort` replaces the user's choice, taken as `name` ascending
  when the new Definition has no `sort`; an unchanged `sort` keeps the user's
  header choice.

**Selection.**

| Gesture | Effect |
|---|---|
| Click | Select only this entry |
| Ctrl+click | Toggle this entry |
| Shift+click | Select the range from the anchor, in display order |
| Ctrl+Shift+click | Add the range from the anchor, or only the clicked entry when no anchor is shown; the clicked entry becomes the anchor and the focus |
| Click empty space | Clear the selection |
| Double-click, Enter | `host.open` on the focused entry |
| ↑ ↓ (and ← → in a grid) | Move focus and select |
| Shift+arrow | Extend the range from the previous focus |
| Ctrl+arrow, then Ctrl+Space | Move focus without selecting, then toggle |
| Home / End, PgUp / PgDn | Jump; in a grid, PgUp and PgDn move by whole tile rows keeping the column |
| Typing letters | Type-ahead: focus the next entry whose name starts with the typed text; the text resets after 1 s without typing |

A pointer Shift+click with no anchor in the Display_Order acts as a plain click:
it selects only the clicked entry and anchors it. Shift with a movement key is
decided by the previous focus: with the previous focus and the anchor shown it
selects `anchor..=target`; with the previous focus shown and no anchor it makes
the previous focus the anchor and selects `focus..=target`; with no focus it
selects only the target and anchors it. Ctrl with a movement key and no Shift
moves only the focus when one is shown. With no focus shown, every movement key,
plain, Ctrl, Shift or Ctrl+Shift, focuses the §8.11 target (the last entry row for
End, the first otherwise), selects only it and anchors it.

In a grid, ↑, ↓, PgUp and PgDn clamp to the first or last tile row keeping the
column and leave the focus unchanged when it is already on that edge row; the
selection result still applies. ←, →, Home and End keep the focus on the first or
last entry row. ← and → do nothing in a table. The anchor and the focus may name
unselected entries.

A Group_Header press leaves the selection unchanged and a press in empty space
clears it. Every press, a scrollbar press included, focuses the view area; a
scrollbar press clears type-ahead, leaves the selection unchanged and is not an
empty-space press. A pruned selection removes whatever left the Display_Order
after a store change, a group change or a collapse, and the host is told the new
selection.

The template reports every change to the host, which owns the selection
(`plugin.md` §4). When a watch event removes an entry, it leaves the selection;
a renamed entry stays selected (engine `Renamed`).

**Virtualisation.** Rows (or tiles) have a fixed height from the density
setting. Only the visible rows plus 10 above and below are built, with spacers
standing in for the rest, so scrolling cost depends on the window size, not the
folder size. A table or tree row and a grid Group_Header are bands of
`row_height`; a grid tile row is a band of the tile height.

**State the host keeps per view instance.** `view-host` defines the template
state and the Application holds one per view instance: sort, scroll offset,
expanded folders and type-ahead. The kept offset survives widget rebuilds, and
the state is discarded when the user navigates away. A density change goes
through `set_metrics`; a tile-size change arrives as a new `GridSpec` in a new
Definition and goes through `keep`. Either path rebuilds the band offsets and
content height and clamps the offset; the density path keeps the expanded set,
the sort and the selection unchanged, while the tile-size path keeps the expanded
set subject to §6.3, applies the changed-sort rule, and prunes the selection. A
pure tile-size change leaves all three unchanged. An Entry_Store change rebuilds
the Display_Order from the current Definition's configuration without calling the
plugin.

A table or tree column may carry `button = { label, open_with = "editor" }`,
`open_uri = "fields.uri"` or `open = true` instead of `field`. It draws one
`sm` button per row; the press carries the row's entry and the column index,
never an action table, and the host rebuilds the action from the Definition.

### 6.2 Table

```lua
ui.table {
    columns = {
        { field = "name" },                                  -- always first; shows the icon
        { field = "fields.title", label = "Title", width = 3 },
        { field = "size", align = "center", folders = "size" },
        { field = "modified" },
    },
    sort = { by = "name", dir = "asc" },
    groups = nil,                                            -- §6.4
}
```

- `columns` defaults to name, size, kind, modified. `width` is a relative
  weight (default 1; name defaults to 3). `label` defaults to the field's name.
  The host gives each column at least `weight × 120` logical pixels and enough
  room for its content, then shrinks the columns together only when they do not
  fit.
- `align` is `start`, `center` or `end`, and applies to both the heading and
  the cells. It defaults to `end` for `size` and `start` for every other field.
- Dragging a column divider resizes that column. The dragged width overrides
  the computed one and is remembered in the settings across restarts.
- The host normalises the column list for every Definition, Rust-built ones
  included: an empty list uses the defaults, a non-empty list with no `name`
  gains a weight-3 `name` column at the front, and a misplaced or repeated `name`
  column is moved to the front with the others dropped. The first two produce one
  diagnostic each. The header, the sort mark, the widths, the alignment and the
  cells all read the normalised list.
- The header stays visible while scrolling.

### 6.3 Tree

`ui.tree` takes the same properties as a table. The first column is indented by
depth and has an expand chevron on folders.

- → expands a collapsed folder; on an expanded folder it moves the focus to its
  first child and selects only that child when the folder has children in the
  Entry_Store, and does nothing otherwise. ← collapses or moves to the parent;
  clicking the chevron toggles.
- Expanding always re-lists the child folder through the host, paged, with the
  hidden and filter rules applied. The children appear in `data.children` for the
  plugin and are scraped like other entries.
- Depth is 1-based: the location's entries are depth 1 and rows go to depth 16. A
  folder at depth 16 has no chevron and does not expand.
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

- Tiles show the entry icon, the title, and optional subtitle and badges. A tile
  whose `title` field has no value yet shows the entry's display name.
- Tile width × height is fixed by the tile size and the density:
  `sm` 112×88 (compact) / 120×104 (comfortable), `md` 152×120 / 160×140,
  `lg` 208×168 / 220×192, and `xl` 280×224 / 300×248.
- A grid Group_Header is drawn at the row height and each group starts on a new
  tile row below its header.

**Cards.** A cards template takes `title`, `subtitle`, `fields`, `badge`,
`image`, `sort`, `group_by`, `groups`, `summary` and `folders_first`, plus three
layout properties:

- `tile`: `sm`, `md` (default), `lg` or `xl`. Card widths are 200, 260, 320 and
  440 logical pixels at comfortable density (184, 240, 296 and 400 at compact)
  and the image slot is 64, 96, 128 or 192 pixels.
- `title_align`: `start` (default), `center` or `end` for the title line.
- `surface`: `card` (default) draws a raised background and border; `plain`
  draws neither. A plain card keeps selection and focus feedback.
- `gap`: an optional space token (`xs`, `sm`, `md`, `lg`, `xl`) inserted between
  the image slot and the title; the card grows by that amount.

- **Sheet previews.** For `xlsx xlsm xlsb xls ods csv tsv` files the Shell
  draws the first non-empty rows (at most 12) and columns (at most 4) of the
  first sheet as a small page, read through the same bounded Reader as
  `doc.read`. The page is parsed and rasterised to a bitmap of the usual
  64, 128 or 256 pixel bucket on a blocking thread, never on the UI thread, so
  the view only draws a finished image (a tile shows its icon until it
  arrives). The bitmap is cached under `<Data_Directory>/thumbnails` by entry,
  size and modified time, like an image thumbnail. Grid tiles and cards with
  `image = "entry"` show it in the image slot.
- **Thumbnails.** For image files, a thumbnail replaces the icon. The Shell
  decodes off the UI thread for PNG, JPEG, GIF, WebP, BMP, TIFF and ICO, from
  at most 20 MiB; an SVG file is read as bounded bytes and drawn as vector art
  at the slot size instead of being decoded. A header over 40 megapixels is
  refused before any pixel is decoded. The bucket is the smallest of 64, 128 and 256 pixels that covers the
  slot's logical size times the display scale, so a 64 px tile does not hold
  256 px of pixels; EXIF orientation is applied and the longer side is at most
  the bucket. At most four decodes run at once, and only tiles in the viewport
  are decoded. The in-memory cache holds at most 64 MiB of RGBA bytes and is
  shared across folders, evicting the least recently demanded key. Decoded
  thumbnails are also written under `<Data_Directory>/thumbnails`, keyed by
  entry id, bucket, size and modified time, so a restart reuses them instead of
  decoding again. A broken image draws the entry icon
  at the slot size and records no plugin diagnostic; it is not retried until its
  size or modified time changes. Cards `image = "entry"` and `image =
  "fields.<name>"`, grid tiles, and `ui.image` all use the same lookup.
- `ui.image` draws the entry in a `sm`, `md` or `lg` box (64, 128 or 256 logical
  pixels) with `ContentFit::Contain`, and accepts the Layout_Props. An id the
  open session does not know draws an empty box with a muted border and records
  `ui.image: entry <id> is not an entry of this folder` once per view instance
  and render. A failed or refused decode also draws the empty box and records
  nothing in the plugin's buffer.

**Groups** apply to the table, tree (top level only), and grid:

- Groups render in the order given, each with a header showing its title and count.
- Within a group, the template's sort applies.
- Ids the host does not know are ignored. An id in two groups appears in the
  first only, with a diagnostic.
- **Every entry appears.** Entries that are in no group are collected into a
  trailing `Other` group. An empty `groups` list sends every entry to `Other`. A
  plugin bug can misplace an entry, but it cannot make it invisible.
- Empty groups are not shown.

### 6.5 MOR-23 template resolutions

The templates follow these concrete rules:

- **Icons.** The extension table maps `png jpg jpeg gif bmp webp svg tiff ico heic`
  to `image`; `mp4 mkv mov avi webm wmv flv m4v` to `video`; `mp3 wav flac ogg m4a aac
  opus` to `audio`; `zip tar gz bz2 xz 7z rar zst` to `archive`; source and config
  extensions to `code`; `doc docx odt rtf` to `document`; `xls xlsx ods csv tsv` to
  `spreadsheet`; `ppt pptx odp` to `presentation`; `pdf` to `pdf`; `md markdown` to
  `note`; `txt log text` to `text`. A link uses its own extension and draws a small
  link overlay when that extension has a row; otherwise it uses `link`. No link
  target is resolved.
- **Order.** Natural order compares maximal ASCII-digit runs by numeric value and
  other characters after per-character Unicode lowercasing. A digit run sorts before
  a non-digit character, and a proper prefix sorts first. Equal names break by name
  bytes then session id, so `02` precedes `2`.
- **Sorting.** Folders first; missing values last in both directions; descending
  reverses each partition exactly, tie-breaks included; `kind` sorts by its label and
  lists compare item by item.
- **Selection.** Plain, Ctrl, Shift and Ctrl+Shift clicks follow the table in §6.1;
  Ctrl+Shift with no anchor adds only the clicked entry. Keyboard moves follow the
  same rules, the grid clamps vertical moves to the first or last tile row in the
  kept column, and `prune` removes anything that leaves the Display_Order.
- **State.** `view-host` defines the template state and the Application holds one per
  view instance: sort, scroll offset, expanded folders and type-ahead. A density
  change rebuilds the band layout; a tile-size change arrives as a new Definition
  and is rebuilt by the keep path. An entry-store change rebuilds the Display_Order
  without calling the plugin.
- **Bands.** A table or tree row and a grid group header are `row_height` bands; a
  grid tile row is a tile-height band. Only the visible bands plus 10 above and below
  are built, with spacers, so scrolling never depends on the entry count.
- **Notes.** Inserted or moved name columns, repeated name columns and duplicate
  group ids are filed once per Definition, including across store changes.

## 7. Primitives

Primitives let a plugin build its own layout around, or instead of, a template.

| Category | Primitive | Key properties |
|---|---|---|
| Layout | `column`, `row` | `gap`, `align`, `padding`, children |
| | `container` | `padding`, `tone` (a `SurfaceTone`: `surface`, `raised`, `none`, `card`, `accent`, `success`, `warning`, `danger`), `border` (bool), `radius` (`none`, `sm`, `md`), one child |
| | `scrollable` | `id`, `direction` (`vertical`, `horizontal`), one child |
| | `spacer` | `grow` (bool) |
| | `divider` | — |
| Content | `text` | `value`, `size`, `tone`, `weight`, `wrap` |
| | `icon` | `name` (host icon or `assets/<name>.svg`), `tone`, `size` |
| | `badge` | `label`, `tone` |
| | `progress` | `value` 0–1, `tone`. Doubles as a bar in charts such as `timeline`'s density bars |
| | `image` | `entry` (id), `size` (`sm`, `md`, `lg`): one image file shown through the thumbnail path. A non-string `entry` warns and draws an empty box |
| Input | `button` | `label`, `icon`, `style` (`primary`, `secondary`, `ghost`), `on_press` |
| | `input` | `id`, `value`, `placeholder`, `on_change`, `on_submit` |
| | `toggle` | `id`, `label`, `value`, `on_toggle` |
| | `select` | `id`, `options`, `value`, `on_select` |
| | `tooltip` (Should) | `text`, one child |
| Templates | `table`, `tree`, `grid` | §6 |

`card` draws the surface fill with a hairline border, the `md` radius and a
soft shadow, for a panel that sits above the view area. `accent`, `success`,
`warning` and `danger` draw a light wash of that colour with a hairline of the
same colour, for status banners and pills.

A container's `tone` is `SurfaceTone`, a different
set from the text and icon `Tone` values (`default`, `muted`, `accent`, `danger`,
`warning`, `success`).

Layout children are the table's positional entries, and a `children = { ... }`
table is accepted too (the two forms may be combined). This keeps the shipped
Blank starter and older plugins working.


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
  | a template inside a vertical `scrollable` | Fixed height of 24 × row height | A virtualised template needs a bounded viewport |
  | a template inside a horizontal `scrollable` | Fixed width of 640 px | A virtualised template needs a bounded viewport |
  | a second or later template in one Definition | The placeholder box | One template owns focus, selection and type-ahead |
  | main-axis `align_y` on a shrinking `column`, or `align_x` on a shrinking `row` | start | There is no spare space to align within |
  | `width = "fill"` or a portion inside a horizontal `scrollable` | shrink | The scroll axis is unbounded |
  | `height = "fill"` or a portion inside a vertical `scrollable` | shrink | The scroll axis is unbounded |
  | a portion whose parent is not a `row` (width) or `column` (height) | fill | A portion shares only the parent's main axis |
  | `max_width` inside a horizontal `scrollable` | ignored | The width is unbounded |

  The template's own scrollable uses the id `morph.template-body`. It lies
  outside the `morph.view.` namespace plugin ids map into, so no plugin id can
  name or scroll it, and it differs from every frame widget id. Each diagnostic
  for an inserted or moved name column, a repeated name column, a duplicated
  group id, a template inside a scrollable, or a second template is produced at
  most once per Definition, including across Entry_Store changes; a note that a
  store change first reveals is produced once when it appears.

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
- **Templates** compute a Display_Order and its band offsets only when an input
  changes: the Definition, the sort, the expanded set, the density or tile size,
  or the Entry_Store revision. Per-frame work is bounded by the visible range, so
  a 10,000-entry folder costs the same per frame as a small one.
- **Iced** is `iced` 0.14.0, with its default features plus `tokio` and `svg`.
  The `image` feature is deferred to V-019 (thumbnails).

### 8.1 Performance targets

| Target | Budget |
|---|---|
| First content after the first page arrives | ≤ 100 ms |
| Scrolling a 10,000-entry table | ≤ 16 ms per frame on the reference machine |
| Keystroke in the filter to updated list | Within one frame; no relisting |
| Theme or font-scale change | Within one frame |
| Display_Order build for 10,000 entries | ≤ 8 ms; measured 5.94 ms median (MOR-23, release; runs vary 2.73–5.94 ms) |
| Scroll frame for 10,000 entries | ≤ 16 ms; measured 0.66 ms median (MOR-23, release; runs vary 0.24–0.66 ms) |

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

**Deferred with an owner.** V-018 (context menu) is not owned by view-frame, view-templates
or app-shell: each defers it. It is scheduled **after MOR-26** as its own story, frame-first
(menu overlay state and rendering, a `HostRequest` to populate it, then the Shell's items),
because `view-host` and `view-model` carry no context-menu machinery today. Any later spec
that defers a "Should" item names the owning story here.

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

MOR-23 settled these implementation decisions (the full statements live in
`.kiro/specs/view-templates/requirements.md`):

| # | Decision | Rationale |
|---|---|---|
| Q1 | Use `view_model::value` merged with MOR-21 unchanged | The merged file is byte-identical to the earlier copy, so the format and sort rules hold |
| Q2 | Type-ahead focuses and selects the found entry and anchors it | Enter, the toolbar and the status bar then act on what the user sees |
| Q3 | → on an expanded folder moves to its first child and selects it, or does nothing without children | The desktop tree convention; → and ← become inverse moves |
| Q4 | `kind` shows `Folder`, `<EXT> file`, `File`, `Link` or `Other` | No MIME table, the same on Linux and Windows, and a useful sort order |
| Q5 | A changed plugin `sort` replaces the user's choice; an unchanged one keeps it | The header click survives re-renders while a plugin can still change the sort |
| Q6 | A grid tile with no `title` value shows the display name | Progressive scraping would otherwise show indistinguishable blank tiles |
| Q7 | The V3/V4 tasks live in `.kiro/specs/view-templates/` | Keeps MOR-22's closed spec untouched |
| Q8 | The MOR-24 `TemplateSlot` signature stays unchanged | The closure already carries the store, selection and state, and the analysis carries order and scroll context |
| Q9 | `view-model` holds Natural_Order, Group_Resolution and the Selection_Model; `view-host` holds the store, sort, icons, bands, type-ahead and state | Matches `structure.md` and `view.md` §10, and keeps entry types and Iced out of `view-model` |
| Q10 | ← and → do nothing in a table | A table fills its width, so there is nothing to scroll sideways |
| Q11 | A cut entry draws in `text_muted` on the selection fill, with a contrast test | The dimming stays visible on selected rows; the pair is about 4.8:1 light and 4.9:1 dark |
| Q12 | A link gets an overlay only when its own extension has an icon row; no target is resolved | `EntryKind::Symlink` reports links unfollowed, so the target kind is never known |
| Q13 | The template scroll id lies outside `morph.view.` | No plugin id can collide with or scroll it |
| Q14 | `view-host` defines the Template_State; the Application holds one per View_Instance | Iced state belongs in the application model, and the rules stay testable |
| Q15 | A grid Group_Header is a row-height band, each group starting a new tile row | One band model serves mixed heights and keeps headers uniform |
| Q16 | `prune` drops ids outside the Display_Order, clears an outside anchor or focus, and keeps an unselected in-order one | `Selection::retain` drops an unselected anchor or focus, which §7.8 now allows |
| R1 | The Application applies the hidden and name-filter rules before entries reach the store | The template and the plugin see the same entries |
| R2 | The anchor and focus may name unselected entries | Ctrl+click on the anchor and Ctrl+arrow need it |
| R3 | Folders stay first in both sort directions | Explorer and GNOME Files do the same |
| R4 | Entries without a value sort last in both directions | One rule for built-in and scraped fields |
| R5 | Ctrl+Shift+click adds a range, or only the clicked entry without an anchor; the Page keys follow the arrow-key modifier rules | Desktop convention and one rule for every movement key |
| R6 | Depth is 1-based, rows go to 16, and a depth-16 folder has no chevron | "Up to 16 levels" becomes one testable boundary |
| R7 | A template in a `scrollable`, or a second template, draws with a substitution and one note | A virtualised template needs a bounded viewport; D4 allows one template |
| R8 | Either the developer's Windows machine or the VM satisfies the Windows gate | Steering and AGENTS.md accept both |
| R9 | A descending sort reverses each partition exactly, tie-breaks included | Descending becomes ascending with each partition reversed |
| R10 | The tile size and density together fix tile width and height | Both inputs are needed for the fixed-size tile |
| R11 | A digit run sorts before a letter at the same position, and a token prefix sorts first | Matches ASCII and the Explorer/GNOME natural sort |
| R12 | Grid PgUp and PgDn keep the column and move by whole tile rows | One column rule for every vertical grid move |
| R13 | Shift+click with no anchor acts as a plain click; Shift+move anchors on the previous focus, or selects only the target with no focus | Keeps the pointer model unchanged and follows the keyboard convention |
| R14 | The `text_muted` on `selection` contrast test lives in the View_Host tests beside the cut drawing | Both values are public and `view-host` already parses the themes |
| R15 | A scrollbar press reports the region and clears type-ahead, leaves the selection unchanged and is not an empty-space press | It is a template press, and clearing the selection would surprise the user |
| R16 | A unit test inside `view-host` compares the template scroll id with the frame's own id constants | The rule is checked against the ids in use without new public API |
| R17 | With no focus, every movement key, whatever the modifiers, focuses and anchors the §8.11 target; Ctrl+Shift+move behaves as Shift | Removes the 8.8/8.11 conflict and gives every combination a defined result |
| R18 | Ctrl+Shift+click with no anchor adds only the clicked entry, keeps the rest and anchors and focuses it | Dropping the existing selection would surprise a user holding Ctrl |
| R19 | In a grid, ↑, ↓, PgUp and PgDn clamp to the edge tile row keeping the column; a table or tree keeps the focus on the edge entry row | Matches file-manager behaviour and the design's edge clamp |
| R20 | Density changes go through `set_metrics`, tile-size changes through `keep`; either rebuilds the bands and clamps the offset; a store change rebuilds the Display_Order without a plugin call | Band heights depend on both inputs, and the plugin passes configuration only |
| R21 | A store change produces only the notes not yet produced for that Definition | A new problem should be seen once, not on every listing update |
| R22 | A `Session_Id` shows in at most one Entry_Row in every Template_Kind; the first in Display_Order wins | The Selection_Model identifies entries by id and cannot tell duplicate rows apart |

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

## 4.8 Plugin mode workspace

In Plugin mode the assistant panel is a project workspace.

- With no project open, the Panel shows the **Plugin_Landing**: a New plugin
  button, the six fixed Starter_Prompts, and one row per plugin with its name,
  id, origin badge (Bundled, Yours, Generated), view titles, a Draft mark, a
  Failed state, and Open or Fork to edit.
- Opening a project shows the **Project_Screen**: `<name> · <status>` above the
  Chat timeline, with Save, Revert and Close project. The status is `Draft`,
  `Saved` or `Unsaved changes`; errors are listed from the newest reload.
- The live Draft_Plugin is offered in the view area under the project's real
  view addresses, marked `Draft`. A Draft_Reload keeps the same address when
  the view id still exists and otherwise chooses the first draft view, so
  host-held template state survives.
- A Project_Conversation is kept per project. Reopening the project loads that
  conversation and continues it, with its Messages, Steps and Project_Events.

## 14. Related documents

- [Engine specification](engine.md)
- [Plugin specification](plugin.md)
- [Product steering](../../.kiro/steering/product.md)
- [Structure steering](../../.kiro/steering/structure.md)
