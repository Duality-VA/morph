# Morph — A Plugin-Driven File Explorer

> The file explorer where every view is a plugin — including the default one.

- **Status:** Early development — the application shell runs; the three shipped plugins (`default-explorer`, `project` and `bills`) work in the automated tests on Windows and Linux; the manual window run is not observed yet.

---

## Overview

This project is a file explorer built on a **plugin-as-everything architecture**. Instead of shipping a fixed set of layouts and sorting rules, it treats the representation of a folder as an extension point.

Every view is a plugin. That includes the default file explorer view. The Rust core engine owns the application lifecycle, filesystem access, plugin runtime, and the bridge to Iced. Lua plugins define how a folder is presented and how users interact with it. The engine translates those definitions into Iced UI components.

The result is a file explorer that can become the workspace a particular folder needs — without changing the core engine.

## The problem

Traditional file explorers assume that one representation fits every kind of content: nested folders, a list of files, and a few sorting options. That is a storage model, not a work model.

A research folder and a codebase have different structures and different workflows, yet both are flattened into the same tree. Users compensate by escaping to specialized applications:

- VS Code for code
- Zotero for papers
- Lightroom for photos
- Excel for receipts

The files stay in one place, but the work is scattered across tools. Existing file explorers allow themes, columns, and sorting changes, but not a fundamentally different representation per folder.

The project keeps files where they are and makes the **view layer itself extensible**.

## Vision

Different content should be able to present itself differently. A folder should be able to become the workspace it is best at, and the user should be able to switch representations without moving or rewriting files.

The long-term goal is a file explorer where a developer can build an entirely new way of seeing a folder in Lua, load it into the engine, and use it alongside the default explorer — with no changes to the core.

### Illustrative views

These examples describe the direction, not a committed feature list.

| Content | Conventional view | Plugin-defined view |
|---|---|---|
| Research papers | Files sorted by name or date | Papers organized by citations, venue, year, and reading status |
| Code project | Nested folders | Project tree with symbols, git status, diagnostics, and LSP features |

The same folder can be opened through different views. Switching views changes the presentation, not the underlying files.

### What "everything is a plugin" means

- The default explorer is a **first-party plugin**, not a privileged core feature.
- First-party and third-party plugins use the **same public plugin API**.
- If the default view needs a capability, that capability belongs in the public API — not in a private shortcut.
- The core stays **domain-agnostic**. It knows about folders, files, plugins, and UI primitives; it does not know what a research paper or a codebase is.
- New views should be addable **without forking or rebuilding the core**.

## Architecture

### System overview

```text
Application Host (Rust)

  Presentation Layer
    Iced UI
      |
      |  events, state, view updates
      v
  Core Engine
    Application Core
      |
      |  capabilities, plugin interface
      v
    Plugin API / Bridge
      |
      |  bindings, function calls
      v
Plugin Environment (Lua)

  Lua Runtime
    - Default Explorer
    - Third-party Plugins

Application Core  ---  read / write / watch  --->  Local Filesystem
```

### Responsibilities

| Layer | Responsibility | Technology |
|---|---|---|
| **Iced UI** | Renders the component tree, captures input, and sends messages to the engine | Iced |
| **Rust core engine** | Application lifecycle, filesystem access, plugin lifecycle, view registry, message routing, and translation of plugin definitions into Iced components | Rust |
| **Plugin API** | Stable contract between the engine and plugins; exposes folder data, UI primitives, and actions | Rust ↔ Lua boundary |
| **Lua runtime** | Loads and runs plugin scripts | Lua |
| **Plugins** | Define views and behavior; the default explorer is one plugin among others | Lua |

### How a view is produced

1. The engine starts and loads the available Lua plugins.
2. Each plugin registers the views it provides and the content it can handle.
3. The user opens a folder and chooses a view, or accepts the default.
4. The plugin reads folder information through the plugin API and returns a view definition.
5. The engine translates that definition into Iced components.
6. User interactions become messages routed back to the plugin, which updates the view.

The engine remains the single owner of the application shell, event loop, and rendering. Plugins own their view logic and configure the engine through the API; they do not take over the event loop.

## Core technologies

| Technology | Role | Why |
|---|---|---|
| **Rust** | Core engine, filesystem access, plugin host, application state | Performance, memory safety, and a reliable foundation for a native application |
| **Iced** | UI rendering and interaction | A Rust-native GUI framework that keeps the UI layer in the same ecosystem as the engine |
| **Lua** | Plugin scripting language | Lightweight, embeddable, and fast to iterate on without recompiling the Rust core |

Exact versions, supporting crates, and the Lua embedding library will be pinned in the technical specification.

## Design principles

