# Requirements Document

Feature: plugin-runtime — Plugin Runtime (MOR-19)

## Introduction

Morph is a file explorer in which every view is a plugin, including the default
explorer. A plugin decides how the contents of a folder are shown, and it does so
only inside the **view area** of the window. The frame around it (toolbar, path
bar, places sidebar, status bar) belongs to the host and looks the same whatever
plugin is active. A plugin that misbehaves can break the view area and nothing
else.

This spec covers the foundation of the plugin runtime in the `plugin-host` crate,
tracked as Jira MOR-19 and as slices P1 and P2 of `docs/specs/plugin.md` §20:

- P1: manifest parsing and validation, discovery, and per-plugin diagnostics.
- P2: one OS thread per plugin, the request protocol, the Lua sandbox, and
  execution budgets.

`docs/specs/plugin.md` (Draft v0.1, 2026-11-23) is the source of truth. Where this
document and `plugin.md` disagree, `plugin.md` wins. Its decisions D1–D12 (§21)
are settled and are not reopened here.

This rewrite replaces the earlier version of this spec wholesale. The earlier
text described an obsolete model and is not kept for compatibility. `design.md`
and `tasks.md` in this directory still describe that obsolete model until the
design and task phases rewrite them.

Some acceptance criteria make decisions that `plugin.md` leaves open. Each one is
marked **(Addition A-n)** and listed in "Additions to plugin.md" at the end, so it
can be folded into `plugin.md` or overruled there.

## Glossary

Terms reused from `docs/specs/plugin.md` §3:

- **Host**: the Rust side of the plugin boundary: `plugin-host`, `view-host`, and the app shell.
- **Plugin**: a directory with a `plugin.toml` manifest and a Lua entry script.
- **View**: one way of presenting a folder. A plugin declares one or more.
- **Location**: the folder currently open in the window.

Terms specific to this spec:

- **Runtime**: the part of the Host implemented in the `plugin-host` crate. Every requirement in this spec names the Runtime or one of its parts below.
- **Caller**: the code that uses the Runtime's public API. In the product this is the app shell (MOR-25); in this story it is the test suite.
- **Plugin_Root**: one directory in the ordered list the Caller passes to Discovery. Each subdirectory of a Plugin_Root is a candidate Plugin.
- **Plugin_Directory**: the subdirectory of a Plugin_Root that holds one Plugin.
- **Manifest**: the parsed contents of a Plugin's `plugin.toml` (`plugin.md` §5.2).
- **Manifest_Parser**: the Runtime component that turns manifest text into a validated Manifest or a typed error.
- **Discovery**: the Runtime component that scans the Plugin_Roots, validates manifests, and resolves duplicate ids.
- **Plugin_Id**: the validated `id` of a Manifest, which equals its Plugin_Directory name.
- **API_Major**: the Runtime's plugin API major version. In this story it is `"1"`.
- **Entry_Script**: the Lua file named by the Manifest's `entry` field.
- **Plugin_Table**: the Lua table that the Entry_Script returns.
- **Worker**: the OS thread that the Runtime starts for one Plugin. The Worker alone creates, owns, and drops that Plugin's Lua state.
- **Request**: a message the Runtime sends to a Worker. The Request kinds are `Load`, `Matches`, `Init`, `Render`, `Update`, `Scrape(batch)`, `Reload`, and `Shutdown` (`plugin.md` §13).
- **Response**: a message a Worker sends back for one Request.
- **Sequence_Number**: the number the Runtime assigns to a Request and that its Response carries.
- **Sandbox**: the restricted set of Lua libraries and globals available to plugin code (`plugin.md` §12).
- **Module_Name**: the string argument a plugin passes to `require`.
- **Phase**: the plugin entry point being executed: `Load`, `matches`, `init`, `render`, `update`, `scrape.wants`, or `scrape.run`.
- **Budget**: the instruction, wall-clock, and memory limits that apply to one call in one Phase (`plugin.md` §14).
- **Budget_Monitor**: the Runtime component that enforces Budgets with an instruction-count hook.
- **Diagnostic**: one recorded event: time, Plugin_Id, optional View id, Phase, severity, message, and a Lua traceback where one exists.
- **Diagnostic_Buffer**: the per-plugin ring buffer that holds the most recent 200 Diagnostics.
- **Runtime_Diagnostics**: the Diagnostics that cannot be attributed to a valid Plugin_Id, such as an invalid manifest.
- **RuntimeError**: the error type of `plugin.md` §15.

## Requirements

### Requirement 1: Spec and steering match plugin.md

