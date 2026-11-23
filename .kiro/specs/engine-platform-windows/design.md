# Design Document

Feature: engine-platform-windows, Jira MOR-8.

## Overview

`engine-platform-windows` supplies the syscall-level `PlatformFs` implementation
for Windows. Everything portable — paging, hidden filtering, scope checks,
identity, async dispatch — stays in `engine-fs-local`. The crate owns five
operations and the Windows rules they need.

```text
engine-core
    ↑
engine-fs-local  (LocalFs, SPI, identity, contract suite)
    ↑
engine-platform-windows  (WindowsPlatform, WindowsDirCursor)
    ↓
std::fs + windows-sys (drive enumeration only)
```

The crate is `#![cfg(windows)]`-gated module by module and compiles to an empty
library elsewhere, so the Linux workspace build is unaffected.

## Modules

| Module | Responsibility |
| --- | --- |
| `platform` | `WindowsPlatform`; `lstat`, `read_at`, `canonicalize`, `roots`, `open_dir`; home-root rule |
| `cursor` | `WindowsDirCursor` over `std::fs::ReadDir` |
| `meta` | Attribute bits → `PlatformMeta`; hidden, read-only, kind, link target, stored name |
| `path` | `strip_verbatim`, `to_verbatim`, and `is_volume_root`, all pure |
| `error` | `platform_error`; errors 32 and 33 → `IoKind::Busy` |
| `volumes` | The only `unsafe`: drive enumeration, the stored-name lookup, and the critical-error guard |

`WindowsPlatform` is a unit struct. It holds no state, so one value can serve any
number of `LocalFs` values and is trivially `Send + Sync`.

## Decisions

1. **`std` first, `windows-sys` only for volumes.** `std::fs` provides attributes
   (`MetadataExt::file_attributes`), `seek_read`, long-path handling, and treats
   junctions as symlinks. Only drive enumeration has no `std` equivalent, so
   `windows-sys` is target-specific and limited to
   `Win32_Storage_FileSystem` + `Win32_System_WindowsProgramming`.