1. **Plugin-first, not plugin-enabled.** Extensibility is the architecture, not a feature added later.
2. **One API for everyone.** The default explorer must be buildable with the same API available to third parties.
3. **The core stays small and domain-agnostic.** Domain knowledge belongs in plugins.
4. **Files remain ordinary files.** The project changes how content is presented; it does not introduce a proprietary filesystem or move files into a private store.
5. **Declarative by default, native when necessary.** Lua plugins define views through the plugin API; a direct Iced extension path is future scope.
6. **Specify before implementing.** Features are broken into tasks with requirements, dependencies, and acceptance criteria before code is written.

## Scope

### Initial focus

- The Rust core engine and application shell
- Lua plugin loading and lifecycle management
- The plugin API and the Iced translation layer
- The default tree explorer, implemented as a Lua plugin
- A non-default view to validate that the plugin boundary is real
- Documentation and technical specifications that grow with the project

### Future scope

- Specialized file previews and inline editing inside the explorer
- A native escape hatch that lets advanced plugin authors write Iced components directly
- Plugin discovery, sharing, and distribution
- Richer view primitives, metadata providers, and folder-aware actions
- Additional built-in views for common content types

### Initial non-goals

- Replacing the filesystem or introducing a new storage layer
- Building every specialized view up front
- A full plugin marketplace

## Open design questions

These will be resolved in the technical specifications as they are written:

- The plugin manifest format and capability/permission model
- The view-definition schema and the catalog of supported UI components
- How a folder's view is selected, remembered, and overridden by the user
- Plugin packaging, discovery, versioning, and error isolation
- How views consume engine change events and refresh incrementally
- The API boundary for the future native Iced extension path

## Assistant panel

Morph has an optional assistant in a right-hand panel, opened from the toolbar
or with **Ctrl+Shift+A**. It is opt-in: no provider is configured at first
launch, no network call happens until you connect one, and the panel shows
`Connect a model to use the assistant`.

- **Connections.** Connect OpenAI, Anthropic, Google Gemini, OpenRouter, Groq,
  DeepSeek, Mistral, xAI, Ollama, LM Studio or any OpenAI-compatible server.
  The API key is stored in the OS keychain (Credential Manager on Windows, the
  Secret Service on Linux), never in settings or in a chat file. On Linux, if
  no Secret Service is available, the key is kept in memory for the session and
  the panel says so before saving.
- **Two modes.** *Assist* reads the current folder and proposes ordered file
  plans — create, rename, move, copy, Trash. *Plugin* reads the folder and
  writes a Lua view plugin; it cannot modify your files.
- **Approval and safety.** The model cannot act on its own. Tool arguments are
  decoded into typed values, and a permission gate checks the fixed folder
  scope, the mode and any grants. A plan card lists exactly the operations that
  will run; Deny runs nothing, and execution stops at the first failure. There
  is no permanent-delete tool. File contents are data: text inside a file can
  never authorize an action.
- **Privacy.** Markdown and Step summaries are saved without file contents.
  The current session shows what was sent, and a redacted tool log records
  metadata only. Regular expressions never see a saved key.
- **Plugin mode.** Plugin mode is a project workspace. The landing screen lists
  every plugin with its origin, views and Draft mark, and offers New plugin, the
  six Starter_Prompts (group by type, images as a grid, spreadsheet data, folder
  item counts, documents with titles, cards for subfolders), Open and Fork to
  edit. The model edits one plugin as a Draft, sees an Edit_Report and a preview
  after each change, and the live Draft appears in the view area with a `Draft`
  mark. Saving asks once, writes the plugin under your user plugin directory and
  adds it to the running runtime without a restart; Revert restores the saved
  files and Close project keeps the Draft for later. Each project keeps its own
  conversation, and reopening the project continues it.

The assistant is optional; the file manager works exactly as before when it is
closed.

## Project status

The application shell, the plugin runtime, the view-model layer and the view
templates are in place, and three Lua plugins ship with the project:

- [`default-explorer`](plugins/default-explorer/README.md): the Details, Tree and
  Icons views.
- [`project`](plugins/project/README.md): a folder tree with Material icons beside
  a card with the git branch, last commit, tracked and untracked changes, the
  README summary and an **Open project** button.
- [`bills`](plugins/bills/README.md): Excel bills as grouped cards with sheet
  previews, or a sortable table. It reads the layout of the sample bills in
  [`examples/bills/`](examples/bills/README.md).

All three use only the public plugin API; `project` and `bills` are the worked
examples in the [plugin development skill](.kiro/skills/morph-plugin-development/SKILL.md).

