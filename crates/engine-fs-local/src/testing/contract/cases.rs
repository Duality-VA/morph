//! The contract cases, one function per row of the design's table.
//!
//! Each case builds its own fixture, runs against a [`Harness`], and returns
//! `Err(message)` on failure. Entries are compared as sorted names or sets,
//! never by enumeration order.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsString;
use std::time::{Duration, Instant};

use engine_core::{
    ChangeEvent, EngineError, Entry, EntryId, EntryKind, ListOptions, NameRule, OperationEvent,
    OperationKind, OperationRequest, Vfs, VfsPath, WatchHandle, WatchOptions, WriteMode,
};

use super::support::{
    CaseResult, Harness, OTHER_PROVIDER, PROVIDER, WATCH_TIMEOUT, all_entries, apply_rule,
    collect_for_window, collect_quiet, completed_names, ensure, ensure_eq, entry_named, event_name,
    expect_invalid_path, expect_not_found, identity_triples, ids_by_name, list_ok, names_in, opts,
    page_all, provider, read_ok, run_operation, sorted_names, stat_ok, summary_of, wait_for,
    wait_for_counter, wait_for_end,
};
use crate::spi::PlatformFs;
use crate::testing::{Fault, Fixture, FixtureChange, FixtureFactory, PlatformOp};

/// How long the dropped-list case lets the `list` future run before it drops
/// it. The gate is closed, so the future can only end by this timeout.
const DROP_AFTER: Duration = Duration::from_millis(100);

/// How long the dropped-list case waits for a blocked or finishing thread.
const SETTLE: Duration = Duration::from_secs(5);

const REASON_UNKNOWN: &str = "unknown or expired cursor";
const REASON_MISMATCH: &str = "cursor belongs to a different listing";

// ---------------------------------------------------------------------------
// AC 1: roots
// ---------------------------------------------------------------------------

pub(super) async fn roots_have_ids_kind_and_provider<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new());
    let roots = h
        .fs()
        .roots()
        .await
        .map_err(|e| format!("roots failed: {e}"))?;
    ensure(!roots.is_empty(), || "roots() returned no roots".to_owned())?;

    let mut ids = BTreeSet::new();
    // `VfsPath` deliberately has no `Ord` (decision D5), so de-duplicate by hash.
    let mut paths = HashSet::new();
    for root in &roots {
        ensure(!root.id.as_str().is_empty(), || {
            format!("root {} has an empty id", root.path)
        })?;
        ensure_eq(root.path.provider(), &provider(), "provider of a root path")?;
        ensure(!root.display_name.is_empty(), || {
            format!("root {} has an empty display name", root.path)
        })?;
        ensure(ids.insert(root.id.clone()), || {
            format!("root id {} appears twice", root.id)
        })?;
        ensure(paths.insert(root.path.clone()), || {
            format!("root path {} appears twice", root.path)
        })?;
    }

    // The same root keeps its id from one call to the next.
    let again = h
        .fs()
        .roots()
        .await
        .map_err(|e| format!("second roots call failed: {e}"))?;
    let first: Vec<_> = roots.iter().map(|r| (&r.id, &r.path)).collect();
    let second: Vec<_> = again.iter().map(|r| (&r.id, &r.path)).collect();
    ensure_eq(second, first, "roots on a second call")?;

    if factory.capabilities().controlled_roots {
        ensure_eq(roots.len(), 1, "number of roots")?;
        ensure_eq(
            roots.iter().map(|r| &r.path).collect::<Vec<_>>(),
            vec![&h.root_vpath()?],
            "the root path",
        )?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// AC 2: paging
// ---------------------------------------------------------------------------

/// Pages a directory of `count` visible files with `limit` and checks the page
/// sizes, the cursors, and that the pages cover the directory exactly once.
async fn paging_case<F: FixtureFactory>(
    factory: &F,
    count: usize,
    limit: u32,
    expected_sizes: &[usize],
) -> CaseResult {
    let fixture = Fixture::new().dir("pages").bulk("pages", count, |_| false);
    let h = Harness::new(factory, &fixture);
    let dir = h.vpath("pages")?;
    let pages = page_all(h.fs(), &dir, false, Some(limit)).await?;

    let sizes: Vec<usize> = pages.iter().map(|p| p.entries.len()).collect();
    ensure_eq(sizes, expected_sizes.to_vec(), "page sizes")?;

    let has_cursor: Vec<bool> = pages.iter().map(|p| p.next_cursor.is_some()).collect();
    let mut expected_cursors = vec![true; pages.len()];
    if let Some(last) = expected_cursors.last_mut() {
        *last = false;
    }
    ensure_eq(
        has_cursor,
        expected_cursors,
        "which pages carry next_cursor",
    )?;

    let expected: Vec<String> = (0..count).map(Fixture::bulk_name).collect();
    ensure_eq(
        sorted_names(&all_entries(&pages)),
        expected,
        "the entries of all pages together",
    )
}

pub(super) async fn paging_covers_directory_exactly<F: FixtureFactory>(factory: &F) -> CaseResult {
    paging_case(factory, 250, 100, &[100, 100, 50]).await
}

pub(super) async fn paging_exact_multiple_has_no_empty_page<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    paging_case(factory, 200, 100, &[100, 100]).await
}

// ---------------------------------------------------------------------------
// AC 3: hidden entries
// ---------------------------------------------------------------------------

pub(super) async fn hidden_filter_fills_full_pages<F: FixtureFactory>(factory: &F) -> CaseResult {
    // Every second file is hidden. Hidden names start with a dot, which a
    // platform that derives hidden from the name needs.
    let mut fixture = Fixture::new().dir("hid");
    let mut visible = Vec::new();
    let mut hidden = Vec::new();
    for i in 0..150 {
        if i % 2 == 1 {
            let name = format!(".h{i:05}");
            fixture = fixture.hidden_file(format!("hid/{name}"), b"");
            hidden.push(name);
        } else {
            let name = format!("v{i:05}");
            fixture = fixture.file(format!("hid/{name}"), b"");
            visible.push(name);
        }
    }
    visible.sort();
    hidden.sort();

    let h = Harness::new(factory, &fixture);
    let dir = h.vpath("hid")?;

    let pages = page_all(h.fs(), &dir, false, Some(10)).await?;
    let first = pages.first().map_or(0, |p| p.entries.len());
    ensure_eq(first, 10, "visible entries on the first page")?;
    let sizes: Vec<usize> = pages.iter().map(|p| p.entries.len()).collect();
    let mut expected_sizes = vec![10; 7];
    expected_sizes.push(5);
    ensure_eq(sizes, expected_sizes, "page sizes without hidden entries")?;
    let entries = all_entries(&pages);
    ensure(entries.iter().all(|e| !e.hidden), || {
        "a hidden entry was listed with include_hidden false".to_owned()
    })?;
    ensure_eq(sorted_names(&entries), visible.clone(), "visible entries")?;

    let pages = page_all(h.fs(), &dir, true, Some(10)).await?;
    let sizes: Vec<usize> = pages.iter().map(|p| p.entries.len()).collect();
    ensure_eq(sizes, vec![10; 15], "page sizes with hidden entries")?;
    let entries = all_entries(&pages);
    let (flagged, plain): (Vec<_>, Vec<_>) = entries.iter().cloned().partition(|e| e.hidden);
    ensure_eq(sorted_names(&flagged), hidden, "entries flagged hidden")?;
    ensure_eq(sorted_names(&plain), visible, "entries not flagged hidden")
}

// ---------------------------------------------------------------------------
// AC 4: symlinks
// ---------------------------------------------------------------------------

pub(super) async fn symlinks_reported_not_followed<F: FixtureFactory>(factory: &F) -> CaseResult {
    let fixture = Fixture::new()
        .dir("s/sub")
        .file("s/target.txt", b"12345678")
        .symlink("s/link", "s/target.txt")
        .symlink("s/dirlink", "s/sub");
    let h = Harness::new(factory, &fixture);
    let dir = h.vpath("s")?;
    let link = h.vpath("s/link")?;
    let dirlink = h.vpath("s/dirlink")?;

    let page = list_ok(h.fs(), &dir, opts(false, None, None)).await?;
    ensure_eq(
        sorted_names(&page.entries),
        ["dirlink", "link", "sub", "target.txt"]
            .map(String::from)
            .to_vec(),
        "entries of the directory",
    )?;
    for (name, points_at) in [("link", "target.txt"), ("dirlink", "sub")] {
        let entry = entry_named(&page.entries, name)?;
        ensure_eq(entry.kind, EntryKind::Symlink, &format!("kind of `{name}`"))?;
        ensure_eq(entry.size, None, &format!("size of `{name}`"))?;
        let shown = entry.symlink_target.as_deref().unwrap_or_default();
        ensure(shown.ends_with(points_at), || {
            format!(
                "symlink_target of `{name}` is {shown:?}, expected it to end with `{points_at}`"
            )
        })?;
    }
    let target = entry_named(&page.entries, "target.txt")?;
    ensure_eq(target.kind, EntryKind::File, "kind of `target.txt`")?;
    ensure_eq(target.size, Some(8), "size of `target.txt`")?;
    ensure_eq(target.symlink_target.clone(), None, "target of a file")?;
    ensure_eq(
        entry_named(&page.entries, "sub")?.kind,
        EntryKind::Directory,
        "kind of `sub`",
    )?;

    for (path, name) in [(&link, "link"), (&dirlink, "dirlink")] {
        let stat = stat_ok(h.fs(), path).await?;
        ensure_eq(
            stat.kind,
            EntryKind::Symlink,
            &format!("stat kind of `{name}`"),
        )?;
        ensure(stat.symlink_target.is_some(), || {
            format!("stat of `{name}` has no symlink_target")
        })?;
        ensure_eq(
            stat.id,
            entry_named(&page.entries, name)?.id.clone(),
            &format!("stat id of `{name}`"),
        )?;
    }

    let counting = h.counting();
    ensure_eq(counting.count(PlatformOp::ReadAt), 0, "read_at calls")?;
    let canonicalized = counting.paths(PlatformOp::Canonicalize);
    for followed in [&link, &dirlink] {
        ensure(
            !canonicalized.iter().any(|p| p == followed.as_path()),
            || format!("canonicalize was called on the link {followed}"),
        )?;
    }
    ensure_eq(
        counting.paths(PlatformOp::OpenDir),
        vec![dir.as_path().to_path_buf()],
        "directories opened (a link must not be entered)",
    )
}

// ---------------------------------------------------------------------------
// AC 5 and 6: reads
// ---------------------------------------------------------------------------

fn read_fixture() -> Fixture {
    Fixture::new()
        .dir("r/d")
        .file("r/eight.bin", b"12345678")
        .file("r/empty.bin", b"")
}

pub(super) async fn read_respects_bounds<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &read_fixture());
    let file = h.vpath("r/eight.bin")?;

    // (offset, max_bytes, expected bytes, expected eof)
    let reads: [(u64, u64, &[u8], bool); 8] = [
        (4, 2, b"56", false),
        (6, 100, b"78", true),
        (0, 8, b"12345678", true),
        (0, 7, b"1234567", false),
        (8, 1, b"", true),
        (8, u64::MAX, b"", true),
        (100, 4, b"", true),
        (u64::MAX, 4, b"", true),
    ];
    for (offset, max_bytes, bytes, eof) in reads {
        let got = read_ok(h.fs(), &file, offset, max_bytes).await?;
        ensure_eq(
            (got.bytes.as_slice(), got.eof),
            (bytes, eof),
            &format!("read at offset {offset} for {max_bytes} bytes"),
        )?;
    }
    let empty = read_ok(h.fs(), &h.vpath("r/empty.bin")?, 0, 10).await?;
    ensure_eq(
        (empty.bytes.len(), empty.eof),
        (0, true),
        "read of an empty file",
    )
}