2. **Hidden is `FILE_ATTRIBUTE_HIDDEN` alone.** `FILE_ATTRIBUTE_SYSTEM` marks
   infrastructure (`C:\Windows\Fonts` is `S R`, `$Recycle.Bin` is `S H`). Treating
   SYSTEM as hidden makes folders Explorer shows disappear. A leading dot means
   nothing on Windows. A volume root is never hidden: NTFS marks `C:\` itself
   `HIDDEN | SYSTEM`, and honouring that would let a filter hide a whole drive.

3. **`readonly` is a file rule.** Windows sets `FILE_ATTRIBUTE_READONLY` on
   `Documents`, `Desktop`, and `Downloads` to mean "this folder has a
   `desktop.ini` customisation", not "cannot write". A view that drew a lock from
   that bit would mark the user's main folders locked. The conversion is
   `readonly = kind != Directory && attributes & READONLY != 0`.

4. **Link kind comes from the file type, not the attributes.** Any name-surrogate
   reparse point in the final component is `EntryKind::Symlink`, whether it is a
   symlink or a junction, because both redirect a path. `link_target` is read only
   for a reparse point, and `read_link` never follows it.

5. **Verbatim prefixes are a syscall detail, never identity.** `std::fs::canonicalize`
   returns `\\?\C:\…`. The platform strips that prefix unconditionally, including
   for paths whose plain form exceeds `MAX_PATH`; `std` re-adds it at the syscall
   when needed. An earlier length-conditional strip gave one file two ids:
   `list` hashed `canonical(folder) + name`, `stat` hashed the whole canonical
   path, and a short folder holding a long file produced two different
   `EntryId`s. UNC and volume-GUID verbatim forms are left unchanged because they
   have no plain equivalent. Plain paths stay inside the engine.

6. **Identity.** For a file or a directory, `stat` canonicalises the whole path and
   hashes the result, then reports the on-disk name as `display_name`. `list`
   hashes `canonical(folder) + enumerated name`. Both hash the same string, so
   `stat(entry.path).id == entry.id`, including over `MAX_PATH`. A link is
   different: the final component is not resolved, because resolving it would
   hand the link its target's identity, so its id is
   `canonical(parent) + on-disk name`. `lstat` supplies the stored spelling
   through `PlatformMeta::on_disk_name` (decision 14); a platform that makes no
   claim falls back to the caller's spelling.

7. **Junction traversal is policy, not a guarantee.** A standard user on Windows 11
   24H2+ can create a junction and the OS may then refuse traversal with
   `ERROR_UNTRUSTED_MOUNT_POINT` (os error 448). The engine reports what the OS
   does: contents when traversal is allowed, `PermissionDenied` when it is not.
   A broken junction follows the same policy: `NotFound` when traversal is
   allowed and the target is gone, `PermissionDenied` when it is refused. The
   integration test probes a live junction before deleting the target, because
   `read_dir` on a broken junction cannot distinguish "refused" from "target
   gone", so the test is green on both policies and never skips silently.

8. **Errors 32 and 33 are `Busy`.** `ERROR_SHARING_VIOLATION` and
   `ERROR_LOCK_VIOLATION` mean another process holds the file. Every path in the
   crate, including directory enumeration, goes through `platform_error`, so a
   sharing violation during paging cannot degrade to `IoKind::Other`.

9. **`read_at` checks the kind first.** `File::open` on a directory fails with
   access denied, which would surface as `PermissionDenied` instead of
   `IsDirectory`. The platform reads the followed metadata, refuses a directory
   and a broken link before opening, opens with `std`'s read/write/delete sharing
   so another program can still save or rename the previewed file, and reports
   `file_size` from the handle.

10. **Roots never stall.** Home is first and only when `USERPROFILE` is absolute;
    `LocalFs::roots` fails the whole call for one relative root, so one odd
    variable must not empty the sidebar. Drives follow in letter order. Labels are
    queried for fixed and removable drives; a USB stick keeps its label. Optical
    and mapped network drives are not queried, because empty media and a
    disconnected share can block. Every label query also runs under
    `SEM_FAILCRITICALERRORS`, so even a fixed volume that fails cannot raise a
    "There is no disk in the drive" dialog on a thread the user cannot see.

11. **`unsafe` lives in one module.** Win32 drive enumeration needs it. Every block
    in `volumes.rs` carries a `// SAFETY:` comment naming the buffer length and
    the null-termination rule. The rest of the crate is safe `std`.

12. **Paging state stays in `engine-fs-local`.** The cursor only answers
    `next_batch(max)`. `next_batch(0)` is `Unsupported`, not an empty batch: a
    zero-sized batch cannot make progress and an empty batch would falsely claim
    exhaustion. `LocalFs::fill` clamps to `MIN_BATCH`, so the case is defensive
    only.

13. **Verbatim conversion at the syscall boundary.** Win32 rewrites a plain path
    before NTFS sees it: a trailing dot or space is stripped, and a component
    such as `nul.txt` can name a device. Names of those shapes exist on NTFS
    because WSL, Git and Cygwin create them. `path::to_verbatim` rewrites an
    absolute disk or UNC path to `\\?\C:\…` or `\\?\UNC\…` immediately before
    every OS call that takes a path — `lstat`, `open_dir`, `read_at`,
    `canonicalize`, and the `read_link` in `meta` — so all of them reach the
    real entry. The engine keeps the plain form for identity and display; the
    prefix never crosses the SPI.

    Conversion is skipped when it would change meaning: a path that already
    carries a namespace prefix is already what the OS needs, a relative or
    drive-relative path cannot take a verbatim prefix, and a path still
    containing `..` must stay plain because the verbatim namespace reads `..`
    literally. `VfsPath` normalises `..` before the platform is called, so the
    guard protects a direct SPI caller rather than the engine.

    A directory named `folder.` and files named `trail.`, `name ` and `nul.txt`
    are listed, stat'ed and read through `LocalFs`, and `list` and `stat` agree
    on their ids. The property test asserts the conversion always yields an
    absolute path, never double-prefixes, and round-trips through
    `strip_verbatim`.

