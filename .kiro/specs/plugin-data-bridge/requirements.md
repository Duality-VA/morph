# Requirements Document

Feature: plugin-data-bridge — Plugin data bridge and view selection (MOR-20)

## Introduction

Morph shows every folder through a view, and every view is a plugin. A plugin
does not know which folders it serves and never sees a path. The host opens a
folder, hands each plugin a description of it, and each view scores how well it
fits. The host shows the best-fitting view and gives that view's plugin the
folder's entries to present.

This spec covers that hand-off in the `plugin-host` crate, tracked as Jira MOR-20
and as slices P3 and P4 of `docs/specs/plugin.md` §20:

- P3, the data bridge: session ids, entry tables, `ctx` and `data`, `fs.list`,
  `fs.stat`, `fs.read`, and incremental updates of the entry tables.
- P4, view selection: the plugin module contract, the view registry, `matches`
  scoring, the view-choice policy, and per-folder memory for the session.

It builds on the plugin runtime of MOR-19 (`.kiro/specs/plugin-runtime/`): the
manifest, discovery, one Worker thread per plugin, the request protocol, the
Sandbox, Budgets, and Diagnostics. Terms defined there are reused unchanged.

`docs/specs/plugin.md` (Draft v0.1) is the source of truth. Where this document
and `plugin.md` disagree, `plugin.md` wins. Its decisions D1–D12 (§21) are
settled. Acceptance criteria that decide something `plugin.md` leaves open are
marked **(Addition B-n)** and listed in "Additions to plugin.md" at the end.
The `B` series continues the MOR-19 `A` series without reusing its numbers.

**Change from the MOR-20 story text.** Calling `init` moves to MOR-21, together
with `render` and `update`, because a view's state is only used by rendering.
MOR-20 builds the `ctx` that `init` will receive.

## Glossary

Terms reused from `.kiro/specs/plugin-runtime/requirements.md`: Host, Plugin,
View, Location, Runtime, Caller, Plugin_Id, Plugin_Table, Worker, Request,
Response, Sequence_Number, Sandbox, Phase, Budget, Budget_Monitor, Diagnostic,
Diagnostic_Buffer, RuntimeError.

Terms specific to this spec:

- **Vfs**: the engine's filesystem trait (`engine_core::Vfs`), supplied to the Runtime by the Caller. Every `fs.*` call is served through it.
- **View_Table**: one element of the `views` array in the Plugin_Table, describing one View (`plugin.md` §6).
- **View_Id**: the `id` field of a View_Table.
- **View_Address**: `<plugin-id>.<view-id>`, the Runtime-wide name of a View.
- **View_Registry**: the Runtime's list of valid Views of loaded Plugins, with their titles and icons.
- **Location_Session**: the period from the Caller opening a Location until the Caller opens another one or closes it. At most one is open at a time.
- **Session_Id**: an opaque string the Runtime issues to name the Location, an entry, or an expanded folder inside one Location_Session (`plugin.md` §7.1, D6).
- **Id_Table**: the Runtime-held map from Session_Id to the engine `VfsPath` and `Entry` it names.
- **Entry_Model**: the Runtime-held, ordered collection of every engine `Entry` of the Location, hidden entries included, built from pages and watch events.
- **Visible_Entries**: the Entry_Model with the hidden rule and the name filter applied (Requirement 6).
- **Entry_Table**: the Lua table that describes one entry to plugin code (`plugin.md` §7.1).
- **Projection**: the function that turns an engine `Entry` and its Session_Id into an Entry_Table.
- **Ctx**: the `ctx` table passed to `matches` and, in MOR-21, to `init` (`plugin.md` §7.2).
- **Data**: the `data` table passed to `render` and `update` in MOR-21 (`plugin.md` §7.3).
- **Sample_Ready**: the moment the Location_Session has 200 Visible_Entries or the listing is complete, whichever comes first.
- **Score**: the normalised result of one View's `matches(ctx)` for one Location_Session, a number from 0 to 100.
- **Offered_Views**: the Views whose Score is above 0 for the current Location_Session.
- **View_Memory**: the Runtime-held map from a Location's `VfsPath` to the View_Address the user chose for it.
- **Active_View**: the View the Runtime chose, or the Caller set, for the current Location_Session.
- **Fs_Api**: the Lua functions `fs.list`, `fs.stat`, and `fs.read` (`plugin.md` §11).
- **Fs_Error**: the Lua table `{ code = "...", message = "..." }` returned as the second value of a failed Fs_Api call.

## Requirements

### Requirement 1: Spec documents stay consistent

**User Story:** As a contributor, I want the MOR-20 documents to agree with each other and with `plugin.md`, so that nobody builds against a stale description.

#### Acceptance Criteria

