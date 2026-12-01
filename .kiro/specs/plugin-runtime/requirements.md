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

Requirements 18 to 31 extend this spec with Jira story MOR-26, "Integration:
shipped plugins and POC acceptance" (slices P7 and P8, requirement P-017). They
depend on MOR-21 (rendering, actions, scrapers), MOR-23 (templates), MOR-24
(primitives and view-area states), and MOR-25 (the running app). The timeline
plugin (P-018), the demo video, the GitHub mirror, and the submission write-up
are out of scope. Observed results (acceptance, performance, gates) are recorded
in the Completion_Report when the runs happen, never in this document.
`design.md` and `tasks.md` do not yet cover Requirements 18 to 31.

Some acceptance criteria make decisions that `plugin.md` leaves open. Each one is
marked **(Addition A-n)** and listed in "Additions to plugin.md" at the end, so it
can be folded into `plugin.md` or overruled there. A criterion that only restates
a rule already settled in `plugin.md` or `view.md` cites that section instead and
carries no A-n mark.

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

Terms specific to Requirements 18 to 31 (MOR-26, integration):

- **Frame**: the host-owned window parts around the view area (`view.md` §4).
- **Public_API**: the Host API of `plugin.md` §11 together with the Sandbox of §12.
- **API_Allowlist**: the set of global names that plugin code may read, made of the Sandbox's Lua globals and the Public_API namespaces. The names `_G` and `_ENV` are not in the API_Allowlist.
- **Default_Explorer**: the shipped plugin in `plugins/default-explorer/` with the Views `details`, `tree`, and `icons`.
- **Notes_Plugin**: the shipped plugin in `plugins/notes/` with the View `cards`.
- **Demo_Fixtures**: the committed folders under `tests/fixtures/demo/`: the **Mixed_Fixture** (files of several types) and the **Notes_Fixture** (Markdown notes).
- **Large_Fixture**: a listing of 10,000 entries that the Performance_Check generates in memory at test time. It creates no file on disk.
- **Global_Scan_Test**: the test that scans the Lua sources of a shipped plugin for globals outside the API_Allowlist and for any reference to `_G` or `_ENV`. It is a defence-in-depth check; the Sandbox is what confines plugin code.
- **Boundary_Scan_Test**: the test that scans the Rust sources under `crates/engine-core/src/` for plugin ids and content-type terms, and the Discovery, Worker, and Sandbox sources for the id `default-explorer`.
- **Golden_Test**: a test that renders a shipped View for a Page_Description and compares the `ViewNode` JSON with an expected file.
- **Page_Description**: a list kept in a Golden_Test with one record per Demo_Fixture entry (name, kind, size, and modification time), from which the Golden_Test builds the `DirectoryPage` it feeds to the Runtime.
- **Repository_Root**: the directory that holds the workspace `Cargo.toml` and the `plugins/` and `tests/` directories. A test finds it from `CARGO_MANIFEST_DIR`, so a path under it keeps working when `cargo test` runs with the crate directory as the working directory.
- **Tag_Group**: a group of the `cards` View whose id and title are the exact text of one tag.
- **Performance_Check**: the release-only, ignored-by-default test that measures first content time and scroll frame time on the Large_Fixture.
- **View_Switcher**: the frame control that lists the Views scoring above 0 for the current Location (`plugin.md` §8).
- **Acceptance_Run**: one recorded execution of the POC acceptance steps of Requirement 28 on one platform, automated or manual.
- **Completion_Report**: the written account of the story's observed results; observed results are recorded there and never in this document.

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

1. THE `plugin-host` crate SHALL depend only on `engine-core`, `view-model`, `mlua`, `thiserror`, `toml`, and `tokio`, each declared with `workspace = true`, plus dev-dependencies, and SHALL NOT depend on `iced`, `view-host`, or `app`.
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

### Requirement 18: The default-explorer package (P-017, P7)

**User Story:** As a user, I want the default explorer to be a normal plugin with three views, so that the first thing I see is an ordinary file explorer and the plugin boundary has no privileged path.

#### Acceptance Criteria

1. THE Default_Explorer SHALL live in the Repository_Root's `plugins/default-explorer/` with a `plugin.toml` Manifest whose `id` is `default-explorer`, an `init.lua` Entry_Script, and its view modules under `views/`.
2. THE Default_Explorer Manifest SHALL pass the Manifest_Parser and Discovery with no warning and no Runtime_Diagnostic.
3. THE Default_Explorer SHALL declare exactly three Views, with the ids `details`, `tree`, and `icons` and the titles `Details`, `Tree`, and `Icons`. **(Addition A-45)**
4. THE `details` View SHALL render the `ui.table` template with four columns, in this order: the fields `name`, `size`, `kind`, and `modified`, where the `kind` column carries the label "Type". The field reference `type` is not valid and SHALL NOT appear in the view definition.
5. THE `tree` View SHALL render the `ui.tree` template.
6. THE `icons` View SHALL render the `ui.grid` template.
7. THE `matches` function of each Default_Explorer View SHALL return 1 for every Location.
8. THE `details` View SHALL show the `size` and `modified` values as the Frame shows them, which the `ui.table` template does by field type (`view.md` §6.1), and SHALL make no `fmt.*` call for a column. The `fmt.*` namespace remains available to a View built from primitives (`plugin.md` §11).
9. THE Default_Explorer SHALL provide a `README.md` that describes its three Views and states that it uses only the Public_API.

### Requirement 19: The default explorer uses only the public API (P-017)

**User Story:** As a maintainer, I want a test that proves the default explorer reaches nothing but the documented API, so that "no privileged path" is observed rather than asserted.

