# Proposal — Plugin freedom v1

**Status:** **Proposal — not decided. Requires maintainer + Anurag approval before any spec changes.**  
**Date:** 2026-11-24  
**Affects (only after approval):** `docs/specs/plugin.md`, `docs/specs/view.md`, `.kiro/specs/plugin-runtime/requirements.md`

---

This document collects, in one review package, every change to `plugin.md` and
`view.md` that the MOR-19 plugin-runtime spec has raised, plus two gaps in what
a plugin can do in v1: showing images, and remembering its own settings. It
also records the limits we propose to keep on purpose. Nothing here changes
MOR-19's scope. MOR-19 is implemented against the approved
`.kiro/specs/plugin-runtime/requirements.md` and `design.md` as they stand, and
no spec, steering file, or Jira story has been edited for this proposal.

## 1. Pending additions from the plugin-runtime spec

### 1.1 Additions A-1 to A-20 (from `requirements.md`, "Additions to plugin.md")

`requirements.md` says these should be added to `plugin.md`, or overruled
there, before MOR-19 merges. The rule and reason columns are reproduced from
that table. "Proposed target" is the `plugin.md` section we propose the rule
lands in. The Decision column is for the reviewers.

| # | Rule | Reason | Proposed target | Decision (Accept / Amend / Reject) |
|---|---|---|---|---|
| A-1 | Required manifest fields are `id`, `name`, `version`, `api_version`, `entry`; `description` is optional; `name` must be non-empty | §5.2 lists the fields but not which are required | §5.2 | |
| A-2 | `version` must be valid SemVer 2.0.0 | §5.2 says "semantic version" in a comment without a validation rule | §5.2 | |
| A-3 | `api_version` must be ASCII digits without a leading zero, so `"1.0"` and `"01"` are rejected | §16 calls it "a major version as a string" but does not define the format | §5.2, cross-referenced from §16 | |
| A-4 | `entry` must be relative, contain no `..`, and resolve to a regular file inside the Plugin_Directory | Keeps the entry script inside the plugin, matching the `require` rule of §12 | §5.2 | |
| A-5 | A missing Plugin_Root is an info diagnostic; subdirectories without `plugin.toml` are ignored | The user plugin directory often does not exist, and stray folders should not produce noise | §5.3 | |
| A-6 | The Runtime exposes a sorted list of known plugins with their load status | §18 P-013 says diagnostics are exposed to the shell; the shell also needs to know which plugins loaded | §15 | |
| A-7 | Worker threads are named after their Plugin_Id | Makes panics and thread-leak tests diagnosable | §13 | |
| A-8 | Requests not implemented yet reply with `RuntimeError::Protocol` | §13 defines the request set, and MOR-19 implements only part of it | §13 | |
| A-9 | `Load` runs under a bounded instruction, wall-clock, and memory budget, with values chosen in `design.md` | §14 has no row for loading the entry script | §14 (values in N9 below) | |
| A-10 | `Load` on an already-loaded plugin is a protocol error; `Reload` is the only way to replace a state | §13 does not say what a repeated `Load` does | §13 | |
| A-11 | Module_Name segments use ASCII letters, digits, `_`, and `-` | §12 forbids `..` and absolute paths; a positive charset rule is simpler to verify on both platforms | §12 | |
| A-12 | Diagnostics carry a severity of info, warning, or error | §11 has `log.info`, `log.warn`, `log.error`, but §15 does not list a severity field | §15 | |
| A-13 | Diagnostic messages are capped at 4 KiB | Keeps the 200-entry buffer bounded in memory | §15 | |
| A-14 | A plugin's diagnostics survive its reload | The user needs to see why a plugin failed after retrying it | §15 | |
| A-15 | `log.*` and `host.*` are available while the entry script runs | The §11 phase table does not list the load phase | §11 (new "load" column in the phase table) | |
| A-16 | `Reload` re-runs the entry script and does not re-read `plugin.toml` | Manifest changes go through discovery again; auto-reload is P-015 | §13 | |
| A-17 | `Reload` of a plugin whose Worker panicked starts a new Worker | Makes "Retry" (`view.md` §5.2) work after a panic | §13 | |
| A-18 | The sandbox also removes `string.dump`, `collectgarbage`, `rawset`, `rawget`, and `warn` | `string.dump` produces bytecode; `collectgarbage` distorts the memory budget; `rawset`/`rawget` bypass the locked `host`/`log` metatables; `warn` is an output channel outside diagnostics (design N7) | §12 (sandbox table) | |
| A-19 | Entry and module source files over 1 MiB are refused | The host reads source outside Lua's memory accounting, so the read needs its own cap (design N13) | §12 and §14 (budget row) | |
| A-20 | `require` module names and the manifest `entry` must match the on-disk letter case of the file and its directories | Case-insensitive file systems such as Windows' would load `views/cards.lua` for `require("Views.Cards")` (or `init.lua` for `entry = "Init.lua"`), and the same plugin would fail on Linux; an exact match keeps plugins portable and stops one file being cached under two names | §12 and §5.2 | |