1. THE `.kiro/specs/plugin-data-bridge/` documents SHALL treat `plugin.md` decisions D1–D12 as settled and SHALL mark every decision that `plugin.md` leaves open as an Addition.
2. THE Jira issue `MOR-20` SHALL reference this spec and SHALL record that calling `init` belongs to MOR-21.
3. THE `.kiro/specs/plugin-runtime/design.md` slice map SHALL reference this spec as the owner of P3 and P4.
4. THE `.kiro/` directory and every file under it SHALL remain tracked in git.

### Requirement 2: Plugin module contract (P-004, §6)

**User Story:** As a plugin author, I want the host to check my plugin table against one written contract and tell me exactly what is wrong, so that a typo costs me one view and a clear message instead of a silent failure.

#### Acceptance Criteria

1. WHEN a Plugin loads or reloads successfully THEN THE Runtime SHALL read the `views` field of the Plugin_Table and validate each element as a View_Table.
2. IF `views` is missing, is not a table, is not a sequence with keys 1 to n, or is empty THEN THE Runtime SHALL fail the Load with `RuntimeError::Load` whose message names the problem, and mark the Plugin failed. **(Addition B-1)**
3. THE Runtime SHALL require each View_Table to have `id`, `title`, `matches`, `init`, and `render`, and SHALL accept `icon`, `update`, and `scrape` as optional keys.
4. THE Runtime SHALL require `id` to be a string of 1 to 64 characters from lowercase ASCII letters, ASCII digits, and `-`, so that a View_Address has exactly one `.`. **(Addition B-2)**
5. THE Runtime SHALL require `title` to be a non-empty string of at most 128 characters and `icon`, when present, to be a non-empty string of at most 64 characters. **(Addition B-3)**
6. THE Runtime SHALL require `matches`, `init`, and `render` to be functions, `update`, when present, to be a function, and `scrape`, when present, to be a table whose contents MOR-21 validates.
7. IF a View_Table is not a table, lacks a required key, or has a key of the wrong type or value THEN THE Runtime SHALL skip that View, keep the Plugin's other Views, and record an error Diagnostic naming the Plugin_Id, the View's position in `views`, the View_Id when it is a valid string, the key, and the expected type or rule.
8. WHEN a View_Table contains a key that is not defined in criterion 3 THEN THE Runtime SHALL register the View and record one warning Diagnostic per unknown key, naming the key.
9. IF two View_Tables in one Plugin have the same `id` THEN THE Runtime SHALL keep the one that comes first in `views`, skip the later one, and record an error Diagnostic naming the id and both positions. **(Addition B-4)**
10. THE Runtime SHALL read the Plugin_Table and every View_Table without invoking Lua metamethods, so that validation runs no plugin code. **(Addition B-5)**
11. THE Runtime SHALL keep each View's functions as Lua registry references inside the Worker and SHALL serialise no part of them.

### Requirement 3: View registry (P-004)

**User Story:** As the app shell author, I want one list of every available view with its title and icon, so that the view switcher can show them without touching Lua.

#### Acceptance Criteria

1. THE Runtime SHALL address each registered View by its View_Address.
2. THE Runtime SHALL expose the View_Registry to the Caller as owned values carrying the View_Address, Plugin_Id, View_Id, title, and optional icon of each View, sorted by View_Address in ascending byte order.
3. WHEN a Plugin reloads successfully THEN THE Runtime SHALL replace that Plugin's entries in the View_Registry with the Views of the new Plugin_Table.
4. WHEN a Plugin becomes failed or stopped THEN THE Runtime SHALL remove that Plugin's Views from the View_Registry.
5. THE View_Registry SHALL contain no Lua type and no Lua registry reference.

### Requirement 4: Location sessions and session ids (P-004, §7.1, D6)

**User Story:** As a user, I want a plugin to reach only the folder I opened and what I expanded inside it, so that a third-party view cannot read anything else on my disk.

#### Acceptance Criteria

1. WHEN the Caller opens a Location THEN THE Runtime SHALL end the current Location_Session, if any, and start a new one for that Location. **(Addition B-6)**
2. THE Runtime SHALL issue a Session_Id for the Location itself, for each entry in a page or child page the Caller adds, and for each entry an Fs_Api call returns.
3. WHILE a Location_Session is open, THE Runtime SHALL map the same engine `EntryId` to the same Session_Id.
4. THE Runtime SHALL never issue the same Session_Id twice during its lifetime, so that an id from an ended Location_Session cannot name an entry of a later one. **(Addition B-7)**
5. THE Runtime SHALL form each Session_Id from ASCII letters and digits only, at most 24 bytes long, and SHALL derive no part of it from a path or name. **(Addition B-7)**
6. WHEN a Location_Session ends THEN THE Runtime SHALL drop its Id_Table, and every later use of its Session_Ids SHALL be treated as an id the Runtime did not issue.
7. THE Runtime SHALL keep the Id_Table on the Rust side, and no Lua value SHALL contain a `VfsPath`, an engine `EntryId`, or a native path. The lossy `display_path` text of Requirement 7 is the only path-derived text in Lua.