**User Story:** As a contributor, I want the plugin-runtime spec and the plugin-boundary steering to say what `docs/specs/plugin.md` says, so that no agent or person builds against the obsolete model.

#### Acceptance Criteria

1. THE `.kiro/specs/plugin-runtime/requirements.md`, `design.md`, and `tasks.md` documents SHALL describe the view-area-only model of `plugin.md` §1 and SHALL treat `plugin.md` decisions D1–D12 as settled.
2. THE `.kiro/steering/plugin-boundary.md` steering file SHALL state the rules of `plugin.md` for plugin authors: the package layout and manifest (§5), the module shape (§6), id-based data access (§7), templates and primitives styled by tokens (§10.1), `action.open` and `action.select` as the only host actions (§10.2), the API table and phase table (§11), the Sandbox (§12), and the Budgets (§14).
3. THE `.kiro/steering/plugin-boundary.md` steering file SHALL keep its `fileMatch` front matter for `plugins/**/*.lua`, `crates/plugin-host/**/*.rs`, and `crates/view-host/**/*.rs`.
4. THE spec and steering documents SHALL describe only constructs defined in `plugin.md`, and SHALL contain none of the superseded model's constructs: plugins owning or changing the frame, a data-prefetch declaration in the view table, a session object API, filesystem calls that take paths instead of session ids, list widgets outside the §10 templates, Lua functions attached to widgets as action handlers, instruction budgets other than those of §14, or error variants other than the six of §15.
5. THE `.kiro/` directory and every file under it SHALL remain tracked in git.

### Requirement 2: Manifest parsing and validation (P-002)

**User Story:** As a plugin author, I want a manifest with clear rules and clear rejection messages, so that I know why my plugin did not load.

#### Acceptance Criteria

1. THE Manifest_Parser SHALL accept manifest text in TOML with the fields `id`, `name`, `version`, `api_version`, `entry`, and `description`, as in `plugin.md` §5.2.
2. THE Manifest_Parser SHALL require the fields `id`, `name`, `version`, `api_version`, and `entry`, each as a TOML string, and SHALL treat `description` as an optional TOML string. **(Addition A-1)**
3. IF the manifest text is not valid TOML THEN THE Manifest_Parser SHALL return a typed error whose reason states that the TOML is invalid and includes the parser's location information.
4. IF a required field is missing or is not a TOML string THEN THE Manifest_Parser SHALL return a typed error whose reason names the field.
5. IF `id` is empty, is longer than 64 characters, or contains a character outside lowercase ASCII letters, ASCII digits, and `-` THEN THE Manifest_Parser SHALL return a typed error whose reason names the `id` value and the rule it breaks.
6. IF `id` differs from the Plugin_Directory name THEN Discovery SHALL reject the Plugin with a reason that names both the `id` and the directory name.
7. IF `name` is empty THEN THE Manifest_Parser SHALL return a typed error whose reason names the field. **(Addition A-1)**
8. IF `version` is not a semantic version as defined by SemVer 2.0.0 THEN THE Manifest_Parser SHALL return a typed error whose reason names the `version` value. **(Addition A-2)**
9. IF `api_version` is not a non-empty string of ASCII digits without a leading zero THEN THE Manifest_Parser SHALL return a typed error whose reason names the `api_version` value. **(Addition A-3)**
10. IF `api_version` is well formed and differs from API_Major THEN THE Manifest_Parser SHALL return a typed error whose reason names both the declared major and API_Major (`plugin.md` §16).
11. IF `entry` is empty, is an absolute path, has a root or drive prefix, or contains a `..` component THEN THE Manifest_Parser SHALL return a typed error whose reason names the `entry` value. **(Addition A-4)**
12. IF the `entry` path, once resolved against the Plugin_Directory with symbolic links followed, is not a regular file inside that Plugin_Directory THEN Discovery SHALL reject the Plugin with a reason that names the `entry` value. **(Addition A-4)**
13. WHEN the manifest text contains a key that is not one of the six defined fields THEN THE Manifest_Parser SHALL accept the Manifest and report one warning per unknown key, naming the key.
14. THE Manifest_Parser SHALL return either a Manifest or a typed error for every input string, and SHALL NOT panic.

### Requirement 3: Manifest serialisation (P-002)

**User Story:** As a maintainer, I want manifests to serialise back to TOML losslessly, so that the parser and the manifest type cannot drift apart unnoticed.

#### Acceptance Criteria

1. THE Runtime SHALL provide a serialiser that formats a Manifest as TOML text containing the six defined fields, omitting `description` when the Manifest has none.
2. FOR ALL valid Manifests, serialising and then parsing SHALL produce a Manifest equal to the original (round-trip property).
3. WHEN the Manifest_Parser parses the serialiser's output THEN THE Manifest_Parser SHALL report no unknown-key warnings.

