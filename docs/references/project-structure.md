# Project Structure Reference

**Status:** Base structure reference  
**Last updated:** 2026-11-12

This document defines the top-level layout for the project. The Cargo workspace, crate skeletons, Nix flake, and Makefile are initialized. Each crate has a manifest and a minimal `src/lib.rs` (or `src/main.rs` for the app); no implementation modules have been created yet.

## Top-level layout

```text
morph/
├── Cargo.toml                  # workspace manifest
├── Cargo.lock
├── flake.nix                   # Nix dev shells and Linux package
├── flake.lock
├── Makefile                    # build/test/package entry points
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
│   └── default-explorer/       # first-party Lua plugin package
│
├── assets/
│   ├── icons/
│   ├── themes/
│   └── fonts/
│
├── packaging/
│   ├── linux/
│   └── windows/
│
├── scripts/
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

### `flake.nix`

- `devShells.<system>.default` — Linux development shell with the Rust toolchain and native Iced/wgpu dependencies (X11, Wayland, Vulkan/OpenGL, fontconfig/freetype, ALSA, udev, OpenSSL, pkg-config, cmake, ninja, git).
- `devShells.<system>.cross` — cross-compilation shell for `x86_64-pc-windows-gnu` using `pkgsCross.mingwW64`, with the linker and `CC`/`AR` variables set.
- `packages.<system>.default` — Linux package built with `rustPlatform.buildRustPackage`.
- `checks.<system>.default` — points at the default package.
- `apps.<system>.default` — runs the packaged `morph` binary.

The flake currently declares only `x86_64-linux` as a system. Windows is produced through the `cross` shell rather than a separate Nix system output.

### `Makefile`

The Makefile is the daily entry point and wraps the flake where needed.

| Target | Action |
|---|---|
| `make dev` | Enter the default Nix development shell |
| `make check` | `cargo check --workspace` |
| `make check-windows` | Cross-check the Windows target in `.#cross` |
| `make fmt` / `make fmt-check` | Format or verify formatting |
| `make clippy` | Clippy with warnings denied |
| `make test` | `cargo nextest run --workspace`, then `cargo test --doc --workspace`; plain `cargo test --workspace` when nextest is missing |
| `make build-linux` | Release build for Linux |
| `make build-windows` | Cross release build for Windows |
| `make run` | Run the app |
| `make nix-build` | Build the Linux package with Nix |
| `make nix-check` | `nix flake check` |
| `make package-linux` | Linux tarball in `dist/linux/` |
| `make package-windows` | Windows zip in `dist/windows/` |
| `make package` | Both packages |
| `make clean` | Remove Cargo, `dist/`, and `result` output |

## Still planned

These are intentionally not created yet:

- `rust-toolchain.toml` — optional toolchain pinning if Nix does not own it
- `.github/workflows/linux.yml` and `.github/workflows/windows.yml` — cross-platform CI

## Current state

- Cargo workspace initialized at the repository root.
- Crate manifests and minimal source roots exist for every workspace member.
- The app package is named `morph`; its crate folder is `crates/app`.
- `flake.nix` and `flake.lock` exist; the flake parses and the lockfile is resolved.
- `Makefile` exists and `make help` works.
- Empty module, asset, packaging, script, test, and workflow directories contain `.gitkeep` placeholders.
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
