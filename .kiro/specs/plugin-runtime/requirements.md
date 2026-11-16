# Requirements Document — Plugin Runtime

## Introduction

Morph is a file explorer where every view is a plugin. This spec covers the layer that makes that true: discovering Lua plugins, letting them register views, giving them read-only access to folder data through a governed API, and translating their view definitions into Iced widgets.

The runtime is the product's central claim. If a capability here is only reachable by first-party code, the architecture is a fiction and the project has no reason to exist.

Scope is the plugin boundary and the rendering bridge. The filesystem contract itself is covered by `docs/specs/engine.md`; the application shell is a separate spec.

## Glossary

- **Host** — the Rust side of the boundary: `plugin-host` plus `view-host`.
- **Plugin** — a directory under `plugins/` with a manifest and Lua entry script.
- **View** — a plugin-provided way of presenting one folder.
- **View definition** — the table a plugin returns from `render`.
- **Action** — a plain Lua table with a `type` field, produced by a user interaction and routed back to the plugin that owns the view.
- **Session** — one open folder plus the active view and its state.

## Requirements

### Requirement 1: Plugin discovery and loading

**User Story:** As a user, I want the app to find the plugins that ship with it and any I add, so that views are available without a rebuild.

#### Acceptance Criteria

1. WHEN the application starts THEN the Host SHALL read every plugin directory under `plugins/` that contains a `plugin.toml` manifest and an entry script named by that manifest.
2. WHEN a manifest is missing required fields, is not valid TOML, or names an unsupported `api_version` THEN the Host SHALL skip that plugin, record a diagnostic with the path and reason, and continue loading the remaining plugins.
3. WHEN a plugin's entry script raises an error or returns something other than a plugin table THEN the Host SHALL isolate the failure to that plugin and keep every other plugin usable.
4. WHEN the same plugin directory is discovered twice THEN the Host SHALL load it once and report a duplicate-ID diagnostic for the second.
5. WHEN the application is running THEN the Host SHALL support reloading a single plugin without restarting the process, discarding the previous Lua state for that plugin.

### Requirement 2: View registration and selection

**User Story:** As a user, I want to pick how a folder is shown, and I want the app to suggest sensible views, so that switching representation is one click.

#### Acceptance Criteria

1. WHEN a plugin loads successfully THEN the Host SHALL register every view it declares, keyed by plugin ID and view ID.
2. WHEN a folder is opened THEN the Host SHALL evaluate each registered view's `matches` predicate against the folder context and present the matching views as choices.
3. WHEN no view matches a folder THEN the Host SHALL fall back to the default explorer view rather than showing an empty window.
4. WHEN a view's `matches` predicate raises an error or exceeds the evaluation budget THEN the Host SHALL treat that view as non-matching and log the failure.
5. WHEN the user selects a view for a folder THEN the Host SHALL persist that choice for the folder and restore it on the next open, until the user changes it.
6. WHEN a view becomes unavailable because its plugin failed or was removed THEN the Host SHALL fall back to the default explorer and tell the user which view was lost.

### Requirement 3: Governed folder data access

**User Story:** As a plugin author, I want to read the folder I am displaying, so that my view can present real content without reimplementing filesystem access.

#### Acceptance Criteria

1. WHEN a plugin requests a directory listing THEN the Host SHALL serve it through `FileSystemProvider` with paging, and SHALL NOT expose raw platform handles or native paths.
2. WHEN a plugin requests data for a path outside the currently open session root THEN the Host SHALL reject the request with a typed error.
3. WHEN a plugin requests file bytes THEN the Host SHALL enforce the configured byte limit and return a typed error instead of unbounded content.
4. WHEN a view declares a data requirement in its `needs` table THEN the Host SHALL batch the fetches for that view before calling `render`.
5. WHEN a filesystem request fails THEN the Host SHALL return a typed error table to the plugin and SHALL NOT panic, retry indefinitely, or block the UI thread.
6. WHEN a plugin reads data THEN the Host SHALL record the read in the plugin's diagnostic log, without logging file contents.

### Requirement 4: View rendering

**User Story:** As a user, I want plugin-defined views to look like real native UI, so that an extensible explorer does not feel like a toy.

#### Acceptance Criteria

1. WHEN a plugin returns a view definition THEN the Host SHALL validate it against the published schema and reject unknown element types with a diagnostic naming the offending element.
2. WHEN the definition is valid THEN the Host SHALL translate it into Iced elements and render them inside the application shell.
3. WHEN the definition requests an element or attribute the platform cannot honour THEN the Host SHALL render the nearest supported equivalent and log the substitution.
4. WHEN the definition exceeds the documented nesting or node budget THEN the Host SHALL reject the definition rather than freeze the UI.
5. WHEN the application theme changes THEN the Host SHALL re-render existing views without requiring a plugin reload.
6. WHEN a view is rendered THEN the Host SHALL expose only the documented primitives; no plugin input may inject arbitrary markup or shell commands.

