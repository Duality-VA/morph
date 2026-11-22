//! The contract cases, one function per row of the design's table.
//!
//! Each case builds its own fixture, runs against a [`Harness`], and returns
//! `Err(message)` on failure. Entries are compared as sorted names or sets,
//! never by enumeration order.

use std::collections::{BTreeSet, HashSet};
use std::ffi::OsString;
use std::time::{Duration, Instant};

use engine_core::{EngineError, EntryId, EntryKind, ListOptions, Vfs, VfsPath, WatchOptions};

use super::support::{
    CaseResult, Harness, OTHER_PROVIDER, PROVIDER, all_entries, ensure, ensure_eq, entry_named,
    expect_invalid_path, expect_not_found, ids_by_name, list_ok, opts, page_all, provider, read_ok,
    sorted_names, stat_ok,
};
use crate::spi::PlatformFs;
use crate::testing::{Fixture, FixtureFactory, PlatformOp};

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
// AC 12: watch
// ---------------------------------------------------------------------------

pub(super) async fn watch_is_unsupported<F: FixtureFactory>(factory: &F) -> CaseResult {
    let h = Harness::new(factory, &Fixture::new().dir("w"));
    let dir = h.vpath("w")?;
    match h.fs().watch(&dir, WatchOptions::default()).await {
        Err(EngineError::Unsupported { operation }) if operation == "watch" => Ok(()),
        other => Err(format!(
            "watch of {dir}: expected Unsupported(\"watch\"), got {other:?}"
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
