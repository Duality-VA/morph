# Requirements Document

Feature: engine-platform-linux, Jira MOR-7

## Introduction

`engine-platform-linux` implements the `PlatformFs` SPI from `engine-fs-local`
(MOR-6) for Linux, so that `LocalFs::new(id, Arc::new(LinuxPlatform::new()))`
lists, stats, and reads a real disk. It covers slice E3 of
`docs/specs/engine.md`.

These requirements come from `design.md` and adopt its recommended defaults
under "Decisions to confirm". Three of those defaults depart from the story
text, and the requirements below follow the design:

- Mounts under `/mnt` are `RootKind::Drive`, not `Filesystem` (decision 1).
- The mountinfo parser takes bytes, not `&str` (decision 2).
- The Home root is left out when `$HOME` is not an absolute directory (decision 3).

Out of scope: inotify and change notification (E6), any change to
`engine-core` or to the `PlatformFs` SPI, wiring into `crates/app`, and
permissions, owners, ACLs, and xattrs.

## Glossary

- **Linux_Platform**: The `LinuxPlatform` type, which implements `PlatformFs`.
- **Linux_Cursor**: The `LinuxDirCursor` type, which implements `DirCursor` over `std::fs::ReadDir`.
- **Provider**: A `LocalFs<LinuxPlatform>` value, which implements `engine_core::Vfs`.
- **Mountinfo_Parser**: The crate-private function `parse_mountinfo`, which turns the bytes of `/proc/self/mountinfo` into roots.
- **Root_Assembler**: The crate-private function `assemble_roots`, which orders and de-duplicates the home root, `/`, and parsed mounts.
- **Fixture_Factory**: The test-only `LinuxFixtureFactory`, which implements `FixtureFactory` on real temporary directories.
- **Contract_Suite**: The `run_contract_suite` function in the `testing` feature of `engine-fs-local`.
- **Usable_Home**: The value of `std::env::home_dir()` when it is an absolute path that names an existing directory.
- **Special_File**: A FIFO, socket, block device, or character device.
- **Pseudo_Filesystem**: A filesystem type in the pseudo set listed in `design.md`, such as `proc`, `sysfs`, `cgroup2`, `tmpfs`, `squashfs`, or `overlay`.
- **Network_Filesystem**: One of the filesystem types `nfs`, `nfs4`, `cifs`, `smb3`, or `fuse.sshfs`.
- **Denial_Capable**: A test process for which `chmod 000` on a directory makes `read_dir` fail. A process with `CAP_DAC_OVERRIDE`, such as root, is not Denial_Capable.

## Requirements

### Requirement 1: Crate shape and dependencies

**User Story:** As a maintainer, I want the Linux crate to compile everywhere and depend only on the engine crates, so that the Windows build stays green and the dependency direction stays inward.

#### Acceptance Criteria

1. WHERE the build target is not Linux, THE engine-platform-linux crate SHALL compile to an empty library, so that `cargo test --workspace` builds on Windows.
2. THE engine-platform-linux crate SHALL declare only `engine-core` and `engine-fs-local` as normal dependencies.
3. THE engine-platform-linux crate SHALL declare only `engine-fs-local` with the `testing` feature, `tokio`, `proptest`, and `tempfile` as dev-dependencies.
4. THE engine-platform-linux crate SHALL forbid `unsafe` code with `#![forbid(unsafe_code)]`.
5. THE engine-platform-linux crate SHALL expose `LinuxPlatform`, with a `new()` constructor and a `Default` implementation, as its only public item.
6. THE Linux_Platform SHALL be `Send + Sync + 'static` and hold no state, so that one value can serve any number of Providers.
7. THE engine-platform-linux crate SHALL deny `clippy::unwrap_used` and `clippy::expect_used` outside test code.
8. THE engine-platform-linux crate SHALL give every public item a doc comment that describes its contract, enforced by `#![warn(missing_docs)]`.
9. THE engine-platform-linux crate SHALL NOT change any file under `crates/engine-core/` or the `PlatformFs` SPI in `crates/engine-fs-local/src/spi.rs`.

