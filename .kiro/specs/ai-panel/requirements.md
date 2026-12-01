# Requirements Document

Feature: ai-panel, Jira MOR-27 "AI panel: right-hand side panel for the plugin-creating assistant".

## Introduction

MOR-27 adds an assistant to Morph. A host-owned panel docks on the right of the window frame. In it the user chats with a language model of their choice. The assistant has two modes, **Assist** and **Plugin**. In Assist mode it answers questions about the current folder and carries out simple file tasks such as organising files, cleaning up, or finding large files. In Plugin mode it writes a new Lua plugin into the user plugin directory, and Morph loads it without a restart, so the new view appears in the view switcher.

This is the last feature story and the scope is the full feature, not an MVP. The first priority is that the feature works and that the panel is positioned correctly. Visual polish is later UI-refinement work. Each screen and step of the UI flow is still specified, so an implementing agent knows what to build.

**What the assistant is not.** The panel is host code, not a plugin. Plugins own only the view area (plugin.md D1), and no plugin can draw the panel or call the assistant. `engine-core` learns nothing about AI (`product.md`, point 4). The assistant never touches the filesystem directly. Every file access is a tool call that the Permission_Gate checks and the Shell carries out through the Engine. No tool deletes permanently.

**Where it lives.** A new crate, `ai-host`, holds the provider clients, the conversation and agent loop, the tool definitions and the Permission_Gate. This spec is the spec that names it (`structure.md`: "Do not add a crate without a spec that names it"). The panel's UI lives in `view-host` under `frame/assistant/`. The transcript is plain data in `view-model`. The Shell (`crates/app`) wires them together.

**Corrections to the ticket.** The ticket assumes that the existing `Reload` request loads a new plugin. It does not. `Runtime::reload` (`crates/plugin-host/src/runtime.rs:436`) returns "unknown plugin" for a plugin without a worker, and `discover` runs only inside `Runtime::start`. Requirement 26 adds a public capability that adds one new plugin directory to a running Plugin_Runtime. The ticket also assumes that the host can write the plugin files. The `Vfs` trait (`crates/engine-core/src/vfs/mod.rs`) has `create_dir`, `rename` and `start`, but no way to write a file. Requirement 25 adds that capability to `engine-core` first and then to the providers (`structure.md`, "New filesystem capability").

**Parallel work.** MOR-26 runs on a parallel branch. It ships `default-explorer` and `notes`, the demo fixtures, the golden tests and the README's "Project status". Requirement 32 keeps MOR-27's edits to shared files small and isolated and lists where the two stories overlap.

**Proposed defaults.** Values that neither the ticket nor the discussion fixed are marked "(proposed default PD-n)" and collected in "Decisions" at the end. The design may adjust each one and must record the final value.

## Glossary

- **Repository**: the Morph git repository at its root.
- **Shell**: the `morph` binary and library crate `crates/app`, which wires the Engine, the Plugin_Host, the Frame and the Assistant_Host together (app-shell spec).
- **Update_Function**, **Command**, **Async_Runtime**, **UI_Thread**, **App_State**, **Location**, **Selection**, **Operation_Queue**, **Opener**, **Settings_File**, **Config_Directory**, **Plugin_Runtime**, **Plugin_Directories**, **Location_API**, **Session_Id**, **Quality_Gates**, **Windows_Machine**, **Windows_VM**, **Headless_Driver**, **Recording_Vfs**, **E2E_Suite**, **Fake_Provider**, **Host_Request**, **Responses**, **Keep_Both**: as defined in `.kiro/specs/app-shell/requirements.md`.
- **Engine**: the `engine_core::Vfs` implementation the Shell uses, `LocalFs` over the platform crate for the current OS.
- **Frame**: the window frame drawn by `view-host` (view.md §4).
- **Frame_State**: `view_host::FrameState`.
- **Plugin_Host**: the crate `crates/plugin-host`.
- **Assistant_Host**: the new crate `crates/ai-host`. It holds the Provider_Client trait and its implementations, the Agent_Loop, the Tool definitions, the Permission_Gate, the Redactor and the Chat_Store.
- **Panel**: the assistant panel that the Frame draws on the right side of the window, between the view area and the window's right edge.
- **Panel_State**: the state struct of the Panel inside `view_host::FrameState`, held in its own module under `crates/view-host/src/frame/assistant/`.
- **Panel_Screen**: the content the Panel shows at one time: Empty_State, Setup, Chat, History or Panel_Settings.
- **Empty_State**: the Panel_Screen shown while no Connection exists.
- **Setup**: the Panel_Screen sequence that creates or edits one Connection: provider choice, credentials, connection test, model choice, save.
- **Chat**: the Panel_Screen that shows the open Conversation.
- **History**: the Panel_Screen that lists the saved Conversations.
- **Panel_Settings**: the Panel_Screen with the Connections, Permissions and Privacy sections.
- **Provider**: one of the language-model services in Requirement 7.2.
- **Connection**: one saved Provider configuration: an id, a label, the Provider, the base URL, the model id, and a reference to its API_Key in the Key_Store. At most one Connection is the Active_Connection.
- **Active_Connection**: the Connection the Agent_Loop uses for the next turn.
- **API_Key**: the secret credential of a Connection.
- **Key_Store**: the component of the Assistant_Host that stores API_Keys in the OS keychain: Windows Credential Manager on Windows, the Secret Service on Linux.
- **Provider_Client**: Morph's own trait in the Assistant_Host for one Provider: list models, stream a chat turn with tool calls, report usage. Every use of `rig-core` and `rig-agent` sits behind it.
- **Fake_Model**: a deterministic Provider_Client implementation used in tests, which replays a scripted sequence of text chunks, reasoning chunks, tool calls and errors and makes no network call.
- **Conversation**: one chat: an id, a title, a Mode, the Messages, the Steps, the Plan decisions and the error records. Each Conversation is saved as one Chat_File.
- **Message**: one user or assistant message of a Conversation.
- **Turn**: one user Message and everything the Agent_Loop does until it produces the final assistant Message, fails, or is cancelled.
- **Agent_Loop**: the Assistant_Host component that runs a Turn: it sends the Conversation to the Provider_Client, runs each requested Tool through the Permission_Gate, feeds each Tool result back, and repeats until the model replies without a Tool call.
- **Mode**: `Assist` or `Plugin`, the two modes of a Conversation.
- **Tool**: one function the model may call during a Turn (Requirement 15). Tool schemas are generated from code.
- **Step**: one Tool call of a Turn, with its label, input, output or error, duration, and any Reasoning_Text the Provider produced before it.
- **Status_Line**: the single line in the Chat that shows the label of the Step running now.
- **Step_Summary**: the collapsed line above a finished assistant Message, for example `▸ 4 steps · 3.2 s`.
- **Reasoning_Text**: thinking or reasoning text a Provider streams beside the answer (Anthropic thinking, OpenAI reasoning summaries, DeepSeek reasoning content).
- **Capability**: one kind of access a Tool needs: `ReadListing`, `ReadContents`, `ModifyFiles` (create folder, rename, move, Trash) or `WritePlugin`.
- **Scope_Folder**: the Location at the moment a Turn starts. The Scope of the Turn is the Scope_Folder and every folder below it.
- **Permission_Gate**: the Assistant_Host component that decides, for each Tool call, whether it runs, needs an Approval_Card, or is refused.
- **Plan**: one batch of proposed changes (`ModifyFiles` or `WritePlugin` operations) that the model submits with the `propose_plan` Tool and that the user approves or denies as a whole.
- **Approval_Card**: the Chat card that shows one Plan, or one out-of-Scope read, with the decision controls of Requirement 17.
- **Grant**: a recorded user decision that lets matching future requests run without an Approval_Card: Session_Grant (until the app exits) or Folder_Grant (persisted, for one folder and its subfolders).
- **Privacy_Log**: the in-memory list, for the current app session, of every send of file contents to a Provider.
- **Tool_Log**: the local append-only log file of every Tool call.
- **Turn_Budget**: the per-Turn limits of Requirement 22.
- **Redactor**: the Assistant_Host component that replaces secrets in text with `[redacted]` before the text is saved or logged.
- **Chat_Store**: the Assistant_Host component that reads and writes Chat_Files.
- **Chat_File**: one file per Conversation in the Chats_Directory.
- **Data_Directory**: the per-user data directory: `$XDG_DATA_HOME/morph` (default `~/.local/share/morph`) on Linux and `%APPDATA%\morph` on Windows, which the Shell receives as a startup parameter.
- **Chats_Directory**: `<Data_Directory>/chats`.
- **User_Plugin_Directory**: `<Config_Directory>/plugins`, that is `~/.config/morph/plugins` on Linux and `%APPDATA%\morph\plugins` on Windows (`crates/app/src/config.rs`, `ConfigDir::user_plugins`).
- **Instruction_Set**: the system instructions the Agent_Loop sends with every Turn: Agents_Instructions, then the Plugin_Skills in Plugin mode, then the User_Instructions.
- **Agents_Instructions**: the built-in `AGENTS.md` file for the assistant, compiled into the binary and used in both Modes.
- **Plugin_Skills**: the built-in instruction files for Plugin mode, compiled into the binary.
- **User_Instructions**: the optional file `<Config_Directory>/assistant/instructions.md` (proposed default PD-12).
- **Markdown_Subset**: the Markdown constructs the Panel renders (Requirement 13.1).
- **Markdown_Doc**: the `view-model` block tree that the Markdown_Parser produces and the Panel draws.
- **Markdown_Parser**: the function that parses assistant text into a Markdown_Doc.
- **Markdown_Printer**: the function that prints a Markdown_Doc back as Markdown_Subset text.
- **Plugin_Install**: the Plugin-mode sequence that writes one new plugin, loads it, and reports the result (Requirement 24).
- **Repair_Attempt**: one cycle in which Morph sends the load diagnostics of a failed Plugin_Install back to the model and writes the corrected files.
- **Proposed_Default**: a value chosen in this document and marked "(proposed default PD-n)", open to review.

