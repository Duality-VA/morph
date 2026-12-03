# `ctx` and `data`

`matches(ctx)` and `init(ctx)` receive:

| Field | Value |
|---|---|
| `ctx.location` | `{ id, name, display_path }` of the open folder. |
| `ctx.sample` | Up to 200 entry tables from the folder, without scraped fields. |
| `ctx.platform` | `"linux"` or `"windows"`. |

There is no `ctx.folder`, `ctx.count` or `ctx.now`. Count with `#ctx.sample`
(a sample, not the whole folder) or use `fs.count`.

`ctx.location.id` is the open folder's Session_Id. `init` can pass it to `fs.*`
to read root files such as `.git/HEAD` or `README.md`; `render` cannot call
`fs`.

`render(state, data)` and `update` receive `data`:

| Field | Value |
|---|---|
| `data.entries` | The visible entries in listing order, at most 100,000. Each entry's `fields` table holds its scraped values. |
| `data.children` | `{ [folder_id] = entries }` for folders expanded in a tree. |
| `data.selection` | Selected ids as a set: `{ [id] = true }`. |
| `data.location` | The same table as `ctx.location`. |
| `data.loading` | `true` while more pages are still arriving. |
| `data.now` | The render time in epoch milliseconds, fixed for one render. |

There is no `data.fields`, `data.groups` or `data.sort`: grouping and sorting
are template properties (`group_by`, `sort`), done by the host. `data` is
read-only.

An entry has `id`, `name`, `kind` (`file`, `dir`, `link` or `other`), `ext`,
`size` (files only), `hidden`, `readonly`, `link_target` and `fields`. It also
has these, each a number or text or `nil`:

| Field | Type | Meaning |
|---|---|---|
| `modified`, `created`, `accessed` | integer or nil | Epoch milliseconds. `created` is nil where the filesystem keeps no birth time |
| `mode` | string or nil | Permission bits as `ls -l` prints them, `"rwxr-xr-x"`. nil on Windows |
| `mode_octal` | string or nil | The same bits as `"0755"`. nil on Windows |
| `owner`, `group` | string or nil | Names. nil on Windows |
| `system`, `archive` | boolean or nil | Windows attributes. nil on Linux |

This is the complete list. There is no `path`, `is_link`, `read_only`, MIME
type or `child_count` on an entry table. For anything else, do not probe
entries or try other names: say that Morph does not expose it and offer the
nearest field. A folder's item count is the `child_count` column field, or
`fs.count` when you need it in Lua.

Use `entry.id` with `fs.*` and with `action.open` / `action.select`.
