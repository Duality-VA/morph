# When the API lacks something: extend the core

The product rule (`.kiro/steering/product.md`, `plugin-boundary.md`): the core
stays domain-agnostic, and the default explorer uses only the public API. When
a layout needs something the API cannot express, add a **reusable,
domain-neutral capability** that every plugin can use. Never add a hardcoded
view, a check for one plugin id, or a private path.

Good: "containers take a `radius`", "a `day` column format", "per-entry icons
from a field", "`git.status` from git's own files". Bad: "a bills panel
widget", "if plugin == 'project' then …".

First check whether the need is already met: a scraper field plus a template
format or rule, a computed column, `group_by`, a `summary`, or primitives
around the template. Only extend when it is not.

Changing Rust is a different task from writing a plugin: follow the
repository's steering (`.kiro/steering/structure.md`, `tech.md`,
`rust-conventions.md`) and its quality gates (`cargo fmt --all`,
`cargo clippy --workspace --all-targets -- -D warnings`, `make test`).

## A new primitive or property

All four layers change together (`structure.md`, "Where things belong"):

1. **`crates/view-model/`**: the pure data type. `src/node.rs` (`ViewNode`
   variants and their fields), `src/tokens.rs` (token sets), `src/layout.rs`
   (sizes, radius, max width), `src/template.rs` (template specs, formats,
   buckets), `src/rules.rs` (rule conditions), `src/format.rs` (formatters),
   `src/icon.rs` (host icon names). No Iced, no Lua, no workspace dependency.
2. **`crates/plugin-host/src/convert/`**: Lua table → `ViewNode`.
   `elements.rs` (`ElementType`, `fn properties`, the per-element arms of
   `Walker::element`) and `template_props.rs` (lenient template upgrades).
   New elements also go in the constructor list of `src/ui_api.rs`. Decide
   whether a bad value rejects (old primitive tokens) or warns and drops (newer
   properties).
3. **`crates/view-host/`**: `ViewNode` → Iced. `src/view_area/render.rs` for
   primitives, `src/template/*.rs` for templates (`widget.rs`, `cards.rs`,
   `icons.rs`, `kind.rs`), `src/theme.rs` for token styles. No I/O here.
4. **Docs**: `docs/specs/view.md` (§3 tokens, §6 templates, §7 primitives) and
   `docs/specs/plugin.md`, then this skill's references.

Tests: converter cases in `crates/plugin-host/tests/convert.rs` and
`src/convert/tests.rs`, golden outputs in `crates/plugin-host/tests/golden/`,
renderer and layout tests in `crates/view-host/tests/`. Property tests are
expected for converter totality (arbitrary values never panic).

## A new host API

1. Implement it in `crates/plugin-host/src/<name>_api.rs` (Rust) or as Lua
   built on existing APIs, like `git_api.lua` loaded by `git_api.rs`.
2. Install it in `crates/plugin-host/src/sandbox.rs` (the `*_api::install`
   calls) and lock the namespace with `ui_api::lock`.
3. Gate it by phase (see `phase_allows` in `fs_api.rs`) and return
   `nil, { code, message }` for runtime failures, raising only for argument
   errors.
4. Bound it: put limits in `src/limits.rs`, charge time to the phase budget
   (`budget.rs`), never pass native paths or handles into Lua (session ids
   only), and keep work off the UI thread.
5. A new filesystem capability starts as an `engine-core` trait method, then
   the providers (`structure.md`).
6. Document it in `docs/specs/plugin.md` §11 and here.

## Dependency rules to keep

`view-model` depends on no workspace crate; `view-host` and `plugin-host` do not
depend on each other; `engine-core` knows nothing of UI or Lua.
`crates/view-model/tests/dependency_direction.rs` enforces this.