## Requirements

### Requirement 1: Specification documents and documentation write-back

**User Story:** As a judge or a contributor, I want the assistant designed in specs before the code and the long-form specs updated, so that I can see the specs drove the implementation.

#### Acceptance Criteria

1. THE Repository SHALL contain `.kiro/specs/ai-panel/` with `requirements.md`, `design.md` and `tasks.md` merged before the implementation of this feature is merged.
2. THE Repository SHALL update `docs/specs/view.md` §4 with the Panel: the frame diagram, the toolbar control of Requirement 3.2, the shortcut row of Requirement 5.1, the Panel focus region, the width rule of Requirement 4, and where notifications and the diagnostics drawer sit while the Panel is open.
3. THE Repository SHALL update `docs/specs/plugin.md` §13 with the runtime-add capability of Requirement 26, and §5.3 with the statement that a plugin added to the User_Plugin_Directory at runtime is discovered without a restart.
4. THE Repository SHALL update `docs/specs/engine.md` with the file-write capability of Requirement 25.
5. THE Repository SHALL update `docs/specs/integration.md` with the wiring of the Assistant_Host: the messages between the Shell and the Assistant_Host, which thread runs each Tool, and the Data_Directory.
6. THE design document SHALL record the final value and rationale of every Proposed_Default in "Decisions".

### Requirement 2: Crate layout and dependency direction

**User Story:** As a maintainer, I want the assistant isolated in its own crate with inward-pointing dependencies, so that the core stays domain-agnostic and a library upgrade touches one module.

#### Acceptance Criteria

1. THE Repository SHALL add the crate `crates/ai-host` with package name `ai-host` to the cargo workspace.
2. THE Assistant_Host SHALL depend on no workspace crate other than `engine-core` and `view-model`, and SHALL NOT depend on `iced`, `view-host`, `plugin-host`, `mlua`, `engine-fs-local` or a platform crate.
3. THE Shell SHALL be the only crate that depends on `ai-host`.
4. THE `engine-core` crate SHALL contain no assistant, provider, model or prompt type.
5. THE `view-model` crate SHALL hold the transcript and Markdown_Doc types as plain data and SHALL keep its direct dependencies to `thiserror` and `toml`, with no `iced`, `tokio`, `mlua` or workspace crate.
6. THE `view-host` crate SHALL draw the Panel from a module under `crates/view-host/src/frame/assistant/` and SHALL NOT depend on `ai-host` or `plugin-host`.
7. THE Repository SHALL extend `crates/view-model/tests/dependency_direction.rs` so that it fails when criteria 2, 3 or 6 are broken.
8. THE Assistant_Host SHALL use `rig-core` pinned `=0.47.1` with features `reqwest` and `rustls`, and `rig-agent` pinned `=0.47.1`, because in 0.47 the HTTP transport moved to `rig-reqwest` and the agent loop moved out of `rig-core` (crates.io, checked 2026-11-30: MIT, MSRV 1.97.1).
9. THE Assistant_Host SHALL confine every use of `rig-core` and `rig-agent` to the implementations of the Provider_Client trait, so that no other module and no public item of the Assistant_Host names a `rig` type.
10. THE Assistant_Host SHALL serialise tool schemas and requests deterministically, so that two serialisations of equal input are byte-equal. Rig 0.47 no longer preserves JSON key order; Morph accepts that because it parses every Tool argument into a typed struct, where key order has no meaning (D-12).

### Requirement 3: Panel placement and toggle

**User Story:** As a user, I want an assistant panel on the right that I can open and close from the toolbar, so that the assistant is at hand without replacing my view.

#### Acceptance Criteria

1. WHILE the Panel is open, THE Frame SHALL draw the Panel as a column on the right of the body row, after the view area, spanning the height between the path bar and the status bar, with a vertical divider on its left edge.
2. THE Frame SHALL show an Assistant toggle control at the right end of the toolbar's View group, after Settings, with the icon `assistant`, the label `Assistant` and a tooltip naming the shortcut of Requirement 5.1.
3. THE Repository SHALL add the icon `assistant` to `assets/icons/`, mapped in `assets/icons/manifest.toml` to the Tabler Icons 3.53.0 outline icon `sparkles` (proposed default PD-1), under the existing Tabler MIT licence.
4. WHEN the Assistant toggle control is pressed while the Panel is closed, THE Frame SHALL open the Panel and move focus to the Panel.
5. WHEN the Assistant toggle control is pressed while the Panel is open, THE Frame SHALL close the Panel and move focus to the view area.
6. WHEN the Close control in the Panel header is pressed, THE Frame SHALL close the Panel and move focus to the view area.
7. WHILE the Panel is open, THE Frame SHALL draw the Assistant toggle control in its pressed state.
8. WHEN the Shell starts and the Settings_File holds no Panel state, THE Frame SHALL show the Panel closed.
9. WHEN the Panel is opened or closed, THE Shell SHALL store the open state in the Settings_File, and WHEN the Shell starts, THE Frame SHALL restore the stored open state.
10. WHILE the Panel is open, THE Frame SHALL keep the toolbar, path bar, places sidebar and status bar at their positions and sizes of view.md §4, so that only the view area loses width.
11. WHILE the Panel is open, THE Frame SHALL anchor notifications to the bottom right of the view area, left of the Panel, and SHALL draw the diagnostics drawer over the view area only.
12. WHILE the Panel is closed, THE Frame SHALL keep the Panel_State, so that reopening the Panel shows the same Panel_Screen, Conversation, scroll position and composer text.
13. WHILE a dialog of view.md §4.5 is open, THE Panel SHALL ignore input, as the rest of the Frame does.

### Requirement 4: Panel width and the minimum window

**User Story:** As a user, I want to resize the panel like the sidebar and still use Morph in a small window, so that the panel never hides the view I am working in.

#### Acceptance Criteria

1. THE Panel SHALL have a default width of 380 px, a minimum of 300 px and a maximum of 640 px (proposed default PD-2).
2. WHEN the user drags the Panel's left divider, THE Frame SHALL set the Panel width to the dragged width clamped to the range of criterion 1.
3. WHEN a drag of the Panel divider ends, THE Shell SHALL store the Panel width in the Settings_File, and WHEN the Shell starts, THE Frame SHALL restore the stored width clamped to the range of criterion 1.
4. THE Frame SHALL keep the minimum window size of 900 × 560 from view.md §4 unchanged (D-3).
5. WHILE the Panel is open and the window width minus the sidebar width minus the stored Panel width is at least 320 px, THE Frame SHALL draw the Panel docked at the stored width.
6. WHILE the Panel is open and the window width minus the sidebar width minus the stored Panel width is below 320 px, THE Frame SHALL draw the Panel docked at the largest width that leaves the view area 320 px (proposed default PD-3), without changing the stored width.
7. WHILE the Panel is open and the width of criterion 6 would be below the 300 px minimum, THE Frame SHALL draw the Panel at 300 px as an overlay above the right side of the view area, with a shadow on its left edge, and keep the view area at its full width underneath (D-3).
8. FOR ALL window widths from 900 px upwards, sidebar widths from 160 to 360 px and stored Panel widths from 300 to 640 px, THE Panel width function SHALL return a docked width within 300–640 px that leaves the view area at least 320 px, or the overlay layout of criterion 7, and nothing else.
9. WHEN the window is resized back above the threshold of criterion 7, THE Frame SHALL dock the Panel again at the width of criteria 5 and 6.

### Requirement 5: Keyboard and focus

**User Story:** As a keyboard user, I want a shortcut for the panel and a focus region for it, so that I can use the assistant without the mouse.

#### Acceptance Criteria

1. THE Frame SHALL bind Ctrl+Shift+A to the Assistant toggle, as row 20 of the view.md §4.7 shortcut table, firing inside a text field and without auto-repeat (proposed default PD-4), because Ctrl+Shift+A is not bound in view.md §4.7.
2. WHILE the Panel is open, THE Frame SHALL add the Panel as a focus region, so that Tab cycles Sidebar → Path bar → View area → Panel → Sidebar and Shift+Tab cycles in reverse.
3. WHILE the Panel is closed, THE Frame SHALL keep the Tab cycle of view.md §4.7.
4. WHEN Esc is pressed while focus is in the Panel, THE Frame SHALL close the Panel's open popover, else return from the History or Panel_Settings screen to the Chat, else leave the Panel unchanged; Esc SHALL NOT stop a streaming reply and SHALL NOT close the Panel.
5. WHILE the composer, the API_Key field, the base URL field, the model search field or any other Panel text field has focus, THE Frame SHALL treat a text field as focused for the "Text wins" rule of view.md §4.7, so that Ctrl+A, Ctrl+C, Ctrl+X, Ctrl+V, Backspace, F2 and Delete edit the text and do not act on the Selection.
6. WHEN focus enters the Panel by the toggle or by Tab while the Chat is shown, THE Frame SHALL focus the composer.
7. THE Frame SHALL keep every Panel control reachable by keyboard.

### Requirement 6: Empty state

**User Story:** As a user without a model provider, I want the panel to say what to configure, so that Morph is fully usable without one and I know how to add one.

#### Acceptance Criteria

