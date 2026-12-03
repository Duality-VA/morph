# Requirements Document

Feature: plugin-render-actions-scrapers — Plugin rendering, actions and scrapers (MOR-21)

## Introduction

Morph shows every folder through a view, and every view is a plugin. MOR-19 gave
each plugin its own worker thread, sandbox and budgets. MOR-20 gave plugins the
folder's entries, scored every view with `matches`, and chose the view to show.
This story makes the chosen view draw the view area and respond to the user.

This spec covers that work in the `plugin-host` crate, tracked as Jira MOR-21
and as slices P5 and P6 of `docs/specs/plugin.md` §20:

- P5, rendering and actions: calling `init`, `render` and `update`; the `ui.*`,
  `action.*` and `fmt.*` namespaces; converting a view definition into a
  validated `view-model` `ViewNode` tree; routing actions to the host or to
  `update`.
- P6, scrapers: validating the `scrape` table, running `wants` and `run` in
  batches after the first frame, validating and caching the fields, and serving
  render and update requests ahead of queued scrape batches.

It builds on `.kiro/specs/plugin-runtime/` (MOR-19, Additions A-1…A-20) and
`.kiro/specs/plugin-data-bridge/` (MOR-20, Additions B-1…B-23), and on the
`view-model` crate of `.kiro/specs/view-frame/` (MOR-22). Terms defined there are
reused unchanged.

`docs/specs/plugin.md` (Draft v0.1) is the source of truth. Where this document
and `plugin.md` disagree, `plugin.md` wins. Its decisions D1–D12 (§21) are
settled. Acceptance criteria that decide something `plugin.md` leaves open are
marked **(Addition C-n)** and listed in "Additions to plugin.md" at the end. The
`C` series continues the `A` and `B` series without reusing their numbers.

Some criteria change rules that earlier specs set. They are marked
**(Amendment)** and listed in "Amendments to earlier specs". Priority scheduling
of worker requests (Requirement 23) changes MOR-19's first-in-first-out rule
R5.9. It is **approved**: the maintainer recorded the approval in the
"Amendments to earlier specs" table on 2026-11-27, which unblocks the
Requirement 23 tasks. The default view icon (Requirement 24.5) changes
plugin-data-bridge R3.2 and needs the maintainer's confirmation.

**Change from the MOR-21 story text.** The story says to add the P5 and P6 tasks
to `.kiro/specs/plugin-runtime/`. They live in this spec instead, as MOR-20's
P3 and P4 tasks live in `.kiro/specs/plugin-data-bridge/`.

## Glossary

Terms reused from `.kiro/specs/plugin-runtime/requirements.md`: Host, Plugin,
View, Location, Runtime, Caller, Plugin_Id, Plugin_Table, Worker, Request,
Response, Sequence_Number, Sandbox, Phase, Budget, Budget_Monitor, Diagnostic,
Diagnostic_Buffer, RuntimeError.

Terms reused from `.kiro/specs/plugin-data-bridge/requirements.md`: Vfs,
View_Table, View_Id, View_Address, View_Registry, Location_Session, Session_Id,
Id_Table, Entry_Model, Visible_Entries, Entry_Table, Projection, Ctx, Data,
Sample_Ready, Score, Offered_Views, View_Memory, Active_View, Fs_Api, Fs_Error.

Terms specific to this spec:

- **View_Instance**: one Active_View showing one Location_Session, from the `init` call until the Active_View changes, the Location_Session ends, or the View's Plugin reloads, fails or stops (`plugin.md` §3).
- **View_Instance_Id**: an opaque identifier the Runtime issues for one View_Instance and never issues again.
- **View_State**: the Lua value returned by `init` and replaced by `update`, kept on the Worker as a Lua registry reference.
- **Failed_Instance**: a View_Instance that the Runtime has marked failed under Requirement 8. The Runtime calls none of its functions again.
- **Definition**: the Lua value returned by `render` (`plugin.md` §3, "view definition").
- **Element**: one Lua table in a Definition that describes a template or a primitive. Its `type` field names its Element_Type.
- **Element_Type**: one of `column`, `row`, `container`, `scrollable`, `spacer`, `divider`, `text`, `icon`, `badge`, `progress`, `button`, `input`, `toggle`, `select`, `table`, `tree`, `grid` (`view.md` §6–§7, Must items only).
- **Template_Element**: an Element whose Element_Type is `table`, `tree` or `grid`.
- **Sequence part**: the integer keys `1..n` of a Lua table, where `n` is the largest integer such that every key from 1 to `n` is present, so the part ends at the first missing integer key (Requirements 10.5, 11.2).
- **Element_Path**: the position of an Element in its Definition, written from the root under Requirement 10.13: one segment per Element, joined by `:`; each segment is the Element's type, or `?` when the type is missing or not a string; every segment except the last is followed by `/` and the 1-based sequence position of the next Element. Example: `column/2:row/1:text`.
- **Converter**: the Runtime component that turns a Definition into a `view_model::node::ViewNode` tree or a rejection.
- **ViewNode**: the `view_model::node::ViewNode` type and the template types it contains (`TableSpec`, `GridSpec`, `ColumnSpec`, `SortSpec`, `Group`).
- **Render_Id**: the Sequence_Number of the `Render` Request that produced a ViewNode. Every action the Caller delivers names the Render_Id of the ViewNode it came from.
- **Action_Table**: a Lua table used as an action (`plugin.md` §10.2), with a non-empty string `type`.
- **Action**: the owned `view_model::action::Action` value the Converter builds from an Action_Table.
- **Action_Size**: the measure of Requirement 14.4, compared with the 4 KiB limit of `plugin.md` §14.
- **Host_Action**: an Action whose `type` is `host.open` or `host.select`.
- **Ui_Api**, **Action_Api**, **Fmt_Api**: the Lua tables `ui`, `action` and `fmt` (`plugin.md` §11).
- **Phase_Table**: the "What each phase may call" table of `plugin.md` §11.
- **Zone**: the `view_model::format::ZoneOffsets` value the Caller supplies for `fmt.date`.
- **Scraper**: the `scrape` table of a View_Table (`plugin.md` §9.1).
- **Field_Name**: a scraped field name, valid under `view_model::field::FieldName` (`[a-z][a-z0-9_]*`, at most 64 bytes).
- **Field_Type**: one of `text`, `number`, `bool`, `time`, `list` (`plugin.md` §9.1).
- **Field_Value**: one validated scraped value of a Field_Type, as an owned Rust value.
- **Scrape_Job**: the scraping work of one View_Instance whose View has a Scraper.
- **Scrape_Candidate**: an entry of `data.entries` or `data.children` that the Scrape_Job has not yet considered.
- **Wanted_Entry**: a Scrape_Candidate for which `wants` returned `true`.
- **Scrape_Batch**: the payload of one `Request::Scrape`, holding 1 to 25 entries.
- **Scrape_Failure**: one `run` call that raised an error, exceeded its Budget, returned a value that is neither nil nor a table, or crossed the 4 MiB `fs.read` limit (Requirement 21.1).
- **Scrape_Cache**: the Runtime-held map from (View_Address, engine `EntryId`, size, modified time, Scraper `version`) to the validated Field_Values of one entry.
- **Request_Class**: the class MOR-19 gives each Request kind: Interactive (`Matches`, `Init`, `Render`, `Update`), Background (`Scrape`), Control (`Load`, `Reload`, `Shutdown`).
- **Data_Withheld**: the state in which the Runtime withholds Data because the Visible_Entries exceed 100,000 (`plugin.md` §7.3, §14).

## Requirements

### Requirement 1: Spec documents stay consistent

**User Story:** As a contributor, I want the MOR-21 documents to agree with each other, with the earlier specs and with `plugin.md`, so that nobody builds against a stale description.

#### Acceptance Criteria

1. THE `.kiro/specs/plugin-render-actions-scrapers/` documents SHALL contain no criterion that contradicts `plugin.md` decisions D1–D12, SHALL mark every criterion that decides something `plugin.md` leaves open with an **(Addition C-n)** marker, and SHALL give every C-n number used in a marker exactly one row in the "Additions to plugin.md" table, with a non-empty Addition and Why. No C-n number SHALL appear twice in that table, and no C-n number SHALL be reused from the A series (`.kiro/specs/plugin-runtime/`) or the B series (`.kiro/specs/plugin-data-bridge/`).
2. WHEN MOR-21 is marked done, THE Jira issue `MOR-21` SHALL contain the path `.kiro/specs/plugin-render-actions-scrapers/` and SHALL name that spec as the home of the P5 and P6 tasks, replacing the story text that places those tasks in `.kiro/specs/plugin-runtime/`.
3. WHEN MOR-21 is marked done, THE P5 and P6 rows of the `.kiro/specs/plugin-runtime/design.md` slice map SHALL each link to `.kiro/specs/plugin-render-actions-scrapers/`, as its P3 and P4 rows link to `.kiro/specs/plugin-data-bridge/`, and SHALL name MOR-21 as the owning story.
4. WHEN the change that adds the `view-model` dependency to `plugin-host` is merged, THE same change SHALL update `.kiro/steering/tech.md` so that it states without condition that `plugin-host` depends on `engine-core` and `view-model`, removing the wording that `plugin-host` "may depend on `view-model` once MOR-21 adds that edge". The same change SHALL also update `docs/specs/plugin.md` §7.3 so that it states that `plugin-host` uses `view_model::filter::name_matches`, removing the wording that describes a local whole-string matcher used until MOR-21.
5. THE `.kiro/` directory and every file under it SHALL remain tracked in git: `git check-ignore` SHALL report no match for `.kiro/` or any path under it, git SHALL report no untracked or ignored file under `.kiro/` at the MOR-21 branch head, and no MOR-21 change SHALL delete or move a tracked file under `.kiro/`.
6. THE `.kiro/specs/plugin-render-actions-scrapers/` documents SHALL mark every criterion that changes a rule set by `.kiro/specs/plugin-runtime/` or `.kiro/specs/plugin-data-bridge/` with an **(Amendment)** marker, and SHALL give each such change exactly one row in the "Amendments to earlier specs" table that names the earlier rule by its identifier, describes the change, cites the amending requirement, and states the approval status.
7. IF the "Amendments to earlier specs" row for plugin-runtime R5.9 does not record the maintainer's approval, THEN THE MOR-21 task list SHALL keep every task that implements Requirement 23 not started, and SHALL keep plugin-runtime R5.9 (first-in-first-out order) as the scheduling rule that every other MOR-21 task builds and tests against.
8. IF a criterion in these documents conflicts with `docs/specs/plugin.md`, THEN THE criterion SHALL be changed to match `plugin.md`. IF `plugin.md` conflicts with another referenced document such as `view.md`, THEN THE documents SHALL follow `plugin.md` and SHALL record the conflict in the "Open questions" section, naming both document sections and the document that needs correction.

### Requirement 2: Dependency edge and crate boundaries

**User Story:** As a maintainer, I want `plugin-host` to gain exactly one new dependency, `view-model`, so that the plugin boundary stays real and Iced stays out of the plugin runtime.

#### Acceptance Criteria

1. THE `[dependencies]` table of `crates/plugin-host/Cargo.toml` SHALL list exactly six crates, `engine-core`, `mlua`, `thiserror`, `toml`, `tokio`, and `view-model`, and SHALL declare each of them with `workspace = true`. Only the `[dev-dependencies]` and `[features]` tables may name other crates. **(Amendment of plugin-data-bridge R16.1)**
2. THE closure of normal and build dependencies of `plugin-host` SHALL contain none of `view-host`, `iced` or any crate whose name starts with `iced_`, `app`, `engine-fs-local`, `engine-platform-linux`, or `engine-platform-windows`. THE closure of normal and build dependencies of `view-host` SHALL NOT contain `plugin-host`. A dev-dependency such as `engine-fs-local` with the `testing` feature is outside both closures.
3. THE `crates/view-model/tests/dependency_direction.rs` test SHALL assert that the set of direct normal dependencies of `plugin-host` equals the six crates of criterion 1, which includes `view-model`. It SHALL assert that the `plugin-host` closure contains none of the crates named in criterion 2. It SHALL keep its existing assertions:
   - the direct normal dependencies of `view-model` are exactly `thiserror` and `toml`;
   - the `view-model` closure contains no `mlua`, `tokio`, `iced` or workspace crate;
   - the `view-host` closure contains neither `plugin-host` nor any `mlua` crate;
   - the `engine-core` closure contains no `view-*` crate, `plugin-host`, `iced` or `mlua` crate.
4. THE public API of `plugin-host`, meaning every `pub` item reachable from its crate root together with the types in those items' signatures and public fields, SHALL name no `mlua` type, raw platform handle, or open file descriptor. Every ViewNode, Action, Field_Value and scrape progress value that crosses the crate boundary SHALL be an owned value that is `Send + 'static` and holds no reference into a Lua state.
5. THE `members` list of the root `Cargo.toml` `[workspace]` table SHALL name the same crates after the change as before it.
6. THE `plugin-host` crate root SHALL keep `#![forbid(unsafe_code)]`, `#![deny(missing_docs)]` and `#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]`. The approved-file list of `crates/engine-core/tests/unsafe_policy.rs` SHALL contain no `plugin-host` file. Every public item SHALL carry a doc comment that states its contract. No non-test code SHALL call `unwrap()` or `expect()` on data from the filesystem, plugin code, or the Caller. `cargo clippy --workspace --all-targets -- -D warnings` SHALL pass.
7. THE Runtime SHALL report every failure this spec adds through one of the six existing `RuntimeError` variants of MOR-19: `Manifest`, `Load`, `Api`, `Budget`, `Protocol`, and `Data`. Engine errors SHALL stay wrapped in `Data`. THE change SHALL add no `RuntimeError` variant and SHALL rename or remove none.
8. WHERE MOR-21 needs a type in `view-model` that does not exist yet, THE change SHALL only add new items to `view-model`. It SHALL NOT remove, rename, or change the signature, fields, variants, derives or trait implementations of an existing `view-model` item. It SHALL keep the direct normal dependencies of `view-model` at exactly `thiserror` and `toml`, and SHALL list every added item under "Coordination with MOR-23 and MOR-24".
9. IF a dependency edge causes any closure checked under criterion 3 to contain a forbidden crate, THEN the `crates/view-model/tests/dependency_direction.rs` test SHALL fail, and its failure message SHALL name each dependency path from the root crate to the forbidden crate.
10. THE `crates/view-model/tests/dependency_direction.rs` test SHALL pass in both the Linux job and the Windows job of `.github/workflows/ci.yml`, because each run checks only the dependency graph of its host platform.