### Requirement 5: Entry tables (P-004, §7.1)

**User Story:** As a plugin author, I want every entry described by the same plain table, so that I can filter and group entries with ordinary Lua.

#### Acceptance Criteria

1. THE Projection SHALL produce a Lua table with the fields `id`, `name`, `kind`, `ext`, `size`, `modified`, `created`, `hidden`, `readonly`, `link_target`, and `fields`, holding only strings, integers, booleans, nil, and tables of those, with no userdata, functions, or metatables.
2. THE Projection SHALL set `id` to the entry's Session_Id and `name` to the engine `Entry.display_name`.
3. THE Projection SHALL set `kind` to `"file"` for `EntryKind::File`, `"dir"` for `EntryKind::Directory`, `"link"` for `EntryKind::Symlink`, and `"other"` for `EntryKind::Other` and for any kind the engine adds later.
4. WHERE `kind` is `"file"` or `"link"`, THE Projection SHALL set `ext` to the text after the last `.` of `name`, converted with Unicode lowercase mapping, when that `.` is not the first character of `name`; otherwise, and for every other kind, `ext` SHALL be `""`. For example, `Report.TAR.GZ` gives `"gz"`, `.bashrc` gives `""`, `.config.json` gives `"json"`, and `notes.` gives `""`. **(Addition B-8)**
5. THE Projection SHALL set `size` to the engine size in bytes when `kind` is `"file"` and the engine reports a size, and to nil otherwise.
6. THE Projection SHALL set `modified` and `created` to the engine timestamps as integer Unix epoch milliseconds, and to nil when the engine reports none.
7. THE Projection SHALL set `hidden` and `readonly` to the engine's booleans, `link_target` to the engine's symlink target display hint or nil, and `fields` to an empty table.
8. THE Projection SHALL not expose the engine's access time.

### Requirement 6: Entry model and filters (P-004, `view.md` §4.2)

**User Story:** As a user, I want the show-hidden toggle and the name filter to behave the same in every view, so that switching views never shows me files I chose to hide.

#### Acceptance Criteria

1. THE Runtime SHALL keep one Entry_Model per Location_Session that holds every entry the Caller supplied, hidden entries included, and SHALL document that the Caller lists the Location with `include_hidden = true`. **(Addition B-9)**
2. THE Runtime SHALL order the Entry_Model as follows: entries of each new page are appended in page order; an entry whose `EntryId` is already present replaces it in place; removing an entry deletes it and keeps the order of the rest. **(Addition B-10)**
3. THE Runtime SHALL compute Visible_Entries as the Entry_Model in its order, without entries whose `hidden` is true unless show-hidden is on, and without entries whose name does not contain the name-filter text.
4. THE Runtime SHALL match the name filter as a substring of the entry's display name after applying Unicode lowercase mapping to both, and SHALL treat an empty filter as matching every entry. **(Addition B-11)**
5. WHEN the Caller opens a new Location THEN THE Runtime SHALL clear the name filter and keep the show-hidden setting.
6. WHEN the Caller changes show-hidden or the name filter THEN THE Runtime SHALL recompute Visible_Entries from the Entry_Model without the Caller listing the Location again.
7. THE Runtime SHALL apply the hidden rule and the name filter to child entries of expanded folders in the same way as to entries of the Location.

### Requirement 7: The ctx table (P-004, §7.2)

**User Story:** As a plugin author, I want a quick, consistent look at the folder when my view is asked whether it fits, so that `matches` can decide fast.

#### Acceptance Criteria

1. THE Runtime SHALL build Ctx with `location`, `sample`, and `platform`.
2. THE Runtime SHALL set `ctx.location` to `{ id, name, display_path }`, where `id` is the Location's Session_Id, `name` is the Location's display name or, for a root without one, its `display_path`, and `display_path` is the lossy display text of the Location's `VfsPath`.
3. THE Runtime SHALL set `ctx.sample` to Entry_Tables for the first 200 Visible_Entries at Sample_Ready, in Entry_Model order, each with an empty `fields` table.
4. THE Runtime SHALL set `ctx.platform` to the same value as `host.platform`.
5. THE Runtime SHALL build Ctx at Sample_Ready and not before. **(Addition B-12)**
6. THE Runtime SHALL build a separate Ctx in each Plugin's Lua state, so that changes one Plugin makes to its Ctx cannot reach another Plugin.