### Requirement 4: Plugin discovery (P-001)

**User Story:** As a user, I want the app to find valid plugins and report broken ones without failing to start, so that one bad plugin never costs me the window.

#### Acceptance Criteria

1. THE Discovery SHALL take an ordered list of Plugin_Roots from the Caller and SHALL contain no hard-coded plugin locations.
2. WHEN Discovery scans a Plugin_Root THEN Discovery SHALL treat each immediate subdirectory that contains a `plugin.toml` file as a candidate Plugin, and SHALL ignore files and subdirectories without `plugin.toml`. **(Addition A-5)**
3. IF a Plugin_Root does not exist THEN Discovery SHALL skip that Plugin_Root and record an informational Runtime_Diagnostic naming its path. **(Addition A-5)**
4. IF a Plugin_Root or a `plugin.toml` file exists but cannot be read THEN Discovery SHALL skip it and record a Runtime_Diagnostic naming the path and the operating system's error message.
5. IF a candidate Plugin fails any rule of Requirement 2 THEN Discovery SHALL skip that Plugin, record a Runtime_Diagnostic that names the `plugin.toml` path and the reason, and continue with the remaining candidates.
6. WHEN a Manifest is accepted with unknown-key warnings THEN Discovery SHALL record each warning as a warning-severity Diagnostic in that Plugin's Diagnostic_Buffer.
7. IF two valid candidates declare the same Plugin_Id THEN Discovery SHALL keep the candidate from the earlier Plugin_Root in the Caller's list and record a duplicate-id Runtime_Diagnostic that names both `plugin.toml` paths.
8. THE Discovery SHALL order the accepted Plugins by Plugin_Id in ascending byte order, independent of directory enumeration order.
9. THE Runtime SHALL start Workers and send `Load` Requests in ascending Plugin_Id order.
10. WHEN Discovery and loading finish THEN THE Runtime SHALL return control to the Caller with every accepted Plugin either loaded or marked failed, including the case where no Plugin is valid.
11. THE Runtime SHALL expose a list of known Plugins with Plugin_Id, Manifest, Plugin_Directory, and load status (loaded, failed with reason, or stopped), sorted by Plugin_Id. **(Addition A-6)**
12. THE Discovery API SHALL document that it performs blocking filesystem calls and that the Caller must not invoke it on the UI thread.

### Requirement 5: Worker thread and request protocol (P-003)

**User Story:** As the app shell author, I want each plugin to run on its own thread behind a message protocol, so that Lua never runs on the UI thread and one plugin cannot stall another.

#### Acceptance Criteria

1. THE Runtime SHALL start exactly one Worker per loaded Plugin, and that Worker SHALL be the only thread that creates, uses, or drops the Plugin's Lua state.
2. THE Runtime SHALL name each Worker thread after its Plugin_Id. **(Addition A-7)**
3. THE Runtime SHALL deliver Requests to a Worker over a `std::sync::mpsc` channel and SHALL deliver Responses over a `tokio::sync::mpsc` channel (`plugin.md` §13).
4. THE Runtime SHALL define the Request type with exactly the kinds `Load`, `Matches`, `Init`, `Render`, `Update`, `Scrape(batch)`, `Reload`, and `Shutdown`.
5. THE Runtime SHALL implement `Load`, `Reload`, and `Shutdown` in this story.
6. WHEN a Worker receives `Matches`, `Init`, `Render`, `Update`, or `Scrape(batch)` THEN THE Worker SHALL send a Response carrying a `RuntimeError::Protocol` that names the Request kind as not yet supported, and SHALL remain able to process later Requests. **(Addition A-8)**
7. WHEN the Runtime sends a Request THEN THE Runtime SHALL assign it a Sequence_Number that is greater than every Sequence_Number previously assigned for that Plugin.
8. WHEN a Worker finishes a Request THEN THE Worker SHALL send exactly one Response that carries the Plugin_Id and the Request's Sequence_Number.
9. WHILE a Worker is executing a Request, THE Worker SHALL leave every later Request for that Plugin queued until the current Request has its Response, and SHALL process queued Requests under the priority rule of the approved MOR-21 amendment (`.kiro/specs/plugin-render-actions-scrapers/requirements.md`, Requirement 23, "Amendments to earlier specs"): `Shutdown` first, then Interactive and Control in arrival order, then Background. This supersedes the earlier send-order rule; there is still one Request in flight.
10. THE Runtime SHALL execute no Lua code on the Caller's thread.
11. IF a Worker thread panics THEN THE Runtime SHALL catch the panic at the Worker's thread boundary, record an error Diagnostic for that Plugin, mark that Plugin failed, and keep every other Plugin's Worker running.
12. IF a Request is sent to a Plugin whose Worker has terminated THEN THE Runtime SHALL return a typed error for that Plugin instead of panicking or blocking.