### Requirement 2: Entry metadata

**User Story:** As a plugin author, I want each entry's kind, size, timestamps, and hidden flag to match what Linux reports, so that views show accurate information.

#### Acceptance Criteria

1. WHEN the Linux_Platform converts metadata that was read without following a final symlink, THE Linux_Platform SHALL report a symlink as `EntryKind::Symlink`, a directory as `EntryKind::Directory`, a regular file as `EntryKind::File`, and a Special_File as `EntryKind::Other`.
2. THE Linux_Platform SHALL report `hidden` as true exactly when the bytes of the entry's final path component start with `b'.'`.
3. THE Linux_Platform SHALL report the size in bytes from the metadata for every entry.
4. THE Linux_Platform SHALL report `modified` and `accessed` from the metadata, and SHALL report `None` for a timestamp only when `std` returns an error for it.
5. WHEN the filesystem reports a birth time through `statx`, THE Linux_Platform SHALL report it as `created`.
6. IF the filesystem does not report a birth time, THEN THE Linux_Platform SHALL report `created` as `None` and SHALL NOT fill it from another timestamp.
7. THE Linux_Platform SHALL report `readonly` from `Permissions::readonly`.
8. WHEN an entry is a symlink, THE Linux_Platform SHALL report the link's target in `link_target` without following it.
9. IF reading a symlink's target fails after its metadata was read, THEN THE Linux_Platform SHALL report `link_target` as `None` and the call SHALL still succeed.
10. WHEN an entry is not a symlink, THE Linux_Platform SHALL report `link_target` as `None`.

### Requirement 3: lstat and canonicalize

**User Story:** As the engine, I want `stat` and identity to see the link itself and the real path respectively, so that symlinks are reported, not followed, and identity is unique.

#### Acceptance Criteria

1. WHEN `lstat` is called on a path, THE Linux_Platform SHALL return metadata for the final component without following it, as defined in Requirement 2.
2. WHEN `lstat` is called on a broken symlink, THE Linux_Platform SHALL return `EntryKind::Symlink` with its `link_target` and SHALL NOT return an error.
3. WHEN `canonicalize` is called on an existing path, THE Linux_Platform SHALL return the absolute path with every symlink resolved.
4. IF `canonicalize` is called on a missing path or a dangling symlink, THEN THE Linux_Platform SHALL return `PlatformError::NotFound`.

### Requirement 4: Directory enumeration

**User Story:** As a user browsing a folder, I want the listing to stream in batches with metadata, so that large directories page quickly and without loading everything at once.

#### Acceptance Criteria

1. WHEN `open_dir` is called on a directory, or on a symlink to a directory, THE Linux_Platform SHALL return a Linux_Cursor over that directory.
2. IF `open_dir` is called on a path that is not a directory, THEN THE Linux_Platform SHALL return `PlatformError::NotDirectory`.
3. IF `open_dir` is called on a missing path, THEN THE Linux_Platform SHALL return `PlatformError::NotFound`.
4. WHEN `next_batch(max)` is called, THE Linux_Cursor SHALL return at most `max` entries.
5. THE Linux_Cursor SHALL never yield the names `.` or `..`.
6. WHEN the Linux_Cursor has returned an empty batch, THE Linux_Cursor SHALL return an empty batch on every later call.
7. WHEN `next_batch(0)` is called, THE Linux_Cursor SHALL return an empty batch and treat the enumeration as exhausted.
8. THE Linux_Cursor SHALL report each entry name as the native `OsString`, with no lossy conversion.
9. WHEN the metadata of an enumerated entry can be read relative to the open directory without following a symlink, THE Linux_Cursor SHALL fill `PlatformEntry::meta` with it, as defined in Requirement 2.
10. IF the metadata of an enumerated entry cannot be read, THEN THE Linux_Cursor SHALL report `meta` as `None` and continue with the next entry.
11. IF the directory stream reports an error, THEN THE Linux_Cursor SHALL return that error mapped through `PlatformError::from_io`.
12. WHEN a Linux_Cursor is dropped, THE Linux_Cursor SHALL release its directory stream without panicking.