### Requirement 3: Phase budgets (§14)

**User Story:** As a user, I want a slow or looping view to fail on its own, so that the window stays responsive.

#### Acceptance Criteria

1. THE Budget_Monitor SHALL apply a 50 ms wall-clock limit and no instruction limit to each `init`, `render` and `update` call. The measurement SHALL run from the start of the Lua function call until it returns or raises, so that Converter work after `render` returns does not count toward the limit.
2. THE Budget_Monitor SHALL apply a 20 ms wall-clock limit and no instruction limit to each `scrape.run` call. Each entry's `run` call SHALL be measured on its own, from its start until it returns or raises.
3. THE Budget_Monitor SHALL apply a limit of 100,000 instructions and 2 ms wall clock to each `scrape.wants` call. Each entry's `wants` call SHALL be measured on its own, and the first of the two limits found exceeded at a hook check SHALL end the call. **(Addition C-1)**
4. WHILE a Worker is blocked inside an Fs_Api call during an `update` or `scrape.run` call, THE Budget_Monitor SHALL pause that call's wall-clock measurement and resume it when the Fs_Api call returns, so that only the time outside Fs_Api calls counts toward the 50 ms and 20 ms limits. **(Addition C-2)**
5. IF the Fs_Api calls of one `update` or `scrape.run` call have been blocked for 2 seconds in total THEN every later Fs_Api call in that same `update` or `scrape.run` call SHALL return nil and an Fs_Error with code `Timeout` without contacting the Vfs. The Lua call SHALL keep running under its wall-clock limit, and the total SHALL start at zero for the next `update` or `scrape.run` call. **(Addition C-2)**
6. IF an allocation during an `init`, `render`, `update`, `scrape.wants` or `scrape.run` call would take the Plugin's Lua state over the 64 MiB limit of MOR-19 (plugin-runtime R9.2, R9.6) THEN THE Worker SHALL fail that call with `RuntimeError::Budget` whose kind is `BudgetKind::Memory`, and the Plugin SHALL stay loaded.
7. WHEN a call exceeds a limit of criterion 1, 2 or 3 THEN THE Budget_Monitor SHALL end the call at the next hook check, which runs every 10,000 Lua instructions (plugin-runtime R9.1, R9.5). THE Worker SHALL then report `RuntimeError::Budget` naming the Plugin, the Phase (`Init`, `Render`, `Update`, `ScrapeWants` or `ScrapeRun`) and the kind (`BudgetKind::WallClock` or `BudgetKind::Instructions`). The outcome SHALL be the one of Requirement 8.1 for `init`, `render` and `update`, Requirement 19.5 for `scrape.wants`, and Requirement 21.2 for `scrape.run`.
8. IF an Fs_Api call is still blocked at the moment the Fs_Api calls of the same `update` or `scrape.run` call reach 2 seconds in total THEN THE Fs_Api SHALL abandon that call at that moment and return nil and an Fs_Error with code `Timeout`, so that one `update` or `scrape.run` call spends at most 2 seconds blocked in Fs_Api calls. **(Addition C-26)**

### Requirement 4: Phase table and API namespaces (§11)

**User Story:** As a plugin author, I want every API function to tell me clearly when I called it in the wrong place, so that a misplaced call costs me a diagnostic instead of a silent failure.

#### Acceptance Criteria

1. THE Sandbox SHALL provide global `ui`, `action` and `fmt` tables in every Phase, locked as the `log`, `host` and `fs` tables are. The `ui` table SHALL hold exactly one function per Element_Type, named after it. The `action` table SHALL hold exactly `open` and `select`. The `fmt` table SHALL hold exactly `size`, `date`, `relative` and `count`. Reading any other key, or assigning any key (new or existing), SHALL raise a catchable Lua error naming the namespace and the key.
2. WHILE the current Phase is `Load`, `matches`, `init`, `update`, `scrape.wants` or `scrape.run`, THE Ui_Api and Action_Api functions SHALL return exactly two values: nil, and an error table whose `code` is the string `"NotAvailable"` and whose `message` is a string. They SHALL NOT raise and SHALL produce no Element and no Action_Table. The current Phase is the Phase of the call that is running when the function is invoked, so the rule also holds for a function value obtained in an earlier Phase and kept in View_State or an upvalue.
3. WHILE the current Phase is `Load`, including module code that `require` runs during `Load`, THE Fmt_Api functions SHALL return exactly two values: nil, and an error table whose `code` is `"NotAvailable"` and whose `message` is a string, without raising. WHILE the current Phase is `matches`, `init`, `render`, `update`, `scrape.wants` or `scrape.run`, THE Fmt_Api functions SHALL return their formatted result. **(Addition C-3)**
4. THE Sandbox SHALL keep `log.*` and `host.*` available in all seven Phases. THE Sandbox SHALL keep `fs.*` available only in `update` and `scrape.run`, and in every other Phase SHALL return the `NotAvailable` Fs_Error of plugin-data-bridge Requirement 10.5.
5. THE `message` of a `NotAvailable` result from a Ui_Api, Action_Api or Fmt_Api function SHALL name the function in `namespace.name` form (for example `ui.button`) and the current Phase by its Phase name, and SHALL contain no native path or `VfsPath` (`plugin.md` D6).
6. IF, in a Phase that allows it, a Ui_Api, Action_Api or Fmt_Api function receives an argument of the wrong Lua type, including nil or a missing value for a required argument, THEN THE function SHALL raise a catchable Lua error naming the function in `namespace.name` form and the argument by name or position (`plugin.md` §11).
7. WHILE the current Phase does not allow a Ui_Api, Action_Api or Fmt_Api function, THE function SHALL return the `NotAvailable` result of criterion 2 or 3 without checking its arguments, so a call with wrong-type arguments in a disallowed Phase raises no error. **(Addition C-27)**
8. THE `plugin-host` tests SHALL use the `test-hooks` Phase runner to call each Ui_Api, Action_Api and Fmt_Api function with valid arguments in each of the seven Phases. They SHALL assert that the result is `NotAvailable` exactly where criteria 2 and 3 require it, and that every other call returns a value with no error table.

### Requirement 5: View instances and init

**User Story:** As a plugin author, I want my view's `init` to run once when my view is shown for a folder, so that I can set up its state from the folder's sample.

#### Acceptance Criteria

1. WHEN the Active_View of the open Location_Session is set to a View, by the Runtime's choice (plugin-data-bridge R14.1, R14.3), by the Caller choosing a View (plugin-data-bridge R14.5), or by the fallback after the previous Active_View disappeared, THEN THE Runtime SHALL end any current View_Instance under criterion 4, start a new View_Instance with a fresh View_Instance_Id, and send exactly one `Init` Request for it to the Active_View's Worker. Two cases change this: criterion 8 covers re-choosing the current View, and while Data_Withheld holds the `Init` waits until Data is restored (Requirement 25.4).
2. WHEN a Worker processes `Init` THEN THE Worker SHALL set the current Phase to `init` and call the View's `init` exactly once, under the `init` Budget of Requirement 3.1. The argument SHALL be a Ctx built under plugin-data-bridge Requirement 7 from the Location_Session's location and Sample_Ready sample: `location`, at most 200 `sample` Entry_Tables with empty `fields`, and `platform`.
3. WHEN `init` returns without raising an error and within its Budget THEN THE Worker SHALL keep the first returned value, nil included, as the View_State of the View_Instance, and SHALL ignore every further returned value. **(Addition C-4)**
4. WHEN the Active_View changes to another View, the Location_Session ends, or the View's Plugin reloads, fails or stops THEN THE Runtime SHALL end the View_Instance, Failed_Instance included. From then on its View_Instance_Id SHALL name no current View_Instance: its results are discarded (Requirement 6.8) and actions naming it are stale (Requirement 16.2). If the Worker is still running, the Worker SHALL release the View_State.
5. WHEN the Active_View's Plugin reloads successfully, the Active_View's View_Address is still in the View_Registry, and the Runtime has received that Plugin's re-run `matches` Responses (plugin-data-bridge R13.2) THEN THE Runtime SHALL keep that View as the Active_View whatever its new Score, start a new View_Instance with a fresh View_Instance_Id, and send one `Init` Request for it (`plugin.md` §8.8, §13). If the View_Address is no longer in the View_Registry, THE Runtime SHALL choose the Active_View again under plugin-data-bridge R14.3 and proceed as in criterion 1.
6. THE Runtime SHALL keep at most one View_Instance per Location_Session. Because at most one Location_Session is open at a time (`plugin.md` §13), the Runtime SHALL have at most one View_Instance at any moment, and SHALL never issue the same View_Instance_Id twice during its lifetime.
7. IF the Runtime's choice yields no View ("no views available", plugin-data-bridge R14.3) THEN THE Runtime SHALL end any current View_Instance under criterion 4, and SHALL start no View_Instance and send no `Init` Request until an Active_View is set.
8. WHEN the Caller chooses the View that is already the Active_View THEN THE Runtime SHALL keep the current View_Instance, Failed_Instance included, with its View_Instance_Id and View_State, and SHALL send no `Init` Request; Retry goes through reload (Requirement 8.4). **(Addition C-28)**
9. IF `init` raises an error or exceeds its Budget THEN THE Worker SHALL keep no View_State for the View_Instance, and THE Runtime SHALL mark the View_Instance a Failed_Instance as in Requirement 8.1 and SHALL send no `Render` Request for it.

### Requirement 6: render

**User Story:** As a user, I want the view to redraw when the folder or the view state changes, without the window waiting on a slow plugin.

#### Acceptance Criteria

1. WHEN `init` completes without failure THEN THE Runtime SHALL send a `Render` Request for the View_Instance at once, without waiting for the 100 ms spacing of criterion 5, unless Data_Withheld holds (Requirement 25.4).
2. WHEN Data changes for a View_Instance, or an `update` completes without failure, THEN THE Runtime SHALL schedule a `Render` Request for that View_Instance. A Data change is any of these: a page of entries or children applied, a watch event applied, a filter change, a selection change (including one made by `host.select`), validated scraped fields applied, a `data.scrape` change, or a `data.loading` change.
3. WHEN a Worker processes `Render` THEN THE Worker SHALL read the system wall clock once, immediately before the call, set `data.now` to that time as an integer in Unix epoch milliseconds, and call `render(state, data)` with the View_State (nil included) and the Plugin's Data, under the 50 ms `render` Budget. Every read of `data.now` during that call SHALL return the same value.
4. WHEN `render` returns THEN THE Worker SHALL pass the first returned value to the Converter as the Definition and ignore every further returned value. THE Worker SHALL then reply with either the ViewNode or a `RuntimeError::Protocol` that names the Element_Path and the rule broken (Requirements 10–14). A rejection makes the View_Instance a Failed_Instance under Requirement 8.1.
    Where the wording below says the Runtime or the Worker "starts" a `Render` Request, the measured time is the moment the Worker starts the `render` Lua call: the Runtime sends each `Render` at once, and the Worker parks one that is not yet due (design S1), so send time and start time differ by the parking wait.
5. THE Worker SHALL start consecutive `render` calls for one View_Instance at least 100 ms apart, measured between the times it starts them. THE Worker SHALL cover every change of criterion 2 that is scheduled during that wait with a single `render` call, so that a View_Instance receives at most 10 `render` calls per second (`plugin.md` §4 step 9).
6. WHEN several `Render` Requests for the same View_Instance are queued on a Worker THEN THE Worker SHALL execute only the one with the highest Sequence_Number. THE Worker SHALL answer each older one as superseded without running Lua, reporting no ViewNode and recording no Diagnostic for it, and SHALL keep the MOR-19 rule of one Response per Request.
7. THE Runtime SHALL report each ViewNode to the Caller tagged with its View_Instance_Id and Render_Id. IF a ViewNode's Render_Id is not greater than that of the last ViewNode reported for the same View_Instance THEN THE Runtime SHALL discard it without reporting it and without recording a Diagnostic.
8. THE Runtime SHALL discard, without reporting and without a Diagnostic, every `Init`, `Render`, `Update` or `Scrape` result whose View_Instance has ended. A Worker that dequeues an `Init`, `Render` or `Update` for an ended View_Instance SHALL answer it as cancelled without running Lua. **(Addition C-29)**
9. WHILE the current Phase is `render`, THE Sandbox SHALL make every `fs.*` call return nil and `{ code = "NotAvailable", message = ... }` without contacting the Vfs, and SHALL offer no clock other than `data.now`. These are the parts of the `plugin.md` §10.1 purity contract that the Sandbox can enforce.
10. WHEN a change of criterion 2 is scheduled for a View_Instance, including while an earlier `render` call for it is queued or running, THEN THE Worker SHALL start a `render` call for it no later than the later of two times: the time the change was scheduled, and 100 ms after the previous `render` call for it started. This makes the final Data always rendered (`plugin.md` §4 step 9). The rule does not apply once the View_Instance has ended, while it is a Failed_Instance (Requirement 8.3), or while Data_Withheld holds (Requirement 25.4).
11. IF `render` raises an error or exceeds its 50 ms Budget THEN THE Worker SHALL reply without a ViewNode, THE Runtime SHALL handle the View_Instance as in Requirement 8.1, and THE Runtime SHALL leave the last reported ViewNode and its Render_Id unchanged.

### Requirement 7: update

**User Story:** As a plugin author, I want my `update` to receive the user's action and the current folder data, so that my view can change its state in response.

#### Acceptance Criteria