### Requirement 6: Loading a plugin (P-003)

**User Story:** As a plugin author, I want a failing entry script to fail only my plugin, with a message I can act on, so that I can fix it without restarting into a broken app.

#### Acceptance Criteria

1. WHEN a Worker processes `Load` THEN THE Worker SHALL create a fresh Sandbox, run the Entry_Script in it under the Load Budget, and require the script to return a Lua table.
2. WHEN the Entry_Script returns a table THEN THE Worker SHALL keep the Plugin_Table, and every function it contains, as Lua registry references inside the Worker, without serialising any part of it.
3. THE Worker SHALL perform no per-View validation or registration of the Plugin_Table during `Load`; that work belongs to the view registry in MOR-20.
4. IF the Entry_Script cannot be read when `Load` runs (for example, it was removed or became unreadable after Discovery accepted it), has a syntax error, raises an error, or returns a value that is not a table THEN THE Worker SHALL reply with `RuntimeError::Load` naming the cause, record an error Diagnostic with the Lua traceback where one exists, and mark the Plugin failed.
5. IF `Load` exceeds the Load Budget THEN THE Worker SHALL reply with `RuntimeError::Budget` for Phase `Load` and record an error Diagnostic.
6. THE Load Budget SHALL bound instructions, wall-clock time, and memory, with values recorded in `design.md`. **(Addition A-9)**
7. IF a Worker receives `Load` for a Plugin that is already loaded THEN THE Worker SHALL reply with `RuntimeError::Protocol` and keep the current Lua state. **(Addition A-10)**
8. WHEN one Plugin fails to load THEN THE Runtime SHALL keep every other Plugin loadable and usable.
9. IF the Entry_Script file is larger than 1 MiB THEN THE Worker SHALL refuse to read it, reply with `RuntimeError::Load` naming the file and the limit, and mark the Plugin failed. **(Addition A-19)**
10. IF the file system resolves the Entry_Script under an on-disk name whose letter case differs from `entry` in any path component THEN THE Worker SHALL reply with `RuntimeError::Load` naming both spellings and mark the Plugin failed. **(Addition A-20)**

### Requirement 7: Sandbox libraries (P-003)

**User Story:** As a user, I want plugin code confined to a small, known set of Lua libraries, so that a third-party plugin cannot touch my files or my system outside the API.

#### Acceptance Criteria

1. THE Sandbox SHALL provide the Lua 5.4 base library and the `string`, `table`, `math`, and `utf8` libraries.
2. THE Sandbox SHALL leave the globals `dofile`, `loadfile`, and `load` undefined.
3. THE Sandbox SHALL leave the globals `io`, `os`, `debug`, and `coroutine` undefined.
4. THE Sandbox SHALL leave `package.loadlib` undefined and SHALL provide no searcher that loads C modules.
5. THE Sandbox SHALL replace the global `print` with a function that records its arguments in the Plugin's Diagnostic_Buffer instead of writing to standard output.
6. THE Sandbox SHALL provide the restricted `require` of Requirement 8 as the only way to load additional Lua code.
7. THE Sandbox SHALL also leave `string.dump` and the globals `collectgarbage`, `rawset`, `rawget`, and `warn` undefined. **(Addition A-18)**

### Requirement 8: Restricted require (P-003)

**User Story:** As a plugin author, I want to split my plugin into modules, so that a larger view stays readable, while the host still keeps my code inside my own directory.

#### Acceptance Criteria

