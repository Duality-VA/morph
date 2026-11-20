# Design Document — engine-platform-linux

Jira: MOR-7. Depends on MOR-6 (`PlatformFs` SPI, `LocalFs`, contract suite,
merged). Runs in parallel with MOR-8 (Windows). Spec slice: E3 in
[docs/specs/engine.md](../../../docs/specs/engine.md) §10. SPI design:
[engine-fs-local design](../engine-fs-local/design.md).

## Overview

`crates/engine-platform-linux` is currently a one-line doc comment. This story
adds `LinuxPlatform`, an implementation of `engine_fs_local::spi::PlatformFs`
that talks to the real Linux filesystem through `std`. Everything portable
(paging, hidden filtering, identity, scope checks, async dispatch, error
context) already lives in `LocalFs`, so this crate only answers five
synchronous questions:

| SPI method | Linux mechanism (`std`) |
|---|---|
| `roots` | `std::env::home_dir`, `/`, and `/proc/self/mountinfo` |
| `open_dir` | `std::fs::read_dir` wrapped in `LinuxDirCursor` |
| `lstat` | `std::fs::symlink_metadata` + `std::fs::read_link` |
| `read_at` | `std::fs::metadata` check, `File::open`, `FileExt::read_at` (`pread`) |
| `canonicalize` | `std::fs::canonicalize` (`realpath`) |

After this story, `LocalFs::new(id, Arc::new(LinuxPlatform::new()))` lists a
real disk, and `run_contract_suite` passes against it.

## Goals and non-goals

**Goals**

- A `LinuxPlatform` that meets every obligation in `spi.rs` with no `unsafe`
  and no runtime dependency beyond `engine-core` and `engine-fs-local`.
- Linux rules from engine.md §7.1: dotfiles hidden, names kept as bytes,
  symlinks reported and not followed, `created` only when the filesystem
  records a birth time.
- Root discovery that never fails: `/` is always returned, home when it is
  usable, user-relevant mounts when `/proc/self/mountinfo` can be read.
- Reads that cannot hang a blocking thread on a FIFO or a device.
- The shared contract suite plus Linux-specific integration and property tests
  on real temporary directories.