### Requirement 8: The data table (P-004, §7.3)

**User Story:** As a plugin author, I want the active folder's full contents available as a Lua table that stays current, so that rendering in MOR-21 needs no extra calls.

#### Acceptance Criteria

1. THE Runtime SHALL keep Data only in the Lua state of the Plugin that owns the Active_View, and SHALL release it from that state when the Active_View changes to another Plugin or the Location_Session ends. **(Addition B-13)**
2. THE Runtime SHALL set `data.entries` to an array of Entry_Tables for the Visible_Entries, in Entry_Model order.
3. THE Runtime SHALL set `data.children` to a table mapping each expanded folder's Session_Id to an array of Entry_Tables for its visible child entries, in page order.
4. THE Runtime SHALL set `data.selection` to a table mapping each selected Session_Id to `true`.
5. THE Runtime SHALL set `data.location` to the same value as `ctx.location`.
6. THE Runtime SHALL set `data.loading` to `true` from the start of the Location_Session, and again from a rescan, until the Caller adds the last page.
7. THE Runtime SHALL set `data.scrape` to `{ done = 0, total = 0 }`; MOR-21 fills it.
8. THE Runtime SHALL set `data.now` to the current time in integer Unix epoch milliseconds each time it updates Data; MOR-21 refreshes it before each call that receives Data.
9. THE Runtime SHALL document that Data is read-only for plugin code and that a change a plugin makes to it may be overwritten by the next update. **(Addition B-14)**

### Requirement 9: Incremental updates (P-004, §7.3, `engine.md` §4.6)

**User Story:** As a user, I want a 10,000-entry folder to stay responsive as files change, so that the host patches what changed instead of copying the folder into Lua again.

#### Acceptance Criteria

1. WHEN the Caller adds a page for the Location THEN THE Runtime SHALL add its entries to the Entry_Model and add the visible ones to `data.entries` and, before Sample_Ready, to the pending sample.
2. IF the Caller adds a page whose directory is not the Location of the open Location_Session THEN THE Runtime SHALL reject the page with `RuntimeError::Protocol` and leave the Entry_Model unchanged.
3. WHEN the Caller applies `Created { entry }` or `Modified { entry }` THEN THE Runtime SHALL upsert `entry` by `entry.id` as in Requirement 6.2.
4. WHEN the Caller applies `Removed { id, .. }` THEN THE Runtime SHALL delete `id` from the Entry_Model and from the selection, with no effect when it is absent.
5. WHEN the Caller applies `Renamed { old_id, new_entry, .. }` THEN THE Runtime SHALL delete `old_id`, then upsert `new_entry`, in that order.
6. WHEN the Caller applies `RescanRequired` for the Location THEN THE Runtime SHALL clear the Entry_Model and `data.entries`, set `data.loading` to `true`, keep the Location_Session and its Id_Table, and rebuild from the pages the Caller adds next.
7. WHEN an update changes the Entry_Model or the filters THEN THE Runtime SHALL change in Lua only the Entry_Tables of entries that were added, removed, or changed, and SHALL keep the same Lua table for each entry that is unchanged and still visible.
8. FOR ALL Entry_Models built from a listing followed by any sequence of watch events and filter changes, THE Data after incremental updates SHALL equal the Data built from scratch by projecting the final Entry_Model with the final filters (equivalence property).
9. WHEN the Caller adds a child page for the Session_Id of a folder in the Location_Session THEN THE Runtime SHALL add its entries to that folder's children, issuing Session_Ids for them.
10. IF the Caller adds a child page for a Session_Id that is not a folder of the open Location_Session, or more than 16 levels below the Location, THEN THE Runtime SHALL reject it with `RuntimeError::Protocol`.
11. WHEN the Caller collapses an expanded folder THEN THE Runtime SHALL remove that folder and every folder expanded under it from `data.children`.
12. WHEN the Caller sets the selection THEN THE Runtime SHALL keep only the Session_Ids that name entries in the Entry_Model or in expanded children, and drop the rest.
13. WHEN an id dies — a `Removed` entry, or the old id of a `Renamed` one — THEN THE Runtime SHALL drop everything filed under it from `data.children`, together with its expanded marker, so no stale id stays reachable. (A renamed expanded folder stays expanded by re-listing it from its new path — owned by MOR-25, which requires on-demand listing.)

### Requirement 10: Fs_Api rules common to all calls (P-004, §11, §14)

**User Story:** As a plugin author, I want file reads that fail with a code I can handle, so that a missing file or a slow disk does not crash my view.

#### Acceptance Criteria