pub(super) async fn read_directory_is_is_directory<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &read_fixture());
    let dir = h.vpath("r/d")?;
    let options = engine_core::ReadOptions {
        offset: 0,
        max_bytes: 16,
    };
    match h.fs().read(&dir, options).await {
        Err(EngineError::IsDirectory { path }) if path == dir => Ok(()),
        other => Err(format!(
            "read of {dir}: expected IsDirectory, got {other:?}"
        )),
    }
}

pub(super) async fn read_zero_bytes_probes_eof<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &read_fixture());
    let file = h.vpath("r/eight.bin")?;

    // (offset, expected eof)
    for (offset, eof) in [(0, false), (7, false), (8, true), (100, true)] {
        let got = read_ok(h.fs(), &file, offset, 0).await?;
        ensure_eq(
            (got.bytes.len(), got.eof),
            (0, eof),
            &format!("probe of the 8-byte file at offset {offset}"),
        )?;
    }
    let empty = read_ok(h.fs(), &h.vpath("r/empty.bin")?, 0, 0).await?;
    ensure_eq(
        (empty.bytes.len(), empty.eof),
        (0, true),
        "probe of an empty file",
    )?;

    let probe = engine_core::ReadOptions {
        offset: 0,
        max_bytes: 0,
    };
    let missing = h.vpath("r/missing.bin")?;
    expect_not_found(h.fs().read(&missing, probe).await, &missing, "probe")?;
    let dir = h.vpath("r/d")?;
    match h.fs().read(&dir, probe).await {
        Err(EngineError::IsDirectory { path }) if path == dir => Ok(()),
        other => Err(format!(
            "probe of {dir}: expected IsDirectory, got {other:?}"
        )),
    }
}

// ---------------------------------------------------------------------------
// AC 7: scope
// ---------------------------------------------------------------------------

pub(super) async fn foreign_provider_path_never_reaches_platform<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    // The foreign path names a location that exists, so a missing scope check
    // would succeed instead of failing.
    let fixture = Fixture::new().dir("a").file("a/x.txt", b"x");
    let h = Harness::new(factory, &fixture);
    let dir = h.foreign_vpath("a")?;
    let file = h.foreign_vpath("a/x.txt")?;
    let names = [PROVIDER, OTHER_PROVIDER];

    expect_invalid_path(
        h.fs().list(&dir, ListOptions::default()).await,
        &names,
        "list of a foreign path",
    )?;
    expect_invalid_path(h.fs().stat(&file).await, &names, "stat of a foreign path")?;
    expect_invalid_path(
        h.fs()
            .read(
                &file,
                engine_core::ReadOptions {
                    offset: 0,
                    max_bytes: 4,
                },
            )
            .await,
        &names,
        "read of a foreign path",
    )?;
    expect_invalid_path(
        h.fs().watch(&dir, WatchOptions::default()).await,
        &names,
        "watch of a foreign path",
    )?;

    ensure_eq(h.counting().total(), 0, "platform calls for foreign paths")?;
    ensure_eq(
        h.gated().cursors_opened(),
        0,
        "cursors opened for foreign paths",
    )
}

// ---------------------------------------------------------------------------
// AC 8: missing and denied
// ---------------------------------------------------------------------------

pub(super) async fn missing_path_is_not_found<F: FixtureFactory>(factory: &F) -> CaseResult {
    let fixture = Fixture::new().dir("a").file("a/x.txt", b"x");
    let h = Harness::new(factory, &fixture);
    // One path whose parent exists and one whose parent does not.
    for relative in ["a/gone.txt", "nothing/here"] {
        let path = h.vpath(relative)?;
        expect_not_found(h.fs().stat(&path).await, &path, "stat")?;
        expect_not_found(
            h.fs().list(&path, ListOptions::default()).await,
            &path,
            "list",
        )?;
        expect_not_found(
            h.fs()
                .read(
                    &path,
                    engine_core::ReadOptions {
                        offset: 0,
                        max_bytes: 4,
                    },
                )
                .await,
            &path,
            "read",
        )?;
    }
    Ok(())
}

pub(super) async fn denied_path_is_permission_denied<F: FixtureFactory>(factory: &F) -> CaseResult {
    let fixture = Fixture::new().dir("open").denied("locked");
    let h = Harness::new(factory, &fixture);
    let locked = h.vpath("locked")?;
    match h.fs().list(&locked, ListOptions::default()).await {
        Err(EngineError::PermissionDenied { path }) if path == locked => {}
        other => {
            return Err(format!(
                "list of {locked}: expected PermissionDenied, got {other:?}"
            ));
        }
    }
    // The denied directory is still listed in its parent.
    let page = list_ok(h.fs(), &h.root_vpath()?, opts(true, Some(1000), None)).await?;
    ensure(
        page.entries.iter().any(|e| e.display_name == "locked"),
        || "`locked` is missing from its parent's listing".to_owned(),
    )
}

// ---------------------------------------------------------------------------
// AC 9: identity
// ---------------------------------------------------------------------------

pub(super) async fn identity_ignores_spelling<F: FixtureFactory>(factory: &F) -> CaseResult {
    let fixture = Fixture::new()
        .dir("a/b")
        .file("a/one.txt", b"1")
        .file("a/two.txt", b"2");
    let h = Harness::new(factory, &fixture);
    let root = h.root_vpath()?;

    let plain = list_ok(
        h.fs(),
        &root.join("a").map_err(|e| e.to_string())?,
        opts(true, None, None),
    )
    .await?;
    let expected = ids_by_name(&plain.entries)?;
    ensure_eq(expected.len(), 3, "entries of `a`")?;

    for spelling in ["a/./b/..", "a//", "./a/", "a/b/../."] {
        let dir = root
            .join(spelling)
            .map_err(|e| format!("cannot spell `{spelling}`: {e}"))?;
        let page = list_ok(h.fs(), &dir, opts(true, None, None)).await?;
        ensure_eq(
            ids_by_name(&page.entries)?,
            expected.clone(),
            &format!("ids when the directory is spelled `{spelling}`"),
        )?;
    }

    // stat and list agree on every id.
    for entry in &plain.entries {
        let stat = stat_ok(h.fs(), &entry.path).await?;
        ensure_eq(
            stat.id,
            entry.id.clone(),
            &format!("stat id of `{}`", entry.display_name),
        )?;
    }
    Ok(())
}

/// `stat` and `list` must agree on one entry's id even when the path is long
/// enough that a platform may use an extended-length form internally.
///
/// This is the case that caught the Windows `\\?\` split: `list` derives the id
/// from `canonical(folder) + name` while `stat` derives it from
/// `canonical(path)`, and a length rule inside the platform's canonicalisation
/// made those disagree for a short folder holding a long name.
pub(super) async fn stat_agrees_with_list_on_long_paths<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let long_dir = "d".repeat(80);
    let long_name = format!("{}.txt", "n".repeat(220));
    let fixture = Fixture::new()
        .dir("a")
        .dir(format!("a/{long_dir}"))
        .file(format!("a/{long_dir}/{long_name}"), b"x");
    let h = Harness::new(factory, &fixture);
    let root = h.root_vpath()?;
    let dir = root
        .join(format!("a/{long_dir}"))
        .map_err(|e| e.to_string())?;

    let page = list_ok(h.fs(), &dir, opts(true, None, None)).await?;
    let listed = entry_named(&page.entries, &long_name)?;
    let stat = stat_ok(h.fs(), &listed.path).await?;

    ensure_eq(
        stat.id,
        listed.id.clone(),
        "stat id vs list id on a long path",
    )?;
    Ok(())
}

pub(super) async fn identity_through_symlinked_dir_matches<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let fixture = Fixture::new()
        .dir("real")
        .file("real/x.txt", b"x")
        .file("real/y.txt", b"y")
        .symlink("alias", "real");
    let h = Harness::new(factory, &fixture);
    let real = h.vpath("real")?;
    let alias = h.vpath("alias")?;

    let via_real = list_ok(h.fs(), &real, opts(true, None, None)).await?;
    let via_alias = list_ok(h.fs(), &alias, opts(true, None, None)).await?;
    ensure_eq(
        ids_by_name(&via_alias.entries)?,
        ids_by_name(&via_real.entries)?,
        "ids through the symlinked directory",
    )?;

    // The path keeps the spelling the caller used. The id does not.
    for entry in &via_alias.entries {
        let expected = alias.join(&entry.display_name).map_err(|e| e.to_string())?;
        ensure_eq(entry.path.clone(), expected, "entry path through the alias")?;
    }
    let through = stat_ok(h.fs(), &h.vpath("alias/x.txt")?).await?;
    let direct = entry_named(&via_real.entries, "x.txt")?;
    ensure_eq(through.id, direct.id.clone(), "stat id through the alias")
}

pub(super) async fn symlink_identity_uses_link_parent<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let fixture = Fixture::new()
        .dir("l")
        .file("l/target.txt", b"t")
        .symlink("l/link", "l/target.txt");
    let h = Harness::new(factory, &fixture);
    let dir = h.vpath("l")?;
    let page = list_ok(h.fs(), &dir, opts(true, None, None)).await?;
    let link = entry_named(&page.entries, "link")?;
    let target = entry_named(&page.entries, "target.txt")?;
    ensure(link.id != target.id, || {
        "a symlink has the same id as its target".to_owned()
    })?;

    // The id is the identity of the canonical parent plus the entry's own name.
    let canonical = h
        .gated()
        .canonicalize(&h.native("l"))
        .map_err(|e| format!("canonicalize of the parent failed: {e}"))?;
    let identity_of = |name: &str| -> Result<EntryId, String> {
        VfsPath::new(provider(), canonical.join(name))
            .map(|p| EntryId::from_canonical_path(&p))
            .map_err(|e| e.to_string())
    };
    ensure_eq(link.id.clone(), identity_of("link")?, "id of the symlink")?;
    ensure_eq(
        target.id.clone(),
        identity_of("target.txt")?,
        "id of the target",
    )?;

    let stat = stat_ok(h.fs(), &link.path).await?;
    ensure_eq(stat.id, link.id.clone(), "stat id of the symlink")?;
    // The link's own spelling, not the target's and not a resolved path.
    ensure_eq(
        stat.display_name.clone(),
        link.display_name.clone(),
        "stat display name of the symlink",
    )
}

// ---------------------------------------------------------------------------
// AC 10: non-UTF-8 names
// ---------------------------------------------------------------------------