1. WHEN plugin code calls `require` with a Module_Name made of one or more dot-separated segments THEN THE Sandbox SHALL load the file formed by joining the segments with the platform path separator, appending `.lua`, and resolving the result against the Plugin_Directory; for example `require("views.cards")` loads `views/cards.lua`.
2. IF a Module_Name has an empty segment or a segment containing a character other than ASCII letters, ASCII digits, `_`, and `-` THEN THE Sandbox SHALL raise a catchable Lua error naming the Module_Name. **(Addition A-11)**
3. WHEN plugin code calls `require("../x")`, `require` with an absolute path, or `require` with a drive-prefixed path THEN THE Sandbox SHALL raise a catchable Lua error naming the Module_Name.
4. IF the resolved module file, with symbolic links followed, lies outside the Plugin_Directory THEN THE Sandbox SHALL raise a catchable Lua error naming the Module_Name.
5. WHEN plugin code calls `require` with the name of a C module THEN THE Sandbox SHALL raise a catchable Lua error naming the Module_Name and SHALL load no native code.
6. IF no module file exists for a valid Module_Name THEN THE Sandbox SHALL raise a catchable Lua error naming the Module_Name.
7. WHEN a module is required twice in the same Lua state THEN THE Sandbox SHALL return the value from the first load without running the module file again.
8. THE Sandbox SHALL run module code under the Budget of the call that invoked `require`.
9. IF a module file is larger than 1 MiB THEN THE Sandbox SHALL raise a catchable Lua error naming the Module_Name and the limit, without reading the file into Lua. **(Addition A-19)**
10. IF the file system resolves the module file under an on-disk name whose letter case differs from the Module_Name's segments in any path component THEN THE Sandbox SHALL raise a catchable Lua error naming the Module_Name and the on-disk spelling. **(Addition A-20)**

### Requirement 9: Execution budgets (P-012)

**User Story:** As a user, I want an infinite loop or a memory bomb in a plugin to end in a diagnostic, so that the window keeps working.

#### Acceptance Criteria

1. THE Budget_Monitor SHALL install an instruction-count hook that runs every 10,000 Lua instructions and checks both the instruction count and the elapsed wall-clock time of the current call (`plugin.md` §14).
2. THE Runtime SHALL set the Lua memory limit of each Plugin's Lua state to 64 MiB.
3. THE Budget_Monitor SHALL start each call's instruction count and wall-clock measurement at zero when the call begins.
4. THE Budget_Monitor SHALL select instruction and wall-clock limits by Phase, so that MOR-20 and MOR-21 add the `plugin.md` §14 limits for `matches`, `init`, `render`, `update`, `scrape.wants`, and `scrape.run` as configuration without changing the enforcement mechanism.
5. WHEN a call exceeds its instruction or wall-clock limit THEN THE Budget_Monitor SHALL end the call at the next hook check and the Worker SHALL report `RuntimeError::Budget` with the Phase and the kind of limit exceeded.
6. WHEN an allocation would exceed the Lua memory limit THEN THE Worker SHALL fail the current call with `RuntimeError::Budget` whose kind is memory.
7. WHEN any Budget is exceeded THEN THE Worker SHALL record an error Diagnostic naming the Phase and the limit, and the Runtime and every other Plugin SHALL keep working.
8. WHILE no call is executing in a Worker, THE Budget_Monitor SHALL consume no instruction or wall-clock budget.

### Requirement 10: Errors (P-012, P-013)

**User Story:** As the app shell author, I want typed errors that keep engine failures apart from plugin bugs, so that the shell can tell the user what actually went wrong.

#### Acceptance Criteria

1. THE Runtime SHALL define `RuntimeError` with exactly the six variants of `plugin.md` §15: `Manifest { path, reason }`, `Load { plugin, message }`, `Api { plugin, function, message }`, `Budget { plugin, phase, kind }`, `Protocol { plugin, message }`, and `Data(EngineError)`.
2. THE `RuntimeError::Data` variant SHALL wrap an `engine_core::EngineError` unchanged, so that engine cancellation and engine failures stay distinguishable from plugin faults.
3. THE Runtime SHALL define `Phase` with a value for each Phase in the Glossary, and SHALL define `BudgetKind` with at least the values instructions, wall clock, and memory.
4. THE Runtime SHALL derive `thiserror::Error` on `RuntimeError`, and each variant's message SHALL name the plugin or path it concerns.
5. THE Runtime SHALL return `RuntimeError` from every fallible public function in `plugin-host`.
6. THE Runtime SHALL contain no `unwrap()` or `expect()` on data that comes from the filesystem, from plugin code, or from user input.

### Requirement 11: Diagnostics and the log API (P-013)

**User Story:** As a plugin author, I want my messages and the host's errors in one bounded log per plugin, so that I can debug a view without a terminal.

#### Acceptance Criteria