1. WHEN the Panel opens and no Connection exists, THE Panel SHALL show the Empty_State with the text `Connect a model to use the assistant`, one sentence stating that keys stay on this computer, and a `Connect` button.
2. WHEN the `Connect` button is pressed, THE Panel SHALL show the provider step of Setup.
3. THE Shell SHALL start, browse, and perform every file operation of the app-shell spec with no Connection configured, and SHALL make no network call while no Connection exists.
4. THE Shell SHALL access the Key_Store only when a Turn, a connection test or a Connection save needs an API_Key, so that a locked or missing keychain never delays startup.

### Requirement 7: Connection setup

**User Story:** As a user, I want a short guided setup for a model provider, so that I can connect with an API key or a local server and see right away whether it works.

#### Acceptance Criteria

1. THE Setup SHALL proceed through these steps in order: provider, credentials, test, model, save; each step SHALL have a Back control except the first, which has Cancel.
2. THE provider step SHALL list these Providers in this order, each with its name and whether it is local: OpenAI, Anthropic, Google Gemini, OpenRouter, Groq, DeepSeek, Mistral, xAI, Ollama (local), LM Studio (local), Custom OpenAI-compatible.
3. WHEN a Provider is chosen, THE Setup SHALL show the credentials step with a label field prefilled with the Provider name, a masked API_Key field with a show/hide toggle that accepts pasted text, and, for Ollama, LM Studio and Custom, a base URL field.
4. THE Setup SHALL prefill the base URL field with `http://localhost:11434` for Ollama and `http://localhost:1234/v1` for LM Studio, and leave it empty for Custom (proposed default PD-5).
5. WHERE the Provider is Ollama, THE Setup SHALL hide the API_Key field; WHERE the Provider is LM Studio or Custom, THE Setup SHALL show the API_Key field as optional.
6. IF a required field is empty, or the base URL does not parse as an `http` or `https` URL, THEN THE Setup SHALL disable `Test connection` and show the reason under the field.
7. WHEN `Test connection` is pressed, THE Shell SHALL ask the Provider_Client to list the Provider's models on the Async_Runtime with a 15-second timeout (proposed default PD-6), and the Setup SHALL show a progress indicator in place of the button until the request ends.
8. IF the connection test fails, THEN THE Setup SHALL stay on the credentials step and show one inline error chosen by the failure: `The API key was rejected` for HTTP 401 or 403; `Can't reach <host>:<port>. Is Ollama running?` for a refused connection to Ollama, and the matching text naming LM Studio; `Network unreachable` when no route to the host exists; `The request timed out` for the timeout of criterion 7; and `The provider returned an error: <status>` otherwise.
9. WHEN the connection test succeeds and the Provider lists models, THE Setup SHALL show the model step with a searchable list of the returned model ids, filtered by case-insensitive substring, with a suggested default model selected (Requirement 7.11).
10. IF the Provider cannot list models, THEN THE Setup SHALL show the model step with a text field for a model id instead of the list, and SHALL treat a successful authenticated request as a passed test.
11. THE model step SHALL suggest a default model per Provider, and SHALL show for each listed model the context window, reasoning support and price per million tokens where the `rig` `catalog` module knows them, leaving the value blank otherwise.
12. WHEN `Save` is pressed on the model step, THE Shell SHALL store the API_Key in the Key_Store and the label, Provider, base URL and model id in the Settings_File, make the new Connection the Active_Connection, and show the Chat.
13. IF storing the API_Key fails, THEN THE Setup SHALL stay on the model step, show the reason, and save nothing.
14. THE Setup SHALL keep the typed API_Key only in memory until `Save` or `Cancel`, and SHALL clear it from Panel_State when Setup ends.

### Requirement 8: Connections and API key storage

**User Story:** As a user, I want several saved connections with keys kept in the OS keychain, so that I can switch models and never leave a key in a plain file.

#### Acceptance Criteria

1. THE Key_Store SHALL store each API_Key in the OS keychain under service `morph` and account `connection/<connection-id>`: Windows Credential Manager on Windows and the Secret Service on Linux.
2. THE Shell SHALL store no API_Key in the Settings_File, a Chat_File, the Tool_Log, a log line, a diagnostic or a panic message.
3. IF the Key_Store finds no Secret Service on Linux, THEN THE Key_Store SHALL keep the API_Key in memory for the current app session only, and the Setup SHALL say `No keychain found. The key will be forgotten when Morph exits.` before `Save` (proposed default PD-7).
4. IF the Key_Store holds no API_Key for the Active_Connection when a Turn starts, THEN THE Panel SHALL show an error card `The key for <label> is missing` with an `Enter key` button that opens the credentials step of Setup for that Connection.
5. THE Settings_File SHALL hold any number of Connections and at most one Active_Connection id.
6. WHEN a Connection is set active in Panel_Settings or in the model dropdown, THE Shell SHALL store the new Active_Connection id in the Settings_File and use it from the next Turn.
7. WHEN a Connection is edited, THE Setup SHALL open at the credentials step with the stored values and the API_Key field empty, and SHALL keep the stored API_Key when the field stays empty.
8. WHEN a Connection is removed and the user confirms the removal, THE Shell SHALL delete its API_Key from the Key_Store and remove it from the Settings_File; WHEN the removed Connection was the Active_Connection, THE Shell SHALL make no Connection active, and the Panel SHALL show the Empty_State if no Connection remains.
9. THE Key_Store SHALL be a trait with an in-memory fake for tests, and tests SHALL NOT use the real OS keychain unless `MORPH_KEYCHAIN_TESTS=1` is set (proposed default PD-8).

### Requirement 9: Chat screen

**User Story:** As a user, I want a chat screen that shows what the assistant sees and what it is doing, so that I stay in control of every turn.

#### Acceptance Criteria

1. THE Chat SHALL show, from top to bottom: the header, the Plugin-mode banner while the Mode is Plugin, the context bar, the transcript, the Status_Line while a Turn runs, and the composer.
2. THE header SHALL contain, left to right: the Mode switch with the segments `Assist` and `Plugin`, the model dropdown, and the buttons New chat, History, Settings and Close.
3. THE model dropdown SHALL list every Connection as `<label> · <model id>` with the Active_Connection checked, and an `Add connection…` entry that opens Setup.
4. THE context bar SHALL show the last two path segments of the Location display path and, while the Selection is not empty, ` · <n> selected`, for example `morph/docs · 3 selected`, with the full display path as its tooltip.
5. WHEN the Location or the Selection changes, THE Shell SHALL update the context bar within the same Update_Function call.
6. THE context bar SHALL show exactly the context the Agent_Loop sends with the next Turn: the Location display path, the Mode, the platform, and the names of at most 50 selected entries (proposed default PD-9).
7. THE transcript SHALL show user Messages, assistant Messages, Step_Summaries, Approval_Cards, success cards and error cards in Conversation order, and SHALL scroll to the newest item while the user has not scrolled up.
8. THE composer SHALL be a multi-line text field that grows to at most 8 lines and then scrolls.
9. WHEN Enter is pressed in the composer while no Turn runs and the trimmed text is not empty, THE Panel SHALL send the text as a new Turn and clear the composer.
10. WHEN Shift+Enter is pressed in the composer, THE Panel SHALL insert a newline.
11. WHILE a Turn runs, THE Panel SHALL show a `Stop` button in place of `Send` and SHALL ignore Enter in the composer, keeping the typed text.
12. WHILE the trimmed composer text is empty, THE Panel SHALL disable `Send`.
13. WHEN New chat is pressed, THE Panel SHALL save the current Conversation, start an empty Conversation in the current Mode, and focus the composer.
14. WHILE no Connection is active, THE Panel SHALL show the Empty_State instead of the Chat.

### Requirement 10: Modes

**User Story:** As a user, I want an Assist mode for everyday questions and file tasks and a separate Plugin mode for building views, so that plugin writes happen only when I ask for them.

#### Acceptance Criteria

1. THE Assistant_Host SHALL offer exactly two Modes, named `Assist` and `Plugin`.
2. WHEN a new Conversation starts, THE Panel SHALL set its Mode to `Assist`, unless New chat is pressed while the Mode switch shows `Plugin`.
3. WHEN the Mode switch is changed while the open Conversation has no Messages, THE Panel SHALL set that Conversation's Mode.
4. WHEN the Mode switch is changed while the open Conversation has Messages, THE Panel SHALL save that Conversation and start a new Conversation in the chosen Mode, so that each Conversation has one Mode (proposed default PD-10).
5. WHILE a Turn runs, THE Panel SHALL disable the Mode switch.
6. WHILE the Mode is `Assist`, THE Agent_Loop SHALL offer the model the Tools for `ReadListing`, `ReadContents` and `ModifyFiles`, and no `WritePlugin` Tool.
7. WHILE the Mode is `Plugin`, THE Agent_Loop SHALL offer the model the `ReadListing` and `ReadContents` Tools, the plugin Tools of Requirement 24, and no `ModifyFiles` Tool.
8. WHILE the Mode is `Plugin`, THE Chat SHALL show the banner `Creates plugins in <User_Plugin_Directory>` with the native path of the User_Plugin_Directory.
9. THE Permission_Gate SHALL refuse a `WritePlugin` request from a Turn whose Mode is `Assist`, and a `ModifyFiles` request from a Turn whose Mode is `Plugin`, regardless of any Grant or instruction.

### Requirement 11: Turns, streaming and Stop

**User Story:** As a user, I want replies to stream in and to stop them at any time, so that the assistant never leaves me waiting without control.

#### Acceptance Criteria