pub(super) async fn non_utf8_names_survive_listing<F: FixtureFactory>(factory: &F) -> CaseResult {
    let fixture = Fixture::new()
        .dir("n")
        .file("n/plain.txt", b"p")
        .raw_name_file("n", "raw", b"raw-bytes");
    let h = Harness::new(factory, &fixture);
    let raw = Fixture::raw_name("raw");

    let page = list_ok(h.fs(), &h.vpath("n")?, opts(true, None, None)).await?;
    let native_names: BTreeSet<OsString> = page
        .entries
        .iter()
        .filter_map(|e| e.path.as_path().file_name().map(ToOwned::to_owned))
        .collect();
    let expected: BTreeSet<OsString> = [OsString::from("plain.txt"), raw.clone()].into();
    ensure_eq(native_names, expected, "native names in the entry paths")?;

    let Some(entry) = page
        .entries
        .iter()
        .find(|e| e.path.as_path().file_name() == Some(raw.as_os_str()))
    else {
        return Err("the entry with the non-UTF-8 name is missing".to_owned());
    };
    ensure_eq(
        entry.display_name.clone(),
        raw.to_string_lossy().into_owned(),
        "display name of the non-UTF-8 entry",
    )?;

    // The path still opens the file, which a lossy path could not.
    let read = read_ok(h.fs(), &entry.path, 0, 100).await?;
    ensure_eq(
        (read.bytes.as_slice(), read.eof),
        (&b"raw-bytes"[..], true),
        "read through the native path",
    )?;
    let stat = stat_ok(h.fs(), &entry.path).await?;
    ensure_eq(stat.id, entry.id.clone(), "stat id of the non-UTF-8 entry")
}

// ---------------------------------------------------------------------------
// AC 11: cancellation
// ---------------------------------------------------------------------------

/// Polls `condition` until it holds or `SETTLE` passes.
async fn eventually(condition: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + SETTLE;
    while !condition() {
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    true
}

pub(super) async fn dropped_list_closes_cursor_and_invalidates_token<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let fixture = Fixture::new().dir("g").bulk("g", 5, |_| false);
    let h = Harness::new(factory, &fixture);
    let dir = h.vpath("g")?;
    let all: Vec<String> = (0..5).map(Fixture::bulk_name).collect();

    // Two listings, each parked after one entry. Cursor A will be abandoned in
    // flight. Cursor B must stay usable.
    let first_a = list_ok(h.fs(), &dir, opts(false, Some(1), None)).await?;
    let first_b = list_ok(h.fs(), &dir, opts(false, Some(1), None)).await?;
    let token_a = first_a
        .next_cursor
        .clone()
        .ok_or("the first page of listing A has no cursor")?;
    let token_b = first_b
        .next_cursor
        .clone()
        .ok_or("the first page of listing B has no cursor")?;
    ensure_eq(h.gated().cursors_opened(), 2, "cursors opened")?;
    ensure_eq(
        h.gated().cursor_drops(),
        0,
        "cursors dropped before the test",
    )?;

    // Resume A with a limit above the directory size, so the platform has to
    // be asked for more entries. The gate holds that call.
    let gate = h.gated().gate().clone();
    gate.close();
    let resumed = tokio::time::timeout(
        DROP_AFTER,
        h.fs()
            .list(&dir, opts(false, Some(1000), Some(token_a.clone()))),
    )
    .await;
    // The timeout drops the `list` future when it fires.
    if let Ok(result) = resumed {
        return Err(format!(
            "list finished while the platform was blocked: {result:?}"
        ));
    }
    ensure(gate.wait_for_waiter(SETTLE), || {
        "the platform call was not in flight when the list future was dropped".to_owned()
    })?;
    ensure_eq(
        h.gated().cursor_drops(),
        0,
        "cursors dropped while the blocking call is still running",
    )?;

    // Releasing the gate lets the blocking call finish. Its cursor must close.
    gate.release();
    ensure(eventually(|| h.gated().cursor_drops() >= 1).await, || {
        "the cursor of the dropped list request was never dropped".to_owned()
    })?;
    ensure_eq(h.gated().cursor_drops(), 1, "cursors dropped after release")?;

    // The token of the dropped request is dead.
    expect_invalid_path(
        h.fs()
            .list(&dir, opts(false, Some(1000), Some(token_a)))
            .await,
        &[REASON_UNKNOWN],
        "reuse of the token of a dropped request",
    )?;

    // The other parked cursor still works and covers the rest of the directory.
    let rest_b = list_ok(h.fs(), &dir, opts(false, Some(1000), Some(token_b))).await?;
    ensure_eq(
        rest_b.next_cursor.clone(),
        None,
        "next_cursor of the last page of B",
    )?;
    let mut seen = sorted_names(&first_b.entries);
    seen.extend(sorted_names(&rest_b.entries));
    seen.sort();
    ensure_eq(seen, all, "entries of listing B across both pages")?;
    ensure_eq(h.gated().cursor_drops(), 2, "cursors dropped at the end")
}

// ---------------------------------------------------------------------------
// Watch (Requirements 24.1 and 24.2)
// ---------------------------------------------------------------------------

/// Opens a watch through the provider, with the error turned into a message.
async fn open_watch(
    fs: &impl Vfs,
    dir: &VfsPath,
    options: WatchOptions,
) -> Result<WatchHandle, String> {
    fs.watch(dir, options)
        .await
        .map_err(|e| format!("watch of {dir} failed: {e}"))
}

/// Whether `event` upserts the entry called `name`.
fn upserts(event: &ChangeEvent, name: &str) -> bool {
    matches!(event, ChangeEvent::Created { entry } | ChangeEvent::Modified { entry }
        if entry.display_name == name)
}

/// Whether `event` names `name` in any of its paths, including the source of
/// a `Renamed` (a rename over a temporary name must be caught).
fn mentions(event: &ChangeEvent, name: &str) -> bool {
    match event {
        ChangeEvent::Renamed {
            old_path,
            new_entry,
            ..
        } => {
            new_entry.display_name == name
                || old_path
                    .as_path()
                    .file_name()
                    .is_some_and(|found| found == std::ffi::OsStr::new(name))
        }
        _ => event_name(event).is_some_and(|found| found == name),
    }
}

pub(super) async fn watch_recursive_is_unsupported<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w"));
    let dir = h.vpath("w")?;
    let options = WatchOptions {
        recursive: true,
        debounce_ms: None,
    };
    match h.fs().watch(&dir, options).await {
        Err(EngineError::Unsupported { operation }) if operation == "watch.recursive" => {}
        other => {
            return Err(format!(
                "watch of {dir} with recursive: true: expected Unsupported(\"watch.recursive\"), got {other:?}"
            ));
        }
    }
    ensure_eq(
        h.counting().total(),
        0,
        "platform calls for a recursive watch",
    )
}

pub(super) async fn watch_of_file_or_missing_path_fails<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a").file("a/x.txt", b"x"));
    let file = h.vpath("a/x.txt")?;
    match h.fs().watch(&file, WatchOptions::default()).await {
        Err(EngineError::NotDirectory { path }) if path == file => {}
        other => {
            return Err(format!(
                "watch of a file: expected NotDirectory for that path, got {other:?}"
            ));
        }
    }
    let missing = h.vpath("a/gone")?;
    expect_not_found(
        h.fs().watch(&missing, WatchOptions::default()).await,
        &missing,
        "watch",
    )?;
    ensure_eq(
        h.counting().count(PlatformOp::Watch),
        0,
        "PlatformFs::watch calls for a file or a missing path",
    )
}

pub(super) async fn watch_denied_is_permission_denied<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().denied("locked"));
    let dir = h.vpath("locked")?;
    match h.fs().watch(&dir, WatchOptions::default()).await {
        Err(EngineError::PermissionDenied { path }) if path == dir => Ok(()),
        other => Err(format!(
            "watch of a denied directory: expected PermissionDenied for that path, got {other:?}"
        )),
    }
}

pub(super) async fn watch_reports_isolated_changes<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w").file("w/old.txt", b"old"));
    let dir = h.vpath("w")?;
    let mut handle = open_watch(h.fs(), &dir, WatchOptions::default()).await?;

    let created = FixtureChange::CreateFile {
        path: "w/new.txt".into(),
        bytes: b"new".to_vec(),
        hidden: false,
    };
    h.apply(factory, &created)?;
    wait_for(
        &mut handle,
        |event| matches!(event, ChangeEvent::Created { entry } if entry.display_name == "new.txt"),
        "Created for new.txt",
    )
    .await?;

    let written = FixtureChange::Write {
        path: "w/new.txt".into(),
        bytes: b"changed".to_vec(),
    };
    h.apply(factory, &written)?;
    wait_for(
        &mut handle,
        |event| matches!(event, ChangeEvent::Modified { entry } if entry.display_name == "new.txt"),
        "Modified for new.txt",
    )
    .await?;

    let renamed = FixtureChange::Rename {
        from: "w/new.txt".into(),
        to: "w/renamed.txt".into(),
    };
    h.apply(factory, &renamed)?;
    wait_for(
        &mut handle,
        |event| matches!(event, ChangeEvent::Renamed { new_entry, .. } if new_entry.display_name == "renamed.txt"),
        "Renamed to renamed.txt",
    )
    .await?;

    let removed = FixtureChange::Remove {
        path: "w/renamed.txt".into(),
    };
    h.apply(factory, &removed)?;
    wait_for(
        &mut handle,
        |event| matches!(event, ChangeEvent::Removed { .. } if mentions(event, "renamed.txt")),
        "Removed for renamed.txt",
    )
    .await?;
    Ok(())
}

pub(super) async fn watch_event_identity_matches_list<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w").file("w/a.txt", b"a"));
    let dir = h.vpath("w")?;
    let before = list_ok(h.fs(), &dir, opts(true, None, None)).await?;
    let a_before = entry_named(&before.entries, "a.txt")?.clone();

    let mut handle = open_watch(h.fs(), &dir, WatchOptions::default()).await?;

    let created = FixtureChange::CreateFile {
        path: "w/b.txt".into(),
        bytes: b"b".to_vec(),
        hidden: false,
    };
    h.apply(factory, &created)?;
    let events = wait_for(
        &mut handle,
        |event| matches!(event, ChangeEvent::Created { entry } if entry.display_name == "b.txt"),
        "Created for b.txt",
    )
    .await?;

    let removed = FixtureChange::Remove {
        path: "w/a.txt".into(),
    };
    h.apply(factory, &removed)?;
    let more = wait_for(
        &mut handle,
        |event| matches!(event, ChangeEvent::Removed { .. } if mentions(event, "a.txt")),
        "Removed for a.txt",
    )
    .await?;

    let after = list_ok(h.fs(), &dir, opts(true, None, None)).await?;
    let b_after = entry_named(&after.entries, "b.txt")?.clone();
    let Some(ChangeEvent::Created { entry }) = events.iter().find(|event| upserts(event, "b.txt"))
    else {
        return Err("the Created event for b.txt is missing".to_owned());
    };
    ensure_eq(
        (entry.display_name.clone(), entry.id.clone(), entry.kind),
        (
            b_after.display_name.clone(),
            b_after.id.clone(),
            b_after.kind,
        ),
        "the Created entry against list",
    )?;
    ensure_eq(
        entry.path.clone(),
        b_after.path.clone(),
        "the Created path against list",
    )?;

    let Some(ChangeEvent::Removed { id, path }) = more
        .iter()
        .find(|event| matches!(event, ChangeEvent::Removed { .. }))
    else {
        return Err("the Removed event for a.txt is missing".to_owned());
    };
    ensure_eq(
        id,
        &a_before.id,
        "the Removed id against the earlier listing",
    )?;
    ensure_eq(
        path,
        &a_before.path,
        "the Removed path against the earlier listing",
    )?;

    // Requirements 9.8 and 9.9: a `Renamed` names the old entry and the new
    // entry exactly as `list` does, on both sides.
    let renamed = FixtureChange::Rename {
        from: "w/b.txt".into(),
        to: "w/c.txt".into(),
    };
    h.apply(factory, &renamed)?;
    let moved = wait_for(
        &mut handle,
        |event| matches!(event, ChangeEvent::Renamed { .. }),
        "Renamed for c.txt",
    )
    .await?;
    let after_rename = list_ok(h.fs(), &dir, opts(true, None, None)).await?;
    let c_after = entry_named(&after_rename.entries, "c.txt")?.clone();
    let Some(ChangeEvent::Renamed {
        old_id,
        old_path,
        new_entry,
    }) = moved
        .iter()
        .find(|event| matches!(event, ChangeEvent::Renamed { .. }))
    else {
        return Err("the Renamed event for c.txt is missing".to_owned());
    };
    ensure_eq(
        old_id,
        &b_after.id,
        "the Renamed old_id against the earlier listing",
    )?;
    ensure_eq(
        old_path,
        &b_after.path,
        "the Renamed old_path against the earlier listing",
    )?;
    ensure_eq(
        (
            new_entry.display_name.clone(),
            new_entry.id.clone(),
            new_entry.kind,
        ),
        (
            c_after.display_name.clone(),
            c_after.id.clone(),
            c_after.kind,
        ),
        "the Renamed new_entry against list",
    )?;
    ensure_eq(
        new_entry.path.clone(),
        c_after.path.clone(),
        "the Renamed new path against list",
    )
}