1. THE Sandbox SHALL provide a global `fs` table with `list`, `stat`, and `read`, locked as the `log` and `host` tables are, so that calling a missing `fs` function raises a catchable Lua error naming it.
2. WHEN an Fs_Api call fails THEN THE Fs_Api SHALL return nil and an Fs_Error, and SHALL not raise.
3. THE Fs_Api SHALL set an Fs_Error's `code` to the `EngineError` variant name for engine failures, or to `OutOfScope`, `TooLarge`, `Timeout`, or `NotAvailable`.
4. THE Fs_Api SHALL set an Fs_Error's `message` to text naming the function and the Session_Id, and SHALL include no native path or `VfsPath`. **(Addition B-15)**
5. WHILE the current Phase is not `update` or `scrape.run`, THE Fs_Api SHALL return nil and an Fs_Error with code `NotAvailable` without contacting the Vfs. This includes `Load`, `matches`, `init`, `render`, and `scrape.wants`.
6. IF an Fs_Api call receives a Session_Id that the open Location_Session did not issue THEN THE Fs_Api SHALL return an Fs_Error with code `OutOfScope`.
7. IF `fs.list` or `fs.read` receives the Session_Id of an entry whose `kind` is `"link"` THEN THE Fs_Api SHALL return an Fs_Error with code `OutOfScope`, because the link's target may lie outside the Location. **(Addition B-16)**
8. IF an Fs_Api argument has the wrong Lua type or an option is outside its allowed range THEN THE Fs_Api SHALL raise a catchable Lua error naming the function and the argument. **(Addition B-17)**
9. THE Fs_Api SHALL serve each call through the Caller-supplied Vfs on the Caller-supplied async runtime, blocking only the calling Worker thread.
10. IF an Fs_Api call has not completed after 2 seconds THEN THE Fs_Api SHALL abandon it, return an Fs_Error with code `Timeout`, record a warning Diagnostic, and leave the Worker able to process later calls and Requests.
11. THE Fs_Api SHALL add no entry it returns to the Entry_Model or to Data.

### Requirement 11: fs.list (P-004, §11)

**User Story:** As a plugin author, I want to page through a folder's contents by id, so that I can look inside subfolders without ever handling a path.

#### Acceptance Criteria

1. WHEN plugin code calls `fs.list(dir_id, opts)` THEN THE Fs_Api SHALL list the folder named by `dir_id` and return a table `{ entries = array of Entry_Tables, cursor = string or nil }`.
2. THE Fs_Api SHALL accept `opts.limit` as an integer from 1 to 1,000, default to 500 when it is absent, and accept `opts` itself as absent. **(Addition B-18)**
3. THE Fs_Api SHALL return as `cursor` an opaque token that the Runtime issued for that `dir_id` and Location_Session, and nil when the listing is exhausted.
4. IF `opts.cursor` is not a token the Runtime issued for the same `dir_id` in the open Location_Session THEN THE Fs_Api SHALL return an Fs_Error with code `OutOfScope`. **(Addition B-19)**
5. THE Fs_Api SHALL apply the hidden rule of Requirement 6.3 to the returned entries, and SHALL not apply the name filter.
6. IF `dir_id` names an entry whose `kind` is not `"dir"` and is not the Location THEN THE Fs_Api SHALL return an Fs_Error with code `NotDirectory`.
7. WHILE the listed folder does not change, paging `fs.list` from no cursor until the returned cursor is nil SHALL return every visible entry of the folder exactly once.

### Requirement 12: fs.stat and fs.read (P-004, §11, §14)

**User Story:** As a plugin author, I want to read a bounded slice of a file's bytes by id, so that a scraper can parse a header without loading a whole file.

#### Acceptance Criteria

1. WHEN plugin code calls `fs.stat(id)` THEN THE Fs_Api SHALL return a fresh Entry_Table for the entry, with an empty `fields` table.
2. WHEN plugin code calls `fs.read(id, opts)` THEN THE Fs_Api SHALL return the bytes read as a Lua string and, as a second value, `true` when the read reached the end of the file and `false` otherwise. **(Addition B-20)**
3. THE Fs_Api SHALL accept `opts.offset` as a non-negative integer defaulting to 0 and `opts.max_bytes` as a positive integer defaulting to 1 MiB, and accept `opts` itself as absent.
4. IF `opts.max_bytes` is greater than 1 MiB THEN THE Fs_Api SHALL return an Fs_Error with code `TooLarge` without contacting the Vfs.
5. IF `fs.read` names a folder THEN THE Fs_Api SHALL return the Fs_Error the Vfs reports, with code `IsDirectory`.
6. THE Fs_Api SHALL never return more than `opts.max_bytes` bytes from one `fs.read` call.

### Requirement 13: matches scoring (P-005, §8, §14)