#### Acceptance Criteria

1. THE API_Allowlist SHALL consist of the Lua 5.4 globals and library members that the Sandbox provides (Requirement 7), except `_G` and `_ENV`, and the namespaces and functions of `plugin.md` §11.
2. THE Global_Scan_Test SHALL scan every Lua source file under the Repository_Root's `plugins/default-explorer/` and SHALL collect every global name that the sources read or assign.
3. IF the Global_Scan_Test finds a global name that is not in the API_Allowlist THEN THE Global_Scan_Test SHALL fail and name the file and the global name, and SHALL name the line where the implementation can report one. **(Addition A-37)**
4. THE Global_Scan_Test SHALL treat a local variable, a function parameter, and a module-local name as non-global, and SHALL collect the global names read or assigned inside the body of every function the source defines, not only the names the chunk touches when it loads. Serving a chunk to `load` alone does not meet this criterion, because a function body runs only when it is called; the test SHALL use a source scan, or a scan that also calls each function. **(Addition A-37)**
5. WHEN a Lua source file under the Repository_Root's `plugins/default-explorer/` assigns a global variable THEN THE Global_Scan_Test SHALL fail and name the file and the global name. **(Addition A-22)**
6. THE Global_Scan_Test SHALL apply the same API_Allowlist and the same scanner to the Repository_Root's `plugins/notes/`.
7. THE Discovery, Worker, and Sandbox code SHALL load the Default_Explorer through the same code path as a third-party Plugin, with no branch in any of those three components that tests for the Plugin_Id `default-explorer`. This criterion does not cover the app shell, whose "Use default explorer" fallback names the Plugin_Id.
8. IF a Lua source file under the Repository_Root's `plugins/default-explorer/` or `plugins/notes/` contains the identifier `_G` or `_ENV` THEN THE Global_Scan_Test SHALL fail and name the file and the line. **(Addition A-37)**
9. THE Boundary_Scan_Test of Requirement 28.4 SHALL scan the sources of the Discovery, Worker, and Sandbox components (`crates/plugin-host/src/discovery.rs`, `worker.rs`, and `sandbox.rs`) for the text `default-explorer` and SHALL fail if it appears in any of them, so that criterion 7 is observed rather than asserted.

### Requirement 20: The notes package and its `matches` (P-017, P8)

**User Story:** As a user, I want a folder of Markdown files to appear as notes without any configuration, so that Morph shows its purpose when I open the folder.

#### Acceptance Criteria

1. THE Notes_Plugin SHALL live in the Repository_Root's `plugins/notes/` with a `plugin.toml` Manifest whose `id` is `notes`, an `init.lua` Entry_Script, and its modules under `views/`.
2. THE Notes_Plugin Manifest SHALL pass the Manifest_Parser and Discovery with no warning and no Runtime_Diagnostic.
3. THE Notes_Plugin SHALL declare exactly one View, `cards`, with the title `Notes`. **(Addition A-45)**
4. WHEN at least half of the entries in `ctx.sample` have `ext` equal to `md` THEN THE `matches` function of the `cards` View SHALL return 60.
5. IF fewer than half of the entries in `ctx.sample` have `ext` equal to `md` THEN THE `matches` function of the `cards` View SHALL return 0.
6. IF `ctx.sample` is empty THEN THE `matches` function of the `cards` View SHALL return 0, as the `plugin.md` §6 example does with `#ctx.sample > 0 and md * 2 >= #ctx.sample`.
7. FOR ALL generated samples, THE `matches` function SHALL return 60 when the sample is not empty and twice the count of `md` entries is at least the sample size, and SHALL return 0 otherwise (metamorphic property over sample composition).
8. THE Notes_Plugin SHALL provide a `README.md` that describes the `cards` View, the front matter it reads, and the 8 KiB read limit.

### Requirement 21: The notes scraper (P-017, P-010, P8)

**User Story:** As a user, I want each note's title, tags, and a short excerpt shown on its card, so that I can recognise a note without opening it.

#### Acceptance Criteria