pub(super) async fn watch_merges_a_burst<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w").file("w/f.txt", b"0"));
    let dir = h.vpath("w")?;
    let options = WatchOptions {
        recursive: false,
        debounce_ms: Some(1000),
    };
    let mut handle = open_watch(h.fs(), &dir, options).await?;

    for round in 0..50 {
        let write = FixtureChange::Write {
            path: "w/f.txt".into(),
            bytes: format!("{round}").into_bytes(),
        };
        h.apply(factory, &write)?;
    }

    let events = collect_for_window(&mut handle).await;
    let for_file: Vec<&ChangeEvent> = events
        .iter()
        .filter(|event| mentions(event, "f.txt"))
        .collect();
    ensure_eq(for_file.len(), 1, "events naming f.txt after 50 writes")?;
    ensure(matches!(for_file[0], ChangeEvent::Modified { .. }), || {
        format!("expected one Modified, got {:?}", for_file[0])
    })
}

pub(super) async fn watch_atomic_save_upserts_target<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new().dir("w").file("w/target.txt", b"old"),
    );
    let dir = h.vpath("w")?;
    let before = list_ok(h.fs(), &dir, opts(true, None, None)).await?;
    let mut map: BTreeMap<String, Entry> = before
        .entries
        .iter()
        .cloned()
        .map(|entry| (entry.id.as_str().to_owned(), entry))
        .collect();

    // 1000 ms, like the burst case: a slow machine must not split the save
    // into two windows, which would legitimately deliver `Created tmp.txt`
    // first (Requirement 7.4).
    let options = WatchOptions {
        recursive: false,
        debounce_ms: Some(1000),
    };
    let mut handle = open_watch(h.fs(), &dir, options).await?;

    for change in [
        FixtureChange::CreateFile {
            path: "w/tmp.txt".into(),
            bytes: b"new".to_vec(),
            hidden: false,
        },
        FixtureChange::Write {
            path: "w/tmp.txt".into(),
            bytes: b"newer".to_vec(),
        },
        FixtureChange::Rename {
            from: "w/tmp.txt".into(),
            to: "w/target.txt".into(),
        },
    ] {
        h.apply(factory, &change)?;
    }

    // Requirement 7.2: exactly one upsert for the target — `Created` when the
    // platform reports no removal, `Modified` when it does — and never a
    // `Renamed` from the temporary name.
    let events = wait_for(
        &mut handle,
        |event| upserts(event, "target.txt"),
        "an upsert for target.txt after the atomic save",
    )
    .await?;
    let mut events = events;
    events.extend(collect_quiet(&mut handle, Duration::from_millis(1200)).await);

    ensure_eq(
        events
            .iter()
            .filter(|event| upserts(event, "target.txt"))
            .count(),
        1,
        "upserts for target.txt after the atomic save",
    )?;
    ensure(
        !events
            .iter()
            .any(|event| matches!(event, ChangeEvent::Renamed { .. })),
        || format!("a rename over an existing target must not be a Renamed: {events:?}"),
    )?;
    ensure(
        !events.iter().any(|event| mentions(event, "tmp.txt")),
        || format!("an event names the temporary file: {events:?}"),
    )?;
    ensure(
        !events
            .iter()
            .any(|event| matches!(event, ChangeEvent::RescanRequired { .. })),
        || format!("the save produced a rescan: {events:?}"),
    )?;

    for event in &events {
        apply_rule(&mut map, event);
    }
    let after = list_ok(h.fs(), &dir, opts(true, None, None)).await?;
    ensure_eq(
        identity_triples(map.into_values()),
        identity_triples(after.entries),
        "the applied events against the listing after the save",
    )
}

pub(super) async fn watch_reports_hidden_entries<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w"));
    let dir = h.vpath("w")?;
    let mut handle = open_watch(h.fs(), &dir, WatchOptions::default()).await?;

    let created = FixtureChange::CreateFile {
        path: "w/.hidden".into(),
        bytes: b"h".to_vec(),
        hidden: true,
    };
    h.apply(factory, &created)?;
    let events = wait_for(
        &mut handle,
        |event| matches!(event, ChangeEvent::Created { entry } if entry.display_name == ".hidden"),
        "Created for .hidden",
    )
    .await?;
    let Some(ChangeEvent::Created { entry }) = events.last() else {
        return Err("the Created event for .hidden is missing".to_owned());
    };
    ensure(entry.hidden, || {
        "the Created event for .hidden does not report it as hidden".to_owned()
    })
}

/// Waits for `RescanRequired` for `dir`, then for the end of the stream.
async fn expect_gone_stream(handle: &mut WatchHandle, dir: &VfsPath, what: &str) -> CaseResult {
    let events = wait_for(
        handle,
        |event| matches!(event, ChangeEvent::RescanRequired { .. }),
        &format!("RescanRequired after {what}"),
    )
    .await?;
    let Some(ChangeEvent::RescanRequired { path }) = events.last() else {
        return Err("the RescanRequired event is missing".to_owned());
    };
    ensure_eq(path, dir, "the path of the final RescanRequired")?;
    wait_for_end(handle, what).await?;
    Ok(())
}

pub(super) async fn watched_dir_removed_ends_stream<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w").file("w/f.txt", b"f"));
    let dir = h.vpath("w")?;
    let mut handle = open_watch(h.fs(), &dir, WatchOptions::default()).await?;
    let change = FixtureChange::Remove { path: "w".into() };
    h.apply(factory, &change)?;
    expect_gone_stream(&mut handle, &dir, "the watched directory was removed").await
}

pub(super) async fn watched_dir_renamed_ends_stream<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w").file("w/f.txt", b"f"));
    let dir = h.vpath("w")?;
    let mut handle = open_watch(h.fs(), &dir, WatchOptions::default()).await?;
    let change = FixtureChange::Rename {
        from: "w".into(),
        to: "w-moved".into(),
    };
    h.apply(factory, &change)?;
    expect_gone_stream(&mut handle, &dir, "the watched directory was renamed").await
}

pub(super) async fn watch_close_releases_the_platform_watch<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w"));
    let dir = h.vpath("w")?;
    let mut handle = open_watch(h.fs(), &dir, WatchOptions::default()).await?;
    ensure_eq(h.gated().watches_opened(), 1, "watches opened")?;

    handle.close();
    handle.close();
    let after_close = tokio::time::timeout(Duration::from_secs(1), handle.next()).await;
    ensure(matches!(after_close, Ok(None)), || {
        format!("next() after close(): expected None, got {after_close:?}")
    })?;

    ensure_eq(h.gated().watches_opened(), 1, "watches opened at the end")?;
    wait_for_counter(|| h.gated().watch_drops() >= 1, "the platform watch's drop").await?;
    ensure_eq(h.gated().watch_drops(), 1, "watches dropped at the end")
}

pub(super) async fn watch_does_not_block_the_runtime<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w").file("w/f.txt", b"f"));
    let dir = h.vpath("w")?;
    let mut handle = open_watch(h.fs(), &dir, WatchOptions::default()).await?;

    // Hold one `next()` pending while a `list` runs on the same runtime.
    let mut pending = Box::pin(handle.next());
    let listed = tokio::select! {
        _ = &mut pending => {
            return Err("next() completed before any change was made".to_owned());
        }
        listed = tokio::time::timeout(
            WATCH_TIMEOUT,
            h.fs().list(&dir, opts(false, None, None)),
        ) => listed,
    };
    match listed {
        Err(_) => {
            return Err("a list did not complete while next() was pending".to_owned());
        }
        Ok(page) => {
            page.map_err(|e| format!("list while watching failed: {e}"))?;
        }
    }

    // The still-pending `next()` then receives a later change.
    let created = FixtureChange::CreateFile {
        path: "w/g.txt".into(),
        bytes: b"g".to_vec(),
        hidden: false,
    };
    h.apply(factory, &created)?;
    let received = tokio::time::timeout(WATCH_TIMEOUT, &mut pending).await;
    match received {
        Ok(Some(Ok(ChangeEvent::Created { entry }))) if entry.display_name == "g.txt" => Ok(()),
        other => Err(format!(
            "the pending next() after a later change: expected Created for g.txt, got {other:?}"
        )),
    }
}

// ---------------------------------------------------------------------------
// Cursor rejection
// ---------------------------------------------------------------------------

pub(super) async fn stale_or_mismatched_cursor_is_rejected<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let fixture = Fixture::new()
        .dir("c1")
        .bulk("c1", 5, |_| false)
        .dir("c2")
        .bulk("c2", 5, |_| false);
    let h = Harness::new(factory, &fixture);
    let c1 = h.vpath("c1")?;
    let c2 = h.vpath("c2")?;

    // A token that was never issued.
    expect_invalid_path(
        h.fs()
            .list(&c1, opts(false, Some(1), Some("0".repeat(32))))
            .await,
        &[REASON_UNKNOWN],
        "a token that was never issued",
    )?;

    // A used token is dead, and the continuation carries a new one.
    let page1 = list_ok(h.fs(), &c1, opts(false, Some(1), None)).await?;
    let used = page1.next_cursor.ok_or("page 1 has no cursor")?;
    let page2 = list_ok(h.fs(), &c1, opts(false, Some(1), Some(used.clone()))).await?;
    let fresh = page2.next_cursor.ok_or("page 2 has no cursor")?;
    ensure(fresh != used, || {
        "a continuation page reused the previous token".to_owned()
    })?;
    expect_invalid_path(
        h.fs().list(&c1, opts(false, Some(1), Some(used))).await,
        &[REASON_UNKNOWN],
        "a token that was already used",
    )?;
    // The fresh token still finishes the listing.
    let rest = list_ok(h.fs(), &c1, opts(false, Some(1000), Some(fresh))).await?;
    ensure_eq(rest.entries.len(), 3, "entries left after two pages")?;
    ensure_eq(rest.next_cursor, None, "next_cursor of the last page")?;

    // A token presented for another directory.
    let page = list_ok(h.fs(), &c1, opts(false, Some(1), None)).await?;
    let token = page.next_cursor.ok_or("the page for c1 has no cursor")?;
    expect_invalid_path(
        h.fs().list(&c2, opts(false, Some(1), Some(token))).await,
        &[REASON_MISMATCH],
        "a token for a different directory",
    )?;

    // A token presented with a different include_hidden value.
    let page = list_ok(h.fs(), &c1, opts(false, Some(1), None)).await?;
    let token = page
        .next_cursor
        .ok_or("the second page for c1 has no cursor")?;
    expect_invalid_path(
        h.fs().list(&c1, opts(true, Some(1), Some(token))).await,
        &[REASON_MISMATCH],
        "a token with a different include_hidden",
    )
}