### Requirement 5: Interaction routing and view state

**User Story:** As a user, I want clicking, typing, and navigating to work in every view, so that a plugin view behaves like the default explorer.

#### Acceptance Criteria

1. WHEN a user interacts with a rendered element that declares an action THEN the Host SHALL route that action to the owning plugin's `update` function with the current view state.
2. WHEN `update` returns a new state THEN the Host SHALL re-render that view and preserve list scroll position and input focus where the element identity is unchanged.
3. WHEN `update` returns nothing or an invalid state THEN the Host SHALL keep the previous state and log the failure.
4. WHEN the user double-activates an entry THEN the Host SHALL dispatch the standard `open` action through the same path plugins use, so navigation has one implementation.
5. WHEN keyboard navigation is used THEN the Host SHALL support arrow traversal, Enter activation, and type-ahead within any list element.
6. WHEN a user action originates from a view and is handled by the shell (for example, opening a folder) THEN the Host SHALL notify the plugin so its state can stay consistent.

### Requirement 6: Fault isolation and diagnostics

**User Story:** As a user, I want a broken plugin to cost me that plugin only, so that the explorer never becomes unusable because of third-party code.

#### Acceptance Criteria

1. WHEN a plugin raises an uncaught Lua error THEN the Host SHALL capture the traceback, disable that view, and display a recoverable diagnostic.
2. WHEN a plugin exceeds an execution time budget during `render` or `update` THEN the Host SHALL terminate that call, mark the view failed, and keep the application responsive.
3. WHEN a plugin consumes excessive memory THEN the Host SHALL apply the configured Lua memory limit and surface the limit as a diagnostic instead of allowing process death.
4. WHEN diagnostics exist THEN the Host SHALL expose them in a panel listing plugin, view, operation, and message.
5. WHEN a plugin is disabled by the Host THEN the user SHALL be able to retry loading it without restarting the application.

### Requirement 7: Live refresh

**User Story:** As a user, I want the view to reflect filesystem changes, so that I trust what I see.

#### Acceptance Criteria

1. WHEN a watched directory changes THEN the Host SHALL deliver a coalesced change notification to the active view rather than one notification per raw event.
2. WHEN a change notification arrives THEN the Host SHALL invalidate only the affected data and re-run `render` without discarding view state.
3. WHEN the platform watcher reports an overflow THEN the Host SHALL request a full rescan and tell the view that its data was refreshed wholesale.
4. WHEN watching is unavailable for a location THEN the Host SHALL continue without live updates and indicate that state in the shell.

### Requirement 8: API versioning

**User Story:** As a plugin author, I want a stable, versioned surface, so that a core update does not silently break my plugin.

#### Acceptance Criteria

1. WHEN a plugin declares an `api_version` THEN the Host SHALL accept it only if the major version matches the Host's API major version.
2. WHEN a plugin uses an API function that exists but is deprecated THEN the Host SHALL call it and log a migration warning once per session.
3. WHEN a plugin calls an undefined API function THEN the Host SHALL raise a typed, catchable Lua error naming the function.
4. WHEN the API changes in a breaking way THEN the change SHALL be recorded in `docs/` and reflected in the shipped plugins in the same change.

### Requirement 9: Responsiveness

**User Story:** As a user, I want the window to stay smooth while a view renders a large folder, so that the explorer feels native.

#### Acceptance Criteria

1. WHEN a folder containing 10,000 entries is opened THEN the first frame with content SHALL appear without waiting for every entry to be rendered.
2. WHEN a plugin view renders THEN the Host SHALL keep UI thread work below the configured frame budget and move data preparation off that thread.
3. WHEN a user types in a filter input THEN the Host SHALL update within one frame and SHALL NOT re-fetch data that is already in memory.

### Requirement 10: Single public API

**User Story:** As a judge or reviewer, I want proof that the default explorer is not privileged, so that the extensibility claim is credible.

#### Acceptance Criteria

1. WHEN the default explorer plugin is inspected THEN it SHALL use only documented API calls that a third-party plugin can also call.
2. WHEN a capability is needed by the default explorer and missing from the API THEN the capability SHALL be added to the API rather than implemented in the Host for that plugin.
3. WHEN the default explorer is removed from `plugins/` THEN the application SHALL start, report that no views are available, and remain usable for installing a plugin.
4. WHEN a third-party plugin is installed THEN it SHALL be discoverable and selectable without editing core code or recompiling.