1. THE Notes_Plugin scraper SHALL declare the fields `title` as `text`, `tags` as `list`, and `excerpt` as `text`, and SHALL declare a `version`.
2. THE `wants` function of the scraper SHALL return true only for file entries whose `ext` is `md`, and SHALL perform no `fs` call.
3. WHEN the scraper runs for an entry THEN THE scraper SHALL read at most the first 8 KiB (8,192 bytes) of that entry through `fs.read`.
4. WHEN the read bytes, after dropping one leading UTF-8 byte order mark (EF BB BF) if present, begin with a `---` line and contain a later `---` line THEN THE scraper SHALL parse the YAML front matter between them for `title` and `tags`. A line ends with LF or CRLF, or at the end of the input, and the scraper SHALL NOT include a CR in any value it returns. **(Addition A-40)**
5. THE scraper SHALL accept `tags` as a YAML inline list (`[a, b]`), as a YAML block list (`- a` lines), and as a single scalar value, which is one tag. **(Addition A-42)**
6. WHEN front matter has a `title` whose value, with surrounding quotes and whitespace removed, is not empty THEN THE scraper SHALL return that value as the `title` field. IF that value is empty (a `title:` with no value, a whitespace-only value, or a quoted empty string) THEN THE scraper SHALL omit the `title` field, so that the host shows the entry name for that card (`view.md` §6.4). **(Addition A-46)**
7. THE scraper SHALL return as `excerpt` the text of the first paragraph that follows the front matter, or the first paragraph of the read bytes when there is no front matter, with a leading `---` line dropped, Markdown heading markers removed and line endings normalised to LF, then truncated to the `text` field limit of `plugin.md` §9.1 at a UTF-8 character boundary, so that the cut does not depend on CRLF. **(Addition A-24)**
8. IF the closing `---` line (with LF or CRLF ending, as in criterion 4) is not within the first 8 KiB THEN THE scraper SHALL return no `title` and no `tags` for that entry, SHALL treat the read bytes as body, and SHALL return the excerpt of that body. **(Addition A-24)**
9. IF the read bytes end inside a multi-byte UTF-8 sequence THEN THE scraper SHALL drop the incomplete sequence and SHALL NOT return a malformed text value.
10. IF the front matter is malformed or the file is empty THEN THE scraper SHALL return the fields it could determine, or `nil` when none, and SHALL NOT raise an error.
11. IF `fs.read` returns `nil, err` THEN THE scraper SHALL return `nil` for that entry and SHALL NOT raise an error.
12. THE scraper SHALL return at most 32 tags per entry, matching the `list` limit of `plugin.md` §9.1. IF a tag is longer than the `text` limit of 1 KiB (1,024 bytes) THEN THE scraper SHALL drop that tag and SHALL NOT truncate it. IF more than 32 tags remain after empty and oversize tags are dropped THEN THE scraper SHALL return the first 32 in the order in which they appear in the front matter. **(Addition A-47)**
13. FOR ALL generated Markdown byte strings, THE scraper SHALL return either `nil` or a table whose values conform to the declared field types, and SHALL raise no Lua error (robustness property).
14. FOR ALL generated front matter built from a title and a list of tags, THE scraper SHALL return the same `title` and `tags` for the inline-list and block-list spellings, and, when the list holds at most one tag, for the scalar spelling too (metamorphic property). **(Addition A-42)**
15. FOR ALL generated Markdown byte strings of at most 4 KiB that contain no CR and do not begin with a UTF-8 byte order mark, THE scraper SHALL return the same field values for the byte string, for the same byte string with every LF replaced by CRLF, and for the byte string with one leading UTF-8 byte order mark added (metamorphic property). **(Addition A-40)**
16. FOR ALL generated tag lists whose tags have byte lengths from 0 to 1,100 and whose count is from 0 to 40, THE scraper SHALL return the tags of the list that are not empty and not longer than 1,024 bytes, each unchanged and in the original order, limited to the first 32 of them (filter property). **(Addition A-47)**
17. FOR ALL generated `title` values, THE scraper SHALL return a `title` field only when the value, with surrounding quotes and whitespace removed, is not empty, and every returned `title` SHALL be non-empty (invariant property). **(Addition A-46)**

### Requirement 22: The notes cards view (P-017, P8)

**User Story:** As a user, I want notes as cards grouped by tag, with a way to turn grouping off, so that I can see both the structure and the plain list.

#### Acceptance Criteria

1. THE `cards` View SHALL render the `ui.grid` template with a card per entry that shows the `title`, the `excerpt`, and the `tags` fields, and SHALL fall back to the entry name when `title` is absent (`view.md` §6.4).
2. WHEN the `cards` View opens THEN THE `cards` View SHALL render with the grouping "by tag", as defined in criteria 10 to 12.
3. THE `cards` View SHALL render two `ui.button` primitives, labelled "by tag" and "no grouping", above the grid, and SHALL give the button of the active grouping the style `primary` and the other button the style `secondary`. **(Addition A-43)**
4. WHEN the user presses the "by tag" button THEN THE Runtime SHALL deliver the button's action to the `update` function of the `cards` View, and THE `cards` View SHALL re-render with the grouping "by tag" and the "by tag" button in the style `primary`.
5. WHEN the user presses the "no grouping" button THEN THE Runtime SHALL deliver the button's action to the `update` function of the `cards` View, and THE `cards` View SHALL re-render as one grid that passes no `groups` property, so that the host draws no group header, with the "no grouping" button in the style `primary`. **(Addition A-43)**
6. THE `cards` View SHALL keep the grouping choice in its view state, so that the choice survives scrape batches and store changes within the same View session.
7. THE `cards` View SHALL use only the actions `action.open`, `action.select`, and plain action tables routed to `update` (`plugin.md` §10.2).
8. THE `cards` View SHALL style every element through tokens (`plugin.md` §10.1) and SHALL name no literal color or pixel font size.
9. WHEN scrape batches deliver fields after the first frame THEN THE `cards` View SHALL show cards without fields at once, in the trailing group `Other` while the grouping is "by tag" (the by-tag state always passes a `groups` list, empty until a tag is known), and SHALL add titles, excerpts, and tags as the batches finish, moving each card to its Tag_Group. **(Addition A-43)**
10. WHILE the grouping is "by tag", THE `cards` View SHALL place each entry that has at least one tag in exactly one Tag_Group, namely the Tag_Group of the first of its tags in ascending byte order of the tag text, so that the host records no duplicate-group note (`view.md` §6.4). **(Addition A-36)**
11. THE `cards` View SHALL use the exact tag text, compared case-sensitively and without further normalisation, as both the id and the title of a Tag_Group, so that the tags `Rust` and `rust` form two Tag_Groups. A tag whose text is empty SHALL NOT count as a tag. **(Addition A-36)**
12. WHILE the grouping is "by tag", THE `cards` View SHALL pass its Tag_Groups to the grid in ascending byte order of their tag text and SHALL place entries without a tag in no group, so that the host collects them in its trailing group `Other` (`view.md` §6.4). A tag whose text is `Other` forms an ordinary Tag_Group at its alphabetical position, so it and the host's trailing group can both be titled `Other`; the plugin SHALL NOT rename either. **(Addition A-36)**
13. FOR ALL generated sets of entries with tag lists, THE Tag_Groups of the `cards` View SHALL partition the tagged entries, with each tagged entry in exactly one Tag_Group and each entry without a tag in none, and SHALL be in ascending byte order of their ids (partition property).