// ---------------------------------------------------------------------------
// E8: create_dir and rename
// ---------------------------------------------------------------------------

/// Checks that `result` is `AlreadyExists` for exactly `path`.
fn expect_already_exists<T: std::fmt::Debug>(
    result: Result<T, EngineError>,
    path: &VfsPath,
    what: &str,
) -> CaseResult {
    match result {
        Err(EngineError::AlreadyExists { path: reported }) if &reported == path => Ok(()),
        other => Err(format!(
            "{what}: expected AlreadyExists for {path}, got {other:?}"
        )),
    }
}

/// Checks that `result` is `InvalidName` carrying `reason`.
fn expect_invalid_name<T: std::fmt::Debug>(
    result: Result<T, EngineError>,
    reason: NameRule,
    what: &str,
) -> CaseResult {
    match result {
        Err(EngineError::InvalidName { reason: got, .. }) if got == reason => Ok(()),
        other => Err(format!(
            "{what}: expected InvalidName({reason:?}), got {other:?}"
        )),
    }
}

pub(super) async fn create_dir_returns_entry_matching_stat<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a"));
    let parent = h.vpath("a")?;
    let created = h
        .fs()
        .create_dir(&parent, "new")
        .await
        .map_err(|e| format!("create_dir: {e}"))?;
    ensure_eq(created.kind, EntryKind::Directory, "the created kind")?;
    ensure_eq(created.display_name, "new".to_owned(), "the created name")?;

    let target = h.vpath("a/new")?;
    let stat = stat_ok(h.fs(), &target).await?;
    ensure_eq(
        stat.id.clone(),
        created.id.clone(),
        "stat and create_dir ids",
    )?;
    ensure_eq(stat.kind, EntryKind::Directory, "the stat kind")?;

    let page = list_ok(h.fs(), &parent, opts(false, None, None)).await?;
    ensure_eq(
        sorted_names(&page.entries),
        vec!["new".to_owned()],
        "the listing",
    )?;
    Ok(())
}

pub(super) async fn create_dir_refuses_a_taken_name<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("a")
            .file("a/f.txt", b"x")
            .symlink("a/l", "a/missing"),
    );
    let parent = h.vpath("a")?;
    let taken = h.vpath("a/f.txt")?;
    expect_already_exists(
        h.fs().create_dir(&parent, "f.txt").await,
        &taken,
        "create_dir onto a file",
    )?;
    ensure_eq(
        stat_ok(h.fs(), &taken).await?.size,
        Some(1),
        "the file after a refused create",
    )?;

    // A dangling link holds the name too, so the create must not write
    // through it.
    if factory.capabilities().symlinks {
        let link = h.vpath("a/l")?;
        expect_already_exists(
            h.fs().create_dir(&parent, "l").await,
            &link,
            "create_dir onto a dangling link",
        )?;
    }
    Ok(())
}

pub(super) async fn create_dir_reports_the_broken_name_rule<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a"));
    let parent = h.vpath("a")?;
    h.counting().clear();

    expect_invalid_name(
        h.fs().create_dir(&parent, "").await,
        NameRule::Empty,
        "an empty name",
    )?;
    expect_invalid_name(
        h.fs().create_dir(&parent, "a/b").await,
        NameRule::Separator,
        "a name with a separator",
    )?;
    expect_invalid_name(
        h.fs().create_dir(&parent, ".").await,
        NameRule::DotOrDotDot,
        "a dot name",
    )?;
    // A rule is checked before any filesystem call: no creating call was made.
    ensure_eq(
        h.counting().count(PlatformOp::CreateDir),
        0,
        "creating calls for refused names",
    )?;
    Ok(())
}

pub(super) async fn create_dir_missing_or_file_parent<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a").file("a/f.txt", b"x"));

    let missing = h.vpath("missing")?;
    expect_not_found(
        h.fs().create_dir(&missing, "x").await,
        &missing,
        "create_dir",
    )?;

    let file_parent = h.vpath("a/f.txt")?;
    match h.fs().create_dir(&file_parent, "x").await {
        Err(EngineError::NotDirectory { path }) if path == file_parent => Ok(()),
        other => Err(format!(
            "create_dir inside a file: expected NotDirectory for that path, got {other:?}"
        )),
    }
}

pub(super) async fn create_dir_foreign_provider_never_reaches_platform<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a"));
    h.counting().clear();
    let foreign = h.foreign_vpath("a")?;
    expect_invalid_path(
        h.fs().create_dir(&foreign, "x").await,
        &[],
        "a foreign create_dir",
    )?;
    ensure_eq(
        h.counting().total(),
        0,
        "platform calls for a foreign create_dir",
    )?;
    Ok(())
}

pub(super) async fn create_dir_is_reported_by_the_watch<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w"));
    let dir = h.vpath("w")?;
    let mut handle = open_watch(h.fs(), &dir, WatchOptions::default()).await?;

    let created = h
        .fs()
        .create_dir(&dir, "sub")
        .await
        .map_err(|e| format!("create_dir: {e}"))?;
    let events = wait_for(
        &mut handle,
        |event| matches!(event, ChangeEvent::Created { entry } if entry.display_name == "sub"),
        "Created for sub",
    )
    .await?;
    let Some(ChangeEvent::Created { entry }) = events.iter().find(
        |event| matches!(event, ChangeEvent::Created { entry } if entry.display_name == "sub"),
    ) else {
        return Err("the Created event for sub is missing".to_owned());
    };
    ensure_eq(
        entry.id.clone(),
        created.id.clone(),
        "the watcher and returned ids",
    )?;
    ensure_eq(entry.kind, EntryKind::Directory, "the watched kind")?;
    Ok(())
}

pub(super) async fn rename_returns_an_entry_with_a_new_id<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a").file("a/x.txt", b"x"));
    let source = h.vpath("a/x.txt")?;
    let before = stat_ok(h.fs(), &source).await?;

    let renamed = h
        .fs()
        .rename(&source, "y.txt")
        .await
        .map_err(|e| format!("rename: {e}"))?;
    ensure_eq(renamed.display_name, "y.txt".to_owned(), "the new name")?;
    ensure(renamed.id != before.id, || {
        format!("the id did not change: {}", renamed.id)
    })?;
    ensure_eq(renamed.kind, EntryKind::File, "the renamed kind")?;

    let target = h.vpath("a/y.txt")?;
    let stat = stat_ok(h.fs(), &target).await?;
    ensure_eq(stat.id.clone(), renamed.id.clone(), "stat and rename ids")?;
    expect_not_found(h.fs().stat(&source).await, &source, "stat of the old name")?;

    let page = list_ok(h.fs(), &h.vpath("a")?, opts(false, None, None)).await?;
    ensure_eq(
        sorted_names(&page.entries),
        vec!["y.txt".to_owned()],
        "the listing",
    )?;
    Ok(())
}

pub(super) async fn rename_never_replaces<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("a")
            .dir("a/d1")
            .dir("a/d2")
            .file("a/x.txt", b"x")
            .file("a/y.txt", b"yy"),
    );
    let x = h.vpath("a/x.txt")?;
    let y = h.vpath("a/y.txt")?;
    let d1 = h.vpath("a/d1")?;
    let d2 = h.vpath("a/d2")?;

    for (from, to, what) in [
        (&x, &y, "a file onto a file"),
        (&d1, &d2, "a directory onto a directory"),
        (&x, &d2, "a file onto a directory"),
    ] {
        expect_already_exists(
            h.fs()
                .rename(
                    from,
                    to.file_name().and_then(|n| n.to_str()).unwrap_or_default(),
                )
                .await,
            to,
            what,
        )?;
    }

    ensure_eq(
        stat_ok(h.fs(), &x).await?.size,
        Some(1),
        "x.txt after refusals",
    )?;
    ensure_eq(
        stat_ok(h.fs(), &y).await?.size,
        Some(2),
        "y.txt after refusals",
    )?;
    ensure_eq(
        stat_ok(h.fs(), &d1).await?.kind,
        EntryKind::Directory,
        "d1 after refusals",
    )?;
    ensure_eq(
        stat_ok(h.fs(), &d2).await?.kind,
        EntryKind::Directory,
        "d2 after refusals",
    )?;
    Ok(())
}

pub(super) async fn rename_to_the_same_name_is_a_noop<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a").file("a/x.txt", b"x"));
    let path = h.vpath("a/x.txt")?;
    h.counting().clear();
    let returned = h
        .fs()
        .rename(&path, "x.txt")
        .await
        .map_err(|e| format!("no-op rename: {e}"))?;
    let stat = stat_ok(h.fs(), &path).await?;
    ensure_eq(returned.id.clone(), stat.id.clone(), "the no-op entry")?;
    ensure_eq(
        h.counting().count(PlatformOp::RenameNoReplace),
        0,
        "rename calls for an unchanged name",
    )?;
    Ok(())
}

pub(super) async fn rename_case_only_leaves_one_entry<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a").file("a/notes.txt", b"x"));
    let path = h.vpath("a/notes.txt")?;
    let renamed = h
        .fs()
        .rename(&path, "Notes.txt")
        .await
        .map_err(|e| format!("case-only rename: {e}"))?;
    ensure_eq(
        renamed.display_name,
        "Notes.txt".to_owned(),
        "the new spelling",
    )?;

    let page = list_ok(h.fs(), &h.vpath("a")?, opts(false, None, None)).await?;
    // On a case-sensitive filesystem this is an ordinary rename; on NTFS it
    // proves `MoveFileExW` accepted a target that "exists" as the source.
    ensure_eq(
        page.entries.len(),
        1,
        "the number of entries after a case-only rename",
    )?;
    ensure_eq(
        sorted_names(&page.entries),
        vec!["Notes.txt".to_owned()],
        "the single entry",
    )?;
    Ok(())
}