**Non-goals** (from the story's out-of-scope list)

- inotify and change notification (E6).
- Any change to `engine-core` or to the `PlatformFs` SPI. If the SPI is wrong,
  stop and raise it.
- Wiring into `crates/app`.
- Permissions, owners, ACLs, xattrs (engine.md §4.3 notes).

## Architecture

```mermaid
flowchart TD
    app[app / view-host] -->|"dyn Vfs (async)"| localfs
    subgraph efl[engine-fs-local]
        localfs["LocalFs&lt;P&gt;"] -->|spawn_blocking| spi[[PlatformFs SPI]]
    end
    subgraph linux[engine-platform-linux]
        platform[LinuxPlatform] --> meta[meta: Metadata to PlatformMeta]
        platform --> cursor[cursor: LinuxDirCursor]
        platform --> roots[roots: home, /, mountinfo]
        cursor --> meta
    end
    platform -. implements .-> spi
    platform --> std[(std::fs, /proc/self/mountinfo)]
    efl --> core[engine-core]
```

Dependencies point inward: `engine-platform-linux` → `engine-fs-local` →
`engine-core`. Nothing in this crate is named by EFL or by `engine-core`. No
OS handle leaves the crate except inside the boxed `DirCursor` that EFL owns
and drops (SPI obligation 4).

## Components and Interfaces

### Module layout

| Module | Visibility | Responsibility |
|---|---|---|
| `lib` | public | `#![cfg(target_os = "linux")]`, `#![forbid(unsafe_code)]`, `#![warn(missing_docs)]`, crate docs, re-export of `LinuxPlatform` |
| `platform` | public type, private module | `LinuxPlatform` and `impl PlatformFs` |
| `cursor` | crate | `LinuxDirCursor` and `impl DirCursor` |
| `meta` | crate | `std::fs::Metadata` → `PlatformMeta`: kind mapping, dotfile rule, timestamps, `readonly`, link target |
| `roots` | crate | `parse_mountinfo`, `decode_mount_escapes`, mount classification, `assemble_roots` |

The only public item is `LinuxPlatform` (with `new()` and `Default`). The
mountinfo parser stays `pub(crate)`; its property tests are unit tests inside
the crate, so it does not need to become API.

### Non-Linux targets

`lib.rs` starts with `#![cfg(target_os = "linux")]`, so on Windows the crate
compiles to an empty library (AC 13). Every file under `tests/` carries the
same inner attribute. `cargo test` also builds examples, so `examples/ls.rs`
has a `#[cfg(not(target_os = "linux"))] fn main()` that prints "Linux only" and
exits non-zero.

### Manifest

```toml
[dependencies]
engine-core.workspace = true
engine-fs-local.workspace = true

[dev-dependencies]
engine-fs-local = { workspace = true, features = ["testing"] }
proptest.workspace = true
tempfile.workspace = true
tokio = { workspace = true, features = ["rt-multi-thread", "macros", "time"] }
```

The root `[workspace.dependencies]` gains `tempfile = "3.27"`. crates.io listed
3.27.0 as the newest stable version when this design was written; recheck the
version and its `rust-version` (the workspace declares 1.85) before adding it.

The `testing` feature of `engine-fs-local` is enabled only for tests here, so
`FakePlatform` and the contract suite never reach a release build.

### Public API

```rust
/// The Linux implementation of [`PlatformFs`].
///
/// Stateless: every call goes straight to the operating system, so one value
/// can be shared by any number of `LocalFs` instances and threads.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinuxPlatform;

impl LinuxPlatform {
    /// A platform over the real filesystem of this process.
    pub const fn new() -> Self { Self }
}

impl PlatformFs for LinuxPlatform { /* five methods below */ }
```

## Low-level design

### `meta`: `Metadata` → `PlatformMeta`

One function, used by both `lstat` and the cursor:

```rust
pub(crate) fn meta_from(
    md: &std::fs::Metadata,   // never follows a final symlink
    name: Option<&OsStr>,     // final path component, for the dotfile rule
    link_path: &Path,         // read only when the entry is a symlink
) -> PlatformMeta
```

| Field | Source | Rule |
|---|---|---|
| `kind` | `md.file_type()` | `is_symlink` → `Symlink`, `is_dir` → `Directory`, `is_file` → `File`, anything else (FIFO, socket, block or char device) → `Other`. Symlink is tested first because `symlink_metadata` reports the link itself |
| `size` | `md.len()` | Always `Some`. EFL keeps it only for `File` (`convert.rs`) |
| `modified`, `accessed` | `md.modified().ok()`, `md.accessed().ok()` | `None` only when `std` reports an error |
| `created` | `md.created().ok()` | On Linux `std` obtains this from `statx` `STATX_BTIME`. When the kernel or filesystem gives no birth time, `created()` returns an error and the field is `None`. It is never filled in from `modified` or `ctime` (engine.md §7.1) |
| `readonly` | `md.permissions().readonly()` | `std`'s definition: no write bit set for anyone. It does not ask whether the current user may write |
| `hidden` | `name` | `true` when the final component's bytes start with `b'.'` (`OsStrExt::as_bytes`). `None` (for example `/`) is not hidden |
| `link_target` | `std::fs::read_link(link_path)` | Only when `kind == Symlink`. If `read_link` fails (the link was replaced between the two calls), the field is `None` and the call still succeeds |

The rule for hidden entries uses the name only, so it holds for broken links
and for entries whose metadata could not be read.

### `lstat(path)`

1. `std::fs::symlink_metadata(path)`, error → `PlatformError::from_io`.
2. `meta_from(&md, path.file_name(), path)`.

A final-component symlink is `Symlink` with its target and is never followed.
Parent components are resolved by the kernel, as the SPI allows.

### `open_dir(path)` and `LinuxDirCursor`

`open_dir` calls `std::fs::read_dir(path)`. That follows a final symlink to a
directory, which the SPI requires because opening a directory is navigation.
A regular file gives `ENOTDIR` → `NotDirectory`, a missing path gives
`NotFound`, and a `chmod 000` directory gives `PermissionDenied`.

```rust
pub(crate) struct LinuxDirCursor {
    dir: PathBuf,              // needed only to read symlink targets
    entries: std::fs::ReadDir, // owns the directory stream; released on drop
    exhausted: bool,
}
```

`next_batch(max)`:

1. If `exhausted` or `max == 0`: set `exhausted` and return an empty vector.
   An empty vector means exhaustion in the SPI, so a zero request cannot be
   answered any other way. EFL never asks for 0 (`provider.rs` clamps the
   batch to at least 1).
2. Pull from `ReadDir` until the batch holds `max` entries or the iterator ends.
   When it ends, set `exhausted`.
3. For each `DirEntry`: `name = entry.file_name()` (native bytes, no lossy
   conversion). `meta = entry.metadata().ok().map(|md| meta_from(&md,
   Some(&name), &dir.join(&name)))`. On Linux `DirEntry::metadata` stats the
   name relative to the open directory and does not follow a symlink. When it
   fails (the entry vanished), `meta` is `None` and `LocalFs` makes its own
   `lstat`, which reports or skips the entry with context.
4. An `Err` from the iterator returns `Err(from_io(..))`. EFL then drops the
   cursor and invalidates the listing token (MOR-6 decision 8).

`std::fs::ReadDir` never yields `.` or `..`, so the cursor meets that
obligation without filtering. Dropping the cursor drops `ReadDir`, which closes
the directory stream, and that drop cannot panic.

### `read_at(path, offset, max_bytes)`

The order of the checks matters. Opening a FIFO for reading blocks until a
writer appears, and reading `/dev/zero` never ends, so the type check must
come before `open`.

1. `md = std::fs::metadata(path)` (follows symlinks). A broken link or a
   missing path → `NotFound`.
2. `md.is_dir()` → `IsDirectory`. Not `md.is_file()` → `Unsupported {
   operation: "read of a non-regular file (fifo)" }`, with the type named
   (`fifo`, `socket`, `block device`, `char device`) from
   `FileTypeExt`. This happens before any `open`, so it holds for
   `max_bytes == 0` too.
3. `file = File::open(path)`. Then `fstat` the open handle through
   `file.metadata()`, and repeat the regular-file check on it. That check
   guarantees the bytes come from a regular file even when the path was
   swapped after step 2. `file_size = handle_md.len()`.
4. If `max_bytes == 0` or `offset >= file_size`: return empty bytes and
   `file_size`. This branch handles `offset = u64::MAX` without calling
   `pread`. `pread` takes a signed `off_t`, so a large offset would otherwise
   return `EINVAL`.
5. `wanted = min(max_bytes, file_size - offset)`. The subtraction cannot
   underflow because `offset < file_size`. Convert `wanted` with
   `usize::try_from` and reserve the buffer with `Vec::try_reserve_exact`.
   Allocation failure is `Io { kind: Other }`, not an abort. `LocalFs` already
   clamps `max_bytes` to `max_read_bytes` (16 MiB), so this guards direct SPI
   callers only.
6. Loop `file.read_at(&mut buf[filled..], offset + filled)` until `filled ==
   wanted` or a read returns 0 (the file shrank). Retry on
   `ErrorKind::Interrupted`. Map any other error through `from_io`. Compute
   the offset with `checked_add`. It cannot overflow because `offset + wanted
   <= file_size`, but `checked_add` keeps the code free of arithmetic that
   could panic. Truncate `buf` to `filled`.
7. Return `PlatformRead { bytes: buf, file_size }`.

Known limitation: files in `/proc` report `st_size == 0` and so read as empty.
EFL derives `eof` from `file_size`, and reading past the reported size would
break that formula. This is recorded under Follow-ups.

### `canonicalize(path)`

`std::fs::canonicalize(path).map_err(|e| PlatformError::from_io(&e))`.
`realpath` always returns an absolute path. A missing path or a dangling
symlink gives `NotFound`.

### `roots()`

`roots()` always returns `Ok`. It is a thin shell over a pure function, so the
ordering and fallback rules can be tested without `/proc`:

```rust
fn roots(&self) -> PlatformResult<Vec<PlatformRoot>> {
    let home = usable_home();                                // Option<PathBuf>
    let mountinfo = std::fs::read("/proc/self/mountinfo").ok(); // bytes, not str
    Ok(assemble_roots(home, mountinfo.as_deref().map(parse_mountinfo)))
}
```

**Home.** `usable_home()` calls `std::env::home_dir()` and keeps the result only
when it is absolute and `std::fs::metadata` says it is a directory.
`home_dir` returns `$HOME` as-is, including an empty string, and falls back to
the password database only when `$HOME` is unset. An empty `$HOME` occurs under
`sudo`, cron, and restricted shells. Without the check, `roots()` would return
a relative path, which LocalFs treats as a platform bug.

**`assemble_roots(home, mounts)`**, in this order:

1. Home, if usable: `RootKind::Home`, label `"Home"`.
2. `/`: `RootKind::Filesystem`, no label, so EFL displays `/`.
3. Each parsed mount, in mountinfo order.

A root whose path equals an earlier root's path (`Path` equality, which ignores
a trailing `/`) is dropped, so the first occurrence wins. This handles a home
directory that is itself a mount, stacked mounts, and the root mount line for
`/`. If `mounts` is `None` (no `/proc`, unreadable file), the result is home
and `/` (Story decision 2).

