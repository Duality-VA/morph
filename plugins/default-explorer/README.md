# Default Explorer

The default file explorer for Morph, written as an ordinary Lua plugin.

## Views

- **Details** — a table with name, size, kind (shown as `Type`), and modified.
- **Tree** — the same columns, indented by folder depth.
- **Icons** — a grid of tiles titled by name.

Each view's `matches` returns 1 for every folder, so a specialised view that
scores higher takes over automatically.

This plugin uses only the Public_API of `docs/specs/plugin.md` §11 and the
Sandbox of §12. It has no private access to the host.
