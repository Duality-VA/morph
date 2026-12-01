# Property-test evidence

Requirement 30 asks for at least one property test from MOR-17 to MOR-25 that failed
on a defect the existing unit tests had missed, or an explicit statement that none
was found. This page records one confirmed case and lists every other regression seed
in the repository as unconfirmed, with the reason.

The evidence was gathered by reading the committed `proptest` regression files, the
commit history, and the story specifications, all read-only. No temporary worktree or
replay was created: the pre-fix source was read straight from the parent commit, which
is enough for the pure function below.

## Named case: scrape progress counted a rejoining entry twice

| Item | Value |
|---|---|
| Story | MOR-21 (plugin rendering, actions and scrapers) |
| Test file | `crates/plugin-host/src/scrape/job.rs` (unit-test module) |
| Test name | `each_candidate_appears_in_one_batch` — `// Feature: plugin-render-actions-scrapers, Property 8: Scrape batches cover each candidate at most once` |
| Shrunk failing input | `snapshots = [[10], [], [10]]` |
| Defect | `ScrapeJob` kept `done` and `total` as mutable `i64` counters. `sync` dropped a departed candidate from the queue and the considered set, but left `counted`, `wanted`, and both counters untouched. When the same entry left Data and rejoined, its second settled batch incremented `done` again while `total` still held the first count, so the property `done <= total` failed with `done = 2`, `total = 1`. |
| Fixing commit | `793279b43bd227a395d40284a5e68a7ef7f488f2` — `MOR-21: fix the PR-13 review findings` (2026-11-27) |
| Unit tests that existed then | `batches_are_at_most_25_and_each_id_once`, `no_batch_before_start_or_while_a_render_or_update_is_outstanding`, `remove_drops_queued_candidates_and_rescrape_requeues_one` (in `crates/plugin-host/src/scrape/job.rs` at `793279b^`) |
| Evidence sources | Committed regression file, commit history, and a MOR-21 spec note |

### What the test asserted

The property drives `ScrapeJob` through a sequence of Data snapshots, sends every
batch it returns, and asserts that each candidate appears once, is still in Data, and
that `job.progress().done <= job.progress().total`. The shrunk input starts with the
entry `e10`, empties Data, then brings `e10` back. Requirement 19.9 says an entry that
rejoins Data is treated as a new entry, so the job must be able to scrape it again
while keeping `done <= total`. This describes the rewritten test; the pre-fix property
used `adds`/`removals` and did not assert the counters.

### Why the defect was real

At `793279b^`, `ScrapeJob` declared `done: i64` and `total: i64`. `next_batch` added
one to `total` only for a wanted candidate that was not yet in `counted`, and
`apply` added one to `done` for every settled wanted result. `sync` retained only
`queue` and `considered` against the new snapshot; it never removed the entry from
`counted` or `wanted` and never adjusted the counters. Walking the shrunk input:

1. Snapshot `[10]`: the first batch is applied as `wants = true`, so
   `total = 1` and `done = 1`.
2. Snapshot `[]`: the entry leaves the queue, but `counted` still holds it and the
   counters are unchanged at `done = 1`, `total = 1`.
3. Snapshot `[10]`: the entry is queued again, the batch is applied as settled and
   wanted, and `done` becomes `2` while `total` stays `1`. The assertion failed.

The fix in `793279b` removed the `done`/`total` counters, added `settled`, and made
`progress()` report the lengths of `counted` and `settled`, with `sync` retaining both
sets against the current snapshot. Its message records the rule: "done/total track the
sets an entry leaves with". The same commit added the unit test
`done_never_exceeds_total_across_sync_and_rescrape`, which covers the leave-and-rejoin
case without `proptest`.

### Evidence trail

- `crates/plugin-host/proptest-regressions/scrape/job.txt` holds the regression line:
  `# shrinks to snapshots = [[10], [], [10]]`. The file was added by the fixing commit
  itself, after the rewritten property test failed during that change.
- `git show 793279b^:crates/plugin-host/src/scrape/job.rs` shows the counter-based
  implementation and the three unit tests listed above.
- `git show 793279b -- crates/plugin-host/src/scrape/job.rs` shows the counter removal,
  the set-based `progress()`, the `sync` retention, and the new
  `done_never_exceeds_total_across_sync_and_rescrape` test.
- `.kiro/specs/plugin-render-actions-scrapers/tasks.md`, in the MOR-21 fix list,
  records that "`done` and `total` come from the same sets an entry leaves with, so
  `done ≤ total` always (R21.5, R21.8)".