**`parse_mountinfo(&[u8]) -> Vec<PlatformRoot>`.** The format is
`proc_pid_mountinfo(5)`:

```text
36 35 98:0 /mnt1 /mnt/parent rw,noatime master:1 - ext3 /dev/root rw,errors=continue
(1)(2) (3)  (4)     (5)         (6)        (7)   (8) (9)   (10)       (11)
```

Per line (split on `b'\n'`, fields split on `b' '`, empty fields ignored):

1. Field 5 is the mount point. Fields 7+ are optional tags terminated by a
   lone `-`. The field after `-` is the fs type. A line with fewer than five
   fields, without a `-` at index 6 or later, or without a field after `-` is
   skipped. Parsing never indexes without a bounds check, so a garbage or
   truncated line cannot panic.
2. Decode the mount point with `decode_mount_escapes`. The kernel writes
   space, tab, newline and backslash as `\040`, `\011`, `\012`, `\134`. A
   backslash followed by exactly three octal digits whose value fits in a byte
   becomes that byte. Any other backslash is kept as is. The result becomes a
   path through `OsString::from_vec`, so a non-UTF-8 mount point survives.
3. Skip the line unless the decoded path is absolute.
4. Classify:

| Condition (first match wins) | Result |
|---|---|
| fs type in the pseudo set | skipped |
| fs type in `nfs`, `nfs4`, `cifs`, `smb3`, `fuse.sshfs` | `RootKind::Network` (any location) |
| strictly below `/media` or `/run/media` (component-wise) | `RootKind::Removable` |
| strictly below `/mnt` (component-wise) | `RootKind::Drive` (see decision 1) |
| anything else | skipped |