### Requirement 23: Demo fixtures

**User Story:** As a judge, I want small, committed example folders, so that I can see both shipped plugins work on a clean checkout.

#### Acceptance Criteria

1. THE Demo_Fixtures SHALL live in the Repository_Root's `tests/fixtures/demo/` and SHALL consist of a Mixed_Fixture directory and a Notes_Fixture directory.
2. THE Mixed_Fixture SHALL contain at least one subdirectory and files of at least four types among text, image, PDF, archive, source code, and Markdown, with fewer than half of the files being `.md`. **(Addition A-26)**
3. THE Notes_Fixture SHALL contain at least six `.md` files and no other entry, of which at least three carry YAML front matter with a title and tags, at least one has no front matter, and at least two share a tag. **(Addition A-44)**
4. THE Demo_Fixtures SHALL total less than 256 KiB of committed content. **(Addition A-27)**
5. THE Demo_Fixtures SHALL contain no third-party copyrighted text or images and no file whose content includes a native absolute path.
6. THE Demo_Fixtures SHALL be tracked in git, and no ignore rule SHALL exclude any of their files.
7. THE tests that depend on the Demo_Fixtures SHALL either set the modification times they assert on or SHALL NOT assert on modification times. **(Addition A-28)**
8. THE `.gitattributes` file SHALL contain the rule `tests/fixtures/demo/** text eol=lf` for the text fixtures and a `binary` rule for each binary extension the fixtures use (for example `tests/fixtures/demo/**/*.png binary`), so that a checkout with `core.autocrlf=true` reproduces the committed bytes for both text and binary files. **(Addition A-40)**

### Requirement 24: Golden tests (§19)

**User Story:** As a maintainer, I want each shipped view rendered to an expected `ViewNode` document, so that schema drift in a plugin or in the host shows up as a diff.

#### Acceptance Criteria

1. THE Golden_Tests of the shipped Views SHALL extend the existing golden harness (`crates/plugin-host/tests/golden.rs` and `plugin_host::print::canonical_json`), and FOR EACH of the Views `default-explorer.details`, `default-explorer.tree`, `default-explorer.icons`, and `notes.cards`, THE Golden_Test SHALL load the Plugin from the Repository_Root's `plugins/` through the Runtime, render a Page_Description, and compare the resulting `ViewNode` JSON document to an expected JSON file committed beside the test.
2. THE Golden_Tests of the `default-explorer` Views SHALL use a Page_Description of the Mixed_Fixture, and THE Golden_Test for `notes.cards` SHALL use a Page_Description of the Notes_Fixture and SHALL render after the scraper has finished. THE Golden_Tests SHALL NOT take an entry's size or modification time from a directory listing, so that those values come from the Page_Description and not from the checkout; a listing SHALL be used only for the name check of criterion 11. WHEN the scraper reads an entry of the Notes_Fixture, THE `fs.read` call SHALL return the committed bytes of the file with the same name. **(Addition A-38)**
3. THE Golden_Test for `notes.cards` SHALL include one expected document for the "by tag" state, which is the state when the View opens, and one for the "no grouping" state, reached by delivering the "no grouping" button action to `update`. THE "by tag" document SHALL list its groups in ascending byte order of tag text, SHALL list each tagged entry id in exactly one group, and SHALL list no entry without a tag in any group.
4. WHEN the rendered JSON differs from the expected JSON THEN THE Golden_Test SHALL fail and show the differing path.
5. THE Golden_Test SHALL serialise `ViewNode` values with sorted keys and a fixed indentation, so that the expected files are stable across Linux and Windows.
6. THE expected documents SHALL contain no native path, no timestamp that depends on the test machine, and no value that depends on directory enumeration order.
7. WHERE the environment variable `MORPH_UPDATE_GOLDEN` is set, THE Golden_Test SHALL write the rendered documents to the expected files instead of comparing. **(Addition A-29)**
8. THE Golden_Tests SHALL run on both Linux and Windows against the same expected files.
9. THE shipped-view expected files SHALL be exactly these five files in `crates/plugin-host/tests/golden/shipped/`: `default-explorer-details.json`, `default-explorer-tree.json`, `default-explorer-icons.json`, `notes-cards-by-tag.json`, and `notes-cards-no-grouping.json`. **(Addition A-38)**
10. THE `.gitattributes` file SHALL contain the rule `crates/plugin-host/tests/golden/shipped/*.json text eol=lf`, because the existing rule `crates/plugin-host/tests/golden/*.json` matches only the single directory level.
11. THE Golden_Tests SHALL include a check that the entry names of each Page_Description equal the sorted entry names found in the Demo_Fixture directory it describes, and that check SHALL NOT compare sizes or modification times. **(Addition A-38)**

### Requirement 25: Boundary test (§17, §19)

**User Story:** As a judge, I want proof that the default explorer has no privileged path, so that "every view is a plugin" is a fact about the build.

#### Acceptance Criteria