**User Story:** As a plugin author, I want my view to claim the folders it fits by returning a score, so that it takes over those folders without any configuration.

#### Acceptance Criteria

1. WHEN a Location_Session reaches Sample_Ready THEN THE Runtime SHALL call `matches(ctx)` once for every View in the View_Registry, on that View's Worker.
2. WHEN a Plugin reloads while a Location_Session is open THEN THE Runtime SHALL call `matches(ctx)` again for that Plugin's Views and replace their Scores.
3. THE Runtime SHALL run each `matches` call under the `matches` Budget of `plugin.md` §14: 1,000,000 instructions and 10 ms wall clock.
4. THE Runtime SHALL turn a returned `true` into Score 1, `false` into 0, and a number into that number limited to the range 0 to 100. **(Addition B-21)**
5. IF `matches` returns a number outside 0 to 100 THEN THE Runtime SHALL record a warning Diagnostic naming the View_Address and the value. **(Addition B-21)**
6. IF `matches` returns NaN or a value that is neither a boolean nor a number THEN THE Runtime SHALL set the Score to 0 and record an error Diagnostic naming the View_Address and the returned type. **(Addition B-21)**
7. IF `matches` raises an error or exceeds its Budget THEN THE Runtime SHALL set the Score to 0, record an error Diagnostic with the View_Address and the Lua traceback where one exists, and keep the Plugin loaded.
8. THE Runtime SHALL return Scores to the Caller as owned values tagged with the Location_Session they belong to.

### Requirement 14: View choice and session memory (P-005, P-006, §8)

**User Story:** As a user, I want a folder to open in the view that fits it best, or the one I picked for it last time, so that switching folders feels like the explorer knows my content.

#### Acceptance Criteria

1. WHEN every View in the View_Registry has a Score for the open Location_Session THEN THE Runtime SHALL choose the Active_View and report it to the Caller.
2. THE Runtime SHALL list the Offered_Views ordered by Score, highest first, and by View_Address in ascending byte order for equal Scores.
3. THE Runtime SHALL choose as Active_View, in this order: the View_Memory entry for the Location when that View is in the View_Registry and has a Score above 0; otherwise the first Offered_View; otherwise no View, reported as "no views available".
4. THE Runtime SHALL make the same choice for the same Scores and View_Memory, whatever order Plugins were discovered, loaded, or answered in.
5. WHEN the Caller chooses a View for the open Location_Session THEN THE Runtime SHALL make it the Active_View and record it in View_Memory for the Location.
6. IF the Caller chooses a View_Address that is not an Offered_View of the open Location_Session THEN THE Runtime SHALL return `RuntimeError::Protocol` and keep the Active_View.
7. IF View_Memory names a View for the Location that the Runtime does not use THEN THE Runtime SHALL report the lost View_Address with a reason: missing from the View_Registry, its Plugin failed, or Score 0. **(Addition B-22)**
8. WHEN a remembered View is not used THEN THE Runtime SHALL keep its View_Memory entry, so that the choice returns if the View becomes available again. **(Addition B-22)**
9. THE Runtime SHALL keep View_Memory for the Runtime's lifetime only and SHALL not write it to disk (P-007 is out of scope).

### Requirement 15: Caller API (MOR-25 contract)

**User Story:** As the app shell author, I want a small set of calls that drive a folder through the plugin runtime, so that MOR-25 can wire the window without knowing Lua.

#### Acceptance Criteria

1. THE Runtime SHALL accept a Vfs and an async runtime handle from the Caller in its configuration, and SHALL use them for every Fs_Api call.
2. THE Runtime SHALL provide calls to open a Location, add a page, apply a watch event, add a child page, collapse a folder, set the selection, set show-hidden and the name filter, close the Location, list the View_Registry, list the Offered_Views, and choose a View.
3. THE Runtime SHALL accept engine-core DTOs (`VfsPath`, `DirectoryPage`, `ChangeEvent`) and its own owned types in these calls, and SHALL expose no `mlua` type, raw platform handle, or open file descriptor.
4. THE Runtime SHALL return from each call without running Lua on the Caller's thread and without waiting for a Worker to finish a Lua call.
5. THE Runtime SHALL tag every result it reports for a Location_Session (Scores, the Active_View, lost views) with an identifier of that Location_Session, so that the Caller can discard results of an ended one. **(Addition B-23)**
6. IF the Caller makes a call that needs an open Location_Session while none is open THEN THE Runtime SHALL return `RuntimeError::Protocol`.
7. THE Runtime SHALL document which calls take Session_Ids and which take engine values.

### Requirement 16: Crate boundaries and constraints

**User Story:** As a maintainer, I want the data bridge to keep the architecture rules of MOR-19, so that the plugin boundary stays real.

#### Acceptance Criteria