1. THE Runtime SHALL keep one Diagnostic_Buffer per known Plugin that holds the most recent 200 Diagnostics and discards the oldest Diagnostic when a new one would exceed 200.
2. THE Runtime SHALL record in each Diagnostic the wall-clock time, the Plugin_Id, the View id when one applies, the Phase, a severity of info, warning, or error, the message, and the Lua traceback when one exists. **(Addition A-12 for severity)**
3. THE Sandbox SHALL provide `log.info`, `log.warn`, and `log.error`, each of which records its message in the Plugin's Diagnostic_Buffer with the matching severity.
4. WHEN plugin code calls `print` THEN THE Sandbox SHALL record the arguments, converted with `tostring` and joined by a tab character, as an info Diagnostic.
5. THE Runtime SHALL truncate a Diagnostic message longer than 4 KiB at a UTF-8 character boundary and mark it as truncated. **(Addition A-13)**
6. THE Runtime SHALL keep Runtime_Diagnostics in a separate buffer of the same capacity and record shape.
7. THE Runtime SHALL expose snapshots of each Diagnostic_Buffer and of Runtime_Diagnostics to the Caller as owned data containing no Lua types.
8. THE Runtime SHALL write no file contents into any Diagnostic.
9. WHEN a Plugin is reloaded THEN THE Runtime SHALL keep that Plugin's existing Diagnostics. **(Addition A-14)**

### Requirement 12: Host facts and API surface (§11, §16)

**User Story:** As a plugin author, I want to know which API and platform I run on, and to get a clear error for a misspelled API call, so that my plugin can adapt and fail clearly.

#### Acceptance Criteria

1. THE Sandbox SHALL provide `host.api_version` as the string `"1"` and `host.platform` as `"linux"` on Linux and `"windows"` on Windows.
2. WHEN plugin code assigns to a field of `host` THEN THE Sandbox SHALL raise a catchable Lua error naming the field, and THE Runtime SHALL never read `host` values back from Lua.
3. WHEN plugin code calls a function in the `log` or `host` namespace that does not exist THEN THE Sandbox SHALL raise a catchable Lua error naming the function (`plugin.md` §11).
4. THE Sandbox SHALL make `log.*` and `host.*` available during the `Load` Phase. **(Addition A-15)**
5. THE Sandbox SHALL use snake_case for every Lua-facing identifier it defines.

### Requirement 13: Reload (P-014)

**User Story:** As a plugin author, I want to reload one plugin without restarting Morph, so that I can iterate on a view in seconds.

#### Acceptance Criteria

1. WHEN a Worker processes `Reload` THEN THE Worker SHALL drop the Plugin's current Lua state, create a fresh Sandbox, and run the Entry_Script again as in Requirement 6.
2. WHEN a Plugin is reloaded THEN THE Runtime SHALL carry no module-level Lua state from the previous load into the new one, so that a counter kept in the Entry_Script restarts from its initial value.
3. THE Worker SHALL re-run the Entry_Script named by the Manifest accepted at Discovery and SHALL not re-read `plugin.toml`. **(Addition A-16)**
4. IF the reloaded Entry_Script fails THEN THE Worker SHALL report the failure as in Requirement 6 and leave the Plugin failed with no Lua state from the previous load.
5. IF `Reload` is requested for a Plugin whose Worker has terminated after a panic THEN THE Runtime SHALL start a new Worker for that Plugin and load it. **(Addition A-17)**
6. WHEN one Plugin is reloaded THEN THE Runtime SHALL leave every other Plugin's Lua state untouched.

### Requirement 14: Shutdown and thread lifecycle (P-003)

**User Story:** As a maintainer, I want shutdown to join every plugin thread, so that the app exits cleanly and tests can prove no thread leaks.

#### Acceptance Criteria

1. WHEN the Caller requests Runtime shutdown THEN THE Runtime SHALL send `Shutdown` to every live Worker and join every Worker thread before returning.
2. WHEN a Worker processes `Shutdown` THEN THE Worker SHALL send its Response, drop its Lua state, and exit its thread.
3. IF a Worker is executing a call when shutdown is requested THEN THE Runtime SHALL let the Budget_Monitor end that call and then join the Worker.
4. WHEN the Runtime is dropped without an explicit shutdown THEN THE Runtime SHALL perform the same shutdown.
5. WHEN shutdown completes THEN THE Runtime SHALL report zero live Workers and the result of every join.

### Requirement 15: Crate boundaries and constraints

**User Story:** As a maintainer, I want the runtime to respect the workspace's architecture rules, so that the plugin boundary stays real.

#### Acceptance Criteria

1. THE `plugin-host` crate SHALL depend only on `engine-core`, `mlua`, `thiserror`, `toml`, and `tokio`, each declared with `workspace = true`, plus dev-dependencies, and SHALL NOT depend on `iced`, `view-host`, or `app`.
2. THE `plugin-host` crate SHALL use the workspace `tokio` pin with default features off and only the features it needs, including `sync`.
3. THE public API of `plugin-host` SHALL expose no `mlua` type, no raw platform handle, and no open file descriptor.
4. THE `plugin-host` crate SHALL contain no `unsafe` code.
5. THE `plugin-host` crate SHALL carry a doc comment on every public item that states its contract.
6. THE `plugin-host` crate SHALL use `std::path` for every path and SHALL hard-code no path separator.
7. THE change SHALL add no new crate to the workspace.