### 1.2 Design decisions marked "Addition (needs plugin.md review)" (from `design.md`, Decisions)

Rows N1 to N14 and N22 of the design's Decisions table are additions to
`plugin.md`. Rows N15 to N21 are design-internal and N23 is a deferral; none of
those are listed here. The "Requirements change" column carries the design's
own flag. Only N1 still needs a `requirements.md` change (R5.9, in MOR-21),
and that edit needs the same approval as the `plugin.md` change. N7 and N13
have already been applied to `requirements.md` as A-18 and A-19, and N22 as
A-20.

| # | Decision (summarised from `design.md`) | Requirements change | Proposed target | Decision (Accept / Amend / Reject) |
|---|---|---|---|---|
| N1 | The worker drains its request channel into a local queue tagged Interactive / Background / Control. MOR-19 schedules by arrival order. Slice P6 adds priority (Shutdown first; Background only when nothing else is queued) as a worker-only change | **Yes:** P6 supersedes R5.9's FIFO rule; R5.9 is amended in MOR-21 | §13, cross-referenced from §9.2 rule 3 | |
| N2 | After shutdown starts, queued non-Shutdown requests are answered with `Protocol` without running Lua | No | §13 | |
| N3 | Lua states are created with `LuaOptions::catch_rust_panics(false)`, so `pcall` / `xpcall` cannot swallow Rust panics | No | §12 | |
| N4 | Panic injection for tests through a `test-hooks` cargo feature, enabled by a self dev-dependency, plus a `RuntimeConfig::test_hooks` runtime gate; exposes `__test.panic()` and `__test.thread_name()` | No | §19 | |
| N5 | A caught worker panic answers the in-flight sequence number with `RuntimeError::Protocol`, records an error diagnostic, marks the plugin `Failed`, drops the state, and exits the thread | No | §13 (and §15 for the error) | |
| N6 | No `package` library. Only the `string`, `table`, `math`, and `utf8` libraries are opened; `require` is a Rust function with A-11 name validation, canonical containment, a regular-file check, a registry-held cache, and text-only chunks | No | §12 | |
| N7 | `string.dump`, `collectgarbage`, `rawset`, `rawget`, and `warn` are removed in addition to `dofile`, `loadfile`, `load` | Applied as A-18 (R7.7) | §12 (sandbox table) | |
| N8 | Budget breaches are sticky for the rest of the call, and `pcall` / `xpcall` are wrapped to re-raise a tripped budget, so a plugin cannot catch its way past a limit | No | §14 | |
| N9 | A-9 values: `Load` = 10 M instructions, 250 ms wall clock, memory = the 64 MiB state limit | No | §14 (new `Load` row) | |
| N10 | Shutdown signals all workers, then joins all. The bound is about the largest in-flight call budget across workers: 250 ms in MOR-19, about 2 s plus slack once `fs.*` exists. The shell must not block the UI thread on it | No | §13 | |
| N11 | `tokio` with `workspace = true`, `default-features = false`, `features = ["sync"]` only; responses use `UnboundedSender`, so workers never block and need no Tokio runtime | No (within R15.2) | §13 | |
| N12 | `entry` is `/`-separated and may not contain `\` or `:`, so a manifest means the same file on both platforms | No (refines A-4 / R2.11) | §5.2 | |
| N13 | Entry and module source files over 1 MiB are refused, because the read happens outside Lua memory accounting | Applied as A-19 (R6.9, R8.9) | §12 (for modules) and §14 (as a budget row) | |
| N14 | `LoadStatus` has a transient `Loading` value besides loaded / failed / stopped | No (refines A-6 / R4.11) | §15 | |
| N22 | `require` and `entry` compare the canonical relative path with the requested spelling byte-for-byte and refuse a letter-case mismatch; on Linux casefolded directories (`chattr +F`) the mismatch is not detectable | Applied as A-20 (R6.10, R8.10) | §12, and §5.2 for `entry` | |

### 1.3 Deferred, no decision needed now

| # | Item | Deferred to | Reason |
|---|---|---|---|
| N23 | Protection against slow or hung network-share Plugin_Roots (a startup timeout) and runtime `require` source reads | MOR-25 | Plugin source reads are blocking and outside every budget, and MOR-25 is the story that chooses the roots and calls `start` off the UI thread. This is listed in `requirements.md` "Out of scope" and needs no `plugin.md` change |

## 2. Proposal P-A: images and thumbnails, Should → Must

### 2.1 Today

- `view.md` §9 lists **V-019** "Thumbnails and the `image` primitive (§6.4, §7)"
  as **Should**.
- `view.md` §11 places it in slice **V8** ("Shoulds: context menu, thumbnails,
  theme packages, column resizing"), which depends on V3–V7.
- `view.md` §6.4 already describes the thumbnail behaviour: for image files a
  thumbnail replaces the icon; the host decodes files up to 20 MiB off the UI
  thread, scales them to 256 px, and caches them in memory. §7 lists
  `image` (Should) with `entry` (id) and `size`.
- `view.md` §8 says the Iced feature set (`tokio`, `svg`, and `image` for
  thumbnails) is fixed in slice **V1**. Iced is not yet in `Cargo.toml`.
- MOR-24 excludes thumbnails and the `image` primitive. MOR-24's scope and its
  3-point estimate come from Jira and are not recorded in the repository, so
  they are taken here as stated by the maintainer.

### 2.2 The gap

A plugin can group, label, and lay out files, but it cannot show what an image
looks like. A photo-gallery view, the most obvious specialised view for a file
explorer, would show a grid of identical image icons. Of all v1 limits, this is
the one a user notices first.

### 2.3 Proposal

We propose promoting V-019 to **Must**, with a narrowed scope:

1. **Grid thumbnails.** In `ui.grid`, an entry whose extension is a supported
   image format shows a thumbnail in place of its icon once decoded.
2. **`image` primitive.** `ui.image { entry = <id>, size = "sm" | "md" | "lg" }`
   shows the same thumbnail through the same path. A plugin names an entry by
   its session id. It never passes a path, URL, or bytes.
3. **No new Lua API beyond the primitive.** Thumbnails are host state, like
   sort and scroll. Plugins do not learn whether a decode succeeded.

### 2.4 Cost

| Item | Cost |
|---|---|
| Iced `image` feature | Already planned in `view.md` §8 for slice V1, so the decision is whether V1 keeps it. Keeping it pulls in the `image` crate and its decoders. Binary size and compile time are **not measured**; we propose measuring the release binary with and without the feature in V1 before final approval |
| Decoder scope | Limiting decoders to PNG and JPEG (and possibly GIF first frame and WebP) reduces size and attack surface. How far Iced 0.14 lets us restrict the `image` crate's formats is **unverified**; V1 checks it against the crate sources |
| Decode and cache pipeline in `view-host` | A bounded pool of decode workers off the UI thread (we propose 2), reading bytes through the engine's async read path (the UI thread does no filesystem calls, `tech.md`), scaling to 256 px, and handing a cached image handle to the renderer. An in-memory LRU cache with a byte cap (we propose 64 MiB, about 256 RGBA thumbnails at 256 × 256) keyed by entry id, size, and modified time. Cancelled on navigation |
| MOR-24 growth | We estimate +3 to +5 points: the primitive, grid integration, the pipeline, the cache, the limits below, and their tests. MOR-24 would go from 3 to about 6–8 points. The alternative is a separate story for thumbnails, which leaves MOR-24 at 3 points and lets the work be cut without reopening MOR-24. We recommend the separate story |
| Performance (`view.md` §8.1) | **First content ≤ 100 ms:** unaffected if tiles render with icons first and thumbnails replace them as they arrive; decoding must never gate the first frame. **Scrolling a 10,000-entry table ≤ 16 ms per frame:** the table is unaffected; the grid must reuse cached handles and never decode or rescale on the UI thread. Texture upload of newly visible thumbnails (256 KiB each at 256 × 256 RGBA) is the remaining per-frame cost and should be checked on the reference machine with the 10,000-entry fixture. **Filter keystroke and theme change within one frame:** unaffected, since neither re-decodes |
| Memory | The cache cap above, plus decoder peak memory per in-flight decode, bounded by the limits in §2.5 |

### 2.5 Safety

Decoding image files from the user's disk means parsing untrusted input, which
is attack surface. We propose these rules:

1. **Host-side only.** Decoding happens in `view-host` worker threads, never in
   Lua. Plugins never receive pixel data or bytes for thumbnails.
2. **Bounded input.** File size ≤ 20 MiB (as `view.md` §6.4 already says).
   Dimensions read from the header before full decode, with a cap we propose at
   8,192 px per side and 40 megapixels in total. Decoder allocation limits set
   through the `image` crate's limits API, verified against the pinned version.
3. **Bounded time.** A decode that exceeds 2 s is abandoned and its result
   discarded.
4. **Few formats.** PNG and JPEG are required; GIF (first frame) and WebP are
   optional. SVG files from the user's disk are not rendered as thumbnails; the
   `svg` feature stays for bundled icons only.
5. **Fail to the icon.** A failed, over-limit, timed-out, or unsupported decode
   shows the normal entry icon. A decoder panic is caught on the worker thread
   and treated as a failed decode. Failures are not plugin diagnostics, because
   they are not the plugin's fault.
6. **Scope by id.** `image` takes only a session id issued for the current
   location (plugin.md D6), so a plugin cannot point the decoder at any other file.

### 2.6 Recommendation

We recommend promoting V-019 to Must with the narrowed scope in §2.3, as a
separate story after the grid template (V4), at an estimated 3–5 points, with
PNG and JPEG only unless measurement shows the other decoders are cheap.

What would change this recommendation:

- **The hackathon timebox (2026-12-04, 2:00 PM Pacific).** If the grid template
  and the two Must plugins (`default-explorer`, `notes`) are not working by
  2026-11-30, we recommend keeping V-019 as Should and cutting it. The two Must
  plugins prove the plugin boundary; thumbnails make the demo better but do not
  prove anything the judges require.
- **Measured cost.** If the V1 measurement shows a large binary or compile-time
  increase, or the scrolling check misses 16 ms per frame, we recommend keeping
  it Should.

No edits to `view.md` or MOR-24 have been made.

## 3. Proposal P-B: plugin settings persistence (host-mediated)

### 3.1 Today

`plugin.md` §11 has no storage API. A plugin can keep state in its view state
for one view instance, and that state is lost on navigation, reload, and
restart. A notes view cannot remember that the user prefers "group by folder",
and a gallery cannot remember a tile size. `view.md` §3.2 says display settings
are "stored by the shell (Integration)", so a per-user storage location is
already expected to exist; plugins have no access to it.

### 3.2 Proposal

We propose a small `prefs` namespace:

```lua
local by = prefs.get("group_by")          -- value, or nil when unset
local ok, err = prefs.set("group_by", "tag")
prefs.set("group_by", nil)                -- removes the key
```

| Aspect | Proposal |
|---|---|
| Keys | Strings of 1–128 bytes from `[a-z0-9_.-]` |
| Values | Strings, numbers (integers, or finite floats; NaN and infinity rejected), booleans, and tables of those. A table is either an array (keys `1..n`) or a map with key-rule string keys; mixed tables are rejected. Nesting depth at most 4. No functions, userdata, threads, or cycles |
| Namespace | One namespace per plugin, keyed by the plugin `id`. A plugin cannot read or write another plugin's prefs |
| Size cap | 64 KiB per plugin, measured on the serialised form. A `set` that would exceed it fails and changes nothing |
| Where it is stored | The host writes one file per plugin under the per-user config directory, next to the user plugin directory of `plugin.md` §5.3 (for example `~/.config/morph/prefs/<id>.toml` and `%APPDATA%\morph\prefs\<id>.toml`). The exact path is fixed by the owning story. Never inside the repository or a plugin directory, and never at a path a plugin chooses |
| Format | We propose TOML, because `plugin-host` already depends on `toml` and no new dependency is needed. The owning story confirms that every allowed value round-trips |
| D2 | The plugin performs no filesystem writes. It hands a value to the host, and the host decides where and when to write. D2 ("plugins are read-only in v1") is about the user's files and holds unchanged |

### 3.3 Phase availability

We propose `prefs.get` and `prefs.set` in **`init` and `update` only**.

- `init` is where a view reads its remembered settings into its initial state.
- `update` is where a user action changes a setting, so that is where it is saved.
- **Not in `render`.** `render` must be pure (`plugin.md` §10.1) and may be
  called at any time. Reading prefs there would make its output depend on
  state outside `state` and `data`. A view reads prefs in `init` and keeps the
  values in its state.
- **Not in `matches` or the scraper phases.** `matches` decides which view fits
  a folder and should depend only on the folder; the user's per-folder view
  choice is already host-held (§8). Scrapers extract fields from files and have
  no use for settings.

Calling `prefs.*` in any other phase returns `nil, { code = "NotAvailable", ... }`,
following §11.

### 3.4 Errors

Fallible calls follow the §11 convention: `nil, err` with
`err = { code = "...", message = "..." }`.

| Code | When | Status |
|---|---|---|
| `NotAvailable` | Called outside `init` / `update` | Existing code |
| `TooLarge` | The plugin's serialised prefs would exceed 64 KiB | Existing code |
| `InvalidValue` | A key breaks the key rule, or a value has an unsupported type, a non-finite number, a mixed table, a cycle, or nesting deeper than 4 | **New code, flagged:** needs adding to the §11 code list |

Write failures (disk full, permission denied) happen after `set` has returned,
so they cannot be returned to the plugin. They become a warning diagnostic for
that plugin, and the in-memory value stays in effect for the session.

### 3.5 Behaviour and budget

1. **Snapshot in memory.** The host reads the plugin's prefs file off the
   plugin thread before `Load` and gives the worker an in-memory snapshot.
   `get` reads the snapshot. `get` after `set` in the same session returns the
   new value.
2. **Writes are queued, not performed on the plugin thread.** `set` validates
   the value, checks the cap, updates the snapshot, and queues the new snapshot
   to a host writer. The plugin's cost is validation and serialisation, which
   count against the calling phase's instruction and wall-clock budget.
3. **Debounced.** The writer coalesces changes per plugin and writes at most
   once every 500 ms (proposed value), so a slider dragged in `update` does not
   write on every step.
4. **Atomic.** The writer writes a temporary file in the same directory and
   renames it over the old file, so a crash leaves either the old or the new
   prefs, never a partial file.
5. **Shutdown flushes** pending writes, bounded by a short timeout (proposed
   500 ms), so this adds a known amount to the shutdown latency in design N10.
6. **Corrupt or unreadable file.** Treated as empty, with a warning diagnostic.
   The bad file is kept beside the new one (renamed with a `.bad` suffix) so the
   user can recover it.
7. **Reload keeps prefs.** The snapshot is host-held and survives `Reload`,
   unlike module-level Lua state.
8. **Removal.** Removing a plugin does not delete its prefs file in v1.

### 3.6 Priority and owner

We propose **Should** for v1.

Owner options:

1. **A new small story** (estimate 2–3 points) after MOR-20 (which builds the
   phase gating that `NotAvailable` relies on) and after the shell's settings
   storage exists.
2. **Attach to the shell's settings storage story** (the maintainer names this
   MOR-25), with the Lua surface in MOR-20. The repository records MOR-25 as
   choosing Plugin_Roots and wiring the Runtime into the app; settings storage
   is not mentioned there, so this needs confirming in Jira.

We recommend option 1. Both MOR-20 and MOR-25 are already scoped, and a Should
in its own story can be dropped before the deadline without reopening either.
P-B is **not** assigned to MOR-19.

## 4. Walls kept on purpose

We propose no change to the following limits. They are recorded here so the
reviewers can see they were considered, not overlooked.

| Wall | Where it is decided | Why it stays |
|---|---|---|
| No write access for plugins | `plugin.md` §2 and **D2** | File operations are host frame actions (`engine.md` D13). Third-party code must not be able to destroy the user's data. P-B does not change this: the host writes prefs to a host-chosen file, and the plugin touches no files |
| No subprocesses or other scraper languages | `plugin.md` **D7** ("Scrapers in Lua only for v1") and §20 | No arbitrary program execution, and a judge's machine needs nothing installed |
| No network access, no native Rust or Iced plugins | `plugin.md` §2 "Out of scope (v1)". There is no D-number for these | Same reasoning as D7: nothing to install, nothing that can leave the machine, and no native code outside the sandbox |
| Scrape budgets: 20 ms wall clock per entry, 4 MiB read per entry, 5,000 scraped entries per location | `plugin.md` §14 | These keep large folders smooth. Raising them is a performance decision with its own measurements, not a fix for plugin freedom |
| Render budgets: 50 ms for `init` / `render` / `update`; 5,000 nodes, depth 32, 4 KiB per text | `plugin.md` §14 | Same as above. Templates already show any number of entries without per-row nodes (D4) |
| One template per view | `plugin.md` §10.1, `view.md` D4 | One owner for focus, selection gestures, and type-ahead |
| Current-location scope | `plugin.md` §7.1 and D6 | Session ids scope every call by construction. Widening scope needs its own design |

Plugin write access would reverse D2 and would need its own proposal with its
own safety analysis. The author advises against it for the hackathon build.

## 5. Review checklist

Decisions the reviewers need to make:

1. Accept, amend, or reject each of A-1 to A-20 (§1.1).
2. Accept, amend, or reject each of N1 to N14 and N22 (§1.2), including the N9
   `Load` budget values (10 M instructions, 250 ms, 64 MiB).
3. Approve the remaining requirements change: N1 (R5.9, in MOR-21). N7 and N13
   are already in `requirements.md` as A-18 and A-19, and the case rule as
   A-20; approving those Additions in item 1 confirms them.
4. P-A: promote V-019 to Must or keep it Should; if promoted, choose a separate
   story or MOR-24 growth, and confirm the 2026-11-30 cut-off.
5. P-B: accept the `prefs` API shape, the new `InvalidValue` code, the
   `init` / `update` phase rule, and the 64 KiB cap; choose the owner.
6. Confirm the walls in §4 stay as they are.

After approval:

| Change | Who edits | In which story |
|---|---|---|
| A-1 to A-20, N1 to N14 and N22 into `plugin.md` | The plugin-runtime author (maintainer) | MOR-19, before it merges, as `requirements.md` already asks |
| N7 and N13 into `requirements.md` | Done (A-18, A-19), together with A-20 | MOR-19 |
| N1 into `requirements.md` (R5.9) | The scraper story's author | MOR-21, when P6 introduces priority |
| V-019 priority, slice, and §8.1 notes into `view.md` | The view spec owner (Anurag) | The thumbnail story, or MOR-24 if it grows |
| `prefs` into `plugin.md` §11 (namespace, phase table row, `InvalidValue` code) | The P-B story's author | The P-B story |

## 6. Related documents

- [Plugin specification](../plugin.md): §5 manifest and discovery, §11 host API,
  §12 sandbox, §13 runtime model, §14 budgets, §15 errors, §21 decisions
- [View specification](../view.md): §6.4 grid and thumbnails, §7 primitives,
  §8 and §8.1 rendering and performance targets, §9 V-019, §11 slices V1 and V8
- [Engine specification](../engine.md)
- [Plugin-runtime requirements](../../../.kiro/specs/plugin-runtime/requirements.md):
  "Additions to plugin.md" and "Out of scope"
- [Plugin-runtime design](../../../.kiro/specs/plugin-runtime/design.md): "Decisions"
- [Tech steering](../../../.kiro/steering/tech.md) and
  [product steering](../../../.kiro/steering/product.md)