1. THE `plugin-host` crate SHALL depend only on `engine-core`, `mlua`, `thiserror`, `toml`, and `tokio`, each with `workspace = true`, plus dev-dependencies; it MAY enable further `tokio` features.
2. THE `plugin-host` crate SHALL NOT have a normal (non-dev) dependency on `engine-fs-local`, a platform crate, `view-host`, `iced`, or `app`.
3. THE change SHALL add no new crate to the workspace.
4. THE `plugin-host` crate SHALL contain no `unsafe` code, SHALL document every public item's contract, SHALL use `std::path` for paths, and SHALL contain no `unwrap()` or `expect()` on data from the filesystem, plugin code, or the Caller.
5. THE Runtime SHALL use the six `RuntimeError` variants of MOR-19 and SHALL wrap engine failures returned to the Caller in `RuntimeError::Data` unchanged.

### Requirement 17: Tests

**User Story:** As a judge or reviewer, I want tests for every boundary rule of the data bridge, so that its claims are observed rather than asserted.

#### Acceptance Criteria

1. THE projection tests SHALL assert the Entry_Table of Requirement 5 for a file, a folder, a link, a dotfile, and a name with several extensions.
2. THE Fs_Api tests SHALL assert that an id the Runtime never issued, and an id from an ended Location_Session, give `OutOfScope` from `fs.list`, `fs.stat`, and `fs.read`.
3. THE Fs_Api tests SHALL assert that `fs.read` with `max_bytes` above 1 MiB gives `TooLarge`.
4. THE Fs_Api tests SHALL assert that a stalled fake Vfs gives `Timeout` after 2 seconds and that the same Worker then answers a later call.
5. THE Fs_Api tests SHALL assert that `fs.list` pages a 10,000-entry fixture to exhaustion with every entry exactly once, compared after sorting.
6. THE Fs_Api tests SHALL assert that each Fs_Api function called during `Load`, `matches`, `init`, and `render` gives `NotAvailable`.
7. THE `plugin-host` crate SHALL provide, behind its `test-hooks` feature, a way to run plugin code under a chosen Phase and to snapshot a Plugin's Data as owned values, so that MOR-20 can test phases and tables that MOR-21 drives in the product.
8. THE contract tests SHALL cover a missing `views`, an empty `views`, a View with each required key missing, a View with a wrong type, an unknown key, and a duplicate View_Id.
9. THE matches tests SHALL assert that a raising `matches` scores 0 and records a Diagnostic, and that a `matches` exceeding its Budget scores 0.
10. THE view-choice tests SHALL assert that equal Scores resolve by sorted View_Address under two different Plugin load orders.
11. THE view-choice tests SHALL assert that a remembered View beats a higher Score, and that a remembered View that disappeared falls back and is reported as lost with its reason.
12. THE property test suite SHALL check with `proptest` that, for any listing and any sequence of watch events and filter changes, the Data after incremental updates equals a fresh projection of the final Entry_Model (Requirement 9.8).
13. THE property test suite SHALL check with `proptest` that the `ext` rule of Requirement 5.4 holds for arbitrary names and that the Projection never panics.
14. THE property test suite SHALL check with `proptest` that Session_Ids are unique across Location_Sessions and that the same `EntryId` keeps its Session_Id within one.
15. THE tests SHALL use the in-memory fake provider from `engine-fs-local`'s testing support as a dev-dependency, or a fake Vfs inside the test suite, and SHALL sort collections before asserting on them.

### Requirement 18: Quality gates

**User Story:** As a maintainer, I want MOR-20 to count as done only when the workspace gates pass on both platforms, so that nothing is claimed that was not observed.

#### Acceptance Criteria

1. THE change SHALL pass `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` on Linux.
2. THE change SHALL pass `cargo test --workspace` in the Windows VM through `tests/vm/windows/vm.sh test`.
3. THE change SHALL be reported as done only with the observed result of each gate.

## Out of scope

| Item | Owner |
|---|---|
| Calling `init`, `render`, `update`; `ui.*`, `action.*`, `fmt.*`; actions | MOR-21 |
| Scrapers, `data.scrape` progress, scraped `fields` | MOR-21 |
| Whether time spent inside Fs_Api calls counts against the `update` and `scrape.run` wall-clock budgets | MOR-21 (open question 2) |
| Opening the watch, listing the folder, expanding folders in the UI | MOR-25 |
| The `view-model` crate and Iced rendering | MOR-22, MOR-23, MOR-24 |
| Persisting View_Memory across restarts | P-007 (Should) |
| More than one open Location_Session (tabs, several windows) | Future |

## Open questions

