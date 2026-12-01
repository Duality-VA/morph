# Plugin mode — CP1

This page records what Checkpoint CP1 of `.kiro/specs/plugin-mode` delivers,
how to try it, and the known limitations that later checkpoints remove.

## What works

- Plugin mode offers the seven read Tools and the 22 project Tools instead of
  `propose_plugin`. Schemas come from the Rust argument types; every project
  result is cut to 4 KiB.
- A project is a Draft under `<Data_Directory>/plugin-drafts/<id>/`. The model
  can create one from a Starter (`table`, `tree`, `grid`, `cards`, `blank`),
  open a `Yours`/`Generated` plugin, or fork any plugin.
- Draft files can be listed, read in line ranges, written, patched with exact
  `search`/`replace` edits, renamed, deleted and have `name`, `version` and
  `description` changed. Every Draft path is confined to the Draft_Directory.
- Every edit reloads a Draft_Plugin in the Plugin_Runtime beside its
  Saved_Plugin and answers an Edit_Report with the reload outcome, up to ten
  Structured_Diagnostics and a Preview_Summary of the view.
- `validate_plugin`, `preview_render` and `test_scraper` run in a one-shot
  Preview_Worker, never on the worker that draws the view area.
- `save_plugin` asks once. The card lists the folder and each added, changed
  and removed file. On approval the Shell writes the Saved_Plugin, replaces the
  loaded plugin without a restart, and restores the installed views.
- Project_Events are stored in the Conversation and the Chat_File, with their
  read-only diffs redacted.
- The API_Reference is on demand: `api_reference(topic)` returns one of the
  compiled Markdown topics, and the workflow and summary sent with every
  Plugin-mode request stay within 8 KiB.

## Try it

1. Open a folder with some files and switch to Plugin mode.
2. Ask for a view; the model creates a project from a Starter and edits the
   Draft.
3. Watch the view area: the Draft_Plugin's views are offered with a `Draft`
   mark, including views that score zero for the folder.
4. Ask the model to save, or press Save. Approve the card once; the views switch
   to the Saved_Plugin without a restart.

## Known limitations at CP1

- The Draft_Reload window is 250 ms, but one edit response that contains several
  Edit_Tools relies on the Fake_Model's look-ahead for `batch.last`; a real
  provider marks only the last edit as far as its adapter can tell.
- `validate_plugin` proves the Draft through a Load (syntax and requires) and
  does not yet pre-compile every Lua file separately.
- `test_scraper` reports the `wants` answer and validated fields but not the
  per-field drop reasons or the run time yet.
- Revert is implemented as a Shell helper; the Panel control that calls it
  arrives with the project header (CP2).
- The CP1 end-to-end scenario and the write-confinement and draft-lifecycle
  property tests are still to be written (tasks 1.42, 1.43 and 1.45).

## Where the code lives

- `crates/ai-host/src/tools/project/` — argument types, ids and paths, patch
  algorithm, result rendering, tool registry.
- `crates/ai-host/src/project.rs` — the project policy types the Shell fills.
- `crates/plugin-host/src/{draft,preview,limits}.rs` — the draft slot, the
  Preview_Worker and the enforced limits.
- `crates/app/src/assistant/project/` — the Shell's project state, confined
  Draft IO, Project_Store, content hash, manifest editor, Starters, Project
  Events and the project Tools.