### Requirement 5: Bounded reads

**User Story:** As a preview plugin, I want reads that return the bytes I asked for and never hang, so that previewing the wrong entry cannot freeze a worker thread.

#### Acceptance Criteria

1. WHEN `read_at` is called, THE Linux_Platform SHALL check the type of the followed path before opening it.
2. IF `read_at` targets a directory, THEN THE Linux_Platform SHALL return `PlatformError::IsDirectory`.
3. IF `read_at` targets a Special_File, THEN THE Linux_Platform SHALL return `PlatformError::Unsupported` naming the file type, without opening the file.
4. IF `read_at` targets a missing path or a broken symlink, THEN THE Linux_Platform SHALL return `PlatformError::NotFound`.
5. WHEN `read_at` has opened the file, THE Linux_Platform SHALL check that the open handle refers to a regular file, and SHALL report `file_size` from the open handle.
6. WHEN `max_bytes` is 0 or `offset` is at or past the end of the file, THE Linux_Platform SHALL return empty bytes without reading, including for `offset = u64::MAX`.
7. WHEN `offset` is before the end of the file, THE Linux_Platform SHALL return the bytes from `offset` up to `min(max_bytes, file_size - offset)` bytes, stopping early only if the file shrank.
8. IF a positional read is interrupted, THEN THE Linux_Platform SHALL retry it.
9. IF the read buffer cannot be reserved, THEN THE Linux_Platform SHALL return `PlatformError::Io` with `IoKind::Other` and SHALL NOT abort.
10. THE Linux_Platform SHALL compute read offsets with checked arithmetic and SHALL NOT panic for any combination of `offset` and `max_bytes`.

### Requirement 6: Root discovery

**User Story:** As a user opening Morph, I want my home folder, the filesystem root, and my removable and network drives offered as starting points, so that I can reach my files in one click.

#### Acceptance Criteria

1. WHEN `roots` is called, THE Linux_Platform SHALL return `Ok`.
2. WHERE a Usable_Home exists, THE Root_Assembler SHALL return it first as `RootKind::Home` with the label `"Home"`.
3. IF `std::env::home_dir()` returns an empty, relative, or non-directory path, or no path, THEN THE Root_Assembler SHALL omit the Home root.
4. THE Root_Assembler SHALL return `/` as `RootKind::Filesystem` with no label, after the Home root when present and before every mount.
5. THE Root_Assembler SHALL return parsed mounts after `/`, in mountinfo order.
6. WHEN two roots have equal paths, THE Root_Assembler SHALL keep only the first, with its kind and label.
7. IF `/proc/self/mountinfo` is missing or unreadable, THEN THE Linux_Platform SHALL return the Usable_Home root, if any, and `/`.
8. THE Linux_Platform SHALL return only absolute root paths.

### Requirement 7: Mountinfo parsing

**User Story:** As a user with a USB stick or an NFS share, I want those mounts to appear as roots even when their names contain spaces or non-UTF-8 bytes, and pseudo filesystems never to appear, so that the root list is useful and clean.

#### Acceptance Criteria

