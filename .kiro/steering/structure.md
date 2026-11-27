---
inclusion: always
---

# Project structure and conventions

## Layout

```text
crates/
  app/                     Iced application shell, event loop, wiring
  engine-core/             Contracts and DTOs only: paths, entries, roots, errors, FileSystemProvider
  engine-fs-local/         Portable local-filesystem provider; defines the PlatformFs SPI
  engine-platform-linux/   Linux implementation of PlatformFs
  engine-platform-windows/ Windows implementation of PlatformFs
  plugin-host/             Lua runtime, plugin discovery, API bindings, action dispatch
  view-model/              Pure view data: schema, tokens, actions, selection and formatters
  view-host/               Translates view definitions into Iced components
plugins/
  default-explorer/        First-party Lua plugin — the default tree view
  <name>/                  Third-party plugins use the same layout and the same API
docs/specs/                Long-form specifications; engine.md is the data-layer contract
docs/references/           Supporting material and project references
.kiro/                     Steering, hooks, and specs — always tracked in git
```

## Conventions

- Crate names use kebab-case with the existing `engine-*` / `*-host` prefixes.
- One responsibility per crate. Do not add a crate without a spec that names it.
- Public items carry doc comments that describe the contract, not the implementation.
- Errors are typed (`EngineError`) at public boundaries. `anyhow` is acceptable only inside the app shell.
- No `unwrap()` / `expect()` on filesystem, plugin, or user input; return typed errors.
- Lua-facing identifiers are snake_case; Rust types convert at the boundary.
- Views are data: a plugin returns a view definition, the engine renders it. Plugins never take over the event loop.

## Where things belong

| Need | Location |
|---|---|
| New UI primitive exposed to plugins | A `view-model` type, a `view-host` renderer, and a documented entry in the plugin API spec |
| New filesystem capability | `engine-core` trait first, then providers |
| Behaviour specific to one content type | A Lua plugin, never the core |
| Automation around a development workflow | `.kiro/hooks/` |
| A decision record | `docs/specs/` or a `.kiro/specs/*/design.md` |

## Kiro metadata

`.kiro/` is part of the deliverable, not private tooling. Never add it — or any subfolder — to `.gitignore`, and never delete or relocate it. Specs live in `.kiro/specs/<feature>/`, steering in `.kiro/steering/`, hooks as standalone JSON files in `.kiro/hooks/`.