Pseudo set: `proc`, `sysfs`, `devtmpfs`, `devpts`, `tmpfs`, `ramfs`,
`cgroup`, `cgroup2`, `securityfs`, `debugfs`, `tracefs`, `configfs`,
`pstore`, `bpf`, `mqueue`, `hugetlbfs`, `fusectl`, `binfmt_misc`, `autofs`,
`efivarfs`, `selinuxfs`, `nsfs`, `rpc_pipefs`, `squashfs`, `overlay`.
Everything outside the allowlist of locations and network types is already
skipped, so the set matters only for, say, a `tmpfs` mounted at `/mnt/ram`.

"Strictly below" uses `Path::starts_with` (component-wise) and inequality,
so `/mntx` and `/mnt` itself are not mounts under `/mnt`.

5. Label: the final component of the mount point, lossy UTF-8
   (`/media/usb disk` → `"usb disk"`).

## Data Models

No new engine DTOs. The crate produces the SPI types defined in
`engine-fs-local/src/spi.rs` (`PlatformMeta`, `PlatformEntry`, `PlatformRead`,
`PlatformRoot`, `PlatformError`) and nothing else crosses the crate boundary.
Internally, `roots.rs` uses a private `MountLine { mount_point: PathBuf,
fs_type: Vec<u8> }` between parsing and classification.

