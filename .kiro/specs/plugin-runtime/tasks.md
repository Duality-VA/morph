# Implementation Plan — Plugin Runtime

Tasks are ordered so that each one leaves the workspace compiling. Tasks marked `*` are optional and can be cut without breaking the demo.

- [x] 1. Add runtime dependencies and wiring
  - Add `mlua` (`lua54`, `vendored`), `toml`, `serde`, `thiserror` to `plugin-host`
  - Add `proptest` as a dev-dependency in `plugin-host`
  - Pin every third-party version once in the workspace and reference it with `workspace = true`
  - Defer `tokio` to task 4, where the worker actor actually consumes it
  - Confirm `cargo check --workspace` passes
  - _Requirements: 1.1_

- [ ] 2. Model and parse the plugin manifest
  - Define `PluginManifest { id, name, version, api_version, entry, description }` with `serde`
  - Reject unknown `api_version` majors with `RuntimeError::Manifest`
  - Require `id` to equal the directory name
  - Unit tests: valid manifest, missing field, bad TOML, mismatched ID, wrong API major
  - _Requirements: 1.2, 8.1_

- [ ] 3. Implement discovery
  - Scan `plugins/*` for `plugin.toml`
  - Skip malformed plugins with a diagnostic instead of aborting startup
  - Detect duplicate IDs and keep the first, reporting the second
  - Return a deterministic, sorted plugin list
  - _Requirements: 1.1, 1.2, 1.4_

- [ ] 4. Build the worker actor
  - One `std::thread` per plugin owning an `mlua::Lua`
  - Request enum: `Render`, `Update`, `Reload`, `Shutdown`; responses carry a sequence number
  - Channel types: `std::sync::mpsc` inbound, `tokio::sync::mpsc` outbound
  - Catch panics at the thread boundary and surface them as `RuntimeError::Protocol`
  - Test: spawn, render, reload, shutdown without leaking threads
  - _Requirements: 1.3, 1.5, 6.1_

- [ ] 5. Install the Lua API surface
  - Inject `fs`, `ui`, `ui.*` constructors, `log`, and `session` tables
  - Return `nil, { code, message }` from fallible calls; undefined functions raise a catchable error naming the function
  - Capture `print` into the diagnostic buffer
  - Document each function in `docs/` and keep the steering file in sync
  - _Requirements: 3.5, 8.3_

- [ ] 6. Validate view definitions into `ViewNode`
  - Convert Lua tables into the typed tree; reject unknown element types with the element name in the message
  - Enforce depth ≤ 32, nodes ≤ 5,000, text ≤ 4 KiB
  - Detect duplicate element IDs within a definition
  - Unit tests for every element type plus each budget breach
  - _Requirements: 4.1, 4.4, 4.6_

- [ ] 7. Register views and evaluate matching
  - Store `matches` as a Lua registry reference per view
  - Evaluate predicates with a short instruction budget; a raising or slow predicate means "no match"
  - Fall back to the default view when nothing matches
  - Persist the per-folder choice and fall back cleanly when a view disappears
  - _Requirements: 2.1, 2.2, 2.3, 2.4, 2.5, 2.6_

- [ ] 8. Implement the data bridge
  - Route `fs.list`, `fs.stat`, and `fs.read` through `FileSystemProvider` on the async runtime
  - Reject paths outside the session root with a typed error
  - Enforce the 1 MiB read limit and paging cursors
  - Batch `needs` requests into one fetch per render pass
  - Test: out-of-root path rejected, oversized read rejected, paging covered to exhaustion
  - _Requirements: 3.1, 3.2, 3.3, 3.4_

- [ ] 9. Apply execution budgets
  - `set_hook` checking instructions and wall clock every 10k instructions
  - `set_memory_limit` at 64 MiB, reported as `Budget(Memory)`
  - Bounded wait for engine responses so a stalled provider becomes `Timeout`
  - Tests: infinite loop, memory bomb, slow data call — each yields a diagnostic and a live app
  - _Requirements: 6.2, 6.3_

- [ ] 10. Render `ViewNode` in `view-host`
  - Map every node type to an Iced element with theme tokens
  - Preserve focus and scroll for elements whose `id` is unchanged
  - Log a substitution when a node maps to a fallback
  - Snapshot test the mapping for a representative tree
  - _Requirements: 4.2, 4.3, 4.5, 5.2_

- [ ] 11. Route actions and hold view state
  - Widget callbacks emit `Action`; the router resolves the owning plugin and calls `update`
  - Ignore actions from stale sequence numbers
  - Dispatch `open` through the same path plugins use, then notify the plugin
  - Keyboard: arrows, Enter, type-ahead inside lists
  - _Requirements: 5.1, 5.2, 5.3, 5.4, 5.5, 5.6_

- [ ] 12. Implement diagnostics
  - Per-plugin ring buffer with plugin, view, operation, message, and timestamp
  - Panel in the shell with a retry action that reloads one plugin
  - Failed views render a recoverable diagnostic instead of an empty region
  - _Requirements: 6.1, 6.4, 6.5_

- [ ] 13. Ship the default explorer as a plugin
  - `plugins/default-explorer/` with manifest, entry, and tree view
  - Columns for name, size, and modified time; expand/collapse; hidden-file toggle
  - Verify it uses only documented API calls — no host special-casing
  - _Requirements: 10.1, 10.2, 10.3_

- [ ] 14. Ship a second, visually distinct view
  - `plugins/timeline/`: entries grouped by modified month with a density sidebar
  - Proves the boundary is real and gives the demo its "morph" moment
  - No changes to core crates to add it
  - _Requirements: 10.4_

- [ ] 15. Persist folder-to-view choices
  - Store `path → view` in a per-user config file, not inside the repository
  - Restore on open; fall back when the plugin or view is gone
  - _Requirements: 2.5, 2.6_

- [ ] 16. Property-based tests for the boundary
  - Arbitrary table shapes never panic the validator and always yield `Ok(Vec<ViewNode>)` or a typed `Protocol` error
  - Pagination: concatenating pages equals a single unpaged listing for the fake provider
  - Manifest parser: generated valid manifests always round-trip
  - Record in the submission write-up which invariant caught a real bug
  - _Requirements: 3.1, 4.1, 8.1_

- [ ] 17. Integration test and CI matrix
  - Launch the app headlessly against `tests/fixtures/`, assert entries and an action round-trip
  - Run the suite on Linux and Windows in CI
  - _Requirements: 1.1, 3.1, 5.4_

- [ ] 18. Performance pass
  - Fixture with 10,000 entries: first content frame without full enumeration
  - No UI-thread filesystem calls; verify with a profiling run
  - _Requirements: 9.1, 9.2, 9.3_

- [ ]* 19. Live refresh from watch events
  - Coalesce events, invalidate affected data, re-render with state intact
  - Handle watcher overflow via `RescanRequired`
  - _Requirements: 7.1, 7.2, 7.3, 7.4_

- [ ]* 20. API deprecation channel
  - Deprecated functions warn once per session with the replacement name
  - Document the migration path in `docs/`
  - _Requirements: 8.2, 8.4_
