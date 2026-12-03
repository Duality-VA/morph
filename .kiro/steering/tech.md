---
inclusion: always
---

# Technology and constraints

## Runtime stack

| Layer | Choice | Notes |
|---|---|---|
| Language | Rust, edition 2024 | Toolchain 1.100 (2026-11) is installed |
| UI | `iced` 0.14 | Rendering, input, and the application event loop. Features: default plus `tokio`, `svg` and `image-without-codecs`. MOR-27 pulls the image widget forward from V-019; decoding happens in `app` with `image` 0.25.10, six formats |
| Plugin scripting | Lua 5.4 via `mlua` 0.12 | Embedded in `plugin-host`; features pinned in its manifest |
| Async | `tokio` 1.54 | No blocking work on the UI thread |
| Watching | `rustix` 1.1 inotify on Linux; `notify` 9.0 (RDCW backend) on Windows | Change notifications only after the read path is stable |
| Build | cargo workspace + `Makefile` | `make check`, `make test`, `make run`, `make package` (release binary + plugins zip for this OS) |

`Cargo.toml` wins over this table. Check crates.io before adding a dependency; never copy a version from memory.

## Hard architecture constraints

- `engine-core` has **no** dependency on UI, plugin runtime, platform crates, or filesystem implementations. It defines contracts and types only.
- Platform code lives in `engine-platform-linux` / `engine-platform-windows` behind the `PlatformFs` SPI defined in `engine-fs-local`.
- Dependencies point inward: `app` → `view-host` / `plugin-host`; `view-host` depends on `view-model` and `engine-core`; `plugin-host` depends on `engine-core` and `view-model`. The engine crates point `engine-fs-local` → `engine-core`. Never the reverse.
- `view-model` depends on no workspace crate, no Iced, no Lua and no `tokio`. `view-host` and `plugin-host` do not depend on each other. `crates/view-model/tests/dependency_direction.rs` enforces these rules for the host platform.
- No raw platform handles, open file descriptors, or `mlua::Lua` types cross a crate boundary. Cross with engine DTOs.
- Lua state is not `Send`: exactly one thread owns it, and all interaction goes through channels.
- The UI thread performs no filesystem calls. Listing, stat, and reads are async and return DTOs.

## Environment facts

- Development happens on Windows with PowerShell. CI has Linux and Windows jobs in `.github/workflows/ci.yml`; the Windows runner is an administrator, so standard-user checks still use the developer's Windows machine through `hc` (`tests/windows/windows-test.mjs`), with the QEMU VM (`tests/vm/windows/vm.sh`) as the fallback.
- Anything that runs inside Kiro (hooks, scripts) must be portable — Node or Rust, not bash-only.
- Do not hard-code Windows-only path separators in shared crates; `std::path` everywhere.

## Testing expectations

- Contract tests run against every `FileSystemProvider`, including an in-memory fake.
- Property-based tests cover path normalisation, pagination invariants, and error mapping.
- Tests never rely on OS enumeration order: sort before asserting.
- CI has Linux and Windows jobs; strict Windows checks use `tests/windows/windows-test.mjs` (fallback: `tests/vm/windows/vm.sh`). The Recycle Bin tests run only with `--trash`, when Windows trash code changes.
- Locally the suite runs under `cargo-nextest`, which gives every test its own process; a test that relies on a process-local lock to serialise with another test does not get that protection. Doctests are not nextest's job, so `cargo test --doc` runs beside it. See `docs/references/testing.md`.

## Quality gates

`cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, and `make test` (nextest, or plain `cargo test --workspace` where nextest is absent) must pass before a change is described as done. Report the actual result; never assume.