## Error handling

Every OS error goes through `PlatformError::from_io` (SPI obligation 1). The
crate adds one classification of its own: `read_at` on a non-regular file.

| Situation | errno | `io::ErrorKind` | `PlatformError` |
|---|---|---|---|
| Missing path, dangling symlink in `read_at`/`canonicalize` | `ENOENT` | `NotFound` | `NotFound` |
| `chmod 000` directory, as a non-root user | `EACCES` / `EPERM` | `PermissionDenied` | `PermissionDenied` |
| `open_dir` on a file, or a file used as a parent | `ENOTDIR` | `NotADirectory` | `NotDirectory` |
| `read_at` on a directory | (pre-check) | — | `IsDirectory` |
| `read_at` on a FIFO, socket or device | (pre-check) | — | `Unsupported { operation }` |
| Name longer than `NAME_MAX` | `ENAMETOOLONG` | `InvalidFilename` | `InvalidPath` |
| Interior NUL byte | (std) | `InvalidInput` | `InvalidPath` |
| Symlink loop | `ELOOP` | `FilesystemLoop` | `Io { kind: Other }` |
| Read-only or full volume | `EROFS` / `ENOSPC` | `ReadOnlyFilesystem` / `StorageFull` | `Io { ReadOnly / DiskFull }` |
| Stale NFS handle, `EIO` | `ESTALE` / `EIO` | other | `Io { kind: Other }` |
| Buffer reservation failed in `read_at` | — | — | `Io { kind: Other }` |

`LocalFs` adds the operation name and the `VfsPath` (MOR-6 decision 15). The
crate never formats paths into its own error messages.

`unwrap` and `expect` are forbidden outside tests through
`#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]` in
`lib.rs`. That makes AC 15 a lint, not a review item.

## Concurrency

`LinuxPlatform` is a stateless unit struct, so it is `Send + Sync + 'static`
and can be shared across `LocalFs` instances. `LinuxDirCursor` holds a
`ReadDir`, which is `Send`, satisfying `DirCursor: Send`. Every method blocks.
EFL calls them only from `spawn_blocking`, so the UI thread never touches the
filesystem (tech.md). `read_at` checks the file type before `open`, so a
blocking thread cannot hang on a FIFO or an endless device file.

## Testing strategy

### Fixture factory

`tests/support/mod.rs` defines `LinuxFixtureFactory: FixtureFactory<Platform =
LinuxPlatform>`. It is test infrastructure and not public API.

- Each `build` creates a `tempfile::TempDir` and canonicalizes its path, so the
  fixture root is already canonical even when `$TMPDIR` goes through a symlink.
- Nodes are applied in order: directories with `create_dir_all`, files with
  their bytes (hidden files already have a dot name), symlinks with
  `std::os::unix::fs::symlink` to `root.join(target)`, raw-name files with
  `Fixture::raw_name(stem)`. Denied directories are created first and set to
  mode `000` after every other node, so no later node needs to enter a locked
  directory.
- The guard is a struct that holds the `TempDir` and the list of denied
  directories. Its `Drop` restores mode `755` on those directories before the
  `TempDir` field is dropped, so the removal does not leak directories.