pub(super) async fn rename_of_a_link_renames_the_link<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("a")
            .file("a/target.txt", b"t")
            .symlink("a/l", "a/target.txt"),
    );
    let link = h.vpath("a/l")?;
    let renamed = h
        .fs()
        .rename(&link, "moved")
        .await
        .map_err(|e| format!("rename of a link: {e}"))?;
    ensure_eq(renamed.kind, EntryKind::Symlink, "the renamed kind")?;
    ensure(
        renamed
            .symlink_target
            .as_deref()
            .is_some_and(|target| target.ends_with("target.txt")),
        || format!("the link target changed: {:?}", renamed.symlink_target),
    )?;
    // The target is untouched.
    ensure_eq(
        stat_ok(h.fs(), &h.vpath("a/target.txt")?).await?.size,
        Some(1),
        "the link target after the rename",
    )?;
    expect_not_found(h.fs().stat(&link).await, &link, "stat of the old link name")?;
    Ok(())
}

pub(super) async fn rename_root_and_missing_path<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a"));
    // The fixture root is an ordinary directory; requirement 7.5 is about a
    // filesystem root, which is the last ancestor of any path.
    let fixture_root = h.root_vpath()?;
    let native_root = fixture_root
        .as_path()
        .ancestors()
        .last()
        .map(std::path::Path::to_path_buf)
        .ok_or_else(|| "the fixture root has no ancestors".to_owned())?;
    let root = VfsPath::new(provider(), native_root)
        .map_err(|e| format!("cannot build the filesystem root path: {e}"))?;
    expect_invalid_path(
        h.fs().rename(&root, "x").await,
        &["root"],
        "rename of a root",
    )?;

    let missing = h.vpath("missing")?;
    expect_not_found(
        h.fs().rename(&missing, "x").await,
        &missing,
        "rename of a missing path",
    )?;
    Ok(())
}

pub(super) async fn rename_is_reported_by_the_watch_as_renamed<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w").file("w/a.txt", b"a"));
    let dir = h.vpath("w")?;
    let source = h.vpath("w/a.txt")?;
    let before = stat_ok(h.fs(), &source).await?;
    let mut handle = open_watch(h.fs(), &dir, WatchOptions::default()).await?;

    let renamed = h
        .fs()
        .rename(&source, "a2.txt")
        .await
        .map_err(|e| format!("rename: {e}"))?;
    let events = wait_for(
        &mut handle,
        |event| match event {
            ChangeEvent::Renamed { new_entry, .. } => new_entry.display_name == "a2.txt",
            _ => false,
        },
        "Renamed to a2.txt",
    )
    .await?;
    let Some(ChangeEvent::Renamed { old_id, new_entry, .. }) = events
        .iter()
        .find(|event| matches!(event, ChangeEvent::Renamed { new_entry, .. } if new_entry.display_name == "a2.txt"))
    else {
        return Err("the Renamed event for a2.txt is missing".to_owned());
    };
    ensure_eq(old_id.clone(), before.id, "the old id in the event")?;
    ensure_eq(new_entry.id.clone(), renamed.id, "the new id in the event")?;
    Ok(())
}

/// A copy request into `dest`.
fn copy_into(sources: Vec<VfsPath>, dest: VfsPath) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::Copy,
        sources,
        destination: Some(dest),
    }
}

/// A move request into `dest`.
fn move_into(sources: Vec<VfsPath>, dest: VfsPath) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::Move,
        sources,
        destination: Some(dest),
    }
}

/// A permanent delete of `sources`.
fn delete_of(sources: Vec<VfsPath>) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::DeletePermanently,
        sources,
        destination: None,
    }
}

/// A Trash request for `sources`.
fn trash_of(sources: Vec<VfsPath>) -> OperationRequest {
    OperationRequest {
        kind: OperationKind::Trash,
        sources,
        destination: None,
    }
}

pub(super) async fn start_rejects_a_destination_inside_a_source<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new().dir("a").dir("a/inner").file("a/f.txt", b"x"),
    );
    let err = h
        .fs()
        .start(copy_into(vec![h.vpath("a")?], h.vpath("a/inner")?))
        .await
        .expect_err("a destination inside its source must be refused");
    ensure(
        matches!(err, EngineError::DestinationInsideSource { .. }),
        || format!("expected DestinationInsideSource, got {err:?}"),
    )?;

    let creating = [
        PlatformOp::CreateDir,
        PlatformOp::CreateNew,
        PlatformOp::RenameNoReplace,
        PlatformOp::CreateSymlink,
    ];
    let touched: usize = creating.iter().map(|op| h.counting().count(*op)).sum();
    ensure_eq(touched, 0, "creating calls after a refused request")?;
    Ok(())
}

pub(super) async fn start_rejects_bad_destinations<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a").file("f.txt", b"x"));
    let source = h.vpath("f.txt")?;

    let missing = h.vpath("a/missing")?;
    expect_not_found(
        h.fs()
            .start(copy_into(vec![source.clone()], missing.clone()))
            .await,
        &missing,
        "start with a missing destination",
    )?;

    let file = h.vpath("f.txt")?;
    let refused = h.fs().start(copy_into(vec![source], file)).await;
    ensure(
        matches!(refused, Err(EngineError::NotDirectory { .. })),
        || format!("expected NotDirectory for a file destination, got {refused:?}"),
    )?;
    Ok(())
}

pub(super) async fn start_collapses_duplicates_and_nesting<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("d")
            .file("d/x.txt", b"x")
            .file("a.txt", b"a")
            .dir("dst")
            .dir("dst2"),
    );
    let file = h.vpath("a.txt")?;
    let dir = h.vpath("d")?;
    let nested = h.vpath("d/x.txt")?;

    // A Copy keeps a nested source: the caller asked for two copies.
    let events = run_operation(
        h.fs(),
        copy_into(
            vec![file.clone(), file, dir.clone(), nested.clone()],
            h.vpath("dst")?,
        ),
    )
    .await?;
    let summary = summary_of(&events)?;
    ensure_eq(
        completed_names(&summary),
        vec!["a.txt".to_owned(), "d".to_owned(), "x.txt".to_owned()],
        "completed sources of a copy",
    )?;
    let dst = h.vpath("dst")?;
    ensure_eq(
        names_in(h.fs(), &dst).await?,
        vec!["a.txt".to_owned(), "d".to_owned(), "x.txt".to_owned()],
        "the copy destination",
    )?;
    let leaf = stat_ok(h.fs(), &h.vpath("dst/d/x.txt")?).await?;
    ensure_eq(leaf.kind, EntryKind::File, "the nested file")?;

    // A Move drops a source strictly inside another source.
    let events = run_operation(h.fs(), move_into(vec![dir, nested], h.vpath("dst2")?)).await?;
    let summary = summary_of(&events)?;
    ensure_eq(
        completed_names(&summary),
        vec!["d".to_owned()],
        "completed sources of a move",
    )?;
    let dst2 = h.vpath("dst2")?;
    ensure_eq(
        names_in(h.fs(), &dst2).await?,
        vec!["d".to_owned()],
        "the move destination",
    )?;
    let leaf = stat_ok(h.fs(), &h.vpath("dst2/d/x.txt")?).await?;
    ensure_eq(leaf.kind, EntryKind::File, "the moved nested file")?;
    Ok(())
}

pub(super) async fn start_with_no_sources_finishes_at_once<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("dst"));
    let events = run_operation(h.fs(), copy_into(Vec::new(), h.vpath("dst")?)).await?;
    let summary = summary_of(&events)?;
    ensure(summary.completed.is_empty(), || {
        format!("an empty request completed {:?}", summary.completed)
    })?;
    ensure_eq(summary.failed, 0, "failed items")?;
    ensure_eq(summary.skipped, 0, "skipped entries")?;
    ensure(!summary.cancelled, || {
        "an empty request was cancelled".to_owned()
    })?;
    Ok(())
}

pub(super) async fn copy_into_its_own_folder_keeps_both<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new().dir("a").file("a/report.pdf", b"one"),
    );
    let dest = h.vpath("a")?;
    run_operation(
        h.fs(),
        copy_into(vec![h.vpath("a/report.pdf")?], dest.clone()),
    )
    .await?;
    run_operation(
        h.fs(),
        copy_into(vec![h.vpath("a/report.pdf")?], dest.clone()),
    )
    .await?;
    ensure_eq(
        names_in(h.fs(), &dest).await?,
        vec![
            "report (1).pdf".to_owned(),
            "report (2).pdf".to_owned(),
            "report.pdf".to_owned(),
        ],
        "the folder after two copies into itself",
    )?;
    Ok(())
}

pub(super) async fn copy_conflict_names_follow_the_table<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("a")
            .dir("dst")
            .file("a/report.pdf", b"new")
            .file("dst/report.pdf", b"old")
            .file("dst/report (1).pdf", b"older"),
    );
    let events = run_operation(
        h.fs(),
        copy_into(vec![h.vpath("a/report.pdf")?], h.vpath("dst")?),
    )
    .await?;
    summary_of(&events)?;
    let dst = h.vpath("dst")?;
    ensure_eq(
        names_in(h.fs(), &dst).await?,
        vec![
            "report (1).pdf".to_owned(),
            "report (2).pdf".to_owned(),
            "report.pdf".to_owned(),
        ],
        "the destination",
    )?;
    let copied = read_ok(h.fs(), &h.vpath("dst/report (2).pdf")?, 0, 64).await?;
    ensure_eq(copied.bytes, b"new".to_vec(), "the copied bytes")?;
    Ok(())
}

pub(super) async fn copy_of_a_tree_is_exact<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("src")
            .dir("src/sub")
            .file("src/a.txt", b"hello")
            .file("src/sub/b.bin", [0u8, 1, 2])
            .file("src/sub/empty", b"")
            .dir("dst"),
    );
    let events = run_operation(h.fs(), copy_into(vec![h.vpath("src")?], h.vpath("dst")?)).await?;
    let summary = summary_of(&events)?;
    ensure_eq(summary.failed, 0, "failed items")?;
    ensure_eq(
        completed_names(&summary),
        vec!["src".to_owned()],
        "completed sources",
    )?;

    ensure_eq(
        names_in(h.fs(), &h.vpath("dst")?).await?,
        vec!["src".to_owned()],
        "the destination",
    )?;
    ensure_eq(
        names_in(h.fs(), &h.vpath("dst/src")?).await?,
        vec!["a.txt".to_owned(), "sub".to_owned()],
        "the copied root",
    )?;
    ensure_eq(
        names_in(h.fs(), &h.vpath("dst/src/sub")?).await?,
        vec!["b.bin".to_owned(), "empty".to_owned()],
        "the copied subdirectory",
    )?;
    let text = read_ok(h.fs(), &h.vpath("dst/src/a.txt")?, 0, 64).await?;
    ensure_eq(text.bytes, b"hello".to_vec(), "the copied text")?;
    let binary = read_ok(h.fs(), &h.vpath("dst/src/sub/b.bin")?, 0, 64).await?;
    ensure_eq(binary.bytes, vec![0, 1, 2], "the copied binary")?;
    let empty = read_ok(h.fs(), &h.vpath("dst/src/sub/empty")?, 0, 64).await?;
    ensure(empty.bytes.is_empty(), || {
        format!("the empty file copied {:?} bytes", empty.bytes)
    })?;
    Ok(())
}