1. THE Mountinfo_Parser SHALL accept the raw bytes of `/proc/self/mountinfo`, so that a non-UTF-8 mount point does not prevent other mounts from being parsed.
2. THE Mountinfo_Parser SHALL take the mount point from field 5 and the filesystem type from the field after the lone `-` separator.
3. IF a line has fewer than five fields, has no `-` separator at field 7 or later, or has no field after the separator, THEN THE Mountinfo_Parser SHALL skip the line without panicking.
4. THE Mountinfo_Parser SHALL decode a backslash followed by exactly three octal digits whose value fits in a byte into that byte, and SHALL keep any other backslash unchanged.
5. WHEN a mount point line reads `/media/usb\040disk`, THE Mountinfo_Parser SHALL return the root path `/media/usb disk` as `RootKind::Removable`.
6. THE Mountinfo_Parser SHALL skip a mount whose decoded mount point is not absolute.
7. THE Mountinfo_Parser SHALL skip a mount whose filesystem type is a Pseudo_Filesystem.
8. WHEN a mount's filesystem type is a Network_Filesystem, THE Mountinfo_Parser SHALL return it as `RootKind::Network`, whatever its location.
9. WHEN a mount point is strictly below `/media` or `/run/media`, compared by path components, THE Mountinfo_Parser SHALL return it as `RootKind::Removable`.
10. WHEN a mount point is strictly below `/mnt`, compared by path components, THE Mountinfo_Parser SHALL return it as `RootKind::Drive`.
11. THE Mountinfo_Parser SHALL skip every mount that matches none of the criteria 8 to 10.
12. THE Mountinfo_Parser SHALL label each returned mount with the lossy UTF-8 form of its final path component.

### Requirement 8: Error mapping

**User Story:** As a view, I want typed errors for missing, denied, and wrong-kind paths, so that I can show the right message without parsing strings.

#### Acceptance Criteria

1. THE Linux_Platform SHALL map every operating-system error through `PlatformError::from_io`, except the type checks in `read_at`.
2. WHEN a path does not exist, THE Provider SHALL return `EngineError::NotFound` from `list`, `stat`, and `read`.
3. WHEN a Denial_Capable process lists a directory with mode `000`, THE Provider SHALL return `EngineError::PermissionDenied`.
4. WHEN `list` is called on a regular file, THE Provider SHALL return `EngineError::NotDirectory`.
5. THE Linux_Platform SHALL NOT panic on any path, including paths with non-UTF-8 bytes, names longer than `NAME_MAX`, and symlink loops.

### Requirement 9: Behaviour through LocalFs on a real disk

**User Story:** As a user, I want listing, symlinks, special files, and odd names to behave correctly on my actual disk, so that Morph can be trusted with real folders.

#### Acceptance Criteria

1. WHEN the Provider lists a directory holding 3 files, 1 subdirectory, and 1 dotfile with default options, THE Provider SHALL return 4 entries with the correct `kind` and `size`.
2. WHEN the Provider lists the same directory with `include_hidden: true`, THE Provider SHALL return 5 entries, and the dotfile SHALL have `hidden == true`.
3. WHEN the Provider pages a directory of 5,000 files with `limit: Some(500)` to exhaustion, THE Provider SHALL return 10 pages whose sorted concatenation equals the sorted set of created names.
4. WHEN the Provider lists or stats a symlink to a file, a symlink to a directory, and a broken symlink, THE Provider SHALL report all three as `EntryKind::Symlink` with `symlink_target` set and SHALL NOT return an error.
5. WHEN the Provider lists a symlink to a directory, THE Provider SHALL list the target directory's entries.
6. WHEN the Provider lists a directory holding a FIFO or a socket, THE Provider SHALL report it as `EntryKind::Other`.
7. WHEN the Provider reads a FIFO, THE Provider SHALL return `EngineError::Unsupported` within one second.
8. WHEN the Provider reads an 8-byte file at `(offset, max_bytes)` of `(4, 2)`, `(6, 100)`, and `(8, 1)`, THE Provider SHALL return 2 bytes with `eof == false`, 2 bytes with `eof == true`, and 0 bytes with `eof == true`.
9. WHEN the Provider reads a file with `offset = u64::MAX`, THE Provider SHALL return empty bytes without panicking.
10. WHEN the Provider reads a directory, THE Provider SHALL return `EngineError::IsDirectory`.
11. WHEN the Provider lists a directory holding a file named with the bytes `b"bad\xffname"`, THE Provider SHALL return an entry whose `path.file_name()` is exactly those bytes and whose `display_name` is `"bad\u{FFFD}name"`, and `stat` and `read` on that path SHALL succeed.
12. WHEN the Provider stats or lists a regular file in a temporary directory, THE Provider SHALL report `modified` as present and `created` equal to what `std::fs::symlink_metadata(path).created().ok()` reports.