14. **A link's stored name comes from the find API.** Windows name lookup is
    case-insensitive, so `MyLink` and `mylink` open one entry, but the engine
    hashes the path it is given. Resolving a link would return its target, so
    the final component is never resolved; the stored spelling therefore has to
    come from somewhere else.

    `lstat` keeps `symlink_metadata` for kind, size and timestamps, because
    `file_type().is_symlink()` separates a name-surrogate reparse point from a
    non-name reparse point such as a cloud placeholder, and the find API cannot.
    For a link only, one additional `FindFirstFileW` on the exact path returns
    `cFileName`, the stored final component, and that becomes
    `PlatformMeta::on_disk_name`. The path is converted to verbatim form first
    (decision 13), so awkward names are expressed correctly. A component
    containing `*` or `?` gets no claim, because the find API would read it as a
    pattern; Windows itself will not create such a link, though the POSIX
    namespace can.

    `list` needs no lookup: the enumerated name is already the stored spelling,
    so the cursor fills the field from the batch. `LocalFs` uses the field for a
    link's id and `display_name`, and falls back to the caller's spelling when
    it is `None`. Linux reports `None`, because the SPI cannot prove the typed
    name is the stored one; files and directories keep using `canonicalize`.

## `stat(path)` through the Provider

```text
check_scope
meta = blocking("stat", path, |p| p.lstat(native))
if meta.kind == Symlink:
    name      = meta.on_disk_name
                    .filter(one plain component)
                    .unwrap_or(typed_name)          // stored spelling when known
    canonical = p.canonicalize(parent) / name           // a link keeps its own name
else:
    canonical = p.canonicalize(native)                 // on-disk spelling, case included
    name      = canonical.file_name() or typed_name
Entry { path, id: identity(canonical), display_name: name, ..convert(meta) }
```

`lstat` runs first, so a missing entry reports `NotFound` for the requested path,
not for its parent.

## `roots()`

```text
roots = []
home = home_root_from(USERPROFILE)          // absolute and non-empty, else None
push home as Home
for letter in 'A'..='Z':
    if drive is fixed/removable/cdrom/remote:
        kind = Drive | Removable | Network
        label = query_label(letter) only for fixed/removable
        push letter:\ with kind and optional label
```

`home_root_from` is a pure function so the relative-variable rule is unit-tested
without a seam in `std::env`.

## Concurrency

- One `LocalFs` call runs its platform work on a blocking thread; the platform
  itself holds no locks and no state.
- A cursor is owned by one `list` chain. Dropping it closes the `ReadDir`.
- No lock is held across an `.await`; the crate has no async code of its own.

## Testing

| Layer | Coverage |
| --- | --- |
| Unit | attribute → meta (hidden, SYSTEM, read-only file and folder, volume root, directory size), error 32/33, verbatim strip and round trip, drive-type mapping, `home_root_from` |
| Property | verbatim strip round-trips, stays absolute, and preserves the tail for short and long components |
| Contract | `run_contract_suite(&WindowsFixtureFactory)` on real NTFS; 19 cases |
| Integration | ACs 1–11 through `LocalFs`, including long paths, case identity, unpaired surrogates, junction policy, ACL denial, broken junctions, Unicode names with spaces, trailing-dot link names, case-sensitive directories, and read `eof` |
| Example | `examples/ls.rs` against a real directory |
| CI | Cross-check and clippy for `x86_64-pc-windows-gnu` on Bitbucket; the full suite on a self-hosted Windows runner in the default pipeline |

## Follow-ups recorded, not implemented

Nothing outstanding. The cloud-placeholder question (Requirement 14.5) needs an
SPI and DTO decision, so it is out of scope rather than unverified.
- **Cloud placeholders** (Requirement 14.5): `RECALL_ON_DATA_ACCESS` and `OFFLINE`
  need an SPI and DTO decision.