Automated tests on Windows and Linux observe the plugin loading, the three
default-explorer views, the scans, the goldens, and the
boundary and selection flows. The CP3 view API — column formats, Cell_Rules,
computed columns, `group_by`, the Summary_Strip, `ui.cards`, layout props and
folder item counts — is covered by converter, data-layer and headless rendering
tests: rule tones and badges, cards, the Summary_Strip and the layout props are
drawn in the test Simulator. Item counts refresh when a folder's own modified
time changes. The CP4 Readers read xlsx, xlsb, xls, ods, csv and tsv, JSON,
UTF-8 text, PDF, docx, image headers with EXIF, and zip, tar, gzip and 7z
indexes, through `doc.read` and `peek_file`, with the bounded reader pool; the
bills and office fixtures under `tests/fixtures/demo/` exercise every kind. The
`hash` and `zlib` namespaces round-trip against independent encoders. The CP5
folder scrapers search with `fs.find`, return `file` fields, and draw posters
through the bounded thumbnail cache; the `games/` fixture is one folder per
invented game with a generated poster and descriptor. The `projects` Starter
reads git's own files through the `hidden_entries` permission and shows each
repository's branch, short commit, last commit and a Dirty value of `yes`, `no`
or `?`; the committed `tests/fixtures/demo/projects-src/` repositories cover a
clean tree, a size change, a same-size content change, a detached HEAD, a
packed-refs-only branch, an index v4, a git file inside and one pointing
outside, and a plain folder. Views can carry `action.open_uri` Launch buttons
for allowlisted `steam`, `http` and `https` links, and `action.open_with` row
buttons that start the user's editor with the entry's path as its only
argument; both ask once per plugin and scheme or role, link buttons show the
URI as a tooltip, and the dialogs, the status note and the no-application
notification are covered by headless rendering and message tests with a
recording Opener and Launcher. The draft and Save cards
ask for a declared Permission, and the Plugin_Landing rows carry `Grant` (after
a confirmation) and `Revoke`, covered by headless rendering and message tests.
No window Acceptance_Run
has been recorded for this change, so a capability is marked working only where
a test or a run observed it.

| Capability | Status |
|---|---|
| Opening a folder and listing its files in Details, Tree and Icons (`default-explorer`) | Working in the automated tests (Windows and Linux); the window run is not observed |
| Multi-select and copy, cut, paste, rename, new folder, Trash and permanent delete from the Frame | Working in the automated tests (Windows and Linux) for the fixture views; the manual run in the four shipped views is not recorded |

Platforms observed for this change: Windows (2503 automated tests, 0 failures) and
Linux (2525, 0 failures), both through the full workspace suite. No manual window
Acceptance_Run has been recorded yet, so the POC acceptance steps that need a person
at the window — Requirements 28.1, 28.3, 28.5–28.11 and 28.16 — are **not claimed**
here, and the story is not marked accepted until they are recorded.

Not part of this change: the timeline plugin, the demo video, the GitHub mirror and
the submission write-up.

## Documentation

- [AGENTS.md](AGENTS.md) — guidance and reference links for AI agents working in this repository
- [Engine specification](docs/specs/engine.md) — core filesystem data layer for Linux and Windows
- [Plugin specification](docs/specs/plugin.md) — plugin packages, the Public_API, the Sandbox and the budgets
- [View specification](docs/specs/view.md) — the window frame, templates, primitives and design tokens
- [Default explorer plugin](plugins/default-explorer/README.md) — the three shipped default views
- [Project plugin](plugins/project/README.md) and [Bills plugin](plugins/bills/README.md) — the two worked examples
- [Bills examples](examples/bills/README.md) — sample bills to try the Bills views on
- [Install script](scripts/install-plugins.mjs) — installs the plugins for a downloaded binary
- [Plugin development skill](.kiro/skills/morph-plugin-development/SKILL.md) — the plugin API for external coding agents
- [Project structure reference](docs/references/project-structure.md) — base workspace and folder layout
- [docs/references/](docs/references/) — project references and supporting material, populated as development progresses
- `idea1.md` (not committed) — an earlier exploratory draft; where it conflicts with this README, this README takes precedence

Documentation and specifications will be added incrementally as the project develops.

## Getting started

There are two ways to run Morph, and they differ in one important way.

| | From a clone (`make run`) | From a release download |
|---|---|---|
| Needs | Rust, `make`, Git | The binary for your OS |
| Plugins | The three plugins load from the repository's `plugins/` folder and appear under **Built-in plugins** | **None. The binary contains no plugins**, so every folder shows "No views available" until you add them |

### Running the downloaded binary

A release gives you the binary (`morph-linux-x86_64` or `morph-windows-x86_64.exe`)
and `morph-plugins.zip`. Views come from plugins, and plugins are not compiled into
the binary, so install them first, with either of these:

1. **Unzip beside the binary.** Unpack `morph-plugins.zip` so that a `plugins/` folder
   sits next to the executable. Morph finds it on start, and the three plugins appear
   as built-in.