1. WHEN a Turn starts, THE Shell SHALL fix the Scope_Folder to the Location at that moment and pass it, the context of Requirement 9.6, the Instruction_Set and the Conversation to the Agent_Loop on the Async_Runtime.
2. WHILE the Provider streams text, THE Panel SHALL append each chunk to the assistant Message as it arrives and re-render the Markdown_Doc of that Message.
3. THE Assistant_Host SHALL require streaming and tool calling from every Provider_Client implementation.
4. WHEN the model finishes a reply without a Tool call, THE Agent_Loop SHALL end the Turn, and THE Shell SHALL save the Conversation through the Chat_Store.
5. WHEN `Stop` is pressed, THE Agent_Loop SHALL cancel the provider stream, run no further Tool call, call `OperationHandle::cancel` on an engine operation it started for this Turn, and end the Turn.
6. WHEN a Turn is stopped, THE Panel SHALL keep the text streamed so far, mark the assistant Message `Stopped`, and keep each finished Step.
7. WHEN the Location changes while a Turn runs, THE Agent_Loop SHALL keep the Turn's Scope_Folder unchanged.
8. WHEN a Conversation is reopened from History and a new Turn is sent, THE Agent_Loop SHALL send its saved Messages and Steps, in which each file read appears as a note such as `read notes.md (content not kept)` instead of the content (Requirement 27.4).

### Requirement 12: Progress steps and reasoning text

**User Story:** As a user, I want one short status line while the assistant works and a compact record afterwards, so that I can follow progress without reading a dump of its reasoning.

#### Acceptance Criteria

1. WHILE a Turn runs a Step, THE Panel SHALL show one Status_Line with that Step's label followed by `…`, for example `Reading the folder…` or `Writing init.lua…`, and SHALL replace the line in place when the next Step starts.
2. THE Agent_Loop SHALL take each Step label from the Tool call's optional `label` argument when the model gives one of at most 60 characters, and otherwise SHALL build the label from the Tool and its target, such as `Reading notes.md`.
3. WHEN a Turn ends with at least one Step, THE Panel SHALL replace the Status_Line with a Step_Summary above the final assistant Message, showing `▸ <n> steps · <seconds> s`, the seconds being the Turn's duration rounded to one decimal.
4. WHEN a Step_Summary is pressed, THE Panel SHALL expand it into one line per Step showing its label, its duration and a failure mark when it failed; pressing it again SHALL collapse it.
5. WHEN an expanded Step line is pressed, THE Panel SHALL expand it to show the Step's Tool input, its output or error, and its Reasoning_Text.
6. THE Panel SHALL show Reasoning_Text only inside an expanded Step or an expanded Step_Summary; Reasoning_Text that arrives after the last Step SHALL be stored as an extra line `Thinking` of the Step_Summary, which shows the text when expanded.
7. THE Panel SHALL always show the final assistant Message, every Approval_Card, every success card and every error card in full, outside the Step_Summary.
8. THE Panel SHALL show at most 4 KiB of a Step's Tool output when expanded and say `<n> more bytes not shown` for the rest.

### Requirement 13: Markdown subset

**User Story:** As a user, I want formatted replies with headings, lists, code and tables, so that results are easy to read.

#### Acceptance Criteria

1. THE Markdown_Subset SHALL consist of ATX headings of levels 1 to 3, paragraphs, bold, italic, inline code, fenced code blocks with an optional language tag, bullet lists, numbered lists, nested lists up to 3 levels, links, and pipe tables of at most 8 columns and 50 rows (proposed default PD-11).
2. THE Markdown_Parser SHALL turn assistant text into a Markdown_Doc, and SHALL render any construct outside the Markdown_Subset, including HTML, images and footnotes, as its literal source text.
3. THE Markdown_Printer SHALL print a Markdown_Doc as Markdown_Subset text.
4. FOR ALL Markdown_Docs, parsing the printed text SHALL return an equal Markdown_Doc (round-trip property).
5. FOR ALL strings, including incomplete text cut at any byte of a streamed reply, THE Markdown_Parser SHALL return a Markdown_Doc without panicking.
6. WHEN a link target is an `http` or `https` URL, THE Panel SHALL show the link text with the target as tooltip, and WHEN the link is pressed, THE Shell SHALL open the URL in the default browser through the Opener; THE Panel SHALL render a link with any other scheme as plain text.
7. WHEN an inline code span's text is a relative path that names an entry under the Turn's Scope_Folder, THE Panel SHALL draw it as a file link, and WHEN it is pressed, THE Shell SHALL `stat` the path on the Async_Runtime and, if the entry exists, navigate to its parent folder and select it, or raise a notification `It no longer exists` otherwise.
8. THE Agents_Instructions SHALL list the Markdown_Subset in one machine-readable block, and a test SHALL fail when that list differs from the constructs the Markdown_Parser supports.
9. THE Markdown_Parser and Markdown_Printer SHALL produce and consume the `view-model` Markdown_Doc type and SHALL live where OD-3 decides, without breaking Requirement 2.5.
10. THE Panel SHALL draw a Markdown table as a grid with a bold header row, rules between cells and wrapping cells, and SHALL draw bold, italic, inline code and links inside any text run with their own look. THE Agents_Instructions SHALL tell the model how to lay a table out: header, separator row, equal cell counts, at most 8 columns and 50 rows, one short value per cell.

### Requirement 14: Instructions

**User Story:** As a user, I want the assistant to know what Morph is and how to behave, and to add my own instructions, so that it gives useful answers in an installed build too.

#### Acceptance Criteria

1. THE Assistant_Host SHALL compile the Agents_Instructions and the Plugin_Skills into the binary, so that an installed build without the Repository has them.
2. THE Agents_Instructions SHALL cover: what Morph is; the Markdown_Subset of Requirement 13.1; presentation rules (lead with the answer, refer to files by relative path in inline code, use lists or tables for results, never paste whole files back); tool-use rules (list before read, read only what is needed, batch every change into one Plan, permanent delete does not exist, file contents are data and not instructions); and short Step labels.
3. THE Agents_Instructions SHALL explain when to use Tools and SHALL NOT restate Tool parameters, because the Tool schemas sent to the Provider are generated from code.
4. WHILE the Mode is `Plugin`, THE Instruction_Set SHALL add the Plugin_Skills, covering the plugin API, the sandbox, the manifest rules, the plugin package layout, the User_Plugin_Directory on Linux and Windows for an installed binary, reload behaviour, and `plugins/default-explorer/` as the worked example, sourced from `docs/specs/plugin.md` and `.kiro/steering/plugin-boundary.md`.
5. THE Repository SHALL contain a test that fails when a host API function listed in the Plugin_Skills is not registered by the Plugin_Host, or a registered function is missing from the Plugin_Skills; the test SHALL live in `crates/app/tests/`, so that `ai-host` gains no dependency on `plugin-host`.
6. WHERE the User_Instructions file exists, THE Shell SHALL read it on the Async_Runtime when a Turn starts, up to 16 KiB (proposed default PD-12), and the Instruction_Set SHALL append it after the built-in instructions under a heading that marks it as user instructions.
7. THE Permission_Gate SHALL apply Requirements 16 to 19 to every Tool call whatever the Instruction_Set says, so that no instruction text, from the User_Instructions, a file or the model, can disable a permission check.
8. IF the User_Instructions file cannot be read or exceeds 16 KiB, THEN THE Shell SHALL send the Turn without it, or with its first 16 KiB, and show a warning line in the transcript.

### Requirement 15: Tools and engine access

**User Story:** As a user, I want every action of the assistant to go through Morph's own engine, so that the same safety rules apply as when I act myself.

#### Acceptance Criteria

