# Design note — reading a link's on-disk name

Feature: engine-platform-windows, MOR-14 item B (Windows Requirement 14.1)

**Status: approved (option 1) and implemented in MOR-14.**

## The problem in plain terms

The engine builds an entry's identity from the path the operating system says is
real, not from the path the caller typed. That is what makes `C:\Reports\Q3.TXT`
and `c:\reports\q3.txt` one entry.

A symbolic link or junction does not get that treatment yet. If the engine
resolved the link's path, it would land on the link's *target*, and the link
would inherit the target's identity. So the engine resolves only the link's
parent folder and appends the final component **as typed**. Two spellings of one
link therefore get two ids, and `stat` reports the typed spelling as
`display_name`.

The missing piece is the link's own final component **as stored on disk** — the
"on-disk name" — read without following the link. The current SPI has no way to
return it. Requirement 8.6 documents the exception.

```text
mklink /J C:\work\MyLink C:\data\real

stat C:\work\mylink   -> id( canonical(C:\work) / "mylink" )
list C:\work          -> id( canonical(C:\work) / "MyLink" )
```

Same entry, two `EntryId`s; selection and navigation can split it in two.

## Options

| # | Option | Cost | Verdict |
|---|---|---|---|
| 1 | Add `on_disk_name: Option<OsString>` to `PlatformMeta`, filled by `lstat` | One field; EFL uses it when present | **Recommended** |
| 2 | Add a separate SPI method `fn link_name(&self, path) -> PlatformResult<OsString>` | Extra call per link stat; a new obligation on every platform | Rejected |
| 3 | Keep the exception and document it permanently | Zero | Fallback if v0.1 must not grow the SPI |

Option 2 is rejected because every platform must implement it even when the
honest answer is "I cannot prove the typed name is the stored name" (Linux), and
it adds a syscall path that can fail independently of `lstat`. A field on data
`lstat` already returns is additive and cannot be forgotten by a new platform.

Option 3 is defensible: link spelling is a corner case, and nothing breaks if it
stays documented. It becomes the choice only if the SPI is meant to be frozen
for v0.1.

## Recommended SPI shape

```rust
pub struct PlatformMeta {
    // ... existing fields ...
    /// The final component as stored on disk, when the platform can read it
    /// without following the entry. `None` means "the platform makes no
    /// claim"; EFL then falls back to the caller's spelling.
    pub on_disk_name: Option<OsString>,
}
```

Contract:

- Never the link target.
- `None` is always valid and is the default for any platform that cannot answer.
- EFL uses it for a link's `display_name` and identity. Files and directories
  keep using `canonicalize`, which already returns the on-disk spelling; using
  both would create a second source of truth.
- No new trait method, so `PlatformFs` stays object-safe and its shape is
  unchanged.

## Windows mechanism

`lstat` keeps `symlink_metadata` for kind, size and timestamps. That is not
replaceable: `file_type().is_symlink()` distinguishes a *name-surrogate* reparse
point (symlink, junction) from a non-name reparse point such as a cloud
placeholder, and the find API cannot make that distinction.

Only when the kind is `Symlink`, one additional `FindFirstFileW` on the exact
path returns `WIN32_FIND_DATAW::cFileName` — the stored final component. The
path goes through `path::to_verbatim` (MOR-14 item C), so long names and names
with a trailing dot or space are expressed correctly.

**Guard:** `FindFirstFileW` treats `*` and `?` in the final component as
wildcards. NTFS can store those characters through the POSIX namespace (WSL,
Cygwin), and Windows itself will not create a link with one. If the final
component contains either character, report `None` rather than risk matching a
different entry.

**Alternative mechanism, same field:** open the link with
`FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS` and call
`GetFinalPathNameByHandleW`. It has no wildcard problem but needs a handle and
can fail where `lstat` succeeds today (for example a file held with no sharing).
Keep it as the fallback if the find API proves unreliable; the SPI shape does not
change.

## Linux and the fake

- **Linux: `None`.** On a case-sensitive filesystem the typed name is the stored
  name, but the SPI cannot prove it, and on a case-insensitive mount (FAT,
  exFAT, CIFS `nocase`) it can be wrong. `Some` would be a false claim; `None`
  preserves today's behaviour exactly.
- **Fake: reports the key's final component.** The fake's names are
  case-sensitive, so the stored spelling is the node's own key. That exercises
  EFL's `Some` branch on every CI target, while Linux exercises the fallback.
- **Contract suite:** `symlink_identity_uses_link_parent` also asserts that
  `stat` reports the same `display_name` as `list`. No capability flag is
  needed: the case-variant part is Windows-only by nature and lives in the
  Windows integration test.

## EFL change

`stat_blocking`, link branch only:

```text
canonical_parent = canonicalize(parent)
name  = meta.on_disk_name.clone()
            .filter(is_plain_component)   // a name, never a path
            .unwrap_or(typed)
id    = entry_id(provider, canonical_parent, name)
display_name = name
```

A platform that returned a path-like value would otherwise be able to steer a
link's identity to a different entry, so the engine accepts only one plain
component and falls back to the caller's spelling otherwise.

`list` is unchanged: enumeration already returns stored names. Files and
directories are unchanged.

## Acceptance criteria and docs that move

- Windows Requirement 8.2 extends to links; 8.6 and the "links are not covered"
  notes in `identity.rs`, `lib.rs`, `design.md` and `engine.md` §4.1 go away.
- Windows Requirement 2 gains: on-disk name reported for a link, `None` on
  failure, never the target.
- EFL SPI obligations gain the `on_disk_name` rule.
- Tests: Windows integration (`MyLink` stat'ed as `mylink` → one id, stored
  `display_name`, `list`/`stat` agreement); the contract suite's link case also
  asserts `display_name`; the fake reports its key's final component so EFL's
  `Some` branch runs on every platform.
- Property: identity is stable across case spellings of a link's own name, where
  the capability is present.

## Cost and risk

- About 1–2 days, most of it tests and docs.
- Risk: find-API semantics on unusual names. Mitigated by the verbatim prefix,
  the wildcard guard, and the handle-based alternative behind the same field.
  A trailing-dot junction name and a case-sensitive directory holding `MyLink`
  and `mylink` are both exercised on Windows.
- A standard-user run cannot create a true symlink, so the contract suite's three
  symlink cases skip with a reason. Run elevated on Windows 11, the suite reports
  **19 passed, 0 skipped**, which exercises the new `display_name` assertion with
  real symlinks. A junction covers the same branch for standard users.
- No `engine-core` change. `PlatformMeta` grows one field; every construction
  site is in this workspace, so the compile break is contained.

## What would change this recommendation

- **Do not grow the SPI in v0.1** → option 3; close B as documented behaviour and
  drop the acceptance box from MOR-14.
- **The find API cannot name a case you care about** → switch the mechanism, keep
  the field.

## Decision

Approved: **option 1**. Implemented as an optional `PlatformMeta::on_disk_name`,
filled by `lstat` with `FindFirstFileW` on Windows and left `None` on Linux.