- `capabilities()` is probed once at construction in a scratch directory:
  `symlinks` (create one), `symlink_traversal` (`read_dir` through it),
  `permission_denied` (`chmod 000`, then `read_dir` must fail; a process with
  `CAP_DAC_OVERRIDE`, such as root in the `rust:1` CI image, sees `false`),
  `non_utf8_names` (create one). `controlled_roots` is `false`:
  `LinuxPlatform::roots` reports the real roots, so the suite checks only root
  invariants.

### Test files

| File | Contents |
|---|---|
| `src/meta.rs` (unit) | Kind mapping, dotfile rule, `link_target` only for symlinks |
| `src/roots.rs` (unit + proptest) | Mountinfo fixtures copied from real systems (desktop with `/run/media`, server with NFS, container with overlay), escape decoding, `assemble_roots`, properties P1–P4 |
| `tests/contract.rs` | `run_contract_suite(&LinuxFixtureFactory)` with the skip assertion |
| `tests/linux.rs` | ACs 1, 3–10 against `LocalFs<LinuxPlatform>` on temp directories |
| `tests/properties.rs` | P5–P7 on real temp directories |
| `examples/ls.rs` | AC 12 smoke test |

All integration tests build `LocalFs::new(ProviderId::new("local"),
Arc::new(LinuxPlatform::new()))` and compare entries as sorted names or sets,
never by enumeration order.

### Specific test mechanics

- **FIFO (AC 6).** `std` cannot create a FIFO without `unsafe` or `libc`, so
  the test runs `mkfifo` through `std::process::Command`. coreutils is present
  in the `rust:1` image and on every supported dev host. If the command is
  missing, the test fails with that message rather than skipping. The `read`
  runs under `tokio::time::timeout(1 s)`. On timeout the test first opens the
  FIFO for writing, which releases the blocked `spawn_blocking` thread so
  runtime shutdown does not hang, and then fails. A Unix socket created with
  `std::os::unix::net::UnixListener::bind` covers a second `Other` kind using
  `std` alone.
- **Denied directory (AC 9).** Probed the same way as the factory. When the
  probe shows the process can read through mode `000`, the test writes the
  reason to stderr and returns. That is the only conditional test.
- **Timestamps (AC 10).** The test does not assume what the filesystem
  records. It asserts that `created` from `stat` and from `list` both equal
  `std::fs::symlink_metadata(p).created().ok()`, and that `modified` is
  `Some`. If enumeration ever filled `created` from another source, the two
  values would differ.
- **Contract skips (AC 11).** The test prints every `SuiteReport` skip with its
  reason to stderr, visible with `--show-output`. It asserts that the only
  allowed skip is `denied_path_is_permission_denied`, and only when
  `capabilities().permission_denied` is `false`. Every other skip fails the
  test.

### Where each run happens

| Host | What runs |
|---|---|
| Linux dev host, normal user | Everything; contract suite complete |
| Bitbucket `rust:1` (root) | Everything; the denied cases skip with a printed reason |
| Windows dev host / Windows target check | The crate is empty; `cargo test --workspace` builds it; `cargo check -p engine-platform-linux --all-targets --target x86_64-pc-windows-gnu` in the pipeline proves it |

## Correctness properties

P1–P4 are proptests in `src/roots.rs`. P5–P7 are proptests in
`tests/properties.rs` against real temp directories, with 32 cases each to
keep the suite fast.

- **P1 — Mountinfo totality.** For arbitrary bytes (including invalid UTF-8,
  lone `-` fields, and trailing backslashes), `parse_mountinfo` returns without
  panicking, and every returned root has an absolute path and a kind in
  {`Removable`, `Drive`, `Network`}.
- **P2 — Escape round trip.** For arbitrary bytes `b`,
  `decode_mount_escapes(kernel_mangle(b)) == b`, where the test helper
  `kernel_mangle` escapes space, tab, newline and backslash as the kernel
  does.
