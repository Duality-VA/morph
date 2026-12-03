# Git

`git.status(folder_id)` reads the open folder's git metadata from `.git` files.
It never runs a git program and never touches the network.

```lua
local status = git.status(ctx.location.id)
-- { is_repo = true, branch = "main", commit = "a1b2c3d",
--   dirty = "yes", changed = 2, files = { "views/table.lua", "init.lua" },
--   last_time = 1764700000000, last_message = "Fix invoices" }
```

Fields:

| Field | Meaning |
|---|---|
| `is_repo` | Whether the folder has a `.git` |
| `branch` | The branch name, or `detached <short commit>` |
| `commit` | The short commit hash |
| `dirty` | `yes`, `no`, or `?` when the index is too large or hard to read |
| `changed` | How many tracked paths differ from the index |
| `files` | Up to 200 of those changed paths, relative to the project |
| `last_time` | The last commit's time, epoch milliseconds |
| `last_message` | The last commit's subject, at most 200 characters |

`dirty` compares the index to the working tree, capped at 20,000 tracked
entries and a small hash-confirmation budget. It reads the index; it does not
run `git status`. A repository without a readable `.git`, a split index or a
cap reached returns `?` rather than claiming clean. A content mismatch is
reported as changed, so a line-ending-only difference under a content filter
can appear in the list. `files` lists up to 200 paths that differ from the
index; `changed` is the full count even when the list is capped. Staged-only
and untracked files are not included. Put a long `files` list in a
`ui.scrollable` instead of hiding it.

Reading a hidden `.git` needs the `hidden_entries` Permission in the manifest.
`git.status` calls `fs.*`, so use it in `init`, `update` or `scrape.run`, not
in `render`. `init(ctx)` is the natural place for a project view: it runs once
when the view opens.

```lua
init = function(ctx)
    return { git = git.status(ctx.location.id) }
end,

render = function(state, data)
    local git = state.git
    return ui.column {
        ui.text { value = git.branch or "No repository" },
        ui.text { value = git.commit or "" },
        ui.text { value = "Changes: " .. (git.dirty or "?") },
    }
end,
```