### Requirement 10: Contract suite on a real disk

**User Story:** As a maintainer, I want the shared contract suite to pass against the Linux platform on real temporary directories, so that Linux behaves exactly like the contract every provider follows.

#### Acceptance Criteria

1. THE Fixture_Factory SHALL build each fixture in its own `tempfile::TempDir`, with its root path canonicalized.
2. THE Fixture_Factory SHALL apply fixture nodes in order and SHALL set denied directories to mode `000` after every other node.
3. WHEN a fixture environment is dropped, THE Fixture_Factory SHALL restore access to denied directories and remove the temporary directory.
4. THE Fixture_Factory SHALL probe `symlinks`, `symlink_traversal`, `permission_denied`, and `non_utf8_names` on the host once, and SHALL report `controlled_roots` as false.
5. WHEN the Contract_Suite runs against the Fixture_Factory as a Denial_Capable user, THE Contract_Suite SHALL pass with no skipped case.
6. WHEN the Contract_Suite runs against the Fixture_Factory as a process that is not Denial_Capable, THE Contract_Suite SHALL skip only `denied_path_is_permission_denied`, and the test SHALL print each skip with its reason.
7. IF the Contract_Suite skips any other case, THEN the contract test SHALL fail.

### Requirement 11: Property-based tests

**User Story:** As a maintainer, I want properties that generate inputs no fixture lists, so that parsing, assembly, paging, reads, and names hold for inputs nobody thought of.

#### Acceptance Criteria

1. THE test suite SHALL check that the Mountinfo_Parser returns without panicking for arbitrary bytes, and that every returned root is absolute with kind `Removable`, `Drive`, or `Network` (P1).
2. THE test suite SHALL check that decoding the kernel's escaping of arbitrary bytes returns the original bytes (P2).
3. THE test suite SHALL check that for generated well-formed mountinfo lines, the Mountinfo_Parser produces a root exactly when Requirement 7 says so, with the kind it names (P3).
4. THE test suite SHALL check that for any home value and any mount list, the Root_Assembler returns `/` exactly once, returns Home first exactly when home is absolute, returns no duplicate paths, keeps first-occurrence order, and returns only absolute paths (P4).
5. THE test suite SHALL check that paging generated directories of 0 to 300 files with a random dotfile mask, `include_hidden`, and `limit` through the Provider yields the visible set exactly once, with full pages except the last (P5).
6. THE test suite SHALL check that for generated file lengths, offsets including `u64::MAX`, and `max_bytes` values, `read_at` returns the expected slice and `file_size` and never panics (P6).
7. THE test suite SHALL check that for generated byte names, the Linux_Cursor lists exactly that `OsString` with `hidden` equal to whether the name starts with `b'.'` (P7).

### Requirement 12: Example and quality gates

**User Story:** As a judge or reviewer, I want a command that lists a real folder and green gates in CI, so that I can see the Linux platform working end to end.

#### Acceptance Criteria

1. WHEN `cargo run -p engine-platform-linux --example ls -- <dir>` runs on an existing directory, THE example SHALL print each visible entry with its kind, size, and display name, sorted by name, and exit with status 0.
2. IF the `ls` example is given a missing path, THEN THE example SHALL print the typed error and exit with status 1.
3. IF the `ls` example is given no argument, THEN THE example SHALL print usage and exit with status 2.
4. WHERE the build target is not Linux, THE `ls` example SHALL compile and exit non-zero with a "Linux only" message.
5. THE `bitbucket-pipelines.yml` file SHALL add `engine-platform-linux` to the scoped clippy list and to the Windows-target `cargo check` step.
6. WHEN the change is described as done, `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo test --workspace` SHALL have been run and their actual results reported.
7. THE `docs/specs/engine.md` slice table SHALL mark E3 as done.