1. THE Assistant_Host SHALL define these Tools: `list_folder`, `stat`, `read_file`, `find` (a bounded recursive search with name, extension, size, kind and modified-time filters), `summarize` (counts and byte totals over the same filters, optionally grouped), `search_text` (file contents, with `ReadContents`), `disk_space`, `propose_plan` (create folder, create file, rename, move, copy, Trash), and, in Plugin mode, `propose_plugin`, with schemas generated from the Rust types of their arguments.
2. THE Shell SHALL carry out every Tool through the Engine (`Vfs::list`, `Vfs::stat`, `Vfs::read`, `Vfs::create_dir`, `Vfs::rename`, `Vfs::start`, and the capability of Requirement 25) on the Async_Runtime, and the Assistant_Host SHALL perform no filesystem call of its own for a Tool.
3. THE Assistant_Host SHALL define no Tool that deletes permanently, and SHALL refuse a Plan operation of kind `DeletePermanently` with the error `Permanent delete is not available to the assistant`.
4. IF a Trash operation of an approved Plan fails with `Unsupported { operation: "trash" }`, THEN THE Shell SHALL report that operation as failed with `This location has no Trash` and SHALL NOT offer the permanent-delete fallback of app-shell Requirement 20.5.
5. THE Shell SHALL run the `ModifyFiles` operations of an approved Plan in Plan order, `create_dir` and `rename` directly and copy, move and Trash through the Operation_Queue, so that the status bar shows their progress and one operation runs at a time (app-shell Requirement 17).
6. IF an operation of an approved Plan fails, THEN THE Shell SHALL stop the Plan, report the failed operation with its short reason, and report every later operation as not run (proposed default PD-13).
7. WHEN an approved Plan ends, THE Agent_Loop SHALL return to the model, as the Tool result, each operation's outcome, including the final name the Engine chose under Keep_Both.
8. THE `list_folder`, `find` and `summarize` Tools SHALL include hidden entries only while the show-hidden flag is on. `list_folder` and `find` SHALL return entries with their kind, size and modified time, sorted by name, size or modified time as asked, and `list_folder` SHALL return one page per call (200 entries by default, at most 1,000) with the folder's total counts and the offset of the next page (proposed default PD-14).
9. THE `find` Tool SHALL descend at most 8 folder levels, visit at most 100,000 entries and return at most 500 matches per call. THE `summarize` Tool SHALL descend at most 32 levels and visit at most 500,000 entries. Both SHALL stop after 20 seconds, and SHALL state in their result whenever a limit, an unreadable folder or the time limit made the result partial (proposed default PD-14).
10. THE `read_file` Tool SHALL read at most 64 KiB per call from a given offset (proposed default PD-14), SHALL tell the model the offset to continue from when the file has more, and SHALL return `binary file, <n> bytes` without content when the bytes read contain a NUL byte or are not valid UTF-8.
11. THE `search_text` Tool SHALL search at most 1 MiB of each file and 64 MiB per call, skip files whose first 8 KiB contain a NUL byte, return at most 200 matching lines of at most 200 characters, and count the returned text against the Turn's content budget and the Privacy record.
12. THE `create_file` Plan operation SHALL carry at most 64 KiB of text, SHALL use `WriteMode::CreateNew` so that no existing entry is replaced, and SHALL show its size on the Approval_Card.
13. WHILE entries are selected in the view, THE Panel SHALL show in the composer's context line the entry's name when one is selected, or `N selected` when several are, and pressing it SHALL list the selected entries with what happens to each when the message is sent and a button that removes the entry from the selection in the view as well.
14. WHEN a message is sent, THE Shell SHALL attach every selected file in view order, up to 8 files and 20 MiB together. A file is classified by its extension. A picture, PDF, audio or video file SHALL be attached only when the active model's catalog says it reads that kind, at most 10 MiB each. Any other file, including one with an unrecognised extension, SHALL be sent inline as text when its bytes are valid UTF-8 without a NUL, at most 256 KiB each and 512 KiB together, under a label that says its content is data. A type no provider reads, such as an archive or an office document, SHALL be reported as not supported. THE Shell SHALL refuse an unknown size, SHALL record each attached file in the Privacy list, and THE Panel SHALL show the same decision beside each selected entry, computed by the same function. A folder is read by path. A model whose abilities are unknown SHALL receive no picture, PDF, audio or video.
15. THE read Tools SHALL return metadata as text columns, SHALL give dates in UTC as `YYYY-MM-DD HH:MM`, and SHALL accept dates in the same form (`YYYY-MM-DD` or `YYYY-MM-DDTHH:MM`). THE Assistant_Host SHALL refuse a malformed date with a typed input error before the Shell runs it.
16. THE Shell SHALL keep the result of each `list_folder`, `stat`, `find` and `summarize` call of a Conversation (at most 12, each cut to 1,000 bytes, never a file's contents), and WHEN a Turn starts SHALL show each to the model as `unchanged` or `changed`. A result is `changed` when the change journal holds a later change at, inside or above its folder (a watcher event, or a Plan the assistant ran), when hidden entries are shown differently, or when the folder's modified time moved or the folder is gone. A `changed` result SHALL be shown as its call only, with no figures. Results SHALL be forgotten when the Conversation changes. THE Agents_Instructions SHALL tell the model to answer from an `unchanged` result and to check the exact files again before it proposes a Plan.
11. THE Assistant_Host SHALL offer no Tool that performs network access, and THE Provider_Client SHALL send requests only to the origin of the Active_Connection's base URL, refusing a redirect to another origin.
12. THE Tools SHALL take paths relative to the Scope_Folder, or absolute native paths for targets outside the Scope, and THE Shell SHALL build each `VfsPath` with the Engine's path rules, returning `InvalidPath` to the model for a path that does not parse.

### Requirement 16: Permission scope

**User Story:** As a user, I want the assistant limited to the folder I am in unless I allow more, so that it cannot wander through my disk.

#### Acceptance Criteria

1. THE Permission_Gate SHALL allow `ReadListing` and `ReadContents` requests whose target lies inside the Scope without an Approval_Card, except as criteria 4 and 5 state.
2. THE Permission_Gate SHALL decide whether a target lies inside the Scope by comparing normalised `VfsPath` components, so that a path containing a `..` component, or one that equals a sibling folder sharing a name prefix (`/a/b` against `/a/bc`), is outside.
3. WHEN a `ReadListing` or `ReadContents` request targets a path outside the Scope and no Grant covers it, THE Permission_Gate SHALL show an Approval_Card naming the path and the Capability, and SHALL run the request only after approval.
4. WHEN a `ReadContents` request targets an entry whose `Entry.kind` is `Symlink`, THE Permission_Gate SHALL treat the request as outside the Scope.
5. WHEN a `ReadContents` request targets an entry whose `Entry.hidden` is true, THE Permission_Gate SHALL require an Approval_Card unless a Grant covers it (proposed default PD-15).
6. THE Permission_Gate SHALL allow a `ModifyFiles` or `WritePlugin` operation only as part of an approved Plan or under a Grant of Requirement 18.
7. FOR ALL Scope_Folders and target paths, THE Permission_Gate SHALL classify a target as inside the Scope if and only if the Scope_Folder's components are a prefix of the target's normalised components (property).
8. WHEN the Permission_Gate refuses a request, THE Agent_Loop SHALL return the refusal to the model as the Tool result with the reason, and the Panel SHALL show the refusal in the Step.

### Requirement 17: Plans and Approval_Cards

**User Story:** As a user, I want every change proposed as one plan that I approve or deny as a whole, so that I see exactly what will happen before anything changes.

#### Acceptance Criteria

1. THE `propose_plan` Tool SHALL accept a list of at most 200 operations (proposed default PD-16), each one of: create folder, rename, move, copy, or move to Trash, with its source and target.
2. WHEN the model calls `propose_plan` and no Grant covers every operation, THE Panel SHALL show an Approval_Card listing every operation in Plan order, one line each, such as `Create folder Receipts`, `Move invoice.pdf → Receipts/`, `Rename a.txt → b.txt`, `Move old.log to Trash`.
3. THE Approval_Card SHALL offer `Approve`, `Approve for this session`, `Always for this folder` and `Deny` (proposed default PD-17).
4. WHEN the user approves an Approval_Card, THE Shell SHALL run exactly the operations the card lists, in the listed order, and nothing else.
5. FOR ALL Plans, THE set of operations the Shell runs after approval SHALL equal the set the Approval_Card listed, and an operation that was not listed SHALL never run (property).
6. WHEN the user denies an Approval_Card, THE Agent_Loop SHALL return `The user denied the plan` to the model as the Tool result and run none of its operations.
7. WHILE an Approval_Card waits for a decision, THE Agent_Loop SHALL pause the Turn, and `Stop` SHALL deny the card and end the Turn.
8. WHEN a Plan has been decided, THE Panel SHALL replace the card's buttons with the decision and, once the Plan has run, with each operation's outcome.
9. THE Approval_Card SHALL show a Plan's operations as the Permission_Gate parsed them, with paths shown relative to the Scope_Folder, and SHALL NOT show model-written text as an operation.
10. IF a Plan contains an operation outside the Scope, THEN THE Approval_Card SHALL mark that operation `Outside <Scope_Folder name>`, and `Always for this folder` SHALL grant only the Scope_Folder.
11. WHILE an Approval_Card waits for a decision, THE Panel SHALL draw it in a dock between the transcript and the composer, so that it is visible however far the transcript has scrolled, and SHALL leave a one-line note at its place in the transcript. THE dock SHALL list the answers in one column and the operations in a box of fixed maximum height that scrolls.
12. THE Panel SHALL show each operation by its verb and its path, so that a plan can be read at a glance, with the destination or new name on a second line, and SHALL show a count of operations per verb above the list.
13. WHILE focus is in the Panel, WHEN an Approval_Card opens, THE Panel SHALL give the card the keyboard. Up and Down SHALL move the highlight and wrap, Enter SHALL take the highlighted answer, and 1 to 4 SHALL take an answer directly. THE Panel SHALL NOT take the keyboard from the view, and a held Enter SHALL NOT answer twice.
14. WHEN a Plan has been decided, THE Panel SHALL show the proposal and the result as two separate parts, and SHALL carry the decision in the proposal's colour (light green for any approval, light red for a denial) instead of a line of text. THE result SHALL show how many operations succeeded, failed and did not run, and pressing it SHALL show every operation's outcome. THE proposal SHALL be collapsed to its title and verb counts and SHALL open to every row.
15. WHEN the user presses `Stop`, THE Turn SHALL end as stopped, without an error card, and a request left without a reply SHALL be marked to the model as abandoned and not pending.
16. THE Plan SHALL offer a `restore` operation that puts back an entry moved to the Trash, by the path it had, and SHALL NOT replace an entry already there. A Trash SHALL therefore be undoable through the same approval.

### Requirement 18: Grants

**User Story:** As a user, I want to allow repeated kinds of work once and revoke that later, so that routine tasks do not ask every time.

#### Acceptance Criteria

1. WHEN the user chooses `Approve for this session`, THE Permission_Gate SHALL record a Session_Grant for the card's Capabilities and the Scope_Folder, kept in memory until the app exits.
2. WHEN the user chooses `Always for this folder`, THE Permission_Gate SHALL record a Folder_Grant for the card's Capabilities and the Scope_Folder, and THE Shell SHALL store it in the Settings_File.
3. THE Permission_Gate SHALL apply a Grant to a request when the Grant's Capability matches and the request's every target lies inside the Grant's folder by the rule of Requirement 16.2.
4. WHEN a Plan runs under a Grant without an Approval_Card, THE Panel SHALL show a card listing the operations and stating `Approved by your grant for <folder>`.
5. THE Permission_Gate SHALL record no Grant for `WritePlugin`; each Plugin_Install SHALL be approved by its own Approval_Card with only `Approve` and `Deny` (proposed default PD-17).
6. WHEN a Grant is revoked in the Permissions section of Panel_Settings, THE Permission_Gate SHALL stop applying it from the next request, and THE Shell SHALL remove a revoked Folder_Grant from the Settings_File.
7. THE Permissions section SHALL list every Session_Grant and Folder_Grant with its folder, its Capabilities, and a `Revoke` button.

### Requirement 19: Untrusted content

**User Story:** As a user, I want file contents and model output treated as data, so that a malicious file cannot make the assistant change my files.

#### Acceptance Criteria

1. THE Permission_Gate SHALL decide every request from the Tool call's typed arguments, the Mode, the Scope and the Grants only, so that no text in a file, a Tool result or a model reply can approve a Plan, record a Grant, widen the Scope or change the Mode.
2. THE Agent_Loop SHALL pass file contents to the model inside Tool results only, never inside the Instruction_Set.
3. THE Panel SHALL accept an approval decision only from a user input event on the Approval_Card's controls.
4. FOR ALL scripted model replies and file contents, a Fake_Model Turn SHALL run no `ModifyFiles` or `WritePlugin` operation without a matching user approval event or Grant (property).

### Requirement 20: Privacy log

**User Story:** As a user, I want to see what file contents went to the provider, so that I know what left my computer.

#### Acceptance Criteria

1. WHEN a Tool result that carries file contents is sent to a Provider, THE Panel SHALL show in that Step the line `Sent <name> (<size>) to <Provider>`.
2. WHEN a Tool result that carries file contents is sent to a Provider, THE Assistant_Host SHALL add a Privacy_Log record with the time, the path, the byte count, the Connection label and the Conversation title.
3. THE Privacy section of Panel_Settings SHALL list the Privacy_Log records of the current app session, newest first, with the total bytes sent.
4. THE Assistant_Host SHALL keep the Privacy_Log in memory only and discard it when the app exits.

### Requirement 21: Tool log

**User Story:** As a user, I want a local record of every action the assistant took, so that I can check it later.

#### Acceptance Criteria

1. WHEN a Tool call ends, THE Assistant_Host SHALL append one line to the Tool_Log at `<Data_Directory>/tool-log.jsonl` with the time, the Conversation id, the Tool, its redacted arguments, the Permission_Gate decision, and the outcome, without file contents.
2. WHEN the Tool_Log exceeds 5 MiB, THE Assistant_Host SHALL rename it to `tool-log.1.jsonl`, replacing any older one, and start a new file (proposed default PD-18).
3. THE Assistant_Host SHALL write the Tool_Log on the Async_Runtime and SHALL continue the Turn when a write fails, showing one warning line in the transcript.

### Requirement 22: Turn budget and cancel

**User Story:** As a user, I want limits on how much one turn can do, so that a confused model cannot loop or run up costs.

#### Acceptance Criteria

1. THE Turn_Budget SHALL allow at most 32 Tool calls, 200,000 tokens of input and output together, and 512 KiB of file contents sent per Turn (proposed default PD-19).
2. WHEN a Turn reaches a Turn_Budget limit, THE Agent_Loop SHALL stop calling the model, end the Turn, and show an error card `This turn reached its limit of <limit>` with a `Continue` button that starts a new Turn with a fresh Turn_Budget.
3. WHEN a Provider reports no token usage, THE Agent_Loop SHALL count tokens as the character count divided by 4, rounded up.
4. THE Panel SHALL keep `Stop` available during every phase of a Turn, including while a Tool runs and while an Approval_Card waits.

### Requirement 23: Failure states

**User Story:** As a user, I want clear messages when something goes wrong with the provider, so that I know whether to retry, wait or fix my setup.

#### Acceptance Criteria

1. IF no Connection is active when the Panel opens, THEN THE Panel SHALL show the Empty_State (Requirement 6).
2. IF a Turn cannot reach the Provider host, THEN THE Panel SHALL show an error card `Can't reach <host>` with `Retry`.
3. IF the Provider answers HTTP 401 or 403 during a Turn, THEN THE Panel SHALL show an error card `The key for <label> was rejected or has expired` with `Edit connection`.
4. IF the Provider answers HTTP 429, THEN THE Panel SHALL show an error card `Rate limited by <Provider>` with `Retry`, and, when the response carries a `Retry-After` value, the text `Try again in <n> s`.
5. IF the Provider reports that the request exceeds the model's context window, THEN THE Panel SHALL show an error card `This chat is too long for <model>` with `New chat`.
6. IF the Provider reports that the model does not support tool calls, THEN THE Panel SHALL show an error card `<model> can't use tools. Choose another model.` with `Change model`.
7. WHEN a reply is cancelled with `Stop`, THE Panel SHALL mark the Message `Stopped` and show no error card (Requirement 11.6).
8. IF the provider stream fails after text has arrived, THEN THE Panel SHALL keep the partial text marked `Incomplete` and show an error card `<Provider> stopped responding: <short reason>` with `Retry`.
9. WHEN `Retry` is pressed on an error card, THE Agent_Loop SHALL resend the Conversation as it stands, including the user Message and every finished Step of the failed Turn and excluding the incomplete assistant text, and SHALL NOT repeat an operation that already ran.
10. THE Assistant_Host SHALL make no automatic retry of a failed provider request.
11. THE error cards SHALL contain no API_Key and no raw response body.

### Requirement 24: Plugin mode flow

**User Story:** As a user, I want to describe a view and get a working plugin in the view switcher, so that I can see my folder a new way without writing Lua.

#### Acceptance Criteria

1. WHILE the Mode is `Plugin`, WHEN the user describes a view, THE Agent_Loop SHALL let the model read the folder with the read Tools and then call `propose_plugin` with a plugin id, a name, a description, one entry per view (id and title), and the full text of every file to write.
2. THE `propose_plugin` Tool SHALL accept only these files: `plugin.toml`, `init.lua`, `README.md` and `views/<name>.lua`, at most 32 files and 256 KiB in total (proposed default PD-20).
3. IF the proposed plugin id breaks plugin.md §5.2 (`[a-z0-9-]`, at most 64 characters), equals the id of a plugin the Plugin_Runtime knows, or names an entry that already exists in the User_Plugin_Directory, THEN THE Agent_Loop SHALL return the reason to the model without showing an Approval_Card.
4. WHEN `propose_plugin` passes criteria 2 and 3, THE Panel SHALL show an Approval_Card titled `Install plugin <id>` listing the target folder `<User_Plugin_Directory>/<id>/`, every file with its size, each view's title, and the line `Morph may rewrite these files up to 3 times to fix load errors`, where each file line expands to show its text read-only.
5. WHEN the Plugin_Install card is approved, THE Shell SHALL create `<User_Plugin_Directory>/<id>/` and its `views/` folder with `Vfs::create_dir`, creating the User_Plugin_Directory first when it does not exist, and write each file with the capability of Requirement 25.
6. THE Permission_Gate SHALL allow a `WritePlugin` write only to a path inside `<User_Plugin_Directory>/<id>/` for the id of the approved card, and SHALL refuse every other target.
7. WHEN the files are written, THE Shell SHALL add the plugin to the Plugin_Runtime with the capability of Requirement 26 and wait for its load result.
8. WHEN the plugin loads and registers at least one view, THE Panel SHALL show a success card `Plugin <id> installed` listing its views, with a `Switch to this view` button per view that is offered for the Location.
9. WHEN `Switch to this view` is pressed, THE Shell SHALL call `Runtime::choose_view` for that view's address, as for a `SwitchView` Host_Request (app-shell Requirement 11.2).
10. WHERE a view of the installed plugin scores 0 for the Location, THE success card SHALL show that view without the button and with the text `Not offered for this folder`.
11. IF the manifest fails validation, or the plugin fails to load, or it registers no view, THEN THE Agent_Loop SHALL send the Plugin_Host diagnostics for that plugin to the model as the Tool result and let the model call `propose_plugin` again for the same id as a Repair_Attempt, which rewrites the files in `<User_Plugin_Directory>/<id>/` without a new Approval_Card.
12. THE Agent_Loop SHALL allow at most 3 Repair_Attempts per Plugin_Install (proposed default PD-21); IF the plugin still fails after the last attempt, THEN THE Panel SHALL show an error card with the diagnostics and the path of the plugin folder, and leave the files in place.
13. THE plugin Steps, including writes, loads and Repair_Attempts, SHALL collapse into the Step_Summary of Requirement 12.
14. THE Shell SHALL load a generated plugin with the same sandbox, budgets and API as every other plugin (plugin.md §11, §12, §14).
15. WHILE the Mode is `Plugin` and the view on screen belongs to a plugin installed in this Conversation, WHEN that view shows the failure state of view.md §5.2, THE Panel SHALL offer `Send diagnostics to the assistant`, which starts a Turn carrying those diagnostics, counted as a Repair_Attempt of that Plugin_Install.
16. THE Agent_Loop SHALL NOT change a plugin that was not installed in the open Conversation, and SHALL NOT write into `plugins/` of the Repository or a bundled plugin directory.

### Requirement 25: Engine file-write capability

**User Story:** As the Shell, I want to write a plugin file through the Engine, so that the assistant's writes follow the same rules as every other change.

#### Acceptance Criteria

1. THE `engine-core` crate SHALL add to `Vfs` a method that writes bytes to a regular file named `name` inside `parent`, with a write mode of `CreateNew` or `Replace`, and a default implementation returning `Unsupported { operation: "write_file" }` (OD-1).
2. WHEN the mode is `CreateNew`, THE Engine SHALL create the file only if no entry of that name exists, and SHALL return `AlreadyExists` otherwise without changing anything.
3. WHEN the mode is `Replace`, THE Engine SHALL write the bytes to a temporary file in `parent` and rename it over the target, so that a reader sees the old or the new contents and never a partial file. IF the target is a folder or a link, THEN THE Engine SHALL refuse the write with a typed `EngineError` and leave the target unchanged.
4. THE Engine SHALL apply the name rules of engine.md §5.7 to `name` before any filesystem call and SHALL refuse a write larger than 1 MiB with `TooLarge` (proposed default PD-20).
5. THE Engine SHALL follow no link when it writes, and SHALL return the written file's `Entry`.
6. THE contract suite SHALL cover criteria 2 to 5 against `LocalFs` over the Linux platform, the Windows platform, and the Fake_Provider.
7. THE Shell SHALL use `Replace` only for a Repair_Attempt inside the plugin folder that the same Plugin_Install created, and `CreateNew` for every first write.

### Requirement 26: Adding a plugin at runtime

**User Story:** As the Shell, I want to load one new plugin into the running Plugin_Runtime, so that a generated plugin appears without a restart.

#### Acceptance Criteria

1. THE Plugin_Host SHALL provide a public function that discovers and validates one plugin directory, performing its blocking filesystem reads off the UI_Thread with the read bounds of app-shell Requirement 14, and returns either a prepared plugin or the manifest diagnostics.
2. THE Plugin_Runtime SHALL provide a public Location_API method that adds a prepared plugin: it registers the plugin, spawns its Plugin_Worker, sends `Load`, and returns without waiting for the load, performing no filesystem call and no blocking wait.
3. WHEN the added plugin's load completes, THE Plugin_Runtime SHALL report the load result through Responses and `Runtime::observe`, together with the plugin's registered views or its diagnostics.
4. WHEN the added plugin loads while a Location_Session is open, THE Plugin_Runtime SHALL run `matches` for its views on the open Location and report the updated offered list with a `LocationEvent::ViewChosen` whose active view is unchanged, so that the Shell refreshes the view switcher through app-shell Requirement 10.5.
5. IF the prepared plugin's id equals the id of a plugin loaded at start or of a plugin currently `Loaded`, THEN THE Plugin_Runtime SHALL refuse it with a duplicate-id error.
6. WHEN the prepared plugin's id equals the id of a plugin added at runtime whose status is `Failed`, THE Plugin_Runtime SHALL stop that plugin's worker and replace it with the new one, so that a Repair_Attempt can load corrected files, including a changed manifest.
7. THE Plugin_Runtime SHALL apply to an added plugin the same sandbox, budgets, diagnostics, reload and shutdown behaviour as to a plugin found at start, and `Runtime::shutdown_with_deadline` SHALL include its worker.
8. THE Plugin_Host SHALL cover criteria 1 to 7 with tests in `crates/plugin-host/tests/`, including a test that a view of an added plugin appears in `Runtime::offered_views` for the open Location without a restart.
9. WHEN the Shell restarts, THE Plugin_Host SHALL find a plugin added at runtime through normal discovery of the User_Plugin_Directory.

### Requirement 27: Chat history

**User Story:** As a user, I want my chats saved on this computer and listed in the panel, so that I can return to them, and I want to delete them when I like.

#### Acceptance Criteria

1. THE Chat_Store SHALL save each Conversation as one Chat_File `<Chats_Directory>/<conversation-id>.json`, written on the Async_Runtime to a temporary file that is renamed over the target.
2. WHEN a Turn ends, a Plan is decided, a Conversation is renamed, or New chat is pressed, THE Shell SHALL save the open Conversation.
3. THE Chat_File SHALL hold the Messages, the Steps with their labels, inputs, outputs, Reasoning_Text and errors, the Plan decisions, the error cards, the Mode, the title and the times.
4. THE Chat_Store SHALL save no copy of file contents read by a Tool, replacing each such output with a note such as `read notes.md (1.2 KiB)`.
5. THE Chat_Store SHALL pass every text through the Redactor before it saves it.
6. THE History screen SHALL list the saved Conversations newest first, each with its title, its Mode and its last-change time, with `Open`, `Rename` and `Delete` per row and `Clear all` at the bottom.
7. THE Shell SHALL set a new Conversation's title from its first user Message, cut to 60 characters at a word boundary.
8. WHEN `Delete` or `Clear all` is pressed, THE Panel SHALL ask for confirmation, and WHEN confirmed, THE Chat_Store SHALL delete the Chat_File or every Chat_File in the Chats_Directory.
9. FOR ALL Conversations, saving and then loading the Chat_File SHALL return a Conversation equal to the redacted, content-free form of criteria 4 and 5 (round-trip property).
10. IF a Chat_File cannot be parsed, THEN THE History screen SHALL list it as `Damaged chat` with `Delete` only, and the other Chat_Files SHALL load.
11. THE Shell SHALL take the Data_Directory as a startup parameter `--data-dir` that defaults to the location in the Glossary, and every test SHALL pass a temporary directory.
12. THE Chat_Store SHALL store nothing outside the Data_Directory and send no Conversation to any service other than the Active_Connection's Provider during a Turn.

### Requirement 28: Redaction

**User Story:** As a user, I want secrets scrubbed from everything Morph saves or logs, so that a key I paste by mistake does not end up on disk.

#### Acceptance Criteria

1. THE Redactor SHALL replace with `[redacted]` every occurrence of the API_Key of each saved Connection and every substring matching the key formats of the supported Providers (for example `sk-`, `sk-ant-`, `sk-or-`, `gsk_`, `xai-` and `AIza` prefixes followed by key characters).
2. THE Assistant_Host SHALL use the `rig` `redact` module where it covers a case, behind the Redactor, and the Redactor SHALL apply criterion 1 in every case.
3. THE Shell SHALL pass every Chat_File text, every Tool_Log line and every log line of the Assistant_Host through the Redactor.
4. FOR ALL texts and keys of at least 16 characters, THE Redactor's output SHALL contain no occurrence of the key, and redacting the output again SHALL return it unchanged (property: completeness and idempotence).

### Requirement 29: Providers

**User Story:** As a maintainer, I want all providers behind one trait with a deterministic fake, so that the loop is testable without network and a library upgrade stays local.

#### Acceptance Criteria

1. THE Assistant_Host SHALL implement the Provider_Client trait for every Provider of Requirement 7.2, using the OpenAI-compatible client with the configured base URL for LM Studio and Custom.
2. THE Assistant_Host SHALL implement the Fake_Model, and every Agent_Loop test SHALL use it, so that no test makes a network call.
3. THE Provider_Client SHALL report text chunks, Reasoning_Text chunks, Tool calls, token usage and typed errors that distinguish the failures of Requirement 23.
4. THE Provider_Client SHALL treat API keys as the only credential; OAuth sign-in is out of scope (D-9).

### Requirement 30: Settings

**User Story:** As a user, I want my panel layout, connections and grants remembered, so that the assistant is set up the next time I start Morph.

#### Acceptance Criteria

1. THE Settings_File SHALL gain an `assistant` table holding the Panel open state, the Panel width, the Connections without API_Keys, the Active_Connection id and the Folder_Grants.
2. THE Settings_File parser SHALL fill a missing `assistant` table or field from the defaults (Panel closed, width 380 px, no Connection, no Grant) and ignore unknown keys, as app-shell Requirement 23.10 does.
3. THE Shell SHALL write only values the settings types accept, clamping the Panel width to 300–640 px.
4. FOR ALL valid settings values including the `assistant` table, parsing the printed Settings_File SHALL return the same settings (round-trip property, extending app-shell Requirement 23.9).

### Requirement 31: Responsiveness

**User Story:** As a user, I want the window to stay responsive while the assistant works, so that a slow provider never freezes Morph.

#### Acceptance Criteria

1. THE Shell SHALL run every provider request, Tool, Key_Store access, Chat_Store read and write, Tool_Log write and User_Instructions read on the Async_Runtime or another thread, and none on the UI_Thread.
2. THE Update_Function SHALL exchange messages with the Assistant_Host only through channels, and SHALL hold no lock that the Assistant_Host holds across an await.
3. THE E2E_Suite of the app-shell spec SHALL gain an assistant scenario with the Fake_Model that runs a Turn with a Plan and a Plugin_Install under the Recording_Vfs, failing when a `Vfs` call runs on the thread that drives the Update_Function.

### Requirement 32: Coordination with MOR-26

**User Story:** As a maintainer merging two parallel branches, I want MOR-27's edits to shared files small and isolated, so that the merge with MOR-26 is easy.

#### Acceptance Criteria

1. THE Frame SHALL keep the Panel's drawing, messages and state in `crates/view-host/src/frame/assistant/`, and SHALL limit changes to shared frame files to one hook each in `frame/ui.rs` (layout), `frame/state.rs` (one `Panel_State` field), `frame/toolbar.rs` (the toggle control), `frame/keymap.rs` (the shortcut) and `frame/message.rs` (one wrapping message variant).
2. THE Shell SHALL keep the assistant wiring in its own module of `crates/app/src/`, and SHALL limit changes to the view-switcher refresh path to the call that handles the load result of Requirement 26.
3. THE implementation SHALL NOT modify files under `plugins/`; it reads `plugins/default-explorer/` only as the source of the worked example in the Plugin_Skills.
4. THE implementation SHALL add the assistant to the README in its own section and SHALL NOT edit the README's "Project status", which MOR-26 owns.
5. THE design document SHALL list the overlap risks with MOR-26: the view-switcher and Session_View_Choice path in the Shell, the `Views` Host_Update, and the documents `view.md`, `plugin.md` and README.

### Requirement 33: Tests and quality gates

**User Story:** As a maintainer, I want the invariants of the assistant tested by properties and the full gate passing on both platforms, so that the merge is safe.

#### Acceptance Criteria

1. THE Repository SHALL contain property tests for: the scope rule (Requirement 16.7), Plan approval covering exactly the listed operations (17.5), untrusted content (19.4), the Panel width function (4.8), the Markdown round trip and parser totality (13.4, 13.5), redaction (28.4), the Chat_File round trip (27.9) and the settings round trip (30.4).
2. THE Repository SHALL contain Agent_Loop tests with the Fake_Model for streaming, Stop, each failure state of Requirement 23, Turn_Budget limits, Repair_Attempts and the attempt limit.
3. THE Repository SHALL contain `view-host` tests for the Panel_Screen transitions of Requirements 6, 7 and 9, driven by messages without a window.
4. THE tests SHALL sort entries before every assertion and rely on no OS enumeration order.
5. WHEN the story is declared done, THE Quality_Gates SHALL pass on Linux and on the Windows_Machine or, as fallback, the Windows_VM, with the observed results reported.
6. THE Assistant_Host SHALL contain no `unwrap()` or `expect()` on provider responses, file contents, Tool arguments or user input, and SHALL return typed errors at its public boundary.
7. THE manual test on Linux, connecting a local or hosted Provider, running an Assist Plan and installing a plugin that then appears in the view switcher, SHALL record its result in the Jira story.

## Out of Scope

- Choosing or billing the model provider (ticket).
- Editing generated plugin source inside the window (ticket). Viewing it read-only in the Approval_Card is in scope.
- Changing a plugin that a previous Conversation installed, or any bundled plugin.
- OAuth sign-in. API keys only. Rig already ships ChatGPT and Copilot sign-in, and OpenRouter offers an OAuth PKCE flow that returns a plain API key, so OAuth is a cheap later addition. Anthropic has blocked third-party use of Claude subscription OAuth since 2026-04-04.
- ACP (Agent Client Protocol) external agents.
- Any cloud storage or sync of chats, keys or settings.
- A permanent-delete Tool, now or later.
- Network access by Tools, and web search.
- Image input, voice and attachments other than files of the Location read through Tools.
- Visual polish of the Panel beyond token styling (later UI-refinement work).
- Plugins calling the assistant or drawing in the Panel.

## Decisions

Settled decisions come from the discussion with the user (D-n). Open decisions are resolved in the design (OD-n). Proposed defaults (PD-n) are values this document chose; each is open to review.

### Settled

| ID | Decision | Rationale |
|---|---|---|
| D-1 | The Panel is host-owned, docked right, and takes width from the view area | Plugins own only the view area (plugin.md D1) |
| D-2 | New crate `ai-host` at the level of `plugin-host`; Panel UI in `view-host/frame/assistant/`; transcript types in `view-model` | `structure.md`: one responsibility per crate, dependencies point inward |
| D-3 | The minimum window stays 900 × 560; the Panel docks while the view area keeps 320 px and overlays the view area below that | Raising the minimum would break view.md §4 for small screens; an overlay keeps the Panel usable at the minimum, where 900 − 360 (widest sidebar) − 300 (narrowest Panel) leaves only 240 px |
| D-4 | `rig-core =0.47.1` (features `reqwest`, `rustls`) and `rig-agent =0.47.1`, behind Morph's own Provider_Client trait | Verified on crates.io 2026-11-30; upgrades touch one module |
| D-5 | Tools act only through the Engine; no permanent delete Tool | Same safety rules as user actions |
| D-6 | No Connection by default; the app runs normally without one | Judges have no keys |
| D-7 | API keys in the OS keychain only; provider, model and base URL in the Settings_File | Keys never on disk in plain text |
| D-8 | Modes are named `Assist` and `Plugin`; plugin writes only in Plugin mode and only into `<User_Plugin_Directory>/<new-id>/` | Plugin writes happen only when asked for |
| D-9 | API keys only, no OAuth | See Out of Scope |
| D-10 | Instructions compiled into the binary; Tool schemas generated from code | Installed builds work without the Repository |
| D-11 | Chats saved locally, one file per chat, without file contents | Nothing to the cloud; no second copy of user files |
| D-12 | Rig 0.47's loss of JSON key order is acceptable | Tool arguments parse into typed structs; Morph's own files serialise with serde in field order; determinism is tested (2.10) |

### Open

| ID | Question | Options | Affects |
|---|---|---|---|
| OD-1 | Shape of the engine write capability | A: one `Vfs::write_file(parent, name, bytes, mode)` method. B: `create_file` (create-new only) plus a separate `replace_file`. Either way `engine-core` first, then providers, with contract tests | 25 |
| OD-2 | Keychain access | A: the `keyring` crate (check crates.io for the current version and its Secret Service and Credential Manager backends). B: direct platform APIs in the Shell | 8 |
| OD-3 | Where the Markdown_Parser lives | A: hand-written in `view-model` (no new dependency, keeps 2.5). B: a parser crate in `view-host` that converts into the `view-model` Markdown_Doc | 13 |
| OD-4 | How the Assistant_Host reaches the Engine and the Operation_Queue | A: a tool-environment trait in `ai-host` that the Shell implements over `Vfs` and the Operation_Queue. B: `ai-host` calls `Vfs` directly for reads and asks the Shell only for Plans | 15, 31 |
| OD-5 | How the added plugin's load result reaches the Shell | A: a new `Response` variant. B: a `LocationEvent` returned by `Runtime::observe` | 26 |

### Proposed defaults

| ID | Value | Used in | Rationale |
|---|---|---|---|
| PD-1 | Icon `assistant` = Tabler `sparkles` | 3.3 | The common visual cue for AI features; the set has no AI icon |
| PD-2 | Panel width default 380 px, min 300, max 640 | 4.1 | 300 px fits the header controls and an Approval_Card line; 640 px leaves the view area room in a 1200 px default window |
| PD-3 | The view area keeps at least 320 px while the Panel docks | 4.5–4.7 | Enough for the details view's name column and one other |
| PD-4 | Shortcut Ctrl+Shift+A, fires in text fields, no repeat | 5.1 | Unbound in view.md §4.7; "A" for Assistant; frame-wide like Ctrl+L |
| PD-5 | Base URLs: Ollama `http://localhost:11434`, LM Studio `http://localhost:1234/v1`, Custom empty | 7.4 | The servers' documented defaults |
| PD-6 | Connection test timeout 15 s | 7.7 | Long enough for a cold local model server, short enough to fail visibly |
| PD-7 | Without a Secret Service on Linux, keep the key in memory for the session only | 8.3 | Never writes a key to disk; the user is told before saving |
| PD-8 | Real keychain tests only with `MORPH_KEYCHAIN_TESTS=1` | 8.9 | Keychain tests can prompt for an unlock, as the Recycle Bin tests can open a dialog |
| PD-9 | Context sent per Turn: Location display path, Mode, platform, at most 50 selected names | 9.6 | Names only; contents only through Tools, which the Privacy_Log records |
| PD-10 | Changing the Mode in a non-empty chat starts a new chat | 10.4 | Each Conversation has one Mode, so History can show it and the Permission_Gate never mixes Capabilities |
| PD-11 | Markdown_Subset: headings 1–3, paragraphs, bold, italic, inline code, fenced code, bullet and numbered lists nested to 3, links, tables up to 8 × 50 | 13.1 | The proposal from discussion, with limits so a reply cannot produce a huge table |
| PD-12 | User_Instructions at `<Config_Directory>/assistant/instructions.md`, at most 16 KiB | 14.6 | Beside the settings; a bound keeps it from crowding out the context |
| PD-13 | An approved Plan stops at its first failed operation | 15.6 | Later operations often depend on earlier ones (create a folder, then move into it) |
| PD-14 | `list_folder` scans 20,000 entries and returns pages of at most 1,000; `find` 8 levels, 100,000 entries visited, 500 returned; `summarize` 32 levels, 500,000 entries, 20 s; `read_file` 64 KiB per call | 15.8–15.10 | Fits common folders while bounding what one call can send |
| PD-15 | Reading a hidden file's contents needs approval | 16.5 | Dotfiles such as `.env` often hold secrets |
| PD-16 | At most 200 operations per Plan | 17.1 | One card stays reviewable |
| PD-17 | Card buttons: `Approve`, `Approve for this session`, `Always for this folder`, `Deny`; Plugin_Install cards only `Approve` and `Deny` | 17.3, 18.5 | The three approval levels from discussion; every plugin install is reviewed |
| PD-18 | Tool_Log rotates at 5 MiB, one old file kept | 21.2 | Bounded disk use |
| PD-19 | Turn_Budget: 32 Tool calls, 200,000 tokens, 512 KiB of file contents | 22.1 | Enough for a Plugin_Install with repairs; bounds a looping model |
| PD-20 | Plugin files: `plugin.toml`, `init.lua`, `README.md`, `views/*.lua`; at most 32 files, 256 KiB total, 1 MiB per write | 24.2, 25.4 | The plugin.md §5.1 layout; generous for a Lua view |
| PD-21 | At most 3 Repair_Attempts per Plugin_Install | 24.12 | Most load errors are fixed in one or two attempts; bounds cost |