1. WHEN the app starts with Plugin_Roots that contain the Notes_Plugin but not the Default_Explorer and the Mixed_Fixture is opened, THE app SHALL show the view-area state "No views available for this folder" (`view.md` §5.2).
2. WHEN the app starts with one Plugin_Root that is an empty temporary directory, THE app SHALL show the view-area state "No views available for this folder" for every Location.
3. WHILE the view area shows "No views available for this folder", THE app SHALL keep the toolbar, the path bar, the places sidebar, and the status bar working.
4. WHILE the view area shows "No views available for this folder", THE app SHALL complete navigation to another folder, going back, going forward, and going up.
5. THE boundary test SHALL run through the same app wiring (MOR-25) as the product, with only the Plugin_Roots changed.
6. THE boundary test SHALL leave the Repository_Root's `plugins/default-explorer/` in the repository, by building its Plugin_Roots in a temporary directory that holds copies of the other plugins from the Repository_Root's `plugins/`. **(Addition A-30)**

### Requirement 26: Performance check (view.md §8.1)

**User Story:** As a maintainer, I want measured numbers for a 10,000-entry folder, so that the performance budgets are observed rather than assumed.

#### Acceptance Criteria

1. THE Performance_Check SHALL generate the 10,000 entries of the Large_Fixture in memory at test time, SHALL create no file for them on disk, and SHALL commit no generated entry.
2. THE Performance_Check SHALL open the Large_Fixture with the `default-explorer.details` View.
3. THE Performance_Check SHALL measure the first content time with the app e2e driver (`crates/app/tests/e2e`), as the `Instant` elapsed from the driver's delivery of the first listing page to the first driver state in which `AppState::template` is `Some` and its Display_Order is non-empty, with the default render spacing, and SHALL compare it with the 100 ms budget of `view.md` §8.1. This is the seam `crates/app/tests/e2e/views.rs` already uses; the measurement SHALL NOT require a public accessor for `TemplateState`'s `TemplateSpec`. **(Addition A-39)**
4. THE Performance_Check SHALL measure the scroll frame time of the 10,000-entry table by the same headless procedure as `scroll_frame_10000_under_budget` in `crates/view-host/tests/template_performance.rs` — build and draw one frame per scroll offset — applied to the `TemplateSpec` built from the `default-explorer.details` `ViewNode` and not to that test's synthetic table, and SHALL compare it with the 16 ms budget of `view.md` §8.1. **(Addition A-39)**
5. THE Performance_Check SHALL print each measured value, its unit, its budget, the build profile, and the platform.
6. IF a measured value exceeds its budget THEN THE Performance_Check SHALL list that budget with its measured value in its output and in the completion report, and THE Performance_Check SHALL leave the budget unchanged.
7. WHEN the Performance_Check finishes THEN THE completion report SHALL record the measured values and the machine that produced them, and THE requirements SHALL record no measured value. **(Addition A-31)**
8. THE Performance_Check SHALL make no assertion about the order of the generated entries.
9. THE Performance_Check SHALL be marked `#[ignore]` with a reason that names a command scoped to its own test target, of the form `cargo test --release -p <package> --test <target> -- --ignored`, so that `cargo test --workspace` does not run it. The reason SHALL NOT name a bare `cargo test --release -- --ignored`, which also runs `cross_volume_move_manual` in `crates/engine-platform-linux/tests/linux_ops.rs` and `crates/engine-platform-windows/tests/operations.rs`, and those panic when `MORPH_XVOL_DIR` is unset. **(Addition A-35)**

### Requirement 27: Automatic view selection and switching (P-005, P-006)

**User Story:** As a user, I want Morph to open a notes folder as notes and an ordinary folder as a normal explorer, and to keep my manual choice, so that the right view appears without configuration.

#### Acceptance Criteria

1. WHEN the Notes_Fixture is opened with both shipped plugins loaded and no remembered choice, THE app SHALL select the View `notes.cards`.
2. WHEN the Mixed_Fixture is opened with both shipped plugins loaded and no remembered choice, THE app SHALL select the View `default-explorer.details`.
3. WHEN the Notes_Fixture is open, THE View_Switcher SHALL list `notes.cards` first, because it scores 60 and each Default_Explorer View scores 1, and then the three Default_Explorer Views in the order the host uses for equal scores: `default-explorer.details`, `default-explorer.icons`, then `default-explorer.tree`, by `<plugin-id>.<view-id>` text ascending (`plugin.md` §8.2 and §8.3.2).
4. WHEN the user chooses a View in the View_Switcher for a Location, THE app SHALL show that View and SHALL remember the choice for that Location for the rest of the session.
5. WHEN the user leaves a Location after choosing a View and returns to it in the same session, THE app SHALL show the remembered View.
6. WHEN the user chooses a View in one Location, THE app SHALL leave the remembered choice of every other Location unchanged.
7. THE selection tests SHALL run through the Runtime and the view registry with the shipped plugins from `plugins/`, and SHALL use no stand-in plugins.

### Requirement 28: POC acceptance (product.md, hackathon.md)

**User Story:** As the project owner, I want the credibility checks of `product.md` observed on both platforms, so that the submission claims only what was seen working.

#### Acceptance Criteria

