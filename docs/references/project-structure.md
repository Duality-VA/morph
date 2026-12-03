# Project Structure Reference

**Status:** Base structure reference  
**Last updated:** 2026-11-12

This document defines the top-level layout for the project. The Cargo workspace, crate skeletons and Makefile are initialized. Each crate has a manifest and a minimal `src/lib.rs` (or `src/main.rs` for the app); no implementation modules have been created yet.

## Top-level layout

```text
morph/
├── Cargo.toml                  # workspace manifest
├── Cargo.lock
├── Makefile                    # build/test/package entry points
├── examples/                   # sample data to try the plugins on (bills)
├── README.md
├── AGENTS.md
├── LICENSE
├── .gitignore
│
├── crates/
│   ├── engine-core/
│   │   └── src/
│   │       ├── dto/
│   │       ├── error/
│   │       ├── path/
│   │       └── vfs/
│   ├── engine-fs-local/
│   │   └── src/
│   ├── engine-platform-linux/
│   │   └── src/
│   ├── engine-platform-windows/
│   │   └── src/
│   ├── plugin-host/
│   │   └── src/
│   ├── view-host/
│   │   └── src/
│   └── app/
│       └── src/
│
├── plugins/
│   ├── default-explorer/       # the default views
│   ├── project/                # git-aware project view
│   └── bills/                  # bill cards and table
│
├── assets/
│   ├── icons/
│   ├── themes/
│   └── fonts/
│
├── scripts/                    # install-plugins.mjs, package.mjs, hooks
│
├── docs/
│   ├── specs/
│   │   └── engine.md
│   └── references/
│       ├── README.md
│       └── project-structure.md
│
├── tests/
│   ├── fixtures/
│   └── e2e/
│
└── .github/
    └── workflows/
```

## Workspace members

The root `Cargo.toml` will define a workspace whose members are the crates under `crates/`.

| Path | Crate responsibility |
|---|---|
| `crates/engine-core` | Common contracts, DTOs, errors, path/identity model, VFS traits |
| `crates/engine-fs-local` | Shared local-filesystem provider and the internal `PlatformFs` SPI |
| `crates/engine-platform-linux` | Linux root discovery, metadata mapping, symlinks, watchers |
| `crates/engine-platform-windows` | Windows drive discovery, attributes, long paths, watchers |
| `crates/plugin-host` | Lua runtime, plugin manifests, lifecycle, plugin API, registry |
| `crates/view-host` | Iced rendering host, component catalog, theme, input routing |
| `crates/app` | Binary entry point, platform selection, wiring, configuration |

## Workspace vs modules

- A **workspace member** is a separate crate. Use separate crates only where the boundary is real and useful for parallel work.
- A **module** is a folder inside a crate. Use modules for tightly related code that should not become a separate package.
- `engine-core` keeps its related pieces as modules: `dto`, `error`, `path`, and `vfs`.
- The platform implementations are separate crates because Linux and Windows are developed independently.
- `plugin-host` and `view-host` are separate crates because they depend on the engine core but do not belong inside it.

## Platform binding

```text
engine-platform-linux  ─┐
                        ├──> engine-fs-local ──> engine-core
engine-platform-windows ┘
```

Both platform crates implement the same `PlatformFs` interface. `engine-fs-local` converts that implementation into the common `Vfs` contract. The `app` crate will select the correct platform crate at compile time for the target OS. At the scaffolding stage both platform crates are declared as dependencies so the workspace type-checks everywhere; target gating will be added with the first platform implementation.

## Build files

### `Makefile`

The Makefile is the daily entry point. It uses the system Rust toolchain.

| Target | Action |
|---|---|
| `make check` | `cargo check --workspace` |
| `make fmt` / `make fmt-check` | Format or verify formatting |
| `make clippy` | Clippy with warnings denied |
| `make test` | `cargo nextest run --workspace`, then `cargo test --doc --workspace`; plain `cargo test --workspace` when nextest is missing |
| `make build` | Release build for this machine |
| `make run` | Run the app |
| `make package` | `dist/morph-<os>-x86_64` and `dist/morph-plugins.zip` for this OS (run it on Windows for the Windows binary) |
| `make clean` | Remove Cargo and `dist/` output |

## Still planned

These are intentionally not created yet:

- `rust-toolchain.toml` — optional toolchain pinning
- `.github/workflows/linux.yml` and `.github/workflows/windows.yml` — cross-platform CI

## Current state

- Cargo workspace initialized at the repository root.
- Crate manifests and minimal source roots exist for every workspace member.
- The app package is named `morph`; its crate folder is `crates/app`.
- `Makefile` exists and `make help` works.
- No implementation modules exist yet.
- `cargo check --workspace` passes, and `make test` — nextest plus the doctest step — passes.
- The engine data-layer spec lives at [docs/specs/engine.md](../specs/engine.md).
- The references index lives at [docs/references/README.md](README.md).

## Workspace commands

```bash
make help
make dev
make check
make test
cargo run -p morph
```

## Related documents

- [Project README](../../README.md)
- [Engine specification](../specs/engine.md)
- [References index](README.md)
