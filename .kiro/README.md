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
| `hooks/spec-task-verify.json` | `PostTaskExec` | `cargo test --workspace` after a spec task |
| `hooks/no-unwrap-in-writes.json` | `PreToolUse` on write tools | Blocks `unwrap`/`expect`/`panic!` outside `#[cfg(test)]` |
| `hooks/new-module-needs-tests.json` | `PostFileCreate` on `crates/**/*.rs` | Asks for a test module, or a stated reason there is nothing testable |

The guard hook runs `scripts/hooks/guard-kiro-metadata.mjs` and is deliberately conservative: it only blocks operations that clearly target `.kiro` destructively or hide it from git. The unwrap guard runs `scripts/hooks/check-unwrap.mjs`.

Disable any hook by setting `"enabled": false` in its JSON file; nothing else depends on them.

## Agents

| File | Tools | Use it for |
|---|---|---|
| `agents/engine-dev.json` | read, write, shell, spec | Implementing one engine slice. Writes limited to `crates/**`, `docs/**`, `Cargo.toml`; `.kiro/**` and `.git/**` denied; destructive git commands denied |
| `agents/reviewer.json` | read, shell | Reviewing a diff. Cannot write at all; runs the gates and reports blocking issues separately from nits |

Both load the steering files and the skills. `engine-dev` also loads
`docs/specs/engine.md`; `reviewer` loads the collaboration guide.

## Skills

| Skill | Activates when |
|---|---|
| `skills/engine-slice/` | Starting, continuing or verifying an engine slice (E1–E7) |
| `skills/morph-view-plugin/` | Writing or changing a Lua view plugin |

Skills load progressively: only name and description are read at startup, the
body loads when the request matches. Invoke one directly with `/engine-slice`.

## MCP

`settings/mcp.json` registers two servers:

| Server | What it gives the agent |
|---|---|
| `context7` | Library documentation via `@upstash/context7-mcp@4.7.3` |
| `atlassian` | Jira, Confluence, Bitbucket Cloud and Teamwork Graph through Atlassian's remote MCP server (`https://mcp.atlassian.com/v2/mcp?tools=all`) |

Context7 runs through `npx.cmd`; if the server fails to start, switch `command` to
`npx` — on Windows only one of the two resolves depending on how Kiro spawns the
process.

The Atlassian server is remote and authenticates with OAuth: the first session
that uses it opens a browser sign-in. `tools=all` loads every permission group, so
trim it with `disabledTools` once the tool list is known.

MCP adds tools, not permissions: nothing is auto-approved.


## Workflows

| Recipe | Repeats the job of |
|---|---|
| `workflows/ship-slice.workflow.json` | Taking one engine slice: implement with `engine-dev`, gate it, review with `reviewer`, then loop fix/re-review up to twice before pausing |

Run it with the slice named, for example:

```
Run the saved recipe ship-slice for: E2 fake provider and contract tests
```

Workflows are opt-in per client (`kiroAgent.workflows.enabled`; in the IDE:
**Workspace Configuration → Workflows → enable**), and each chat has a **Use
workflows** control deciding how eagerly Kiro reaches for one. Recipes in
`.kiro/workflows/` only load in a trusted workspace.

A workflow costs more than a single session because every step runs in its own
context. That is the trade: independent review, and a review loop that does not
depend on remembering to ask.

Validate a recipe without Kiro:

```
node scripts/check-workflow.mjs .kiro/workflows/ship-slice.workflow.json
```

Kiro's documented `validate_workflow` tool is absent from IDE 1.1.1010 (checked
against the installed build: zero occurrences, while `run_workflow` and
`inspect_workflow` are present). This script implements the load-time rules that
can be checked offline — unique ids, node shape, repeat caps, `stopWhen` syntax,
agent resolution, template ordering — and exits non-zero on an error. Launching
still performs the runtime validation, which is the only check that knows about
watch handlers.

## Specs

| Spec | Status | Scope |
|---|---|---|
| `specs/plugin-runtime/` | Requirements and design drafted, no tasks started | Lua plugin loading, the governed data API, view definition validation, and the Iced rendering bridge |

`docs/specs/engine.md` predates this directory and remains the authoritative contract for the filesystem data layer. It will be migrated into a Kiro spec when the engine work starts.

## Working in Kiro

- Pick the agent first: `engine-dev` to implement, `reviewer` to critique. The
  default agent has no scoped permissions.
- Start a session with `#spec/plugin-runtime` or open the spec from the Specs panel.
- Reference a steering file directly with `#plugin-boundary` when working on Lua.
- The `Stop` hook means a turn is not finished while the workspace does not compile — expect a continued turn instead of a "done" summary when a change is broken.
- `docs/kiro-usage.md` records what Kiro was actually used for. Add an entry
  after a session, not from memory at the end.