1. WHEN the app is started on Linux and on Windows, THE app SHALL open a real window, open a real folder, and list its real files, as observed in an Acceptance_Run on each platform.
2. THE Acceptance_Run SHALL show that the Default_Explorer is a Lua Plugin that is discovered and loaded through the Runtime, and that the Global_Scan_Test passes for it.
3. THE Acceptance_Run SHALL show that the Notes_Plugin is a separate Plugin directory, and that its `cards` View looks different from the three Default_Explorer Views.
4. THE Boundary_Scan_Test SHALL scan every `.rs` file under `crates/engine-core/src/`, ignoring any `#[cfg(test)]` module, and SHALL NOT scan `crates/engine-core/tests/` or any manifest. THE Boundary_Scan_Test SHALL fail on any occurrence, as a whole word and ignoring ASCII case, of a shipped Plugin_Id or of the terms `notes`, `front_matter`, `markdown`, and `tag`. THE Boundary_Scan_Test SHALL also scan the Discovery, Worker, and Sandbox sources (`crates/plugin-host/src/discovery.rs`, `worker.rs`, and `sandbox.rs`), ignoring any `#[cfg(test)]` module, for the text `default-explorer` and SHALL fail if it appears in any of them. **(Addition A-32)**
5. THE app SHALL support multi-select with the keyboard and the pointer in the `details`, `tree`, `icons`, and `cards` Views.
6. WHEN the user copies, cuts, and pastes the selection from the Frame, THE app SHALL copy or move the entries into the target folder, as observed in an Acceptance_Run.
7. WHEN the user renames an entry from the Frame, THE app SHALL rename it on disk.
8. WHEN the user creates a new folder from the Frame, THE app SHALL create it on disk.
9. WHEN the user sends the selection to the Trash from the Frame, THE app SHALL move the entries to the Trash of the platform.
10. WHEN the user permanently deletes the selection from the Frame after confirming, THE app SHALL remove the entries from disk.
11. THE file operations of criteria 6 to 10 SHALL work in the same way while each of `details`, `tree`, `icons`, and `cards` is the active View, because the Frame performs them (`plugin.md` §21, D1 and D2).
12. THE automated parts of the Acceptance_Run SHALL run on Windows directly with cargo on a Windows development machine or, from a Linux host, through `tests/windows/windows-test.mjs` or `tests/vm/windows/vm.sh`, and on Linux with cargo.
13. THE Windows Recycle Bin tests SHALL run with the `--trash` option only when the change touches Windows trash code (`AGENTS.md`).
14. THE completion report SHALL record each observed Acceptance_Run result with its platform and its date, and THE requirements SHALL record none of them.
15. IF an Acceptance_Run step cannot be run or fails THEN THE completion report SHALL state that step as not observed or failed.
16. THE app SHALL build and launch from a clean checkout with `cargo run -p morph` in the debug profile, which finds the shipped plugins in the repository `plugins/` directory (`crates/app/src/config.rs`). **(Addition A-41)**

### Requirement 29: README status and getting started

**User Story:** As a judge, I want the README to describe the working app and how to run it, so that I can build and launch it from a clean checkout.

#### Acceptance Criteria

1. THE root `README.md` "Project status" section SHALL describe what the app does now, the shipped plugins, and the platforms on which it was observed to run.
2. THE root `README.md` "Getting started" section SHALL list the prerequisites and the commands that build and launch the app on Linux and on Windows, and SHALL give `cargo run -p morph` (debug profile) as the launch command for the shipped plugins. **(Addition A-41)**
3. THE root `README.md` SHALL state that the timeline plugin, the demo video, the GitHub mirror, and the submission write-up are not part of this change.
4. THE root `README.md` SHALL describe each capability as working only after an Acceptance_Run or an automated test has observed it, and SHALL mark every other capability as planned.
5. THE root `README.md` SHALL link to `plugins/default-explorer/README.md`, `plugins/notes/README.md`, and `docs/specs/plugin.md`.
6. THE Acceptance_Run SHALL run the "Getting started" commands on a clean checkout.
7. THE root `README.md` SHALL list as a known limitation that release builds and packages (`cargo build --release -p morph` and `make package`) contain no shipped plugins, because the repository `plugins/` path is searched in debug builds only and the package holds only the binary; such a build finds the shipped plugins only when a `plugins/` directory is placed beside the executable. A copy step is not part of this change. **(Addition A-41)**

### Requirement 30: Property-test evidence

**User Story:** As a hackathon author, I want a record of the property test that caught a bug unit tests missed, so that the Kiro usage write-up cites a real case.

#### Acceptance Criteria

1. THE completion report SHALL name at least one property test from the stories MOR-17 to MOR-25 that failed on a defect which the existing unit tests had not caught, or SHALL state that none was found.
2. WHEN a property test is named, THE completion report SHALL give the test's file and name, the shrunk failing input that `proptest` printed, the defect, the commit that fixed it, and the unit tests that existed at that time.
3. THE evidence SHALL come from `proptest` regression files, commit history, spec notes, or a replay of the defect, and THE completion report SHALL cite which of these it used.
4. IF the evidence for a candidate cannot be confirmed THEN THE completion report SHALL list the candidate as unconfirmed and SHALL NOT use the candidate as the named case.
5. THE evidence SHALL be recorded in a file under `docs/references/` that the completion report names, that `docs/references/README.md` lists, and that `AGENTS.md` links in its "References" section. **(Addition A-34)**

### Requirement 31: Quality gates for the integration story

**User Story:** As a maintainer, I want the integration story to count as done only when the workspace gates pass on both platforms with the shipped plugins in place, so that nothing is claimed that was not observed.

#### Acceptance Criteria