### Requirement 16: Tests

**User Story:** As a judge or reviewer, I want tests that exercise each boundary rule, so that the runtime's claims are observed rather than asserted.

#### Acceptance Criteria

1. THE manifest unit tests SHALL cover invalid TOML, a missing required field, an `id` that differs from its directory name, an `id` with a character outside the allowed set, a wrong `api_version` major, and an unknown key that yields only a warning.
2. THE discovery test SHALL place a valid, an invalid, and a duplicate plugin under the Plugin_Roots and SHALL assert that the valid Plugin loads, that both others produce Diagnostics, and that startup completes.
3. THE sandbox test SHALL assert that `io`, `os`, `debug`, `coroutine`, `dofile`, `loadfile`, and `load` are undefined in plugin code.
4. THE require test SHALL assert that `require("../x")`, `require` with an absolute path, and `require` of a C module each raise a catchable error.
5. THE budget tests SHALL assert that an infinite loop, a memory bomb, and an Entry_Script that raises each produce a Diagnostic, and that the Runtime and another loaded Plugin keep working afterwards.
6. THE reload test SHALL assert that a counter kept in the Entry_Script restarts from its initial value after `Reload`.
7. THE shutdown test SHALL assert that every Worker thread has been joined and that zero Workers remain live.
8. THE panic test SHALL trigger a panic on one Worker through a test-only mechanism and SHALL assert that the other Plugins keep working.
9. THE property test suite SHALL check with `proptest` that generated valid Manifests round-trip through serialisation and parsing.
10. THE property test suite SHALL check with `proptest` that arbitrary manifest text never panics the Manifest_Parser.
11. THE fixture plugins SHALL live under `crates/plugin-host/tests/fixtures/`.
12. THE tests SHALL sort collections before asserting on them and SHALL NOT depend on directory enumeration order.

### Requirement 17: Quality gates

**User Story:** As a maintainer, I want the story to count as done only when the workspace gates pass on both platforms, so that nothing is claimed that was not observed.

#### Acceptance Criteria

1. WHEN the story is reported done THEN `cargo fmt --all` (leaving no diff), `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` SHALL have passed on Linux.
2. WHEN the story is reported done THEN `cargo test --workspace` SHALL have passed on Windows, run directly with cargo on a Windows development machine or through `tests/vm/windows/vm.sh test` from a Linux host.
3. THE completion report SHALL state the observed result of each gate and the platform it ran on.

## Out of scope

These items belong to later stories. Do not add them to MOR-19.

| Item | Owner |
|---|---|
| Session ids, entry tables, `ctx`, `data`, `fs.list` / `fs.stat` / `fs.read`, incremental entry updates (P3) | MOR-20 |
| View registry, per-View validation (`id`, `title`, `icon`, `matches`), `matches` scoring, view-choice policy, per-folder session memory (P4) | MOR-20 |
| Executing `matches`, `init`, `render`, `update`, and `scrape`, and their §14 limits | MOR-20 (`matches`, `init`), MOR-21 (the rest) |
| `ui.*`, `action.*`, `fmt.*`; view definition → `ViewNode` conversion and its budgets (5,000 nodes, depth 32, 4 KiB text, 4 KiB action); action routing (P5) | MOR-21 |
| Scrapers: batching, validation, cache, cancellation, render/update priority over scrape batches (P6) | MOR-21 |
| Templates, primitives, tokens, the frame, the failure card, the diagnostics panel UI | MOR-22, MOR-23, MOR-24 |
| Choosing the Plugin_Roots (bundled and user directories) and wiring the Runtime into the app | MOR-25 |
| A startup or `require` timeout/watchdog for plugin source on slow or hung network shares (reads of plugin source are blocking and outside every Budget) | MOR-25 |
| Shipped plugins `default-explorer`, `notes`, `timeline` | MOR-26 |
| Should items: auto-reload on file change (P-015), persisted view choice (P-007), visible-first scraping (P-011), deprecation warnings (P-016) | Future, not scheduled |

## Traceability

