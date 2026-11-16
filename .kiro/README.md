# .kiro — Kiro configuration and specs

This directory is part of the deliverable for **Kiroween 2026**, where a tracked `.kiro` folder is required at the repository root. Do not gitignore it, delete it, or move it.

## Steering

| File | Inclusion | Purpose |
|---|---|---|
| `steering/product.md` | always | What Morph is, who it is for, what a credible build must show |
| `steering/tech.md` | always | Stack, versions, and the architecture constraints that cannot bend |
| `steering/structure.md` | always | Crate map, where code belongs, conventions |
| `steering/hackathon.md` | always | Submission rules, deadline, bonus prizes, claims policy |
| `steering/rust-conventions.md` | `**/*.rs` | Module shape, error handling, async joining, testing style |
| `steering/plugin-boundary.md` | `plugins/**/*.lua`, `crates/plugin-host/**`, `crates/view-host/**` | The "one public API" rule and the Lua authoring contract |

## Hooks

| File | Trigger | What it does |
|---|---|---|
| `hooks/rust-fmt-on-save.json` | `PostFileSave` on `.rs` | `cargo fmt --all` |
| `hooks/workspace-check-on-stop.json` | `Stop` | `cargo check --workspace --all-targets`; a failure asks the agent to keep working |
| `hooks/guard-kiro-metadata.json` | `PreToolUse` on write and shell tools | Blocks gitignoring or deleting `.kiro` — a disqualification risk |
| `hooks/spec-task-verify.json` | `PostTaskExecution` | `cargo test --workspace` after a spec task |

The guard hook runs `scripts/hooks/guard-kiro-metadata.mjs` and is deliberately conservative: it only blocks operations that clearly target `.kiro` destructively or hide it from git.

Disable any hook by setting `"enabled": false` in its JSON file; nothing else depends on them.

## Specs

| Spec | Status | Scope |
|---|---|---|
| `specs/plugin-runtime/` | Requirements and design drafted, no tasks started | Lua plugin loading, the governed data API, view definition validation, and the Iced rendering bridge |

`docs/specs/engine.md` predates this directory and remains the authoritative contract for the filesystem data layer. It will be migrated into a Kiro spec when the engine work starts.

## Working in Kiro

- Start a session with `#spec/plugin-runtime` or open the spec from the Specs panel.
- Reference a steering file directly with `#plugin-boundary` when working on Lua.
- The `Stop` hook means a turn is not finished while the workspace does not compile — expect a continued turn instead of a "done" summary when a change is broken.