1. WHEN the integration story is reported done THEN `cargo fmt --all` (leaving no diff), `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` SHALL have passed on Linux.
2. WHEN the integration story is reported done THEN `cargo fmt --all` (leaving no diff), `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` SHALL have passed on Windows, run directly with cargo on a Windows development machine or through `tests/windows/windows-test.mjs` or `tests/vm/windows/vm.sh`.
3. THE Golden_Tests, the Global_Scan_Test, the Boundary_Scan_Test, the boundary test, and the selection tests SHALL be part of `cargo test --workspace`.
4. THE Performance_Check SHALL be ignored by default and SHALL NOT run as part of `cargo test --workspace`, and the README and the test's module documentation SHALL give the literal scoped command for the release-profile run, not a form with placeholders, and SHALL NOT give a bare `cargo test --release -- --ignored`, for the reason in Requirement 26.9. **(Addition A-35)**
5. THE completion report SHALL state the observed result of each gate and the platform it ran on, and SHALL state the result of the release-profile Performance_Check run or state that it was not observed.
6. THE shipped plugins and the Demo_Fixtures SHALL add no crate to the workspace and no dependency to any `Cargo.toml`.
7. THE `.kiro/` directory and every file under it SHALL remain tracked in git.

## Out of scope

These items are outside Requirements 1 to 17 (MOR-19). The row that names MOR-26 is the subject of Requirements 18 to 31 of this spec. Every other row is out of scope for this story and is not added here.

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
| Shipped plugins `default-explorer` and `notes`, demo fixtures, golden, boundary, and performance tests, and POC acceptance (Requirements 18 to 31) | MOR-26 |
| Shipped plugin `timeline` (P-018, P9), the demo video, the GitHub mirror, and the submission write-up | Not part of MOR-26 |
| Copying the shipped plugins into release builds and packages (`make package` ships only the binary); Requirement 29.7 records the limitation | Not scheduled |
| Should items: auto-reload on file change (P-015), persisted view choice (P-007), visible-first scraping (P-011), deprecation warnings (P-016) | Future, not scheduled |

## Traceability

The first table maps the MOR-19 acceptance criteria to Requirements 1 to 17. The second maps the `plugin.md` §18 ids to the requirements of the whole spec, including the MOR-26 rows P-017, P-005, P-006, and P-010. The third maps the MOR-26 acceptance criteria to Requirements 18 to 31.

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
| P-017 Ship `default-explorer` and `notes` (slices P7, P8) | 18, 19, 20, 21, 22 |
| P-005, P-006 View choice and session memory (verified with shipped plugins) | 27 |
| P-010 Scrapers (exercised by `notes`) | 21 |

| MOR-26 acceptance criterion | Requirements |
|---|---|
| `default-explorer`: manifest, `init.lua`, `views/` modules, three views, `matches` returns 1, public API only, README | 18, 19 |
| Test scans default-explorer Lua sources for globals outside the API (defence in depth; the Sandbox confines the code), and the three plugin-host components for the id | 19, 28.4 |
| `notes`: `matches` 60 at half `.md`, scraper with front matter and excerpt within 8 KiB, grid of cards by tag (one group per entry, first tag in byte order), buttons through `update`, README | 20, 21, 22 |
| Demo fixtures (mixed folder, notes folder), small enough to commit, line endings pinned | 23 |
| Golden tests: each shipped view to expected `ViewNode` JSON (five expected files) | 24 |
| Boundary test: no `default-explorer`, "No views available for this folder", frame works | 25 |
| Performance check: 10,000 entries against `view.md` §8.1, release-only, missed budgets listed with values | 26, 31.4 |
| Auto selection: notes folder to `notes.cards`, mixed folder to `default-explorer.details`, switcher offers both, choice kept for the session | 27 |
| POC acceptance on Linux and Windows; engine-core knows no content type and the three plugin-host components name no `default-explorer` branch; frame file operations; README status, getting started, and the release-build limitation | 28, 29 |
| Property-test evidence from MOR-17 to MOR-25 | 30 |
| fmt, clippy, and test pass on Linux and Windows | 31 |

## Additions to plugin.md

These decisions are not in `docs/specs/plugin.md`. They should be added to it, or
overruled there, before MOR-26 merges.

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

Additions for MOR-26 (Requirements 18 to 31):