pub(super) async fn copy_recreates_links_as_links<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("src")
            .dir("dst")
            .file("src/f.txt", b"x")
            .symlink("src/l", "f.txt")
            .symlink("src/dangling", "missing"),
    );
    let events = run_operation(h.fs(), copy_into(vec![h.vpath("src")?], h.vpath("dst")?)).await?;
    let summary = summary_of(&events)?;
    ensure_eq(summary.failed, 0, "failed items")?;

    let original = stat_ok(h.fs(), &h.vpath("src/l")?).await?;
    let link = stat_ok(h.fs(), &h.vpath("dst/src/l")?).await?;
    ensure_eq(link.kind, EntryKind::Symlink, "the copied link kind")?;
    ensure_eq(
        link.symlink_target,
        original.symlink_target,
        "the copied link target",
    )?;
    let original = stat_ok(h.fs(), &h.vpath("src/dangling")?).await?;
    let dangling = stat_ok(h.fs(), &h.vpath("dst/src/dangling")?).await?;
    ensure_eq(dangling.kind, EntryKind::Symlink, "the dangling link kind")?;
    ensure_eq(
        dangling.symlink_target,
        original.symlink_target,
        "the dangling link target",
    )?;
    Ok(())
}

pub(super) async fn copy_skips_a_special_file_without_opening_it<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("src")
            .dir("dst")
            .file("src/keep.txt", b"k")
            .special("src/fifo"),
    );
    let events = run_operation(h.fs(), copy_into(vec![h.vpath("src")?], h.vpath("dst")?)).await?;
    let summary = summary_of(&events)?;
    ensure_eq(summary.failed, 0, "failed items")?;
    ensure_eq(summary.skipped, 1, "skipped entries")?;
    ensure_eq(
        names_in(h.fs(), &h.vpath("dst/src")?).await?,
        vec!["keep.txt".to_owned()],
        "the copied folder",
    )?;

    let fifo = h.native("src/fifo");
    let opened = h.counting().paths(PlatformOp::OpenRead);
    ensure(!opened.iter().any(|path| path == &fifo), || {
        format!("the special file was opened: {opened:?}")
    })?;
    Ok(())
}

pub(super) async fn copy_keeps_the_readonly_flag<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("src")
            .dir("dst")
            .readonly_file("src/ro.txt", b"r"),
    );
    let events = run_operation(h.fs(), copy_into(vec![h.vpath("src")?], h.vpath("dst")?)).await?;
    summary_of(&events)?;
    let entry = stat_ok(h.fs(), &h.vpath("dst/src/ro.txt")?).await?;
    ensure(entry.readonly, || {
        "the copied file is not read-only".to_owned()
    })?;
    Ok(())
}

pub(super) async fn copy_missing_source_fails_only_that_item<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("dst").file("a.txt", b"a"));
    let events = run_operation(
        h.fs(),
        copy_into(
            vec![h.vpath("a.txt")?, h.vpath("missing.txt")?],
            h.vpath("dst")?,
        ),
    )
    .await?;
    let summary = summary_of(&events)?;
    ensure_eq(summary.failed, 1, "failed items")?;
    ensure_eq(
        completed_names(&summary),
        vec!["a.txt".to_owned()],
        "completed sources",
    )?;
    ensure_eq(
        names_in(h.fs(), &h.vpath("dst")?).await?,
        vec!["a.txt".to_owned()],
        "the destination",
    )?;

    let failed = events.iter().find_map(|event| match event {
        OperationEvent::ItemFailed { source, error, .. } => Some((source, error)),
        _ => None,
    });
    let (source, error) = failed.ok_or_else(|| "no ItemFailed event".to_owned())?;
    ensure_eq(
        source
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
        Some("missing.txt".to_owned()),
        "the failed source",
    )?;
    ensure(matches!(error, EngineError::NotFound { .. }), || {
        format!("expected NotFound for the missing source, got {error:?}")
    })?;
    Ok(())
}

pub(super) async fn operation_finishes_exactly_once_and_last<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new().dir("dst").file("a", b"a").file("b", b"b"),
    );
    let events = run_operation(
        h.fs(),
        copy_into(vec![h.vpath("a")?, h.vpath("b")?], h.vpath("dst")?),
    )
    .await?;
    let finished = events
        .iter()
        .filter(|event| matches!(event, OperationEvent::Finished(_)))
        .count();
    ensure_eq(finished, 1, "Finished events")?;
    ensure(
        matches!(events.last(), Some(OperationEvent::Finished(_))),
        || "Finished is not the last event".to_owned(),
    )?;
    for event in &events {
        if let OperationEvent::Progress {
            items_done,
            items_total,
            bytes_done,
            bytes_total,
            ..
        } = event
        {
            ensure(*items_done <= *items_total, || {
                format!("items_done {items_done} exceeds items_total {items_total}")
            })?;
            ensure(*bytes_done <= *bytes_total, || {
                format!("bytes_done {bytes_done} exceeds bytes_total {bytes_total}")
            })?;
        }
    }
    Ok(())
}

pub(super) async fn move_on_one_device_is_a_rename<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a").file("f.txt", b"f"));
    let events = run_operation(h.fs(), move_into(vec![h.vpath("f.txt")?], h.vpath("a")?)).await?;
    summary_of(&events)?;
    ensure_eq(
        h.counting().count(PlatformOp::OpenRead),
        0,
        "file opens on a same-device move",
    )?;
    ensure(h.counting().count(PlatformOp::RenameNoReplace) >= 1, || {
        "no rename was recorded".to_owned()
    })?;
    ensure_eq(
        names_in(h.fs(), &h.vpath("a")?).await?,
        vec!["f.txt".to_owned()],
        "the destination",
    )?;
    let source = h.vpath("f.txt")?;
    expect_not_found(
        h.fs().stat(&source).await,
        &source,
        "stat of the moved source",
    )?;
    Ok(())
}

pub(super) async fn move_into_its_own_folder_is_a_noop<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a").file("a/f.txt", b"f"));
    let events = run_operation(h.fs(), move_into(vec![h.vpath("a/f.txt")?], h.vpath("a")?)).await?;
    let summary = summary_of(&events)?;
    ensure_eq(
        completed_names(&summary),
        vec!["f.txt".to_owned()],
        "completed sources",
    )?;
    ensure_eq(
        h.counting().count(PlatformOp::RenameNoReplace),
        0,
        "renames for a no-op move",
    )?;
    ensure_eq(
        names_in(h.fs(), &h.vpath("a")?).await?,
        vec!["f.txt".to_owned()],
        "the folder",
    )?;
    Ok(())
}

pub(super) async fn move_keeps_both_on_conflict<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("src")
            .dir("dst")
            .file("src/f", b"new")
            .file("dst/f", b"old"),
    );
    let events = run_operation(h.fs(), move_into(vec![h.vpath("src/f")?], h.vpath("dst")?)).await?;
    summary_of(&events)?;
    ensure_eq(
        names_in(h.fs(), &h.vpath("dst")?).await?,
        vec!["f".to_owned(), "f (1)".to_owned()],
        "the destination",
    )?;
    let kept = read_ok(h.fs(), &h.vpath("dst/f")?, 0, 64).await?;
    ensure_eq(kept.bytes, b"old".to_vec(), "the kept bytes")?;
    let moved = read_ok(h.fs(), &h.vpath("dst/f (1)")?, 0, 64).await?;
    ensure_eq(moved.bytes, b"new".to_vec(), "the moved bytes")?;
    Ok(())
}

pub(super) async fn move_across_devices_leaves_one_copy<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("dst")
            .other_device("src")
            .file("src/f.txt", b"hello"),
    );
    let events = run_operation(
        h.fs(),
        move_into(vec![h.vpath("src/f.txt")?], h.vpath("dst")?),
    )
    .await?;
    let summary = summary_of(&events)?;
    ensure_eq(summary.failed, 0, "failed items")?;
    ensure_eq(
        names_in(h.fs(), &h.vpath("dst")?).await?,
        vec!["f.txt".to_owned()],
        "the destination",
    )?;
    let copied = read_ok(h.fs(), &h.vpath("dst/f.txt")?, 0, 64).await?;
    ensure_eq(copied.bytes, b"hello".to_vec(), "the copied bytes")?;
    let source = h.vpath("src/f.txt")?;
    expect_not_found(
        h.fs().stat(&source).await,
        &source,
        "stat of the moved source",
    )?;
    Ok(())
}

pub(super) async fn delete_permanently_removes_the_tree<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("gone")
            .dir("gone/sub")
            .file("gone/sub/f", b"x")
            .file("gone/a", b"a"),
    );
    let events = run_operation(h.fs(), delete_of(vec![h.vpath("gone")?])).await?;
    summary_of(&events)?;
    let gone = h.vpath("gone")?;
    expect_not_found(
        h.fs().stat(&gone).await,
        &gone,
        "stat after a permanent delete",
    )?;
    ensure_eq(
        names_in(h.fs(), &h.root_vpath()?).await?,
        Vec::<String>::new(),
        "the fixture root",
    )?;
    Ok(())
}

pub(super) async fn delete_permanently_keeps_link_targets<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("gone")
            .file("target.txt", b"t")
            .symlink("gone/l", "../target.txt"),
    );
    let events = run_operation(h.fs(), delete_of(vec![h.vpath("gone")?])).await?;
    summary_of(&events)?;
    let target = stat_ok(h.fs(), &h.vpath("target.txt")?).await?;
    ensure_eq(target.kind, EntryKind::File, "the link target")?;
    let link = h.vpath("gone/l")?;
    expect_not_found(h.fs().stat(&link).await, &link, "stat of the deleted link")?;
    Ok(())
}

pub(super) async fn delete_permanently_removes_a_readonly_file<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().readonly_file("ro.txt", b"r"));
    let events = run_operation(h.fs(), delete_of(vec![h.vpath("ro.txt")?])).await?;
    let summary = summary_of(&events)?;
    ensure_eq(summary.failed, 0, "failed items")?;
    let ro = h.vpath("ro.txt")?;
    expect_not_found(
        h.fs().stat(&ro).await,
        &ro,
        "stat after deleting a read-only file",
    )?;
    Ok(())
}

pub(super) async fn trash_removes_the_entry_from_its_folder<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("a").file("a/f.txt", b"f"));
    let events = run_operation(h.fs(), trash_of(vec![h.vpath("a/f.txt")?])).await?;
    let summary = summary_of(&events)?;
    ensure_eq(summary.failed, 0, "failed items")?;
    ensure_eq(
        names_in(h.fs(), &h.vpath("a")?).await?,
        Vec::<String>::new(),
        "the folder after trashing its only entry",
    )?;
    Ok(())
}

pub(super) async fn cancel_twice_and_drop_are_harmless<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("src")
            .dir("dst")
            .file("src/a", vec![b'a'; 4096]),
    );
    let handle = h
        .fs()
        .start(copy_into(vec![h.vpath("src")?], h.vpath("dst")?))
        .await
        .map_err(|e| format!("start: {e}"))?;
    handle.cancel();
    handle.cancel();
    drop(handle);

    // The provider still serves a later operation.
    let events = run_operation(h.fs(), delete_of(vec![h.vpath("dst")?])).await?;
    summary_of(&events)?;
    Ok(())
}

// ---------------------------------------------------------------------------
// AC 12: write_file
// ---------------------------------------------------------------------------

/// Calls that could have a filesystem effect.
///
/// `validate_name` is a pure platform query, so it is not an effect and the
/// "before any platform call" cases count the rest.
fn effectful_calls<P: PlatformFs + Clone>(h: &Harness<P>) -> usize {
    h.counting()
        .calls()
        .iter()
        .filter(|call| call.op != PlatformOp::ValidateName)
        .count()
}

