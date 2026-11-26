---
inclusion: always
---

# Technology and constraints

## Runtime stack

| Layer | Choice | Notes |
|---|---|---|
| Language | Rust, edition 2024 | Toolchain 1.100 (2026-11) is installed |
| UI | `iced` 0.14 | Rendering, input, and the application event loop |
| Plugin scripting | Lua 5.4 via `mlua` 0.12 | Embedded in `plugin-host`; features pinned in its manifest |
| Async | `tokio` 1.54 | No blocking work on the UI thread |
| Watching | `rustix` 1.1 inotify on Linux; `notify` 9.0 (RDCW backend) on Windows | Change notifications only after the read path is stable |
| Build | cargo workspace + `Makefile` + Nix flake | `make check`, `make test`, `make run` |

`Cargo.toml` wins over this table. Check crates.io before adding a dependency; never copy a version from memory.

## Hard architecture constraints

- `engine-core` has **no** dependency on UI, plugin runtime, platform crates, or filesystem implementations. It defines contracts and types only.
- Platform code lives in `engine-platform-linux` / `engine-platform-windows` behind the `PlatformFs` SPI defined in `engine-fs-local`.
- Dependencies point inward: `app` → `view-host` / `plugin-host` → `engine-fs-local` → `engine-core`. Never the reverse.
- No raw platform handles, open file descriptors, or `mlua::Lua` types cross a crate boundary. Cross with engine DTOs.
- Lua state is not `Send`: exactly one thread owns it, and all interaction goes through channels.
- The UI thread performs no filesystem calls. Listing, stat, and reads are async and return DTOs.

## Environment facts

- Development happens on Windows with PowerShell; CI runs on Linux only. From a Linux host, Windows is verified on the developer's Windows machine through `hc` (`tests/windows/windows-test.mjs`), with the QEMU VM (`tests/vm/windows/vm.sh`) as the fallback.
- Anything that runs inside Kiro (hooks, scripts) must be portable — Node or Rust, not bash-only.
- Do not hard-code Windows-only path separators in shared crates; `std::path` everywhere.

## Testing expectations

- Contract tests run against every `FileSystemProvider`, including an in-memory fake.
- Property-based tests cover path normalisation, pagination invariants, and error mapping.
- Tests never rely on OS enumeration order: sort before asserting.
- CI runs on Linux only; Windows is verified with `tests/windows/windows-test.mjs` (fallback: `tests/vm/windows/vm.sh`). The Recycle Bin tests run only with `--trash`, when Windows trash code changes.

## Quality gates

`cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` must pass before a change is described as done. Report the actual result; never assume.