1. WHEN the Runtime routes an Action to the Plugin under Requirement 16 THEN THE Runtime SHALL send exactly one `Update` Request carrying that Action to the View_Instance's Worker.
2. WHEN a Worker processes `Update` THEN THE Worker SHALL set `data.now` to the current time in Unix epoch milliseconds, convert the Action to a new Lua table that no earlier call has received, with each `ActionKey::Name` key as a string key and each `ActionKey::Index` key as an integer key (the inverse of Requirement 14.1), and call `update(state, action, data)` with the View_State, that table and the Plugin's Data, under the 50 ms `update` Budget of Requirement 3.1.
3. WHEN `update` returns and its first returned value is not nil, `false` included, THEN THE Worker SHALL make that first returned value the new View_State and SHALL ignore every further returned value.
4. WHEN `update` returns no value, or returns nil as its first value, THEN THE Worker SHALL keep the previous View_State and SHALL ignore every further returned value.
5. IF `update` raises a Lua error THEN THE Worker SHALL keep the previous View_State, SHALL record an error Diagnostic naming the View_Address, the Phase `update` and the Lua traceback where one exists, and THE Runtime SHALL leave the View_Instance running, not mark it as a Failed_Instance, and schedule no `Render` for that `Update` (`plugin.md` §10.2; Requirement 8.1 handles `update` Budget breaches).
6. WHERE a View has no `update` function, THE Runtime SHALL send no `Update` Request and run no plugin code for any Plugin action, SHALL keep the View_State unchanged, SHALL schedule no `Render` for the action, and SHALL record exactly one info Diagnostic per View_Instance, naming the type of the first dropped action, with no Diagnostic for later dropped actions of the same View_Instance. **(Addition C-5)**
7. WHEN two or more Actions are routed to `update` for the same View_Instance THEN THE Worker SHALL process their `Update` Requests one at a time, in the order the Runtime accepted the Actions, SHALL run `update` exactly once per Action without merging any of them, and SHALL give each call the View_State the previous call left (`plugin.md` §13).
8. IF an Action routed to the Plugin under Requirement 16 arrives while Data_Withheld holds for the View_Instance THEN THE Runtime SHALL drop the Action without sending an `Update` Request, SHALL keep the View_State unchanged, SHALL record no Diagnostic, and SHALL return the Action from the deliver-action call as dropped with a reason naming Data_Withheld (Requirement 25.3, 25.4, 25.9). **(Addition C-30)**
9. IF `update` changes the View_State table in place and then raises a Lua error THEN THE Worker SHALL keep those in-place changes in the View_State that the next `render` or `update` receives, and SHALL not restore an earlier copy. **(Addition C-31)**

### Requirement 8: Failed view instances

**User Story:** As a user, I want a broken view to show a clear failure in its own area while the rest of the window keeps working.

#### Acceptance Criteria

1. IF `init` or `render` raises an error, `init`, `render` or `update` exceeds any limit of its Budget (wall clock, instruction count where Requirement 3 sets one, or `BudgetKind::Memory` under Requirement 3.6), or the Converter rejects a Definition THEN THE Runtime SHALL mark the View_Instance as a Failed_Instance and SHALL report it to the Caller exactly once, with the View_Instance_Id, the View_Address, the Phase (`render` for a Converter rejection), and a one-line reason as defined in criterion 6.
2. WHEN a View_Instance becomes a Failed_Instance THEN THE Runtime SHALL record exactly one error Diagnostic in the Plugin's Diagnostic_Buffer with the View_Address, the Phase, the one-line reason and the Lua traceback where one exists. THE Runtime SHALL keep the Plugin loaded, and every other View_Instance of that Plugin SHALL remain unaffected.
3. WHILE a View_Instance is a Failed_Instance, THE Runtime SHALL send no `Render`, `Update` or `Scrape` Request for it, SHALL stop its Scrape_Job, SHALL discard the result of every `Render`, `Update` or `Scrape` Request for it that was in flight when it failed, and SHALL refuse every delivered action for it with `RuntimeError::Protocol`, without calling `update` and without changing its View_State.
4. WHEN the Caller reloads the Failed_Instance's Plugin (Retry, `view.md` §5.2), the Caller chooses another View (including "Use default explorer", `view.md` §5.2), or the Failed_Instance's Location_Session ends THEN THE Runtime SHALL end the Failed_Instance, the Worker SHALL release its View_State, and THE Runtime SHALL proceed as in Requirement 5. After a successful reload, if the View is still the Active_View, that means a new View_Instance with a fresh View_Instance_Id and a new `init` call (Requirement 5.5).
5. WHEN a View_Instance fails THEN THE Runtime SHALL keep answering Requests for every other Plugin and for every other View_Instance of the same Plugin. Each such Request sent after the failure SHALL complete with the result it would have produced without the failure.
6. THE one-line reason of a Failed_Instance SHALL contain no line break, no native path (D6) and no file contents. It SHALL be at most 256 bytes of valid UTF-8 and SHALL name the cause: the first line of the Lua error message, the exceeded `BudgetKind`, or the Converter's rejection with its Element_Path. **(Addition C-32)**
7. THE Runtime SHALL NOT mark a View_Instance as a Failed_Instance for an `update` call that raises an error, which Requirement 7.5 and `plugin.md` §10.2 handle by keeping the previous View_State. The same holds for a Scrape_Failure and for a `matches` call that raises an error or exceeds its Budget (`plugin.md` §5 step 6).
8. IF the reload of a Failed_Instance's Plugin fails THEN THE Runtime SHALL end the Failed_Instance, SHALL start no View_Instance for any View of that Plugin, and SHALL report the failure to the Caller as `RuntimeError::Load` (`plugin.md` §5 step 7 governs the Caller's fallback).

### Requirement 9: ui constructors (§10.1, `view.md` §6–§7)

**User Story:** As a plugin author, I want one constructor per template and primitive, so that I can build a view definition with ordinary Lua.

#### Acceptance Criteria

1. THE Ui_Api SHALL provide exactly one function per Element_Type, named after it: `ui.column`, `ui.row`, `ui.container`, `ui.scrollable`, `ui.spacer`, `ui.divider`, `ui.text`, `ui.icon`, `ui.badge`, `ui.progress`, `ui.button`, `ui.input`, `ui.toggle`, `ui.select`, `ui.table`, `ui.tree`, `ui.grid`. THE Ui_Api SHALL hold no other key.
2. WHEN plugin code calls a Ui_Api function with a table as its first argument during `render` THEN THE function SHALL return a new plain table that has no metatable and holds every key of the argument, array positions included, with the same value read without metamethods. THE returned table SHALL also hold `type` set to the function's Element_Type, which replaces any `type` key in the argument. Nested tables SHALL be the same table references as in the argument and SHALL NOT be copied. THE function SHALL ignore every argument after the first. THE function SHALL leave the argument table unchanged, and assigning a key in either table afterwards SHALL NOT change the other.
3. WHEN plugin code calls `ui.divider` or `ui.spacer` during `render` with no argument or a nil first argument THEN THE function SHALL treat the argument as an empty table and return a table holding only `type`.
4. THE Ui_Api SHALL perform no validation beyond the argument type. A call during `render` whose table argument holds an unknown property, an invalid token value or an invalid child SHALL return its table without raising an error and without recording a Diagnostic, and THE Converter SHALL perform that validation after `render` returns.
5. THE Converter SHALL treat a table built by hand with the same keys and `type` exactly as the table a Ui_Api function returns. **(Addition C-6)**
6. THE Ui_Api SHALL define no constructor for `image` or `tooltip` (Should items, V-019, V-021). Reading `ui.image`, `ui.tooltip` or any other name not listed in criterion 1 SHALL raise the missing-function error of Requirement 4.1.
7. IF a Ui_Api function is called while the current Phase is not `render` THEN THE function SHALL return nil and the `NotAvailable` error table of Requirement 4.2 without examining its arguments, so that a wrong-type argument outside `render` gives `NotAvailable` and not the Requirement 4.6 error. **(Addition C-27)**
8. IF a Ui_Api function other than `ui.divider` and `ui.spacer` is called during `render` with no argument, or with a first argument that is not a table, THEN THE function SHALL raise the catchable Lua error of Requirement 4.6 naming the function and argument 1, and SHALL return no table.

### Requirement 10: Definition conversion rules (§10.1)

**User Story:** As a plugin author, I want a definition error to name the element and the property at fault, so that I can fix my view in one try.

#### Acceptance Criteria