| # | Addition | Reason |
|---|---|---|
| A-22 | The Global_Scan_Test fails on any global assignment in a shipped plugin | Plugins share one Lua state per plugin; a stray global is a hidden channel between modules and a typo hazard |
| A-24 | `excerpt` is the first paragraph, heading markers removed, line endings normalised to LF, cut to the 1 KiB `text` limit; when the front matter has no closing delimiter, the whole read is body with a leading `---` line dropped | §9.1 fixes the limit and the story names the excerpt but not its shape; the unclosed case needs a body start so the excerpt is defined |
| A-26 | The Mixed_Fixture has fewer than half `.md` files and at least four file types | Guarantees `matches` returns 0 for `notes.cards` and the folder is visibly mixed |
| A-27 | Demo_Fixtures total under 256 KiB | "Small enough to commit" needs a number a test can check |
| A-28 | Tests set fixture modification times or do not assert on them | Git does not preserve modification times, so goldens would differ per checkout |
| A-29 | `MORPH_UPDATE_GOLDEN` regenerates expected documents | Keeps schema changes reviewable as diffs instead of hand edits |
| A-30 | The boundary test builds its Plugin_Roots in a temporary directory | The repository keeps `plugins/default-explorer/`, so removal is simulated and nothing is deleted |
| A-31 | Measured performance values live in the Completion_Report, not in the requirements | Results must be observed when the run happens |
| A-32 | The Boundary_Scan_Test scans `crates/engine-core/src/` for plugin ids and the terms `notes`, `front_matter`, `markdown`, and `tag`, and the Discovery, Worker, and Sandbox sources for `default-explorer` | Turns "engine-core knows no content type" and "no privileged path" into checks; the term list may be extended. `crates/engine-core/tests/unsafe_policy.rs` already says "reparse tag" for a Windows filesystem concept, so tests are outside the scan |
| A-34 | Property-test evidence is a file under `docs/references/`, listed in `docs/references/README.md` and linked from `AGENTS.md` | The hackathon write-up needs a citable source in the repository, and `docs/references/README.md` asks that new references are surfaced in `AGENTS.md` |
| A-35 | The Performance_Check is release-only and ignored by default, runs with a command scoped to its own test target (`cargo test --release -p <package> --test <target> -- --ignored`), and generates its 10,000 entries in memory at test time | The existing 10,000-entry checks in `crates/view-host/tests/template_performance.rs` follow the ignore pattern; debug timings mean nothing, and 10,000 file creations would slow every `cargo test --workspace` run. A bare `cargo test --release -- --ignored` also runs the two `cross_volume_move_manual` tests, which panic without `MORPH_XVOL_DIR` |
| A-36 | The `cards` grouping places each entry in the group of its first tag in ascending byte order. The tag's exact text, case-sensitive, is the group id and title. Groups are in ascending byte order, and untagged entries fall into the host's trailing `Other` group. An empty tag is not a tag, and a tag spelled `Other` is an ordinary group | `view.md` §6.4 allows one group per entry and records a diagnostic for a duplicate, so a multi-tag note needs a rule. Exact text keeps `Rust` and `rust` apart without a normalisation rule, and a fixed order makes the "by tag" golden deterministic |
| A-37 | The Global_Scan_Test is defence in depth, and the shipped Lua sources reference neither `_G` nor `_ENV`. The scan covers function bodies, and it names the line only when its implementation can report one | The Sandbox removes only `dofile`, `loadfile`, `load`, `collectgarbage`, `rawset`, `rawget`, `warn`, and `string.dump`, so `_G` and `_ENV` stay reachable and `_G["f".."s"]` would pass any static scan. A load-only `_ENV` proxy misses every call inside a function body, which is where the API use lives. The Sandbox is the guarantee, and the scan catches mistakes in first-party code |
| A-38 | The shipped-view goldens extend the existing harness, build their `DirectoryPage` from a Page_Description instead of listing the fixture folder, read committed bytes for `fs.read`, and consist of five files in `tests/golden/shipped/` | A listing would carry checkout-dependent modification times (see A-28) and, under a CRLF checkout, different sizes, and a name check keeps the description in step with the folder |
| A-39 | First content time is measured with the app e2e driver, and scroll frame time with the headless renderer procedure of `template_performance.rs` applied to the plugin's `TemplateSpec` | The Performance_Check needs an instrument that runs without a window; both exist in the repository. The e2e seam is `AppState::template` with a non-empty Display_Order, and the scroll procedure must run on the shipped definition rather than on the test's synthetic table |
| A-40 | The Demo_Fixtures are pinned to LF in `.gitattributes`, binary fixtures are marked `binary`, and the notes scraper tolerates CRLF line endings and a leading UTF-8 byte order mark | `core.autocrlf=true` on the developer machine would change fixture bytes and sizes, and editors on Windows add a byte order mark; a `text` rule on a binary file corrupts it on `git add` |
| A-41 | The documented launch command is `cargo run -p morph` in the debug profile, and the README lists the release and package limitation | `crates/app/src/config.rs` searches the repository `plugins/` path under `debug_assertions` only, and `make package` ships only the binary, so those builds find no shipped plugins unless a `plugins/` directory sits beside the executable |
| A-42 | The `notes` scraper accepts `tags` as an inline list, a block list, or a scalar, and the scalar spelling is compared only for a list of at most one tag | §9.1 declares `tags` as a `list` but not its YAML spellings; a scalar cannot express two tags, so the metamorphic check compares it only where it is expressible |
| A-43 | The `cards` buttons are labelled `by tag` and `no grouping`; the `no grouping` state passes no `groups` property, while the by-tag state always passes a list, empty until a tag is known | The ticket names the two modes; `plugin.md` §6's example uses different labels and a folder mode, so the shipped plugin overrides it. `groups = nil` draws no header while `groups = {}` draws the host's `Other` header (`view.md` §6.4) |
| A-44 | The Notes_Fixture holds only `.md` files | `matches` returns 60 only when at least half the sample is `.md`; allowing other entries could drop the fixture below half and defeat Requirement 27.1 |
| A-45 | The shipped Views have the titles `Details`, `Tree`, `Icons`, and `Notes` | `title` is required and the View_Switcher shows it, and neither the ticket nor `plugin.md` gives the four titles |
| A-46 | The `notes` scraper omits `title` when the value is empty after removing quotes and whitespace | The host shows the entry name only for an absent field: `crates/view-host/src/template/widget.rs` falls back for `CellContent::Empty`, and a `Text("")` value gives a blank tile title (`view.md` §6.4, Q6). Omitting the field lets the existing fallback apply without a host change |
| A-47 | The `notes` scraper drops a tag longer than 1 KiB instead of truncating it, drops empty tags, and keeps the first 32 remaining tags in front-matter order | Truncation could turn two distinct long tags into one text, or into a tag that equals a shorter real tag, which breaks the exact-text grouping rule (A-36). Dropping before counting keeps the 32-tag limit independent of discarded values |

A-21, A-23, A-25, and A-33 are withdrawn: each restated a rule that `plugin.md` or
`view.md` already settles (`plugin.md` §11 for `fmt`, the §6 example for an empty
`ctx.sample`, `view.md` §6.4 for the title fallback, and `plugin.md` §21 D1 and D2
for the Frame owning file operations). The criteria cite those sections, and the
numbers are not reused.