- **P3 — Classification.** For generated well-formed lines (mount point below
  `/media`, `/run/media`, `/mnt`, home, or elsewhere; fs type drawn from
  pseudo, network and ordinary sets; 0–3 optional tags), a root is produced
  exactly when the classification table says so, with the kind it names.
- **P4 — Root assembly.** For any `home` (absent, absolute, relative, or empty)
  and any list of mounts, `assemble_roots` returns `/` exactly once, returns
  `Home` first exactly when `home` is absolute, has no duplicate paths, keeps
  the order of first occurrence, and returns only absolute paths.
- **P5 — Paging coverage on disk.** For N files (0..300) with a random dotfile
  mask, a random `include_hidden`, and `limit` in 1..=150, paging to exhaustion
  through `LocalFs<LinuxPlatform>` yields the expected visible set exactly
  once, and every page except the last holds `limit` entries.
- **P6 — Read bounds on disk.** For a file of length n (0..256), offset o
  (0..300, plus `u64::MAX`) and `max_bytes` m (0..300),
  `LinuxPlatform::read_at` returns `content[min(o,n) .. min(o+m, n)]` (with
  saturating addition) and `file_size == n`, and never panics.
- **P7 — Native names and the dotfile rule.** For a generated byte name (1..=255
  bytes, no `/` or NUL, not `.` or `..`), a file created with that name is
  listed by `LinuxDirCursor` with exactly that `OsString`, and `hidden` equals
  `name.starts_with(b".")`.

## Acceptance criteria traceability

| AC | Design element | Evidence |
|---|---|---|
| 1 Roots | `assemble_roots`, `usable_home` | `roots_start_with_home_then_filesystem_root` (real), unit `assemble_roots_*`, P4 |
| 2 Mount parsing | `parse_mountinfo`, `decode_mount_escapes` | `mountinfo_decodes_escaped_space_in_mount_point`, `mountinfo_skips_garbage_and_truncated_lines`, P1–P3 |
| 3 Real listing | cursor + dotfile rule | `listing_hides_dotfiles_by_default_and_shows_them_on_request`, P7 |
| 4 Large directory | cursor batching | `large_directory_pages_cover_every_name_once`, P5 |
| 5 Symlinks | `lstat`, `DirEntry::metadata`, `read_dir` follows | `symlinks_are_reported_not_followed`, `listing_a_directory_link_enters_it` |
| 6 Special files | kind `Other`, `read_at` pre-check | `fifo_is_other_and_read_is_unsupported_without_blocking`, `socket_is_other` |
| 7 Read bounds | `read_at` steps 4–6 | `read_bounds_on_disk`, `read_at_u64_max_offset_is_empty`, `read_directory_is_is_directory`, P6 |
| 8 Non-UTF-8 | `OsString` names, `from_vec` mount points | `non_utf8_name_survives_list_stat_and_read`, P7 |
| 9 Errors | error table | `missing_path_is_not_found`, `denied_directory_is_permission_denied`, `open_dir_on_file_is_not_directory` |
| 10 Timestamps | `meta_from` `created` rule | `modified_is_present_and_created_matches_statx` |
| 11 Contract suite | `LinuxFixtureFactory` | `contract_suite_passes_on_real_disk` |
| 12 Smoke | `examples/ls.rs` | Recorded output for `$HOME` and a missing path, pasted in the PR |
| 13 Empty on non-Linux | `#![cfg(target_os = "linux")]` | Windows-target `cargo check` step |
| 14 Dependencies | Manifest | `cargo tree -p engine-platform-linux -e normal --depth 1`; `forbid(unsafe_code)` |
| 15 No unwrap, docs | `deny(clippy::unwrap_used, clippy::expect_used)`, `warn(missing_docs)` | clippy run |
| 16 Gates | `bitbucket-pipelines.yml` clippy list | Real output of fmt, clippy, test |

### `examples/ls.rs`