| MOR-19 acceptance criterion | Requirements |
|---|---|
| Spec and steering match `plugin.md` | 1 |
| Manifest unit tests: invalid TOML, missing field, id mismatch, bad charset, wrong API major, unknown key | 2, 16.1 |
| Valid, invalid, and duplicate plugin: valid loads, others diagnosed, startup completes | 4, 16.2 |
| Sandbox lacks `io`, `os`, `debug`, `coroutine`, `dofile`, `loadfile`, `load` | 7, 16.3 |
| `require("../x")`, absolute path, and C module refused | 8, 16.4 |
| Infinite loop, memory bomb, raising script each diagnosed; host and other plugins keep working | 6, 9, 16.5 |
| Reload discards module-level state | 13, 16.6 |
| Shutdown joins every thread; none left behind | 14, 16.7 |
| Property test: valid manifests round-trip | 3, 16.9 |
| Property test: arbitrary text never panics the parser | 2.14, 16.10 |
| fmt, clippy, and test pass on Linux and Windows | 17 |

| `plugin.md` §18 ID | Requirements |
|---|---|
| P-001 Discovery | 4 |
| P-002 Manifest validation | 2, 3 |
| P-003 Thread and sandbox | 5, 6, 7, 8, 14 |
| P-012 Budgets | 9, 10 |
| P-013 Diagnostics | 10, 11 |
| P-014 Reload | 13 |

## Additions to plugin.md

These decisions are not in `docs/specs/plugin.md`. They should be added to it, or
overruled there, before MOR-19 merges.

| # | Addition | Reason |
|---|---|---|
| A-1 | Required manifest fields are `id`, `name`, `version`, `api_version`, `entry`; `description` is optional; `name` must be non-empty | §5.2 lists the fields but not which are required |
| A-2 | `version` must be valid SemVer 2.0.0 | §5.2 says "semantic version" in a comment without a validation rule |
| A-3 | `api_version` must be ASCII digits without a leading zero, so `"1.0"` and `"01"` are rejected | §16 calls it "a major version as a string" but does not define the format |
| A-4 | `entry` must be relative, contain no `..`, and resolve to a regular file inside the Plugin_Directory | Keeps the entry script inside the plugin, matching the `require` rule of §12 |
| A-5 | A missing Plugin_Root is an info diagnostic; subdirectories without `plugin.toml` are ignored | The user plugin directory often does not exist, and stray folders should not produce noise |
| A-6 | The Runtime exposes a sorted list of known plugins with their load status | §18 P-013 says diagnostics are exposed to the shell; the shell also needs to know which plugins loaded |
| A-7 | Worker threads are named after their Plugin_Id | Makes panics and thread-leak tests diagnosable |
| A-8 | Requests not implemented yet reply with `RuntimeError::Protocol` | §13 defines the request set, and MOR-19 implements only part of it |
| A-9 | `Load` runs under a bounded instruction, wall-clock, and memory budget, with values chosen in `design.md` | §14 has no row for loading the entry script |
| A-10 | `Load` on an already-loaded plugin is a protocol error; `Reload` is the only way to replace a state | §13 does not say what a repeated `Load` does |
| A-11 | Module_Name segments use ASCII letters, digits, `_`, and `-` | §12 forbids `..` and absolute paths; a positive charset rule is simpler to verify on both platforms |
| A-12 | Diagnostics carry a severity of info, warning, or error | §11 has `log.info`, `log.warn`, `log.error`, but §15 does not list a severity field |
| A-13 | Diagnostic messages are capped at 4 KiB | Keeps the 200-entry buffer bounded in memory |
| A-14 | A plugin's diagnostics survive its reload | The user needs to see why a plugin failed after retrying it |
| A-15 | `log.*` and `host.*` are available while the entry script runs | The §11 phase table does not list the load phase |
| A-16 | `Reload` re-runs the entry script and does not re-read `plugin.toml` | Manifest changes go through discovery again; auto-reload is P-015 |
| A-17 | `Reload` of a plugin whose Worker panicked starts a new Worker | Makes "Retry" (`view.md` §5.2) work after a panic |
| A-18 | The sandbox also removes `string.dump`, `collectgarbage`, `rawset`, `rawget`, and `warn` | `string.dump` produces bytecode; `collectgarbage` distorts the memory budget; `rawset`/`rawget` bypass the locked `host`/`log` metatables; `warn` is a free output channel that would bypass diagnostics (design N7) |
| A-19 | Entry and module source files over 1 MiB are refused | The host reads source outside Lua's memory accounting, so the read needs its own cap (design N13) |
| A-20 | `require` module names and the manifest `entry` must match the on-disk letter case of the file and its directories | Case-insensitive file systems such as Windows' would load `views/cards.lua` for `require("Views.Cards")` (or `init.lua` for `entry = "Init.lua"`), and the same plugin would fail on Linux; an exact match keeps plugins portable and stops one file being cached under two names |