1. **Large folders and the 64 MiB Lua memory limit** — decided: cap Data at
   100,000 entries (design open question 1). Past the cap the Runtime releases
   Data with a diagnostic and restores it with a fresh Snapshot once the
   session shrinks below the cap. Recorded in `plugin.md` §7.3 and §14; the
   visible notice belongs to MOR-21.
2. **Fs_Api time and phase budgets.** An `fs.read` can block for up to 2 s while
   `update` has a 50 ms wall-clock budget. MOR-21 must decide whether Fs_Api
   time is excluded from the phase clock.
3. **Links (B-16).** Refusing `fs.read` on links keeps reads inside the Location
   but means a notes folder made of symlinked files cannot be scraped. Allowing
   reads that resolve inside the Location needs a canonical-path check the
   engine does not offer yet.

## Traceability

| MOR-20 acceptance criterion | Requirement |
|---|---|
| Entry table for a file, folder, link, dotfile, several extensions | 5, 17.1 |
| Unissued id gives `OutOfScope` from every `fs.*` | 4, 10.6, 17.2 |
| Read over 1 MiB gives `TooLarge` | 12.4, 17.3 |
| Stalled provider gives `Timeout` after 2 s; thread recovers | 10.10, 17.4 |
| `fs.list` pages 10,000 entries, each once | 11.7, 17.5 |
| `fs.*` from `matches`, `init`, `render` gives `NotAvailable` | 10.5, 17.6 |
| Raising `matches` scores 0 and logs | 13.7, 17.9 |
| Equal scores resolve by sorted address | 14.2, 14.4, 17.10 |
| Remembered choice beats score; lost view reported | 14.3, 14.7, 17.11 |
| Property: incremental updates equal fresh projection | 9.8, 17.12 |
| fmt, clippy, test on Linux and Windows VM | 18 |

## Additions to plugin.md

| # | Addition | Why |
|---|---|---|
| B-1 | A missing, non-sequence, or empty `views` fails the Load | §6 says `views` exists but not what happens without it; a plugin with no views can never be shown |
| B-2 | View ids use `[a-z0-9-]`, 1–64 characters | Keeps `<plugin-id>.<view-id>` unambiguous, matching the plugin id rule of §5.2 |
| B-3 | `title` is required and non-empty, at most 128 characters; `icon` at most 64 | The view switcher needs a label; bounds keep the registry small |
| B-4 | A duplicate view id keeps the first and skips the later one | §6 requires uniqueness but not the outcome |
| B-5 | The host reads plugin and view tables without metamethods | Validation must not run plugin code outside a budgeted call |
| B-6 | One Location_Session at a time | v1 has one window and one view area |
| B-7 | Session ids are never reused and are short ASCII tokens unrelated to names | Stale ids fail as `OutOfScope` instead of naming another file; ids leak nothing |
| B-8 | `ext` is computed for files and links only, with Unicode lowercase | §7.1 does not say which kinds have an extension; a folder named `v1.2` should not have `ext = "2"` |
| B-9 | The host keeps hidden entries and applies the hidden rule itself | Toggling show-hidden must not relist the folder, matching the name-filter rule of `view.md` §4.2 |
| B-10 | Entry order: page order, in-place replacement, removal keeps the rest | §7.3 says "listing order", which is undefined once watch events arrive |
| B-11 | The name filter uses Unicode lowercase on both sides | `view.md` §4.2 says case-insensitive without saying how |
| B-12 | `ctx` is built at 200 visible entries or the end of the listing | Avoids scoring on an empty first page when hidden entries fill it |
| B-13 | Only the active view's plugin holds `data` | Keeps memory proportional to one folder copy, not one per plugin |
| B-14 | `data` is read-only by contract | Host patches cannot preserve plugin edits |
| B-15 | `fs` error messages contain no native path | Engine error text may include paths, which D6 keeps out of Lua |
| B-16 | `fs.list` and `fs.read` refuse links with `OutOfScope` | A link can point outside the location; see open question 3 |
| B-17 | Wrong argument types raise instead of returning `nil, err` | They are programming errors, not runtime conditions a plugin can handle |
| B-18 | `fs.list` limit: default 500, maximum 1,000 | §11 names `limit` without bounds |
| B-19 | `fs.list` cursors are host-issued and bound to one folder | A plugin cannot forge an engine cursor or reuse one on another folder |
| B-20 | `fs.read` returns `bytes, eof` | Chunked reads need to know when the file ended |
| B-21 | `matches` results are clamped to 0–100; NaN and other types score 0 | §8 gives the range but not what happens outside it |
| B-22 | A lost remembered view is reported with a reason and stays remembered | §8.7 says the status bar names it; keeping it lets a reloaded plugin win its folders back |
| B-23 | Results carry a Location_Session identifier | Results from a folder the user already left must be discardable |