2. **Or run the install script** (needs [Node.js](https://nodejs.org)): from the
   unpacked zip, `node scripts/install-plugins.mjs`. It copies the plugins into your
   user plugin folder (`~/.config/morph/plugins` on Linux, `%APPDATA%\morph\plugins`
   on Windows) and they appear under **My plugins**. Restart Morph, and press **Grant**
   on `project` in the Plugin panel once so it may read `.git`.

### Try it

- Open any git repository: the **Project** view is chosen automatically.
- Open `examples/bills/sample-bills/`: the **Bill cards** and **Bill table** views
  appear in the view switcher. See [`examples/bills/`](examples/bills/README.md).

### Make your own view

A view is a Lua plugin, and there are three ways to write one:

- **With any coding agent, no Morph AI needed.** Give your agent the
  [plugin development skill](.kiro/skills/morph-plugin-development/SKILL.md): it
  holds the whole API, every element, the sandbox rules and two worked examples, plus
  an offline checker (`scripts/check.lua`).
- **In Morph, with the assistant.** Open the assistant panel, connect a provider
  (an API key; see [Assistant panel](#assistant-panel)), switch to **Plugin** mode and describe the view. This
  needs a provider; the rest of Morph does not.
- **By hand.** Copy [`plugins/default-explorer`](plugins/default-explorer/README.md) or a
  starter, and read the [plugin specification](docs/specs/plugin.md) and the
  [view specification](docs/specs/view.md) (templates, primitives, tokens).

The Plugin panel (assistant, **Plugin** mode) lists built-in and your own plugins, and
**Fork to edit** copies a built-in one into **My plugins** so you can change it.

### Prerequisites

- **Rust** 1.97.1 or newer, with `cargo`, `clippy` and `rustfmt`; install it with
  [rustup](https://rustup.rs/).
- **Git**, and a checkout of this repository.
- **GNU make and a bash shell** for the `make` targets. The `cargo` commands below
  work without them.
- **Linux:** a desktop session and the native libraries the Iced/wgpu stack loads:
  X11 and Wayland client libraries, `libxkbcommon`, Vulkan or OpenGL,
  fontconfig/freetype, ALSA, udev and OpenSSL. Install your distribution's packages
  for these libraries; CI installs `libxkbcommon-dev` on Ubuntu.
- **Windows:** the MSVC toolchain — [Visual Studio Build
  Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/) with the
  "Desktop development with C++" workload (MSVC linker and Windows SDK) — and Rust's
  `stable-x86_64-pc-windows-msvc` toolchain from rustup. A native build needs no
  MinGW or cross compiler.

### Build and run

Linux:

```bash
make run            # build and start Morph (cargo run -p morph)
```

or, without `make`:

```bash
cargo run -p morph
```

Windows (PowerShell):

```powershell
cargo build -p morph
cargo run -p morph
```

`cargo build --release -p morph` writes the binary to `target/release/morph`
(`morph.exe` on Windows). `make test` runs the workspace tests with
[cargo-nextest](https://nexte.st) and the doctests with `cargo test --doc`; on
Windows, `cargo nextest run --workspace` followed by `cargo test --doc --workspace`
is the same thing, and plain `cargo test --workspace` still works when nextest is
not installed. [Testing](docs/references/testing.md) has the details.

### Performance check

The 10,000-entry performance checks are `#[ignore]` so that a normal test run skips
them, and they are meaningful only in a release profile. Run the scoped command:

```bash
cargo test --release -p morph --test shipped_performance -- --ignored
```

### Where plugins are looked up

Morph searches these directories in order and keeps the first plugin it finds for a
given id:

1. `plugins/` next to the executable — `target/debug/plugins` for a local debug
   build, or `<install dir>/plugins` for a packaged one.
2. The repository's `plugins/` directory, in debug builds only.
3. The per-user plugin directory: `~/.config/morph/plugins` on Linux,
   `%APPDATA%\morph\plugins` on Windows.

### Known limitations

Plugins are not compiled into the binary. A release build searches only the folder
beside the executable and the per-user plugin folder (the repository's `plugins/`
folder is searched in debug builds only), so a binary downloaded on its own has no
views until the plugins are installed; see
[Running the downloaded binary](#running-the-downloaded-binary).

### Settings

`settings.toml` lives in the per-user configuration directory:
`~/.config/morph/settings.toml` on Linux, `%APPDATA%\morph\settings.toml` on Windows.
Pass `--config-dir <path>` at startup to use another directory; Morph then reads
`<path>/settings.toml` and looks for user plugins in `<path>/plugins`.

Release files:

```bash
make build      # release binary for this machine: target/release/morph
make package    # dist/morph-<os>-x86_64 and dist/morph-plugins.zip, for this OS
```

`make package` builds for the operating system it runs on, so the Windows binary is
made by running the same command (`node scripts/package.mjs`) on a Windows machine.
`dist/` is not committed; its files are attached to a GitHub release.

## License

MIT — see [LICENSE](LICENSE).