/// The entry a successful write returns and the entry `stat` reports agree.
pub(super) async fn write_create_new_writes_the_file_and_returns_its_entry<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("d"));
    let dir = h.vpath("d")?;
    let bytes = b"hello, write".to_vec();
    let entry = h
        .fs()
        .write_file(&dir, "new.txt", &bytes, WriteMode::CreateNew)
        .await
        .map_err(|e| format!("create-new write failed: {e}"))?;

    let target = dir.join("new.txt").map_err(|e| e.to_string())?;
    ensure_eq(entry.path.clone(), target.clone(), "the returned path")?;
    ensure_eq(entry.display_name.clone(), "new.txt".to_owned(), "the name")?;
    ensure_eq(entry.kind, EntryKind::File, "the entry kind")?;
    ensure_eq(entry.size, Some(bytes.len() as u64), "the entry size")?;

    let stat = stat_ok(h.fs(), &target).await?;
    ensure_eq(entry, stat, "the returned entry and stat")?;

    let read = read_ok(h.fs(), &target, 0, 64).await?;
    ensure_eq(read.bytes.to_vec(), bytes, "the written bytes")?;
    ensure_eq(
        names_in(h.fs(), &dir).await?,
        vec!["new.txt".to_owned()],
        "the folder after the write",
    )
}

/// An existing entry of any kind refuses `CreateNew` and is left alone.
pub(super) async fn write_create_new_refuses_every_existing_entry<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("d")
            .dir("d/folder")
            .file("d/file", b"old")
            .symlink("d/link", "file"),
    );
    let dir = h.vpath("d")?;
    let before = names_in(h.fs(), &dir).await?;

    for name in ["file", "folder", "link"] {
        let target = dir.join(name).map_err(|e| e.to_string())?;
        match h
            .fs()
            .write_file(&dir, name, b"new", WriteMode::CreateNew)
            .await
        {
            Err(EngineError::AlreadyExists { path }) => {
                ensure_eq(path, target, "the refused path")?;
            }
            other => {
                return Err(format!(
                    "CreateNew over the existing `{name}` gave {other:?}, expected AlreadyExists"
                ));
            }
        }
    }

    ensure_eq(
        names_in(h.fs(), &dir).await?,
        before,
        "the folder after the refused writes",
    )?;
    let file = read_ok(h.fs(), &dir.join("file").map_err(|e| e.to_string())?, 0, 64).await?;
    ensure_eq(
        file.bytes.to_vec(),
        b"old".to_vec(),
        "the existing file's bytes",
    )?;
    let link = stat_ok(h.fs(), &dir.join("link").map_err(|e| e.to_string())?).await?;
    ensure_eq(link.kind, EntryKind::Symlink, "the link is still a link")
}

/// `Replace` swaps an existing file's bytes and returns its new entry.
pub(super) async fn write_replace_swaps_the_bytes_and_returns_the_entry<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new().dir("d").file("d/x", b"old content"),
    );
    let dir = h.vpath("d")?;
    let target = dir.join("x").map_err(|e| e.to_string())?;
    let before = stat_ok(h.fs(), &target).await?;

    let bytes = b"a replacement".to_vec();
    let entry = h
        .fs()
        .write_file(&dir, "x", &bytes, WriteMode::Replace)
        .await
        .map_err(|e| format!("replace write failed: {e}"))?;

    ensure_eq(entry.path.clone(), target.clone(), "the returned path")?;
    ensure_eq(entry.kind, EntryKind::File, "the entry kind")?;
    ensure_eq(entry.size, Some(bytes.len() as u64), "the entry size")?;
    ensure_eq(
        entry.id.clone(),
        before.id.clone(),
        "a replacement keeps the entry's identity",
    )?;
    ensure_eq(
        entry,
        stat_ok(h.fs(), &target).await?,
        "returned entry vs stat",
    )?;
    let read = read_ok(h.fs(), &target, 0, 64).await?;
    ensure_eq(read.bytes.to_vec(), bytes, "the new bytes")?;
    ensure_eq(
        names_in(h.fs(), &dir).await?,
        vec!["x".to_owned()],
        "the folder after the replacement",
    )
}

/// `Replace` needs an existing regular file and never follows a link.
pub(super) async fn write_replace_refuses_missing_folder_and_link_targets<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(
        factory,
        &Fixture::new()
            .dir("d")
            .dir("d/folder")
            .file("d/file", b"old")
            .symlink("d/link", "file"),
    );
    let dir = h.vpath("d")?;

    match h
        .fs()
        .write_file(&dir, "missing", b"new", WriteMode::Replace)
        .await
    {
        Err(EngineError::NotFound { path }) => {
            ensure_eq(
                path,
                dir.join("missing").map_err(|e| e.to_string())?,
                "missing target",
            )?;
        }
        other => return Err(format!("Replace of a missing name gave {other:?}")),
    }

    match h
        .fs()
        .write_file(&dir, "folder", b"new", WriteMode::Replace)
        .await
    {
        Err(EngineError::IsDirectory { path }) => {
            ensure_eq(
                path,
                dir.join("folder").map_err(|e| e.to_string())?,
                "folder target",
            )?;
        }
        other => return Err(format!("Replace of a folder gave {other:?}")),
    }

    match h
        .fs()
        .write_file(&dir, "link", b"new", WriteMode::Replace)
        .await
    {
        Err(EngineError::InvalidPath { .. }) => {}
        other => {
            return Err(format!(
                "Replace of a link gave {other:?}, expected InvalidPath"
            ));
        }
    }
    let link = stat_ok(h.fs(), &dir.join("link").map_err(|e| e.to_string())?).await?;
    ensure_eq(link.kind, EntryKind::Symlink, "the link was not followed")?;
    let file = read_ok(h.fs(), &dir.join("file").map_err(|e| e.to_string())?, 0, 64).await?;
    ensure_eq(
        file.bytes.to_vec(),
        b"old".to_vec(),
        "the link target's bytes",
    )?;
    ensure_eq(
        names_in(h.fs(), &dir).await?,
        vec!["file".to_owned(), "folder".to_owned(), "link".to_owned()],
        "the folder after the refused replacements",
    )
}

/// An invalid name is refused before any platform call.
pub(super) async fn write_refuses_invalid_names_without_touching_platform<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("d"));
    let dir = h.vpath("d")?;
    let before = effectful_calls(&h);

    match h
        .fs()
        .write_file(&dir, "bad/name", b"new", WriteMode::CreateNew)
        .await
    {
        Err(EngineError::InvalidName { name, reason }) => {
            ensure_eq(name, "bad/name".to_owned(), "the rejected name")?;
            ensure_eq(reason, NameRule::Separator, "the broken rule")?;
        }
        other => {
            return Err(format!(
                "an invalid name gave {other:?}, expected InvalidName"
            ));
        }
    }

    ensure_eq(
        effectful_calls(&h),
        before,
        "platform effects made for an invalid name",
    )
}

/// The 1 MiB boundary is checked before the platform sees anything.
pub(super) async fn write_enforces_the_one_mib_limit<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("d"));
    let dir = h.vpath("d")?;
    let limit = 1024 * 1024;

    let at_limit = vec![b'a'; limit];
    h.fs()
        .write_file(&dir, "large", &at_limit, WriteMode::CreateNew)
        .await
        .map_err(|e| format!("a write of exactly 1 MiB failed: {e}"))?;
    let read = read_ok(
        h.fs(),
        &dir.join("large").map_err(|e| e.to_string())?,
        0,
        limit as u64 + 1,
    )
    .await?;
    ensure_eq(read.bytes.len(), limit, "the bytes accepted at the limit")?;

    let before = effectful_calls(&h);
    match h
        .fs()
        .write_file(
            &dir,
            "too-large",
            &vec![b'b'; limit + 1],
            WriteMode::CreateNew,
        )
        .await
    {
        Err(EngineError::TooLarge {
            operation,
            limit: reported,
            actual,
        }) => {
            ensure_eq(operation, "write_file".to_owned(), "the refusing operation")?;
            ensure_eq(reported, limit as u64, "the reported limit")?;
            ensure_eq(actual, limit as u64 + 1, "the reported actual size")?;
        }
        other => {
            return Err(format!(
                "a write of 1 MiB + 1 gave {other:?}, expected TooLarge"
            ));
        }
    }
    ensure_eq(
        effectful_calls(&h),
        before,
        "platform effects made for an oversized write",
    )?;
    ensure_eq(
        names_in(h.fs(), &dir).await?,
        vec!["large".to_owned()],
        "the folder after the refused oversized write",
    )
}

/// A parent owned by another provider never reaches the platform.
pub(super) async fn write_foreign_parent_never_reaches_the_platform<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("d"));
    let foreign = h.foreign_vpath("d")?;
    let before = h.counting().total();

    match h
        .fs()
        .write_file(&foreign, "x", b"new", WriteMode::CreateNew)
        .await
    {
        Err(EngineError::InvalidPath { .. }) => {}
        other => {
            return Err(format!(
                "a foreign parent gave {other:?}, expected InvalidPath"
            ));
        }
    }
    ensure_eq(
        h.counting().total(),
        before,
        "platform calls made for a foreign parent",
    )
}

/// Injected writer, finish and replace failures leave the old bytes and no
/// temporary behind.
pub(super) async fn write_failures_clean_up_and_keep_old_bytes<F: FixtureFactory>(
    factory: &F,
) -> CaseResult {
    let failing = [
        PlatformOp::WriteChunk,
        PlatformOp::FinishWrite,
        PlatformOp::ReplaceFile,
    ];

    for op in failing {
        let h = Harness::new(factory, &Fixture::new().dir("d").file("d/x", b"old"));
        let dir = h.vpath("d")?;
        let target = dir.join("x").map_err(|e| e.to_string())?;
        h.inject_fault(factory, Fault::on(op).under(h.native("d")))?;

        let result = h
            .fs()
            .write_file(&dir, "x", b"new bytes", WriteMode::Replace)
            .await;
        ensure(result.is_err(), || {
            format!("an injected {op:?} failure still returned Ok")
        })?;

        let read = read_ok(h.fs(), &target, 0, 64).await?;
        ensure_eq(
            read.bytes.to_vec(),
            b"old".to_vec(),
            &format!("the old bytes after an injected {op:?} failure"),
        )?;
        ensure_eq(
            names_in(h.fs(), &dir).await?,
            vec!["x".to_owned()],
            &format!("the folder after an injected {op:?} failure (no temporary)"),
        )?;
    }

    // `CreateNew` removes the file it created when the write or finish fails.
    for op in [PlatformOp::WriteChunk, PlatformOp::FinishWrite] {
        let h = Harness::new(factory, &Fixture::new().dir("d"));
        let dir = h.vpath("d")?;
        h.inject_fault(factory, Fault::on(op).under(h.native("d")))?;
        let result = h
            .fs()
            .write_file(&dir, "fresh", b"new", WriteMode::CreateNew)
            .await;
        ensure(result.is_err(), || {
            format!("an injected {op:?} failure still returned Ok")
        })?;
        ensure_eq(
            names_in(h.fs(), &dir).await?,
            Vec::<String>::new(),
            &format!("the folder after a failed CreateNew ({op:?})"),
        )?;
    }
    Ok(())
}
