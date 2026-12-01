# Manifest

`plugin.toml` declares the identity the host loads. `id`, `api_version` and
`entry` cannot be changed by `set_manifest`; a project changes its id only by
being forked.

```toml
id = "bills-view"
name = "Bills"
version = "0.1.0"
api_version = "1"
entry = "init.lua"
description = "One row per bill."

[permissions]
hidden_entries = "Ask"
```

- `id` matches `[a-z0-9-]`, 1–64 characters, and equals the folder name.
- `name` is 1–128 characters and is what the entry file's `title` shows.
- `version` is a dotted numeric version.
- `description` is at most 1,024 characters.
- `entry` is `init.lua` or `views/<name>.lua`.
- `permissions` is optional; `hidden_entries` is the only name at CP1.