1. THE Converter SHALL read the Definition and every Element with raw table access (raw get and raw iteration only), so that conversion runs no plugin code: no metamethod of the Definition or of any value inside it SHALL run during conversion, and a property reachable only through a metatable's `__index` SHALL count as absent.
2. IF the Definition is not a table, or is a table whose `type` key does not hold a string, THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` stating that `render` must return an element and naming the Lua type found.
3. IF a value at a child position of Requirement 11.2 or 11.3 is not a table, or an Element's `type` is missing, not a string, or not an Element_Type (compared case-sensitively, so `Column` is not `column`), THEN THE Converter SHALL reject the whole Definition with `RuntimeError::Protocol` and an error Diagnostic naming the Element_Path and the type found, or the Lua type when the value is not a string. That Diagnostic SHALL be the one error Diagnostic that Requirement 8.2 records for the failure.
4. IF an Element has a string key that is not a property of its Element_Type in Table 11.1 THEN THE Converter SHALL ignore the key without reading its value and record a warning Diagnostic naming the Element_Path and the key. `type` counts as a property of every Element_Type, and nothing under an ignored key counts toward the limits of Requirement 13.
5. IF an Element has a non-string key outside its sequence part THEN THE Converter SHALL ignore the key without reading its value and record a warning Diagnostic naming the Element_Path and the key's Lua type. The sequence part is the integer keys `1..n`, where `n` is the largest integer such that every key from 1 to `n` is present. Under this rule an integer key after a gap, `0`, a negative integer, a non-integral float, a boolean and a table are all outside the sequence part.
6. IF a property marked *required* in Table 11.1 is absent, or a known property has a value of the wrong Lua type or outside its allowed set, including a raw colour, pixel size or font where a token is expected, THEN THE Converter SHALL reject the whole Definition with `RuntimeError::Protocol` naming the Element_Path, the property and the expected type or token set. For a fault inside an entry of `columns`, `groups` or `options`, the name SHALL include the entry's 1-based position and its key, for example `columns[2].width`. **(Addition C-7)**
7. THE Converter SHALL accept a Lua float with a finite, integral value wherever an integer is expected and SHALL then apply that property's allowed range. It SHALL reject a NaN, infinite or non-integral float in that place as a wrong type under criterion 6. It SHALL NOT convert a string to a number, a number to a string, or any non-boolean value to a boolean. **(Addition C-8)**
8. IF a string property holds bytes that are not valid UTF-8 THEN THE Converter SHALL replace each maximal invalid subsequence with one U+FFFD before any other check of that value (token, element id, field reference) and record a warning Diagnostic naming the Element_Path and the property. The Converter SHALL show a non-UTF-8 key or `type` in any Diagnostic with the same replacement. **(Addition C-9)** The 4,096-byte limit of Requirement 13.3 SHALL apply to the string's bytes before replacement. **(Addition C-33)**
9. THE Runtime SHALL record each distinct conversion warning at most once per View_Instance, across all of that View_Instance's Renders. A warning is identified by the View_Instance_Id, the Element_Path, the property or key, and the reason (unknown key, non-string key, invalid UTF-8, or a warning of Requirements 11–12). A new View_Instance SHALL record the warning again. **(Addition C-10)**
10. FOR ALL Lua values returned by `render`, including tables with cycles or metatables, functions, userdata, threads, NaN and non-UTF-8 strings, THE Converter SHALL return either a ViewNode or `RuntimeError::Protocol` and SHALL NOT panic.
11. FOR ALL ViewNodes that satisfy Requirements 11 to 13, printing the ViewNode as a Definition with the test printer of Requirement 26.6 and converting the result SHALL produce an equal ViewNode (round-trip property).
12. IF a Definition contains more than one fault that rejects it THEN THE Converter SHALL report only the first fault met in pre-order, so that the same Definition always gives the same rejection. Pre-order visits the root first. For each Element it checks the `type`, then the properties in Table 11.1 order, then the children in sequence order. The two-path report of Requirement 13.4 is unchanged. **(Addition C-34)**
13. THE Converter SHALL write an Element_Path as one segment per Element from the root, with segments joined by `:`. Each segment is the Element's type. Every segment except the last is followed by `/` and the 1-based sequence position of the next Element, for example `column/2:row/1:text`. A type that is missing or not a string SHALL be written as `?`. **(Addition C-35)**

### Requirement 11: Element properties and tokens (`view.md` §3.1, §6–§7)

**User Story:** As a plugin author, I want each element to take the properties `view.md` documents, styled by tokens only, so that every view looks like Morph.

#### Acceptance Criteria

1. THE Converter SHALL accept for each Element_Type the properties, Lua types and defaults of Table 11.1, SHALL build the matching ViewNode variant with every absent optional property set to its Table 11.1 default (or to none where the table gives no default), and SHALL treat a Lua number where a string is expected, or a string where a number or boolean is expected, as a wrong Lua type under Requirement 10.6. **(Addition C-11 for the defaults)**
2. THE Converter SHALL take the children of `column` and `row` from the Element's sequence part in key order, where the sequence part is the integer keys 1, 2, … up to the first absent integer key; SHALL accept zero children; SHALL read every sequence-valued property of Table 11.1 (`columns`, `groups`, `ids`, `options`) the same way; and SHALL handle integer keys after the first absent one as Requirement 10.5 describes.
3. IF a `container` or `scrollable` has zero children or more than one child in its sequence part THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path and the child count.
4. IF an Element other than `column`, `row`, `container` or `scrollable` has one or more values in its sequence part THEN THE Converter SHALL ignore those values, build the Element from its named properties, and record one warning Diagnostic for the Element naming the Element_Path.
5. THE Converter SHALL parse every token property with the `from_name` function of the matching `view-model` type (`Space`, `Align`, `SurfaceTone`, `ScrollDirection`, `TextSize`, `Tone`, `Weight`, `IconName`, `ButtonStyle`, `ColumnAlign`, `SortDir`, `TileSize`), matching the exact lowercase spelling (kebab-case for `IconName`, for example `folder-open`), and SHALL treat a `None` result, including a different letter case such as `"Md"`, as a value outside the allowed set under Requirement 10.6.
6. IF a `button` has neither a `label` string nor an `icon` THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path; a `label` that is the empty string counts as present. **(Addition C-36)**
7. IF `progress.value` is NaN THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path and the property; otherwise THE Converter SHALL accept any Lua integer or float, including ±infinity, and build the value with `Fraction::from_f64`, which clamps it to `0.0 ..= 1.0` and rounds it to the nearest 0.001.
8. IF a `select` has a `value` that matches no option's `value` byte for byte, including the case where `options` is empty, THEN THE Converter SHALL set the value to none, keep the Element, and record a warning Diagnostic naming the Element_Path. **(Addition C-11)**
9. IF an `id` property of a `scrollable`, `input`, `toggle` or `select` is the empty string or longer than 64 bytes THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path and the id's byte length; otherwise THE Converter SHALL build the id with `ElementId::new`.
10. IF a property marked *required* in Table 11.1 is absent, either on an Element or inside a column, sort, group or option table that is present, THEN THE Converter SHALL reject the whole Definition with `RuntimeError::Protocol` naming the Element_Path and the missing property, written as in Requirement 12.2 (for example `columns[2].field`).
11. IF a column, sort, group or option table has a string key not listed for it in Table 11.1 THEN THE Converter SHALL ignore the key, keep the Element, and record a warning Diagnostic naming the Element_Path and the key, written as in Requirement 12.2 (for example `options[1].lable`).

Table 11.1: element properties. "—" means no default. A property is required when marked *required*, otherwise it is absent. Inside a nested table (column, sort, group, option), *required* applies only when that nested table is present.

| Element_Type | Property | Lua type / allowed values | Default |
|---|---|---|---|
| `column`, `row` | `gap`, `padding` | `Space` token | — |
| | `align` | `Align` token (`start`, `center`, `end`) | `start` |
| | children | sequence of Elements | none |
| `container` | `padding` | `Space` token | — |
| | `tone` | `SurfaceTone` token | `none` |
| | `border` | boolean | `false` |
| | child | exactly one Element | *required* |
| `scrollable` | `id` | element id string | — |
| | `direction` | `ScrollDirection` token | `vertical` |
| | child | exactly one Element | *required* |
| `spacer` | `grow` | boolean | `false` |
| `divider` | — | — | — |
| `text` | `value` | string | *required* |
| | `size` | `TextSize` token | `md` |
| | `tone` | `Tone` token | `default` |
| | `weight` | `Weight` token | `regular` |
| | `wrap` | boolean | `true` |
| `icon` | `name` | `IconName` name | *required* |
| | `tone` | `Tone` token | `default` |
| | `size` | `TextSize` token | `md` |
| `badge` | `label` | string | *required* |
| | `tone` | `Tone` token | `default` |
| `progress` | `value` | number (integer or float) | *required* |
| | `tone` | `Tone` token | `accent` |
| `button` | `label` | string | — |
| | `icon` | `IconName` name | — |
| | `style` | `ButtonStyle` token | `secondary` |
| | `on_press` | Action_Table | — |
| `input` | `id` | element id string | *required* |
| | `value` | string | `""` |
| | `placeholder` | string | — |
| | `on_change`, `on_submit` | Action_Table | — |
| `toggle` | `id` | element id string | *required* |
| | `label` | string | *required* |
| | `value` | boolean | `false` |
| | `on_toggle` | Action_Table | — |
| `select` | `id` | element id string | *required* |
| | `options` | sequence of `{ value = string (required), label = string }` | *required*; an empty sequence is accepted; `label` defaults to `value` |
| | `value` | string | — |
| | `on_select` | Action_Table | — |
| `table`, `tree` | `columns` | sequence of `{ field = field reference (required), label = string, width = integer, align = ColumnAlign token (`start`, `center` or `end`) }` | `TableSpec::default_columns()`; `width` and `align` defaults in Requirement 12.3; an absent `label` leaves `ColumnSpec.label` none |
| | `sort` | `{ by = field reference (required), dir = SortDir token }` | —; `dir` defaults to `asc` |
| | `groups` | sequence of `{ id = string (required), title = string (required), ids = sequence of strings, each built with `SessionId::new` (required) }` | —; an empty sequence gives an empty group list, not none |
| | `folders_first` | boolean | `true` |
| `grid` | `title` | field reference | `"name"` (`FieldRef::Name`) |
| | `subtitle`, `badges` | field reference | — |
| | `tile` | `TileSize` token | `md` |
| | `sort`, `groups`, `folders_first` | as for `table` | as for `table` |

### Requirement 12: Template rules (`view.md` §6, D4)

**User Story:** As a user, I want every view built on a template to behave like a real file list, so that selection, sorting and type-ahead work the same everywhere.

#### Acceptance Criteria

1. IF a Definition contains two or more Template_Elements THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path of the second Template_Element, where "second" means the second Template_Element met in a depth-first, pre-order walk of the Definition that visits children in sequence order; a Definition with zero or one Template_Element SHALL NOT be rejected under this criterion (`plugin.md` §10, `view.md` D4).
2. IF a field reference (`columns[i].field`, `sort.by`, `title`, `subtitle` or `badges`) is a string that `view_model::field::FieldRef`'s parser rejects, THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path, the property and the rejected text; a field reference that is not a string falls under Requirement 10.6.
3. THE Converter SHALL require a column `width` to be an integer from 1 to 65,535, defaulting to 3 for the column whose field is `name` and 1 otherwise, SHALL default a column `align` to `end` for the `size` field and `start` otherwise, and SHALL store an absent `label` as `ColumnSpec.label = None`; IF a `width` is a non-integral number or lies outside 1 to 65,535 THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path, `columns[i].width` and the value found. **(Addition C-12)**
4. IF a `table` or `tree` has a non-empty `columns` whose first column's field is not `name` THEN THE Converter SHALL move the first column whose field is `name` to index 0, keeping the other columns in their given relative order, or SHALL insert the `name` column of `TableSpec::default_columns()` (width 3, align `start`, no label) at index 0 when no column has field `name`, and SHALL record one warning Diagnostic naming the Element_Path. **(Addition C-12)**
5. IF a `table` or `tree` has `columns` present as an empty sequence THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path; an absent `columns` SHALL yield `TableSpec::default_columns()` (Table 11.1).
6. THE Converter SHALL copy `groups` into `Option<Vec<Group>>` in the order given (`None` when `groups` is absent, an empty vector when it is an empty sequence), and SHALL copy each group's `id` and `title` unchanged and each string of its `ids` into `Group.ids` through `SessionId::new`, in the order given and keeping duplicates, without checking ids against the Id_Table; resolving unknown and repeated ids belongs to the templates (`view.md` §6.4, MOR-23).
7. THE Converter SHALL accept a `fields.<name>` reference that parses under criterion 2 whether or not the View has a Scraper or its Scraper declares `<name>` in `fields`, because a missing scraped value shows nothing rather than an error (`view.md` §6.1).
8. IF a column has no `field`, a `sort` table has no `by`, or a group has no `id`, `title` or `ids` THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path and the missing property, since `ColumnSpec.field`, `SortSpec.by` and every `Group` field are required (Table 11.1).

### Requirement 13: Definition budgets (§14)

**User Story:** As a user, I want an oversized view definition to fail as one view, so that a plugin bug cannot freeze the window.

#### Acceptance Criteria

1. IF a Definition contains more than 5,000 Elements THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the limit, and SHALL stop reading the Definition at the 5,001st Element, so that a Definition of exactly 5,000 Elements passes this check and no Element after the 5,001st is read.
2. IF an Element lies at level 33 or deeper, counting the root as level 1, THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path and the limit, and SHALL read no Element below level 33. A Definition whose deepest Element is at level 32 passes this check, and a cyclic Definition is rejected when its cycle reaches level 33.
3. IF any string property, column label, option value or label, group id or title, or group member id is longer than 4,096 bytes THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the Element_Path and the property. A string of exactly 4,096 bytes passes. Length is the byte length of the Lua string before the U+FFFD replacement of Requirement 10.8. Strings inside an Action_Table are not checked here; Requirement 14.3 governs them. **(Addition C-33)**
4. IF two Elements in one Definition have element ids that are byte-for-byte equal THEN THE Converter SHALL reject the Definition with `RuntimeError::Protocol` naming the id and both Element_Paths. Elements without an element id are never compared.
5. THE Converter SHALL count only Elements toward the 5,000 limit; columns, sort tables, groups, options and Action_Tables SHALL not count as Elements. The root Element counts as one Element. A Lua table that appears at more than one Element_Path counts once for each Element_Path. **(Addition C-13)**
6. WHEN the Converter rejects a Definition under criteria 1 to 4 THEN THE Runtime SHALL deliver to the Caller no ViewNode, whole or partial, built from that Definition, and SHALL mark the View_Instance as a Failed_Instance as in Requirement 8.1, while other View_Instances and Plugins keep answering Requests as in Requirement 8.5.
7. IF a Definition breaks more than one of criteria 1 to 4 THEN THE Converter SHALL report only the first breach met in the pre-order of Requirement 10.12. **(Addition C-34)**

### Requirement 14: Action tables in definitions (§10.2)

**User Story:** As a plugin author, I want to attach plain data tables to widgets as actions, so that my `update` learns what the user did.

#### Acceptance Criteria

1. THE Converter SHALL read the value of each action property in Requirement 11 (`on_press`, `on_change`, `on_submit`, `on_toggle`, `on_select`) with raw table access, without invoking Lua metamethods. It SHALL convert that value into an Action under these rules. String keys become `ActionKey::Name`. Integer keys become `ActionKey::Index` with the same value, including zero, negative and non-contiguous keys. Lua strings become `ActionValue::String`, booleans become `ActionValue::Bool`, and Lua integers become `ActionValue::Integer`. Finite Lua floats become `ActionValue::Number`, including floats with an integral value, because Addition C-8 applies only where an integer is expected. Nested tables, including empty ones, become `ActionValue::Table`.
2. IF an Action_Table has any of the following faults THEN THE Converter SHALL reject the whole Definition with `RuntimeError::Protocol` naming the Element_Path and the property: no top-level `type` that is a non-empty string (the check `view_model::action::Action::new` performs); a key that is neither a string nor an integer, including a float key with a non-integral value; a value of another Lua type (function, userdata, light userdata or thread); a NaN or infinite number; or a table at nesting level 9 or deeper, counting the Action_Table as level 1. The depth rule also rejects a cyclic Action_Table. **(Addition C-14)**
3. IF an Action_Table passes criteria 2 and 6 and its Action_Size exceeds 4,096 bytes THEN THE Converter SHALL drop that action property, keep the Element as if the property were absent, and record a warning Diagnostic naming the Element_Path, the property and the size. An Action_Table whose Action_Size is exactly 4,096 bytes SHALL be kept (`plugin.md` §14, "Action dropped").
4. THE Runtime SHALL compute Action_Size as a sum over every key and value at every nesting level, including the `type` key and its value. Each string key or string value adds its byte length. Each integer key, integer value or number value adds 8. Each boolean value adds 1. A nested table adds nothing beyond its contents. **(Addition C-15)**
5. FOR ALL Actions that contain only finite numbers, nest tables at most 8 levels deep and have an Action_Size of at most 4,096 bytes, converting the Action to a Lua table and back through the Converter SHALL produce an equal Action. Every `ActionValue::Integer` SHALL stay an integer and every `ActionValue::Number` SHALL stay a number (round-trip property).
6. IF a string key or string value in an Action_Table holds bytes that are not valid UTF-8 THEN THE Converter SHALL reject the whole Definition with `RuntimeError::Protocol` naming the Element_Path and the property, and SHALL NOT apply the U+FFFD replacement of Requirement 10.8. **(Addition C-37)**

### Requirement 15: action.open and action.select (§10.2)

**User Story:** As a plugin author, I want helpers that build the two host actions, so that I never misspell a reserved action.

#### Acceptance Criteria

1. WHEN plugin code calls `action.open(id)` with a Lua string `id` during `render` THEN THE Action_Api SHALL return a new plain table with no metatable that holds exactly the two keys `type = "host.open"` and `id = id`, and SHALL return no second value. A number `id` is not coerced to a string. It is an argument of the wrong Lua type under Requirement 4.6. Outside `render`, Requirement 4.2 applies.
2. WHEN plugin code calls `action.select(ids)` during `render` with a sequence of 0 or more strings THEN THE Action_Api SHALL return `{ type = "host.select", ids = { ... } }`. This SHALL be a new plain table with no metatable, holding exactly those two keys. Its `ids` SHALL be a new table that holds a copy of `ids[1]` to `ids[n]` in order, with duplicates kept. An empty sequence SHALL produce an empty `ids` table. Changing the argument after the call SHALL not change the returned table.
3. FOR ALL strings `id` and sequences of strings `ids`, WHEN the Converter converts a table returned by `action.open(id)` or `action.select(ids)` that plugin code has not modified THEN THE Converter SHALL build an Action equal to the one `view_model::action::Action::open(SessionId::new(id))` or `Action::select` builds for the same ids in the same order. `Action::route` on that Action SHALL return `ActionRoute::Host(HostAction::Open { id })` or `ActionRoute::Host(HostAction::Select { ids })` with the ids unchanged and in order (round-trip property).
4. IF `action.select` receives a table that has a key other than the integers 1 to n with no gaps, or that holds a value at index 1 to n that is not a Lua string, THEN THE function SHALL raise a catchable Lua error naming `action.select`, the argument and the offending key, and SHALL return no table. **(Addition C-38)**
5. THE Action_Api SHALL not check ids against the Id_Table and SHALL not measure Action_Size. It SHALL return tables for empty, unknown and stale ids. Requirement 16.4–16.6 decides how the host handles those ids when the action is delivered, and Requirement 14.3 drops an action whose Action_Size exceeds 4,096 bytes.

### Requirement 16: Action delivery and routing (§10.2, D12)

**User Story:** As a user, I want a click in any view to open a file or select entries the same way, and every other click to reach the view, so that views stay predictable.

#### Acceptance Criteria

1. THE Runtime SHALL accept actions only through the Caller's deliver-action call, which takes a View_Instance_Id, a Render_Id and an Action; `update`'s return values and every other plugin output SHALL never produce an action (D12).
2. IF the View_Instance_Id names no current View_Instance (never issued, or its View_Instance ended under Requirement 5.4), or the Render_Id is not the Render_Id of the last ViewNode reported for that View_Instance under Requirement 6.7, whether older or newer, THEN THE Runtime SHALL drop the Action, report it to the Caller as stale, send nothing to the Plugin or the host, and record no Diagnostic.
3. IF a delivered Action's Action_Size, computed as in Requirement 14.4 after the Caller added any `value` field with `Action::with_value`, exceeds 4,096 bytes, THEN THE Runtime SHALL drop the Action whether or not it is a Host_Action, report it to the Caller as dropped, send nothing to the Plugin or the host, and record a warning Diagnostic naming the action type and the size; an Action_Size of exactly 4,096 bytes SHALL be accepted.
4. WHEN `Action::route` returns `ActionRoute::Host(HostAction::Open { id })` and `id` names an entry that `Runtime::set_selection` would keep (an entry in the Entry_Model or in expanded children, plugin-data-bridge Requirement 9.12) THEN THE Runtime SHALL report an open request for `id` to the Caller, leave the selection and the View_State unchanged, and send nothing to the Plugin; the Caller SHALL decide between navigating into a folder and opening a file in its default application (`plugin.md` §10.2).
5. WHEN `Action::route` returns `ActionRoute::Host(HostAction::Select { ids })` THEN THE Runtime SHALL replace the selection as `Runtime::set_selection` does, dropping ids not in the Location_Session without a Diagnostic, SHALL treat an empty `ids`, or one whose ids are all dropped, as a request that clears the selection, SHALL report the resulting selection to the Caller, SHALL schedule a `Render` as Requirement 6.2 does for a selection change, and SHALL send nothing to the Plugin.
6. IF `Action::route` returns `ActionRoute::Rejected { reason }` (an unknown `host.` name, a `host.open` without a string `id`, or a `host.select` without an `ids` table or with a non-string value in `ids`), or a `host.open` id names no entry that `Runtime::set_selection` would keep, THEN THE Runtime SHALL drop the Action, report it to the Caller as dropped, leave the selection and the View_State unchanged, send nothing to the Plugin, and record a warning Diagnostic naming the action type and the reason.
7. WHEN `Action::route` returns `ActionRoute::Plugin` THEN THE Runtime SHALL route the Action to `update` as in Requirement 7, or to the no-`update` path of Requirement 7.6 when the View has no `update` function, and SHALL report the Action to the Caller as routed to the Plugin.
8. FOR ALL Actions, THE Runtime SHALL deliver the Action to exactly one of the host, an `Update` Request, the stale path of 16.2, the refusal of Requirement 8.3, or the drop paths of 16.3 and 16.6; SHALL report to the Caller which one it chose; and SHALL deliver a Host_Action to the Plugin never and a non-`host.` Action to the host never (routing property).
9. WHEN the Caller delivers an Action THEN THE Runtime SHALL apply the checks in this order and stop at the first that applies: an unknown or ended View_Instance_Id (16.2), a Failed_Instance (Requirement 8.3, refused with `RuntimeError::Protocol`), a Render_Id mismatch (16.2), the Action_Size limit (16.3), then `Action::route` (16.4–16.7). **(Addition C-39)**
10. WHILE several Actions routed to the Plugin for one View_Instance are pending, THE Runtime SHALL send their `Update` Requests in delivery order, SHALL neither coalesce nor supersede them as Requirement 6.6 does for `Render`, and SHALL check the Render_Id once at delivery, so that an accepted Action is not dropped later when a newer ViewNode is reported before its `update` runs. **(Addition C-40)**

### Requirement 17: fmt (§11, view-frame G1)

**User Story:** As a plugin author, I want sizes and dates formatted exactly as the frame formats them, so that every view reads alike.

#### Acceptance Criteria

1. THE Fmt_Api SHALL provide `fmt.size(bytes)`, `fmt.date(ms)`, `fmt.relative(ms, now)` and `fmt.count(n, noun)`.
2. WHEN `fmt.size`, `fmt.relative` or `fmt.count` is called with arguments that criteria 5 and 6 accept, THE function SHALL return exactly one Lua string that is byte-for-byte equal to the text `view_model::format::size(bytes)`, `view_model::format::relative(ms, now)` or `view_model::format::count(n, noun)` returns for the same values, where an integral float argument is first converted to the integer of equal value (Addition C-8).
3. WHEN `fmt.date(ms)` is called with an argument that criteria 5 and 6 accept, THE function SHALL return exactly one Lua string that is byte-for-byte equal to the text `view_model::format::date(ms, zone)` returns with the Zone of criterion 4, so that `fmt.date(0)` returns `1970-01-01 00:00` when the Zone is `view_model::format::FixedOffset::UTC` and `1970-01-01 01:00` when the Zone is `view_model::format::FixedOffset::new(60)`.
4. THE Runtime SHALL accept a Zone from the Caller in its configuration, SHALL use `view_model::format::FixedOffset::UTC` when the Caller supplies none, and SHALL pass that Zone to every `fmt.date` call made by any Plugin of that Runtime. **(Addition C-16)**
5. IF `fmt.size` or `fmt.count` receives a negative or non-integral number, or `fmt.date` or `fmt.relative` receives a non-integral number in `ms` or `now`, THEN THE function SHALL raise a catchable Lua error whose message names the function (for example `fmt.size`) and the parameter name of criterion 1 (`bytes`, `ms`, `now` or `n`), and SHALL return no text. For this criterion, NaN, positive and negative infinity, and floats whose integral value lies outside the Lua integer range −2^63 to 2^63 − 1 count as non-integral.
6. IF an argument named in criterion 1 is absent or nil, or `bytes`, `ms`, `now` or `n` is not of Lua type number, or `noun` is not of Lua type string, THEN THE function SHALL raise a catchable Lua error whose message names the function and the parameter, SHALL return no text, and SHALL reject a numeric string such as `"10"` instead of coercing it. **(Addition C-41)**
7. IF the `noun` argument of `fmt.count` is not valid UTF-8, THEN THE function SHALL replace each invalid sequence with U+FFFD before formatting and SHALL return the resulting text without raising an error, so that `fmt.count(2, "caf\xff")` returns `2 caf\u{FFFD}s`. **(Addition C-42)**

### Requirement 18: Scraper declaration (§9.1)

**User Story:** As a plugin author, I want my scraper declaration checked when my plugin loads, so that a typo in a field type costs me one diagnostic at load time.

#### Acceptance Criteria

1. WHEN a View_Table that passes plugin-data-bridge R2.3–R2.6 has a `scrape` table during Load or Reload THEN THE Runtime SHALL validate the `scrape` table and its `fields` table with raw table access, invoking no Lua metamethod and calling neither `wants` nor `run`, before the View is registered in the View_Registry.
2. THE Runtime SHALL require all four keys to be present, with `version` a Lua integer from 0 to the largest Lua integer, `fields` a table of 1 to 16 entries whose every key is a string valid as a Field_Name and whose every value is a string equal, case-sensitively, to one Field_Type name, `wants` a value of Lua type `function`, and `run` a value of Lua type `function`. Tables with a `__call` metamethod do not count as functions. **(Addition C-17 for the `version` rule and the lower bound of 1 field)** **(Addition C-43)**
3. IF the `scrape` table breaks a rule of criterion 2 THEN THE Runtime SHALL skip the View, keep the Plugin's other Views, and record exactly one error Diagnostic for that View naming the View_Address, the first failing key in the order `version`, `fields`, `wants`, `run`, the offending Field_Name or non-string key when the failure is inside `fields`, and the rule, as for other View_Table errors (plugin-data-bridge R2.7). **(Addition C-18)** **(Addition C-44)**
4. WHEN the `scrape` table has a key other than `version`, `fields`, `wants` and `run` THEN THE Runtime SHALL keep the Scraper if criterion 2 holds, and record one warning Diagnostic per unknown key naming the View_Address and the key, or the Lua type of a non-string key.
5. THE Runtime SHALL keep `wants` and `run` as Lua registry references inside the Worker and SHALL serialise no part of them.
6. WHEN a View_Table has no `scrape` key THEN THE Runtime SHALL register the View with no Scraper, record no Diagnostic about scraping, and start no Scrape_Job for its View_Instances.

### Requirement 19: Scrape jobs (§9.2 rules 2, 3, 7)

**User Story:** As a user, I want a folder of notes to appear at once and fill in titles as they are read, so that I never wait for scraping.

#### Acceptance Criteria

1. WHEN a View_Instance whose View has a Scraper reports its first ViewNode to the Caller THEN THE Runtime SHALL start its Scrape_Job; THE Runtime SHALL send no `Scrape` Request for a View_Instance before that report, so that the first frame shows the entries without fields (§9.2 rule 2).
2. THE Scrape_Job SHALL take Scrape_Candidates in this order: first `data.entries` in Entry_Model order, then each expanded folder's children, folder by folder in the order the folders were expanded and within each folder in page order. Entries added under criterion 7 SHALL go after every Scrape_Candidate already queued. THE Scrape_Job SHALL consider each Session_Id at most once, except for an entry that Requirement 22.3 rescrapes. **(Addition C-19)**
3. THE Runtime SHALL send a Scrape_Batch that holds the next 25 Scrape_Candidates, or every remaining one when fewer than 25 remain, and SHALL never send an empty Scrape_Batch. THE Runtime SHALL have at most one `Scrape` Request for a View_Instance queued or running at a time, and SHALL send the next Scrape_Batch only after the Response to the previous one arrives. WHEN no Scrape_Candidates remain THEN THE Scrape_Job SHALL stay open and send no `Scrape` Request until criterion 7 adds a candidate.
4. WHEN a Worker processes a Scrape_Batch THEN THE Worker SHALL handle the entries in batch order. For each entry whose `wants` result this Scrape_Job has not yet recorded, THE Worker SHALL call `wants(entry)` once under the `scrape.wants` Budget (Requirement 3.3). For each Wanted_Entry without a Scrape_Cache hit, THE Worker SHALL call `run(entry)` once under the `scrape.run` Budget (Requirement 3.2).
5. IF `wants` raises, exceeds its Budget, or returns a value other than a boolean THEN THE Worker SHALL treat the entry as not wanted, call no `run` for it in this Scrape_Job, record a warning Diagnostic naming the View_Address, and SHALL not count the call as a Scrape_Failure. **(Addition C-20)**
6. WHEN the View_Instance ends THEN THE Runtime SHALL cancel its Scrape_Job. Each queued `Scrape` Request for it SHALL be answered as cancelled without running Lua. A Scrape_Batch in progress SHALL let its current `wants` or `run` call finish or reach its Budget, and SHALL start no call for the next entry. Results that arrive after the cancellation SHALL not be applied to any Data, reported to the Caller, or stored in the Scrape_Cache. **(Addition C-45)**
7. WHEN an entry joins `data.entries` of a running Scrape_Job's View_Instance (through a page, a `Created` watch event, or a filter change), or a child page adds entries to an expanded folder's children, THEN THE Runtime SHALL append those entries to the Scrape_Candidates in the order they were added, skipping any Session_Id the Scrape_Job has already considered.
8. THE Runtime SHALL scrape only the Active_View. WHEN the Active_View changes THEN THE Runtime SHALL empty every entry's `fields` table in Data before the new View_Instance's `init` call, so that the entry tables hold only the fields scraped for the current Active_View.
9. IF a Scrape_Candidate leaves `data.entries` and `data.children` before the Runtime puts it in a Scrape_Batch (a `Removed` watch event, a filter change, or a collapse under plugin-data-bridge R7.11) THEN THE Runtime SHALL drop it from the Scrape_Candidates without calling `wants` or `run` for it. If it rejoins later, criterion 7 SHALL treat it as a new entry.
10. FOR ALL sequences of pages, child pages, watch events, filter changes and collapses applied during one Scrape_Job, THE Runtime SHALL put each Session_Id in at most one Scrape_Batch, except for entries rescraped under Requirement 22.3. Each Scrape_Batch SHALL hold between 1 and 25 entries, and every entry in a Scrape_Batch SHALL be in `data.entries` or `data.children` when the batch is sent (scheduling property).

### Requirement 20: Scrape results (§9.2 rule 4)

**User Story:** As a plugin author, I want bad scraper output dropped with a clear reason, so that one malformed note does not break my view.

#### Acceptance Criteria

1. WHEN `run` returns nil THEN THE Runtime SHALL settle the entry with an empty set of Field_Values, removing any Field_Values that an earlier `run` call or Scrape_Cache hit gave it, and SHALL not count the call as a Scrape_Failure.
2. WHEN `run` returns a table THEN THE Runtime SHALL read the table with raw table access and call no metamethod. It SHALL keep each key that is a declared Field_Name whose value meets criterion 3. It SHALL drop every other key and record a warning Diagnostic naming the View_Address, the field (or the key's Lua type when the key is not a string) and exactly one reason from this set: undeclared field, wrong type, oversize, invalid UTF-8, non-finite number, non-integral time, not a sequence. A declared Field_Name missing from the table SHALL leave that field unset and record no Diagnostic. **(Addition C-46)**
3. THE Runtime SHALL accept these values:
   - `text`: a string of 0 to 1,024 bytes of valid UTF-8.
   - `number`: a Lua integer or a finite Lua float. NaN, +infinity and −infinity SHALL be rejected.
   - `bool`: only `true` or `false`.
   - `time`: a Lua integer of Unix epoch milliseconds, negative values included.
   - `list`: a table whose keys are exactly the integers 1 to n, with n from 0 to 32, where each value is a string of 0 to 1,024 bytes of valid UTF-8.

   A value that breaks any part of its rule SHALL drop the whole field. This includes a `list` with a single bad item. The Runtime SHALL neither truncate the value nor replace invalid bytes with U+FFFD. **(Addition C-21 for UTF-8 and for the per-item limit)** For `time`, the Runtime SHALL also accept a Lua float with an integral value. **(Addition C-47)**
4. THE Runtime SHALL record each distinct field-validation warning (same View_Instance, field and reason) at most once per View_Instance. A repeated occurrence SHALL still drop the value but SHALL record no further Diagnostic. **(Addition C-10)**
5. WHEN an entry's fields are settled under criterion 1, criterion 2 or a Scrape_Cache hit, and the entry has an Entry_Table in Data, THEN THE Runtime SHALL replace the contents of that Entry_Table's `fields` table with exactly the kept Field_Values. It SHALL remove every key that was not kept and keep the identity of both the Entry_Table and its `fields` table (plugin-data-bridge R9.7). Each value SHALL be the Lua string, number, boolean, integer or sequence of strings it was validated from.
6. WHEN a Scrape_Batch finishes THEN THE Runtime SHALL report fields to the Caller for each entry of the batch that was settled by `run` or the Scrape_Cache and still has an Entry_Table in Data. Each report SHALL hold the entry's complete set of kept Field_Values as owned Field_Values, which is empty when the entry has no fields. Each report SHALL be tagged with the View_Instance_Id and the entry's Session_Id, so that templates can show and sort the fields (`view.md` §6.1).
7. FOR ALL Lua values returned by `run`, THE field validation SHALL return a set of kept Field_Values and a list of drop reasons, and SHALL NOT panic. Every kept Field_Value SHALL have a declared Field_Name and meet criterion 3. Every key of a returned table that is not kept SHALL have exactly one drop reason.
8. WHEN `run` returns a table from which no key is kept THEN THE Runtime SHALL settle the entry with an empty set of Field_Values and SHALL not count the call as a Scrape_Failure. The call therefore breaks a run of consecutive Scrape_Failures under Requirement 21.3.
9. IF an entry's fields are settled while the entry has no Entry_Table in Data, because it was removed, filtered out, or its folder was collapsed after the Scrape_Batch was sent, THEN THE Runtime SHALL store the Field_Values in the Scrape_Cache under Requirement 22.1. It SHALL create or change no Entry_Table and SHALL leave the entry out of the Caller report of criterion 6. **(Addition C-48)**

### Requirement 21: Scrape budgets, failures and progress (§9.2 rules 6, 8; §14)

**User Story:** As a user, I want scraping to stop by itself when a scraper keeps failing or the folder is huge, and to see that it stopped.

#### Acceptance Criteria

1. IF the `fs.read` calls of one `run` call would return more than 4 MiB (4,194,304 bytes) in total THEN the Fs_Api SHALL return nil and an Fs_Error with code `TooLarge` for the call that would cross the limit and for every later `fs.read` call of the same `run` call. The entry SHALL get no fields from that `run` call, whatever `run` returns, and THE Runtime SHALL count that `run` call as one Scrape_Failure under criterion 2. A call that brings the total to exactly 4,194,304 bytes SHALL succeed. **(Addition C-49)**
2. IF `run` raises, exceeds its Budget, or returns a value that is neither nil nor a table THEN THE Runtime SHALL give the entry no fields, count one Scrape_Failure, and record a warning Diagnostic naming the View_Address and which of these three conditions occurred.
3. WHEN 20 consecutive `run` calls of one Scrape_Job are Scrape_Failures THEN THE Runtime SHALL stop the Scrape_Job and record an error Diagnostic naming the View_Address. A `run` call that returns nil or a table, even a table whose keys are all dropped under Requirement 20.2, SHALL reset the consecutive count to 0. Entries skipped because `wants` returned `false` or because of a Scrape_Cache hit call no `run`, so they SHALL neither add to the count nor reset it.
4. WHEN a Scrape_Job makes its 5,000th `run` call in one Location_Session THEN THE Runtime SHALL stop the Scrape_Job once that call completes, make no 5,001st `run` call, leave the remaining entries unscraped, and record a warning Diagnostic naming the View_Address. The count SHALL include Scrape_Failures and repeat `run` calls for the same entry, and SHALL exclude Scrape_Cache hits. **(Addition C-50)**
5. WHILE a View_Instance whose View has a Scraper exists, THE Runtime SHALL set `data.scrape` to `{ done = n, total = m }`, starting at `{ done = 0, total = 0 }` in the first Data the View_Instance receives. `total` SHALL be the number of Wanted_Entries found so far. `done` SHALL be the number of those Wanted_Entries whose fields are settled by `run` or the Scrape_Cache, which includes entries whose `run` call was a Scrape_Failure. THE Runtime SHALL add `stopped = "failures"` or `stopped = "limit"` when the Scrape_Job stopped under criterion 3 or 4, and SHALL keep that value until the View_Instance ends. If a single `run` call meets both criterion 3 and criterion 4, `stopped` SHALL be `"failures"`. For a View without a Scraper, `data.scrape` SHALL be nil. **(Addition C-22 for `stopped`)** **(Addition C-51)**
6. WHEN `data.scrape` changes THEN THE Runtime SHALL report the same `done`, `total` and `stopped` values to the Caller, tagged with the View_Instance_Id, no later than the Response to the Scrape_Batch that caused the change, so that the status bar can show it (`view.md` §4.4).
7. WHEN a Scrape_Job stops under criterion 3 or 4 THEN THE Runtime SHALL make no further `wants` or `run` call and send no further `Scrape` Request for that View_Instance. It SHALL ignore entries that Requirement 19.7 would add, and SHALL keep the Field_Values already settled in Data and in the Scrape_Cache, until the View_Instance ends.
8. FOR ALL sequences of `run` outcomes (nil, table, raise, Budget breach, invalid return value) in one Scrape_Job, THE Runtime SHALL keep `0 ≤ done ≤ total`, make at most 5,000 `run` calls, and stop immediately after the first run of 20 consecutive Scrape_Failures, never earlier.

### Requirement 22: Scrape cache and rescraping (§9.2 rule 5)

**User Story:** As a user, I want a folder I return to, or a file that did not change, to keep its fields without being read again.

#### Acceptance Criteria

1. WHEN `run` returns nil or a table for a Wanted_Entry THEN THE Runtime SHALL store that entry's validated Field_Values in the Scrape_Cache under (View_Address, engine `EntryId`, size, modified time, Scraper `version`), storing an empty set of Field_Values when `run` returned nil or when Requirement 20.2 dropped every key. **(Addition C-23 for the engine `EntryId`)**
2. WHEN a Wanted_Entry has a Scrape_Cache hit THEN THE Runtime SHALL apply the cached Field_Values without calling `run`, through the same Data update (Requirement 20.5) and Caller report (Requirement 20.6) as a `run` result; a hit SHALL require all five key components to be equal, and an absent size or modified time SHALL equal only another absent value.
3. WHILE the Scrape_Job of the Active_View's View_Instance is running, WHEN a watch event changes an entry's size or modified time THEN THE Runtime SHALL rescrape that entry only, calling `wants` and, for a Wanted_Entry, `run` once for that entry, and SHALL call `run` for no other entry and keep the Field_Values of every other entry unchanged.
4. THE Runtime SHALL create the Scrape_Cache empty when the Runtime starts and discard it when the Runtime shuts down, and SHALL keep it when a Location_Session ends, a View_Instance ends, or a Plugin reloads. It SHALL hold at most 50,000 entries. WHEN an entry is stored while the Scrape_Cache holds 50,000 entries THEN THE Runtime SHALL first evict the entry whose last store or hit is the oldest. THE Scrape_Cache SHALL also hold at most 64 MiB of scraped bytes: WHEN a store takes the cache over the byte cap THEN THE Runtime SHALL evict entries by the same least-recently-used rule until it is back under the cap or only the entry just stored remains, and the entry just stored SHALL never be evicted by its own store. **(Addition C-55)**
5. THE Runtime SHALL write no part of the Scrape_Cache to disk.
6. IF a `run` call is a Scrape_Failure THEN THE Runtime SHALL store nothing in the Scrape_Cache for that call, so that a later View_Instance calls `run` for that entry again. **(Addition C-52)**
7. WHILE a rescrape under criterion 3 is queued or running for an entry, THE Runtime SHALL keep that entry's previous Field_Values in Data until the rescrape's validated Field_Values replace them, or until Requirement 21.2 removes them because of a Scrape_Failure. **(Addition C-53)**
8. FOR ALL sequences of Scrape_Cache stores and lookups, THE Scrape_Cache SHALL hold at most 50,000 entries, a lookup SHALL hit only on a key stored earlier and not yet evicted, and the cache SHALL NOT panic.

### Requirement 23: Request priority on the worker (§9.2 rule 3, §13)

**User Story:** As a user, I want a click to be answered while a large folder is still being scraped.

#### Acceptance Criteria

1. WHEN a Worker picks its next queued Request THEN THE Worker SHALL pick `Shutdown` first if one is queued, otherwise the Interactive or Control Request with the earliest arrival, and a Background Request only when no Interactive or Control Request is queued. The Worker SHALL make this choice only after it has moved every message already received on its channel into its queue. **(Amendment of plugin-runtime R5.9, design N1 — approved 2026-11-27)**
2. THE Worker SHALL start Interactive and Control Requests other than `Shutdown` in arrival order, treating the two classes as one sequence, and SHALL start Background Requests in arrival order. THE Worker SHALL keep the MOR-19 rules for Sequence_Numbers, exactly one Response per Request, and one Request in flight. THE Worker SHALL keep the plugin-data-bridge rule M2 that every Data message received before a Request starts is applied before that Request starts. THE Worker SHALL send each Response when its Request finishes, carrying that Request's Sequence_Number, so Responses to Requests of different Request_Classes may arrive in an order other than send order.
3. WHILE a Worker is running a Scrape_Batch, WHEN an `Update` or `Render` Request arrives, THE Worker SHALL let the running Scrape_Batch finish without interrupting it, and SHALL then start the `Update` or `Render` before any queued Background Request. The wait therefore lasts at most the remaining `wants` and `run` calls of that one Scrape_Batch: at most 25 of each, each under its own Budget.
4. FOR ALL sequences of Request arrivals of the eight `Request` kinds interleaved with Request completions, THE Worker SHALL start Requests in an order that satisfies criteria 1 and 2, SHALL never start a Background Request while an Interactive or Control Request is queued, and SHALL send exactly one Response for every Request (scheduling property).
5. WHEN a Worker picks `Shutdown` while other Requests remain queued THEN THE Worker SHALL send, for each remaining Request and before the `Shutdown` Response, one Response with `RuntimeError::Protocol` stating that the runtime is shutting down, without running Lua for those Requests. The Worker SHALL then stop. **(Amendment of plugin-runtime R5.9, design N1 — approved 2026-11-27; keeps R5.8 one Response per Request once `Shutdown` can overtake earlier Requests)**

### Requirement 24: Follow-ups from MOR-20 and MOR-22

**User Story:** As a user, I want the name filter and view icons to behave identically in the frame and in plugins.

#### Acceptance Criteria

1. THE Runtime SHALL decide whether an entry passes the name filter with `view_model::filter::name_matches`, called with the entry's name and the Caller's filter query unchanged. Under that function, an entry passes when the query trimmed of leading and trailing whitespace is empty, or when the per-character lowercase form of the name contains the per-character lowercase form of the trimmed query as a substring (view-frame D27). For every name and query, the Runtime's pass/fail result SHALL equal the result of `name_matches`: for example the query `Σ` matches the name `ΑΣ`, the query ` read ` matches `Readme.md`, and a query of only spaces, tabs or newlines matches every name. **(Amendment of plugin-data-bridge R6.4 and B-11)**
2. WHEN a View_Table passes the `icon` checks of plugin-data-bridge R2.5 (a non-empty string of at most 64 characters) and `view_model::icon::IconName::from_name` returns none for its `icon` (including a name that differs from an accepted name only by letter case) THEN THE Runtime SHALL register the View with the icon `views` (`IconName::Views`), keep the View and the Plugin's other Views registered, and record exactly one warning Diagnostic per such View per successful Load or Reload, naming the View_Address and the rejected value. **(Addition C-25)**
3. THE View_Registry SHALL carry each View's icon as an `IconName`. That value SHALL be the result of `IconName::from_name` when it accepts the View_Table's `icon`, and `IconName::Views` under criterion 2 or 5.
4. THE Runtime SHALL convert between its `SessionId` and `view_model::action::SessionId` without changing the id text, in both directions. The text returned by `view_model::action::SessionId::as_str` SHALL be byte-for-byte equal to the Runtime id's text, and a round trip in either direction SHALL return a value equal to the original.
5. WHEN a View_Table has no `icon` key THEN THE Runtime SHALL register the View with the icon `views` (`IconName::Views`) and record no Diagnostic for the missing key. **(Addition C-54)** **(Amendment of plugin-data-bridge R3.2 — needs confirmation)**
6. THE Runtime SHALL convert any `view_model::action::SessionId` delivered by the Caller into its own `SessionId` without validating it, so that an id the Runtime never issued reaches action routing with its text unchanged.

### Requirement 25: Caller API (MOR-25 contract)

**User Story:** As the app shell author, I want a small set of calls and events that drive the active view, so that MOR-25 can wire the view area without knowing Lua.

#### Acceptance Criteria

1. THE Runtime SHALL report each of the following exactly once, as a `LocationEvent` value: each ViewNode, each Failed_Instance, each open request, each selection change caused by `host.select`, each scrape progress change, each batch of validated Field_Values, and each start and each end of Data_Withheld. THE Runtime SHALL return each event from the Caller call during which it produces the event. Events that follow from a Worker `Response` SHALL come from `Runtime::observe`. Every other event SHALL come from the Caller call that caused it, such as `add_page`, `apply_event`, `set_filters`, `choose_view` or the deliver-action call. The existing `LocationEvent::ViewChosen` variant SHALL keep its current meaning.
2. THE Runtime SHALL tag every event of criterion 1 with the `LocationSessionId` of its Location_Session. WHERE a View_Instance exists when the event is produced, THE Runtime SHALL also tag the event with that View_Instance's View_Instance_Id, so that the Caller can discard events of an ended one.
3. WHEN the Caller delivers an Action through the deliver-action call of Requirement 16, THE Runtime SHALL return, without waiting for `update` to run, exactly one of these outcomes:
   - sent to the host, with the open request or resulting selection of Requirement 16.4 or 16.5 returned as events of criterion 1;
   - queued for `update`, meaning an `Update` Request was sent under Requirement 7.1;
   - dropped, with exactly one of these reasons: stale (16.2), over 4,096 bytes (16.3), rejected by `Action::route` (16.6), `host.open` id not in the Location_Session (16.6), View without `update` (7.6), or Data_Withheld (criterion 9).

   For a Failed_Instance, the call SHALL return `RuntimeError::Protocol` (Requirement 8.3) instead of an outcome.
4. WHILE Data_Withheld holds for the open Location_Session, THE Runtime SHALL send no `Init`, `Render`, `Update` or `Scrape` Request for that Location_Session's View_Instance, including a View_Instance that starts while Data_Withheld holds.
5. THE `plugin-host` crate SHALL give the payload types of `Request::Init`, `Request::Render`, `Request::Update` and `Request::Scrape` private fields and no public constructor, and SHALL return no such payload from any public function. The Runtime therefore builds each payload itself, and code outside `plugin-host` cannot build one to pass to `Runtime::send`.
6. THE Runtime SHALL return from each Caller call without running Lua on the Caller's thread and without waiting for a Worker to finish a Lua call. This applies to `open_location`, `close_location`, `add_page`, `apply_event`, `add_child_page`, `collapse`, `set_selection`, `set_filters`, `offered_views`, `choose_view`, `resolve`, `observe` and the deliver-action call. Each of these calls SHALL return while a Worker is still inside a `render` or `scrape.run` call. `Runtime::new` and `shutdown` SHALL keep their MOR-19 waiting behaviour.
7. WHEN the Visible_Entries of the open Location_Session grow from at most the cap to more than the cap, THE Runtime SHALL report one Data_Withheld start event. The event SHALL carry the Visible_Entries count and the cap in force (100,000 unless a `test-hooks` configuration overrides it). THE Runtime SHALL report no further start event until Data_Withheld has ended.
8. WHEN the Visible_Entries of a Location_Session under Data_Withheld shrink to the cap or fewer, THE Runtime SHALL report one Data_Withheld end event carrying the Visible_Entries count. If `init` has not completed for the current View_Instance, THE Runtime SHALL then send `Init` followed by `Render`; otherwise THE Runtime SHALL send `Render` only. THE Runtime SHALL send `Scrape` Requests again only after it reports the first ViewNode that follows the end event.
9. IF the Caller delivers, while Data_Withheld holds, an Action for which `Action::route` returns `ActionRoute::Plugin` THEN THE Runtime SHALL drop the Action, return the outcome dropped with reason Data_Withheld, record no Diagnostic, and leave the View_State unchanged. THE Runtime SHALL still handle Host_Actions under Requirement 16.4 and 16.5. **(Addition C-30)**

### Requirement 26: Tests

**User Story:** As a judge or reviewer, I want each rendering, action and scraper rule tested, so that the boundary's claims are observed rather than asserted.

#### Acceptance Criteria

1. THE conversion tests SHALL cover all 17 Ui_Api constructors of Requirement 9.1. For each constructor they SHALL include one Definition that sets only the required properties and converts to a ViewNode holding the defaults of Table 11.1, and one Definition that sets every property of Table 11.1 and converts to the expected ViewNode. Each result SHALL be compared by equality with a ViewNode built in the test from `view-model` constructors.
2. THE conversion tests SHALL assert that an unknown Element_Type rejects the whole Definition with `RuntimeError::Protocol` and one error Diagnostic naming the Element_Path and the type found. They SHALL also assert that an unknown property still produces a ViewNode, with exactly one warning Diagnostic naming the Element_Path and the key, and that rendering the same Definition a second time in the same View_Instance records no second warning (Requirement 10.9).
3. THE conversion tests SHALL assert that each of the following is rejected with `RuntimeError::Protocol`: two Template_Elements, a duplicate element id, 5,001 Elements, an Element at depth 33, a cyclic Definition, and a text of 4,097 bytes. They SHALL also assert that 5,000 Elements, an Element at depth 32, and a text of exactly 4,096 bytes each convert to a ViewNode (Requirement 13.1–13.4).
4. THE render tests SHALL cover four failure cases: a `render` that raises, a `render` that never returns, an `update` that never returns, and a `render` that allocates more than 64 MiB. For each case they SHALL assert that the View_Instance is reported as a Failed_Instance with the View_Instance_Id, the View_Address and the failing Phase, that one error Diagnostic is recorded, that the Plugin stays loaded, and that the Runtime still answers a `Matches` Request to a second fixture Plugin within 5 seconds of the failure report (Requirements 3.1, 3.6, 8.1, 8.2, 8.5). The 5-second bound is a test timeout, so that a hung Runtime fails the test instead of blocking the suite.
5. THE action tests SHALL assert the following routing outcomes:
   - `host.open` for an entry of the open Location_Session reaches the Caller as an open request, and no `Update` Request is sent.
   - `host.select` reaches the Caller as the resulting selection, without ids that are not in the Location_Session.
   - A custom action reaches `update` with the current Data.
   - An action naming an ended View_Instance, or a Render_Id older than the last reported one, is dropped, reported as stale, and records no Diagnostic.
   - An action of 4,097 bytes is dropped with a warning Diagnostic.
   - An action of exactly 4,096 bytes is delivered (Requirements 16.2–16.7).
6. THE `plugin-host` crate SHALL provide, behind its `test-hooks` feature, a printer from a ViewNode to a Definition table and a canonical JSON printer for ViewNodes, without changing `view-model`. The canonical JSON printer SHALL produce identical bytes for equal ViewNodes on every run and on both Linux and Windows. Neither printer SHALL be reachable from the public API of `plugin-host` when `test-hooks` is off.
7. THE golden test SHALL render a fixture plugin under `crates/plugin-host/tests/fixtures/` against a fixture folder served by a fake provider with fixed names, sizes and modified times, using the UTC Zone and a fixture plugin that does not read `data.now`. It SHALL compare the ViewNode's canonical JSON byte for byte with a committed file and SHALL fail on any difference, showing the differing content.
8. THE scraper tests SHALL assert each of the following:
   - No `Scrape` Request is sent before the View_Instance's first ViewNode report (Requirement 19.1).
   - With a scraper whose `run` takes 15 ms per entry, an `Update` delivered during a Scrape_Batch is served before the next Scrape_Batch starts (Requirement 23.3).
   - An undeclared field, a value of the wrong Field_Type, and a `text` value of 1,025 bytes are each dropped with a warning Diagnostic, while a `text` value of 1,024 bytes is kept (Requirements 20.2, 20.3).
   - Changing one file's modified time through a watch event causes exactly one further `run` call, for that entry, and leaves every other entry's Field_Values unchanged (Requirement 22.3).
   - Returning to a scraped Location calls `run` for no unchanged entry (Requirement 22.2).
   - After the Location_Session ends, `run` is not called again and queued `Scrape` Requests are answered as cancelled (Requirement 19.6).
   - 20 consecutive Scrape_Failures stop the Scrape_Job with `data.scrape.stopped = "failures"`, while 19 Scrape_Failures followed by a successful `run` do not stop it (Requirements 21.3, 21.5).
   - A Scrape_Job stops with `data.scrape.stopped = "limit"` after 5,000 `run` calls in one Location_Session (Requirement 21.4).
9. THE phase tests SHALL assert, for each of `ui.*`, `action.*` and `fmt.*`, the result of a call in each Phase of the Phase_Table (`matches`, `init`, `render`, `update`, `scrape.wants`, `scrape.run`) and in `Load`. `ui.*` and `action.*` SHALL return a value only in `render`. `fmt.*` SHALL return a value in every Phase except `Load`. Every other call SHALL return nil and `{ code = "NotAvailable", message = ... }`, with a message naming the function and the Phase (Requirements 4.2, 4.3, 4.5).
10. THE filter tests SHALL assert that the query `Σ` matches the name `ΑΣ` and that a query with surrounding spaces matches as its trimmed form.
11. THE property test suite SHALL check with `proptest` that arbitrary Lua values passed to the Converter never panic and give a ViewNode or `RuntimeError::Protocol` (Requirement 10.10), and that valid ViewNodes round-trip through the printer and the Converter (Requirement 10.11). The generators SHALL produce values on both sides of each limit of Requirements 13.1–13.3 and 14.2.
12. THE property test suite SHALL check with `proptest` that arbitrary values returned by `run` never panic field validation (Requirement 20.7). The generators SHALL include non-UTF-8 strings, NaN and infinite numbers, and `text` and `list` values on both sides of the limits of Requirement 20.3.
13. THE property test suite SHALL check with `proptest` that arbitrary action payloads are routed by Requirement 16.8 or dropped by the 4,096-byte rule, never mis-routed, and that Actions round-trip through Lua tables (Requirement 14.5).
14. THE property test suite SHALL check with `proptest` that `fmt.*` returns the `view_model::format` text for arbitrary valid arguments (Requirements 17.2, 17.3), and that the Worker never starts a Background Request while an Interactive or Control Request is queued (Requirement 23.4). Each property in criteria 11–14 SHALL run at least `proptest`'s default of 256 cases.
15. THE tests SHALL use fixture plugins under `crates/plugin-host/tests/fixtures/`, the in-memory fake provider from `engine-fs-local`'s testing support or a fake Vfs in the test suite, and SHALL sort collections before asserting on them.
16. THE budget tests SHALL assert, with a fake Vfs that delays each call by 100 ms, that an `update` spending 300 ms blocked in Fs_Api calls does not exceed its 50 ms Budget (Requirement 3.4). They SHALL also assert that once a phase call's Fs_Api calls total 2 seconds, the next Fs_Api call returns nil and an Fs_Error with code `Timeout` and the fake Vfs records no further call (Requirement 3.5).
17. THE tests of this requirement SHALL run, and none SHALL be skipped, under `cargo test --workspace` with no extra flags or environment variables on both the Linux and the Windows CI jobs. This includes every test that needs the `test-hooks` feature.
18. THE Data_Withheld tests SHALL assert that, with 100,001 Visible_Entries, the Runtime sends no `Init`, `Render`, `Update` or `Scrape` Request and reports the visible entry count and the 100,000 cap to the Caller. They SHALL also assert that, when the Visible_Entries drop to 100,000, the Runtime resumes with `init` if none has run, then `render` (Requirement 25.4).

### Requirement 27: Quality gates

**User Story:** As a maintainer, I want MOR-21 to count as done only when the workspace gates pass on both platforms, so that nothing is claimed that was not observed.

#### Acceptance Criteria

1. THE change SHALL pass `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` on Linux. Each command SHALL exit with status 0 when run at the commit that is reported as done.
2. THE change SHALL pass `cargo test --workspace` on Windows at the same commit as criterion 1, through exactly one of these routes: cargo run directly when the working environment is the Windows development machine; `node tests/windows/windows-test.mjs test` without `--trash` from a Linux host, after that commit has been pushed to `origin`, where only exit status 0 counts as a pass and the Recycle Bin target shown as `skip` does not count as a failure; or `tests/vm/windows/vm.sh test` only when the `windows` machine is unreachable, where the run passes only if it exits with status 0.
3. THE change SHALL be reported as done only with these details for each gate in criteria 1 and 2: the command run, the platform (Linux or Windows), the route used for Windows (direct cargo, `node tests/windows/windows-test.mjs`, or `tests/vm/windows/vm.sh`), the commit identifier tested, and the observed exit status.
4. IF any gate in criteria 1 or 2 exits with a non-zero status, including `node tests/windows/windows-test.mjs` exit status 1 (failed), 2 (tool error) or 3 (still running), THEN THE change SHALL NOT be reported as done, and the report SHALL name each gate that failed or did not finish, together with its platform.
5. IF a new commit or an uncommitted edit changes the source after a gate in criteria 1 or 2 has passed, THEN THE change SHALL be reported as done only after every gate in criteria 1 and 2 has passed again at the new commit.
6. IF the change modifies `engine-platform-windows/src/trash*.rs`, `recycle_policy.rs`, the Trash path of `engine-fs-local/src/ops/`, or `crates/engine-platform-windows/tests/recycle_bin.rs`, THEN THE change SHALL also pass `node tests/windows/windows-test.mjs test --trash` with exit status 0. The developer SHALL be told before that run starts.

## Out of scope

| Item | Owner |
|---|---|
| Drawing ViewNodes with Iced: templates, primitives, sorting, selection gestures, virtualisation, id-based widget state | MOR-23, MOR-24 |
| Resolving unknown or repeated group ids, the `Other` group, clipping and the scrollable diagnostic of `view.md` §5.1 | MOR-23, MOR-24 |
| The view-failed card, the diagnostics panel, the status bar text for scrape progress and Data_Withheld | MOR-24, MOR-22 frame |
| Opening files, navigating, choosing the system Zone, wiring the Runtime into the app | MOR-25 |
| Shipped plugins `default-explorer`, `notes`, `timeline` (P7–P9) | MOR-26 |
| `image` and `tooltip` primitives, thumbnails | V-019, V-021 (Should) |
| Scraping visible entries first | P-011 (Should) |
| A disk cache for scraped fields; persisting View_Memory | Future, P-007 |
| Scrapers in other languages, running external programs | Out of v1 (D7) |
| Automatic reload on file change | P-015 (Should) |

## Coordination with MOR-23 and MOR-24

MOR-24 is being built in parallel in another worktree, and MOR-23 consumes the
same types. MOR-21 changes no existing `view-model` item (Requirement 2.8).

| # | Need | Proposal | Status |
|---|---|---|---|
| K-1 | An owned type for one scraped value, shared by `plugin-host` (which produces it) and `view-host` templates (which format and sort it by type, `view.md` §6.1) | Add a new `view_model::value` module: `FieldValue` (`Text(String)`, `Number(f64)`, `Bool(bool)`, `Time(i64)`, `List(Vec<String>)`), `FieldType`, and the `FieldSet` alias. Additive only | Confirmed: MOR-24 adds no scraped value type, so `view_model::value` is used |
| K-2 | Two `SessionId` types (`plugin_host::SessionId` and `view_model::action::SessionId`) | `plugin-host` converts at its boundary (Requirement 24.4, 24.6); neither type changes | No `view-model` change |
| K-3 | The canonical JSON form of a ViewNode for golden tests | Lives in `plugin-host` behind `test-hooks` (Requirement 26.6); no `serde` in `view-model` | No `view-model` change |

## Amendments to earlier specs

| Earlier rule | Change | Approval |
|---|---|---|
| plugin-runtime R5.9: queued Requests run in send order | Shutdown first; Interactive and Control ahead of Background; FIFO within a class (Requirement 23.1–23.4, design N1). When `Shutdown` overtakes queued Requests, each of them gets a `Protocol` Response before the `Shutdown` Response, which keeps R5.8 one Response per Request (Requirement 23.5, design N2) | **Approved by the maintainer on 2026-11-27.** Requirement 1.7 is satisfied, so the Requirement 23 tasks may start |
| plugin-data-bridge R6.4 / B-11: the name filter lowercases whole strings and does not trim | Use `view_model::filter::name_matches` (Requirement 24.1, view-frame D27) | Already decided in view-frame D27 and `plugin.md` §7.3 |
| plugin-data-bridge R16.1: `plugin-host` depends on five crates | Adds `view-model` (Requirement 2.1) | Already permitted by `tech.md` and `view.md` §8 |
| plugin-data-bridge R3.2: a View's icon is optional in the View_Registry | The View_Registry always carries an `IconName`; a View_Table without `icon` gets `IconName::Views` (Requirement 24.3, 24.5, Addition C-54) | **Needs the maintainer's confirmation.** The alternative is to keep `Option<IconName>` in the View_Registry and let the shell choose `views` for an absent icon (Open question 5) |

## Open questions

1. **`update` errors and the failure card.** `plugin.md` §10.2 says a raising
   `update` keeps the previous state and logs; `view.md` §5.2 lists "`update`
   raised" as a View failed cause. This spec follows `plugin.md` (Requirements
   7.5, 8.7): a raising `update` does not fail the View_Instance, but an `update`
   over its Budget does (§14). `view.md` §5.2 should be corrected to match.
2. **`scrape.wants` budget values (C-1).** 100,000 instructions and 2 ms per
   entry are a proposal; `plugin.md` §14 has no row. Review against the
   `notes` plugin in MOR-26.
3. **Scrape_Cache size (C-24, C-55).** 50,000 entries and 64 MiB of
   scraped bytes are proposals sized for a few large folders; the per-entry
   cost is not measured yet. The byte cap of C-55 was added after the PR-13
   review, because the entry cap alone can hold tens of GiB.
4. **Fs_Api time and phase clocks (C-2, C-26).** This closes plugin-data-bridge
   open question 2 by excluding blocked Fs_Api time from the phase clock and
   capping it at 2 s per phase call, abandoning a call that is still blocked when
   the cap is reached. Confirm with the maintainer.
5. **Default view icon (Requirement 24.5, C-54).** Requirement 24.5 gives a View
   without `icon` the icon `IconName::Views` in the View_Registry, which amends
   the optional icon of plugin-data-bridge R3.2. The alternative keeps
   `Option<IconName>` in the View_Registry and lets the shell choose `views`.
   Confirm which one the maintainer wants.
6. **What the 5,000 scrape cap counts (Requirement 21.4, C-50).** `plugin.md`
   §14 says "scraped entries per location". Requirement 21.4 counts `run` calls,
   including Scrape_Failures and rescrapes of the same entry, so that repeated
   watch events cannot cause unbounded work. Counting distinct entries instead
   would let one entry be rescraped without limit. Confirm the reading, or
   correct `plugin.md` §14 to say "`run` calls per location".
7. **`FieldValue` is public and unvalidated (K-1).** Every `FieldValue` the
   Runtime produces is validated before construction by Requirement 20.2 and
   20.3, so plugin-produced values meet the documented limits. The enum stays
   open for the Caller (MOR-25) to build test values from; enforcing the
   limits on construction would mean changing existing `view-model` items,
   which Requirement 2.8 forbids for MOR-21. A validating constructor can be
   added to `view-model` later if the shell needs one.

## Traceability

| MOR-21 acceptance criterion | Requirement |
|---|---|
| Every `ui.*` constructor has a conversion test | 9, 11, 26.1 |
| Unknown element type fails the definition and names the element | 10.3, 26.2 |
| Unknown property only warns | 10.4, 10.9, 26.2 |
| Two templates, duplicate id, 5,001 nodes, depth 33, text over 4 KiB rejected with `Protocol` | 12.1, 13.1–13.4, 26.3 |
| Raising `render` and `render` over 50 ms leave the host alive and the instance failed | 3.1, 3.7, 6.11, 8, 26.4 |
| `host.open` and `host.select` reach the host; a custom action reaches `update` with current `data` | 7, 16.4, 16.5, 16.7, 26.5 |
| A stale action is dropped | 16.2, 26.5 |
| First render before any scrape batch completes | 19.1, 26.8 |
| With a slow scraper, an `update` is served within one batch | 23.3, 26.8 |
| Undeclared field, wrong type, oversize value dropped with a diagnostic | 20.2, 20.3, 26.8 |
| Changing a file's `modified` time rescrapes that entry only | 22.3, 26.8 |
| Navigating away cancels the remaining batches | 19.6, 26.8 |
| After 20 consecutive failures scraping stops; status in `data.scrape` | 21.3, 21.5, 26.8 |
| Property: arbitrary Lua values never panic the converter | 10.10, 26.11 |
| Property: arbitrary scraper results never panic field validation | 20.7, 26.12 |
| Property: arbitrary action payloads routed correctly or dropped by 4 KiB | 14.3, 16.3, 16.8, 26.13 |
| Golden `ViewNode` JSON test for a fixture plugin | 26.6, 26.7 |
| Renders coalesced to at most 10 per second | 6.5, 6.6, 6.10 |
| `init` receives the `ctx` MOR-20 builds | 5.2 |
| `fmt.*` uses `view-model` formatting | 17, 26.14 |
| Phase budgets enforced; time blocked in `fs.*` excluded | 3, 26.16 |
| Data withheld above 100,000 visible entries and resumed when restored | 25.4, 25.7, 25.8, 26.18 |
| fmt, clippy, test on Linux and Windows | 27.1, 27.2, 27.3 |
| Windows VM: tests pass on Windows through the dev machine or, when it is unreachable, the VM | 27.2 |

| `plugin.md` §18 ID | Requirements |
|---|---|
| P-008 Convert and validate definitions with the §14 budgets | 9–15 |
| P-009 Route host actions to the host, others to `update` | 7, 16 |
| P-010 Scrapers: progressive, batched, validated, cached, cancellable | 18–23 |
| P-012 Enforce every §14 budget as a recoverable diagnostic | 3, 8, 13, 14.3, 21 |

## Additions to plugin.md

| # | Addition | Why |
|---|---|---|
| C-1 | `scrape.wants` runs under 100,000 instructions and 2 ms per entry | §14 has no row for `wants`, and the phase cannot be enabled without one |
| C-2 | Time blocked in `fs.*` does not count against a phase's wall clock; one phase call may spend at most 2 s in `fs.*` in total | A 2 s `fs.read` would otherwise break every 20 ms or 50 ms budget on a slow disk; the cap keeps a loop of fast `fs.*` calls bounded |
| C-3 | `fmt.*` returns `NotAvailable` during `Load` | Matches `plugin-boundary.md`; `fmt.date` depends on host configuration that the entry script should not capture |
| C-4 | `init` may return any value, nil included, as the view state | §6 does not say what a nil state means |
| C-5 | A plugin action for a view without `update` keeps the state and logs once per view instance | `update` is optional (§6), but its absence is not described |
| C-6 | A hand-built element table equals the one a `ui.*` constructor returns | Constructors return plain tables (§11), so the converter cannot tell them apart and should not try |
| C-7 | A known property with a wrong type or a non-token value rejects the definition | §10.1 covers unknown types and properties only; rejecting makes "tokens only" enforceable and visible |
| C-8 | An integral float is accepted where an integer is expected | Lua 5.4 arithmetic produces floats such as `3.0` |
| C-9 | Invalid UTF-8 in a string property is replaced with U+FFFD and warns | Plugins truncate names with `string.sub`, which can split a character; failing the view for that is out of proportion |
| C-10 | Conversion and field-validation warnings are deduplicated per view instance | A render can run 10 times a second and would flush the 200-entry diagnostic ring |
| C-11 | Element property defaults (Table 11.1), and a `select` value that matches no option is cleared with a warning | `view.md` §7 lists properties without defaults |
| C-12 | Column width 1–65,535 with defaults 3 for `name` and 1 otherwise; `size` aligns to the end; `name` is moved or inserted first with a warning | `view.md` §6.2 says `name` is always first but not what happens otherwise |
| C-13 | Only elements count toward the 5,000-node budget | §14 says "nodes" without defining them |
| C-14 | Action tables allow string and integer keys, finite numbers, and nesting to depth 8 | §10.2 lists value types but not keys, non-finite numbers, or cycles |
| C-15 | Action size: string bytes, 8 per number, 1 per boolean, summed over keys and values | §14 says 4 KiB without a measure; view-frame assigns the measure to MOR-21 |
| C-16 | `fmt.date` uses a Caller-supplied time zone, UTC by default | `view-model` needs a zone, and reading the OS zone belongs to the shell (view-frame D8) |
| C-17 | Scraper `version` is a non-negative integer, and `fields` declares at least one field | §9.1 gives an example but no rule |
| C-18 | An invalid `scrape` table skips the view, as other view-table errors do | Consistent with plugin-data-bridge B-7 handling |
| C-19 | Scrape order: `data.entries` order, then expanded folders' children in expansion order | §9.2 says "listing order", which is undefined for children |
| C-20 | A failing or non-boolean `wants` means "not wanted" with a warning | §9.2 says nothing about `wants` failing |
| C-21 | Scraped `text` and `list` items must be valid UTF-8; each list item is at most 1 KiB | §9.1 limits `text` but not list items, and Field_Values cross to Rust as strings |
| C-22 | `data.scrape.stopped` is `"failures"` or `"limit"` when scraping stopped | §9.2 says the status bar shows it, but `data.scrape` has no field for it |
| C-23 | The scrape cache keys on the engine `EntryId`, not the session id | Session ids are never reused, so a session-id key could never hit after navigating back |
| C-24 | The scrape cache holds at most 50,000 entries, least recently used evicted | §9.2 rule 5 sets no bound on an in-memory cache |
| C-25 | A view `icon` that is not a known icon name falls back to `views` with a warning | The frame's view switcher takes an `IconName` (view-frame follow-up) |
| C-26 | An `fs.*` call still blocked when the phase call's `fs.*` time reaches 2 s in total is abandoned at that moment with `Timeout` (Requirement 3.8) | §14 limits each `fs.*` call to 2 s (plugin-data-bridge R10.10) but sets no total, so a call that starts just under the 2 s total could otherwise add up to 2 s more |
| C-27 | A `ui.*`, `action.*` or `fmt.*` call in a phase that does not allow it returns `NotAvailable` without checking its arguments (Requirements 4.7, 9.7) | §11 does not say whether the phase check or the argument type check runs first |
| C-28 | Choosing the view that is already active keeps the current view instance and its state; Retry goes through reload (Requirement 5.8) | §8.5 does not say whether re-choosing the active view restarts it |
| C-29 | A worker answers an `init`, `render` or `update` for an ended view instance as cancelled without running Lua (Requirement 6.8) | §10.1 only says late results are discarded; it does not say whether Lua runs for an ended instance, whose view state Requirement 5.4 has already released |
| C-30 | A plugin action delivered while data is withheld is dropped with reason Data_Withheld and no diagnostic, and the view state is unchanged; host actions are still handled (Requirements 7.8, 25.9) | §7.3 withholds `data` but does not say what happens to an action delivered during that time |
| C-31 | In-place changes that `update` made to its state before raising are kept (Requirement 7.9) | §10.2 says an error "keeps the previous state" but not whether in-place changes are undone, and undoing them would mean copying the whole state before every `update` |
| C-32 | A failure reason is one line of at most 256 bytes of valid UTF-8, with no native path or file contents, naming the cause (Requirement 8.6) | §15 and `view.md` §5.2 require a one-line reason but give it no length limit or content rule |
| C-33 | The 4,096-byte string limit is measured on the bytes before U+FFFD replacement (Requirements 10.8, 13.3) | §14 says "4 KiB per text" but not whether length is measured before or after invalid-UTF-8 replacement, and replacement can grow a string |
| C-34 | A definition with several faults reports only the first met in pre-order: root first; for each element its `type`, then its properties in Table 11.1 order, then its children in sequence order (Requirements 10.12, 13.7) | Neither §10.1 nor §14 says which fault is reported when several apply, so two testers could expect different errors |
| C-35 | Element_Path syntax: one segment per element joined by `:`, each the element's type (`?` when missing or not a string), followed by `/` and the 1-based position of the next element (Requirement 10.13) | The only description is one example, which does not cover the index base or invalid types |
| C-36 | An empty-string button `label` meets the label-or-icon rule (Requirement 11.6) | Neither `plugin.md` nor `view.md` says whether an empty label counts |
| C-37 | Invalid UTF-8 in an action table's keys or string values rejects the definition, with no U+FFFD replacement (Requirement 14.6) | Replacing invalid bytes could merge two distinct keys and give `update` values that differ from what the plugin attached |
| C-38 | `action.select` requires keys exactly 1 to n with string values and raises otherwise (Requirement 15.4) | §10.2 and §11 do not define a valid `ids` sequence, so gaps, extra keys and non-string members are left open |
| C-39 | Deliver-action checks run in a fixed order: unknown or ended instance, failed instance, Render_Id mismatch, size limit, then `Action::route` (Requirement 16.9) | §10.2 does not say which outcome wins when one delivery meets several drop conditions |
| C-40 | Accepted plugin actions keep delivery order, are neither coalesced nor superseded, and are checked against the Render_Id only at delivery (Requirement 16.10) | §10.2 drops superseded actions but does not say whether queued `update` calls keep their order or are re-checked |
| C-41 | `fmt.*` neither coerces numeric strings nor accepts missing arguments (Requirement 17.6) | §11 does not say whether Lua string-to-number coercion or a missing argument applies to `fmt.*` |
| C-42 | `fmt.count` replaces invalid UTF-8 in `noun` with U+FFFD instead of raising (Requirement 17.7) | C-9 covers string properties of a definition only, and `view_model::format::count` takes a `&str` |
| C-43 | A scraper `version` must be a Lua integer; an integral float such as `1.0` is rejected (Requirement 18.2) | §9.1 does not say. This differs from C-8 on purpose: `version` is a load-time declaration checked once, not a value produced by arithmetic on every render |
| C-44 | An invalid `scrape` table gives exactly one error diagnostic per view, naming the first failing key in the order `version`, `fields`, `wants`, `run` (Requirement 18.3) | A fixed check order and a single diagnostic per view give one deterministic expected diagnostic |
| C-45 | Results of a cancelled scrape job are not applied to data, reported, or stored in the scrape cache (Requirement 19.6) | §9.2 rule 7 does not say whether cancelled work fills the scrape cache |
| C-46 | `run` results are read with raw table access (Requirement 20.2) | Matches the raw access used for declarations (Requirement 18.1), so that a metamethod cannot run plugin code outside the `scrape.run` budget |
| C-47 | A `time` field also accepts a Lua float with an integral value (Requirement 20.3) | Consistent with C-8, because Lua 5.4 `/` always yields a float |
| C-48 | Fields settled for an entry that left data while its batch ran are cached but neither applied nor reported (Requirement 20.9) | §9.2 does not say what happens to results for entries that left data while their batch was running |
| C-49 | Once one `run` call's `fs.read` total would cross 4 MiB, that read and every later read in the call fail with `TooLarge`, and the call counts as a scrape failure (Requirement 21.1) | The result then does not depend on the size of later reads |
| C-50 | The 5,000 scrape cap counts `run` calls per location session, including failures and repeat calls for the same entry, and excludes cache hits (Requirement 21.4) | Reinterprets §14 "scraped entries per location", so that repeated rescrapes after watch events cannot do unbounded work (Open question 6) |
| C-51 | When one `run` call meets both the failure stop and the limit stop, `data.scrape.stopped` is `"failures"` (Requirement 21.5) | `"failures"` points the plugin author to a fault |
| C-52 | A scrape failure stores nothing in the scrape cache (Requirement 22.6) | §9.2 rule 5 does not say whether failed results are cached |
| C-53 | An entry's previous fields stay in data while its rescrape is queued or running (Requirement 22.7) | §9.2 rule 5 does not say whether stale fields stay visible during a rescrape |
| C-54 | A view without `icon` is registered with the icon `views`, with no diagnostic (Requirement 24.5) | The View_Registry needs a value for an absent `icon`, because `ViewChoice.icon` in `view-host` is a non-optional `IconName`; this amends the optional icon of plugin-data-bridge R3.2 (Open question 5) |
| C-55 | The scrape cache is also bounded by 64 MiB of scraped bytes, evicting least recently used, never the entry just stored (Requirement 22.4) | C-24 bounds the cache by entries only; 16 fields of 1 KiB text each can hold tens of GiB across 50,000 entries, which is an unbounded host memory cost a plugin can cause |