The unit tests that existed before the fix did not assert the progress counters when
an entry leaves and rejoins Data: they covered batch size and uniqueness, the
outstanding-batch gate, and rescrape after removal. That is the gap the property test
closed.

## Candidates that remain unconfirmed

These regression files are committed but do not yield a confirmable defect, so none of
them is used as the named case.

| Regression file | Shrunk input | Why it is unconfirmed |
|---|---|---|
| `crates/view-model/proptest-regressions/group.txt` | `displayed = [3], groups = [Group { id: "g0", title: "g0", ids: [SessionId("3"), SessionId("3")] }]` | The file was added by `1842ee1` (MOR-23), the same commit that added `group.rs`. No later commit changes the corresponding code, and no spec note names a defect or a fix, so the failing version is not in the history. |
| `crates/plugin-host/proptest-regressions/delivery.txt` | `host = false, action_type = "", instance_valid = false, render_matches = false, size = 0, in_session = false, has_update = false, withheld = false` | Added by the broad fix commit `793279b`, which also narrowed the generator from `[a-z.]{0,10}` to `[a-z.]{1,10}` and rewrote the assertions. The seed's empty action type cannot be generated by the new test, so it is not possible to tell whether the failure was a product defect or a defect in the property model. |
| `crates/view-host/proptest-regressions/template/display.txt` | `entries = [], children = [], group_ids = [], grouped = true, kind = Table` | Added by `1842ee1`, the commit that added the display code. No separate fix commit and no spec note identify a defect. |
| `crates/view-model/proptest-regressions/format.txt` | `bytes = 1000` | The view-frame spec notes call the case closed and say it "now passes", but the same commit (`d6d8eec`) added the formatter and a unit test that already asserted `1_000 -> "1.0 kB"`. The remaining failure was in the property's reference model at the unit boundary, not a product defect the unit tests missed. |
| `crates/engine-fs-local/proptest-regressions/error.txt` | `kind = CrossesDevices, msg = "", with_message = false` | Added by `a84915e` (MOR-17), the commit that added the error mapping. No later fix to `error.rs` and no spec note identify a defect. |
| `crates/app/tests/proptest-regressions/prop_filters.txt` | `operations = []` | Moved here by MOR-25 (`5f0563f`); that commit describes a store/plugin-data divergence, but no seed-to-fix link is recorded, so it is not used as the named case. |
| `crates/engine-fs-local/tests/operations_properties.proptest-regressions` | two seeds (`name = "a.", is_dir = false, taken_variants = []` and a `nodes = [Node { … }]` seed) | Added by `a84915e` (MOR-17), the commit that added the property; no later fix or spec note identifies a defect. |
| `crates/engine-fs-local/tests/watch_properties.proptest-regressions` | `capacity = 1, burst = 1` | Added by `d409e76` (MOR-15); no separate fix commit or spec note identifies a defect. |

MOR-25 moved the application filter seed (`5f0563f`) but no MOR-25 seed identifies a
defect, so it offers no shrunk input that could be named.

Conclusion: one case is confirmed (the `ScrapeJob` progress counters above); all other
committed regression seeds remain unconfirmed and are not used as a named case.

## MOR-27 property tests added with the test fixtures

The new properties cover: sorting a folder listing without losing or duplicating
an entry (`crates/app/src/assistant/read_tools.rs`), `summarize` totals equalling
the sum of its groups (same file), a wildcard-free `name_matches` equalling
`contains` (`crates/ai-host/src/tools/read.rs`), provider messages never putting
two user turns together (`crates/ai-host/tests/agent_retry.rs`), control
characters being flattened in context names and results
(`crates/ai-host/tests/instructions_policy.rs`), and the files the shell sends
equalling the files the panel marks attached
(`crates/app/src/assistant/update.rs`). **None of these caught a product defect**;
one early failure was in the property's own byte-count parser and was fixed in
the test. No `proptest-regressions` file was committed for them.

Two defects were found by ordinary tests while adding this coverage, not by a
property test, so they are recorded here only for completeness: a reused
`DecisionId` let a new open card replace an earlier turn's card, and the same
open card was delivered twice (once as a turn event, once with the approval
request). The reducer now appends a genuinely new open card, keeps one copy of
an identical duplicate, and lets a decided update replace its own card
(`crates/view-host/src/frame/assistant/reduce.rs`).
