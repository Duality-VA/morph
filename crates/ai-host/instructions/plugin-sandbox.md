# Plugin sandbox

Plugins run in a Lua sandbox owned by `plugin-host`. The assistant writes code
that must obey the same rules as every other plugin; a generated plugin gets no
extra capability, budget or API.

## What a plugin may do

- Read files through `fs.read` and list folders through `fs.list`. Both are
  bounded; the host decides the maximum and the plugin cannot raise it.
- Build views with `ui.*`, format values with `fmt.*`, and write diagnostics
  with `log.*`.
- Navigate or open through `host.open`, and replace the selection through
  `host.select`.
- Require modules inside its own directory only: `require("views.cards")`.
  `..`, absolute paths and C modules are refused.

## What a plugin cannot do

- Open a socket, start a process, read the environment or touch the clock.
- Call the assistant, the Shell or another plugin's state.
- Draw outside the view area or replace the frame.
- Read a file whose size exceeds the host's bounded read, or follow a link the
  host refuses.
- Use `os`, `io`, `package` or the unsandboxed standard library.

## Budgets and failures

Each call has a time and memory budget. A plugin that exceeds one is stopped
with a diagnostic; other plugins keep running. Every Lua error becomes a typed
diagnostic and never panics the host.

## Reload and repair

The Shell may replace the files of a plugin it installed in the open
Conversation. A failed load returns diagnostics, which the assistant can use
for a bounded repair: at most three rewrites after the approved write. Writes
use CreateNew first and Replace only for a repair of the same install, and they
never leave the approved plugin root.