`ls <path>`: makes the argument absolute with `std::path::absolute`, builds a
`VfsPath`, pages through `LocalFs<LinuxPlatform>::list` with defaults, and
prints one line per entry: kind, size (or `-`), display name, sorted by name
for readability. Errors are printed with `Display` and the process exits 1. A
missing argument prints usage and exits 2. It uses `std::process::ExitCode`;
`anyhow` is reserved for the app shell (structure.md).

## Decisions to confirm

Recommended defaults. Change or veto any of them before tasks are written.

| # | Question | Recommended default | Why |
|---|---|---|---|
| 1 | Kind for mounts under `/mnt` | `RootKind::Drive` (**differs from the story**, which says `Filesystem`) | engine-core documents `Filesystem` as "the filesystem root itself" and `Drive` as "a mounted volume or drive letter". Two `Filesystem` roots would also make the root list ambiguous for the UI |
| 2 | Parser input type | `parse_mountinfo(&[u8])` (**the story says `&str`**) | The kernel escapes only space, tab, newline and backslash. Other bytes, including non-UTF-8 ones, appear raw. `read_to_string` would fail and drop every mount, which conflicts with E-FS-009 |
| 3 | Home when `$HOME` is empty, relative, or not a directory | Omit the Home root; still return `/` and mounts | The story says home is "always returned", but no valid path exists in that case. A relative root is a platform bug in EFL |
| 4 | Root labels | Home → `"Home"`, `/` → none (shows `/`), mounts → final component | Short and recognisable. Localisation is a view concern |
| 5 | FIFO swap race in `read_at` | Type check before `open` plus `fstat` re-check on the handle. No `O_NONBLOCK` | `O_NONBLOCK` needs a `libc` constant or dependency (decision 1 of the story). The remaining race needs a regular file replaced by a FIFO between two syscalls, and it blocks one blocking thread, not the UI |
| 6 | `next_batch(0)` | Return empty and mark exhausted | The SPI defines empty as exhausted. EFL never requests 0 |
| 7 | "Under `/media`" | Strictly below, component-wise | `/mnt` itself is a directory, not a volume. `/mntx` is unrelated |
| 8 | Duplicate root paths | First occurrence wins, including its kind | Same rule as EFL decision 14; keeps home as `Home` when it is a mount |
| 9 | `read_link` fails after `lstat` reported a symlink | `link_target: None`, call succeeds | It is a race with a concurrent change. Failing the whole `stat` would hide an entry that exists |
| 10 | Enforce "no unwrap" | `deny(clippy::unwrap_used, clippy::expect_used)` outside tests | Turns AC 15 into a lint |
| 11 | Prove AC 13 in CI | Add `-p engine-platform-linux` to the Windows-target `cargo check` step, alongside adding it to the clippy list (AC 16) | Without it, "empty on Windows" is only a claim |
| 12 | Disk-backed property tests | 32 cases each | Real file creation is slower than the fake; still enough to vary sizes and masks |

## Follow-ups (not in this story)

- E6: inotify watcher and `RescanRequired` on queue overflow.
- `/proc` and `/sys` files read as empty because they report size 0 or 4096.
  A later story can decide whether `read_at` reads past the reported size for
  those filesystems.
- `O_NONBLOCK` open for `read_at` if a `libc` dependency is ever accepted,
  which closes the FIFO swap race of decision 5.
- More network fs types (`smbfs`, `9p`, `fuse.rclone`, `davfs`) once someone
  needs them.
- Mount labels from `/dev/disk/by-label` instead of the mount point name.
- The hackathon rules require GitHub. The pipeline change here touches
  Bitbucket only; GitHub CI is a separate story (E5).

## Related documents

- [Engine specification](../../../docs/specs/engine.md), §7.1 and §10 (E3)
- [MOR-7 story](../../../docs/jira_stories/MOR-7-engine-platform-linux-implement-platformfs-for-linux.md)
- [engine-fs-local design](../engine-fs-local/design.md)
- `crates/engine-fs-local/src/spi.rs`, `crates/engine-fs-local/src/testing/contract.rs`
