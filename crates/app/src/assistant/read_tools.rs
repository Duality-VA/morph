//! The Engine side of the read tools.
//!
//! Each tool is a bounded `Vfs` call over a request that `ai_host` already
//! validated. The tools are small and combine: `list_folder` and `find` return
//! entries with their metadata, `summarize` totals them, and the walk behind
//! `find` and `summarize` is the same code with the same limits. A result says
//! so whenever a limit cut it short, so the model never presents a partial
//! total as a whole one.

use std::collections::{BTreeMap, VecDeque};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ai_host::tools::read::{self, Query, ReadRequest};
use ai_host::tools::{GroupBy, SortBy, date};
use ai_host::{ToolRequest, ToolResult};
use engine_core::{Entry, EntryKind, ListOptions, ReadOptions, Vfs, VfsPath};
use view_model::assistant::StepId;

/// The entries asked of the provider per page while scanning a folder.
const SCAN_PAGE: u32 = 2_000;

/// Test-only overrides for the walk's visited cap and time limit. The
/// validated bounds stay in force in every build without `cfg(test)`.
#[cfg(test)]
mod walk_limits {
    use std::cell::Cell;

    #[derive(Clone, Copy)]
    pub(super) struct Limits {
        pub(super) visited: usize,
        pub(super) seconds: u64,
    }

    thread_local! {
        static OVERRIDE: Cell<Option<Limits>> = const { Cell::new(None) };
    }

    /// Restores the previous override when the test that set it ends.
    pub(super) struct Guard(Option<Limits>);

    impl Guard {
        pub(super) fn set(limits: Limits) -> Self {
            let previous = OVERRIDE.with(|cell| cell.replace(Some(limits)));
            Self(previous)
        }
    }

    impl Drop for Guard {
        fn drop(&mut self) {
            OVERRIDE.with(|cell| cell.set(self.0));
        }
    }

    pub(super) fn get() -> Option<Limits> {
        OVERRIDE.with(Cell::get)
    }
}

#[cfg(test)]
fn walk_visited_limit(max_visited: usize) -> usize {
    walk_limits::get().map_or(max_visited, |limits| limits.visited)
}

#[cfg(not(test))]
fn walk_visited_limit(max_visited: usize) -> usize {
    max_visited
}

#[cfg(test)]
fn walk_seconds() -> u64 {
    walk_limits::get().map_or(read::MAX_WALK_SECONDS, |limits| limits.seconds)
}

#[cfg(not(test))]
fn walk_seconds() -> u64 {
    read::MAX_WALK_SECONDS
}

/// Runs one already-decided read tool call.
pub async fn read_tool(
    vfs: &Arc<dyn Vfs>,
    scope: &VfsPath,
    show_hidden: bool,
    request: &ToolRequest,
) -> ToolResult {
    let decoded = match read::validate(&request.tool, &request.arguments, scope, show_hidden) {
        Ok(decoded) => decoded,
        Err(error) => return error_result(request.id, error.to_string()),
    };
    match decoded {
        ReadRequest::List {
            path,
            include_hidden,
            limit,
            sort,
            descending,
            offset,
            page,
        } => match scan(vfs, &path, include_hidden, limit).await {
            Ok((entries, cut)) => ok_result(
                request.id,
                list_text(&path, entries, cut, sort, descending, offset, page),
            ),
            Err(message) => error_result(request.id, message),
        },
        ReadRequest::Stat { path } => match vfs.stat(&path).await {
            Ok(entry) => ok_result(request.id, describe(&entry)),
            Err(error) => error_result(request.id, error.to_string()),
        },
        ReadRequest::Read {
            path,
            offset,
            max_bytes,
        } => match vfs.read(&path, ReadOptions { offset, max_bytes }).await {
            Ok(read) => {
                let bytes = read.bytes.len() as u64;
                let text = match readable_text(&read.bytes) {
                    Some(text) => {
                        let mut text = text.to_owned();
                        if !read.eof {
                            text.push_str(&format!(
                                "\n[more follows: read again with offset {}]",
                                offset + text.len() as u64
                            ));
                        }
                        text
                    }
                    None => format!("binary file, {bytes} bytes read from offset {offset}"),
                };
                ToolResult {
                    id: request.id,
                    content: text,
                    is_error: false,
                    content_bytes: bytes,
                    path: Some(path.display()),
                }
            }
            Err(error) => error_result(request.id, error.to_string()),
        },
        ReadRequest::Find {
            path,
            query,
            include_hidden,
            max_depth,
            max_visited,
            max_results,
            sort,
            descending,
        } => {
            let mut hits: Vec<Hit> = Vec::new();
            let walked = walk(
                vfs,
                &path,
                include_hidden,
                max_depth,
                max_visited,
                |entry, folder, _| {
                    if query.matches(entry) {
                        hits.push(Hit::new(folder, entry));
                    }
                },
            )
            .await;
            match walked {
                Ok(report) => ok_result(
                    request.id,
                    find_text(&path, hits, &report, sort, descending, max_results),
                ),
                Err(message) => error_result(request.id, message),
            }
        }
        ReadRequest::DiskSpace { path } => match vfs.disk_space(&path).await {
            Ok(space) => ok_result(request.id, disk_text(&path, &space)),
            Err(error) => error_result(request.id, error.to_string()),
        },
        ReadRequest::SearchText {
            path,
            text,
            case_sensitive,
            query,
            include_hidden,
            max_depth,
            max_visited,
            max_matches,
        } => {
            let search = TextSearch {
                needle: if case_sensitive {
                    text
                } else {
                    text.to_lowercase()
                },
                case_sensitive,
                max_matches,
            };
            search_text(
                vfs,
                request.id,
                &path,
                &query,
                &search,
                include_hidden,
                max_depth,
                max_visited,
            )
            .await
        }
        ReadRequest::Summarize {
            path,
            query,
            include_hidden,
            max_depth,
            max_visited,
            group_by,
            top,
        } => {
            let mut totals = Totals::default();
            let mut groups: BTreeMap<String, Totals> = BTreeMap::new();
            let walked = walk(
                vfs,
                &path,
                include_hidden,
                max_depth,
                max_visited,
                |entry, _, branch| {
                    if !query.matches(entry) {
                        return;
                    }
                    totals.add(entry);
                    if let Some(group_by) = group_by {
                        groups
                            .entry(group_key(group_by, entry, branch))
                            .or_default()
                            .add(entry);
                    }
                },
            )
            .await;
            match walked {
                Ok(report) => ok_result(
                    request.id,
                    summary_text(&path, &query, &totals, groups, group_by, top, &report),
                ),
                Err(message) => error_result(request.id, message),
            }
        }
    }
}

/// Text from the start of `bytes`, or `None` for binary data.
///
/// A multi-byte character cut by the read limit is dropped rather than
/// mistaken for binary data; the caller continues from the returned length.
fn readable_text(bytes: &[u8]) -> Option<&str> {
    if bytes.contains(&0) {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text),
        Err(error) if error.error_len().is_none() => {
            std::str::from_utf8(&bytes[..error.valid_up_to()]).ok()
        }
        Err(_) => None,
    }
}

// ----------------------------------------------------------------- listing

/// Every entry of one folder, up to `limit`, and whether the folder had more.
async fn scan(
    vfs: &Arc<dyn Vfs>,
    path: &VfsPath,
    include_hidden: bool,
    limit: usize,
) -> Result<(Vec<Entry>, bool), String> {
    let mut entries = Vec::new();
    let mut cursor = None;
    loop {
        let page = vfs
            .list(
                path,
                ListOptions {
                    include_hidden,
                    follow_symlinks: false,
                    cursor: cursor.take(),
                    limit: Some(SCAN_PAGE),
                },
            )
            .await
            .map_err(|error| error.to_string())?;
        for entry in page.entries {
            if entries.len() >= limit {
                return Ok((entries, true));
            }
            entries.push(entry);
        }
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => return Ok((entries, false)),
        }
    }
}

/// One page of a folder with its totals above it.
fn list_text(
    path: &VfsPath,
    mut entries: Vec<Entry>,
    cut: bool,
    sort: SortBy,
    descending: bool,
    offset: usize,
    page: usize,
) -> String {
    let mut counts = Totals::default();
    for entry in &entries {
        counts.add(entry);
    }
    let total = entries.len();
    let shown = if cut {
        format!("{total}+ entries (more than the {total} scanned)")
    } else {
        format!("{total} entries")
    };
    let mut text = format!(
        "{}: {shown}: {} folders, {} files, {} links or other. \
         The files directly here total {}.\n",
        path.display(),
        counts.folders,
        counts.files,
        counts.links,
        bytes_text(counts.bytes),
    );
    if entries.is_empty() {
        return text;
    }
    sort_entries(&mut entries, sort, descending);
    if offset >= total {
        text.push_str(&format!(
            "offset {offset} is past the last entry; the folder has {total}.\n"
        ));
        return text;
    }
    let end = (offset + page).min(total);
    text.push_str(&format!(
        "Showing {}-{} of {total}, sorted by {}{}. Columns: kind | bytes | modified (UTC) | name\n",
        offset + 1,
        end,
        sort_name(sort),
        if descending { ", descending" } else { "" },
    ));
    for entry in &entries[offset..end] {
        text.push_str(&format!(
            "{} | {} | {} | {}\n",
            kind_word(entry.kind),
            size_column(entry),
            modified_column(entry),
            clean(&entry.display_name),
        ));
    }
    if end < total {
        text.push_str(&format!("More: call again with offset {end}.\n"));
    }
    if cut {
        text.push_str("The folder holds more entries than were scanned; narrow it with find.\n");
    }
    text
}

fn sort_entries(entries: &mut [Entry], sort: SortBy, descending: bool) {
    entries.sort_by(|left, right| {
        let order = match sort {
            SortBy::Name => std::cmp::Ordering::Equal,
            SortBy::Size => left.size.unwrap_or(0).cmp(&right.size.unwrap_or(0)),
            SortBy::Modified => modified_millis(left).cmp(&modified_millis(right)),
        }
        .then_with(|| name_order(&left.display_name, &right.display_name));
        if descending { order.reverse() } else { order }
    });
}

fn modified_millis(entry: &Entry) -> i64 {
    entry.modified_at.map_or(i64::MIN, |time| time.as_millis())
}

/// Case-insensitive, then exact, so the order is stable across platforms.
fn name_order(left: &str, right: &str) -> std::cmp::Ordering {
    left.to_lowercase()
        .cmp(&right.to_lowercase())
        .then_with(|| left.cmp(right))
}

fn sort_name(sort: SortBy) -> &'static str {
    match sort {
        SortBy::Name => "name",
        SortBy::Size => "size",
        SortBy::Modified => "modified time",
    }
}

// ------------------------------------------------------------------ search

/// One `find` match.
struct Hit {
    path: String,
    kind: EntryKind,
    size: Option<u64>,
    modified: Option<i64>,
}

impl Hit {
    fn new(folder: &VfsPath, entry: &Entry) -> Self {
        Self {
            path: relative(folder, entry),
            kind: entry.kind,
            size: entry.size,
            modified: entry.modified_at.map(|time| time.as_millis()),
        }
    }
}

fn find_text(
    root: &VfsPath,
    mut hits: Vec<Hit>,
    report: &WalkReport,
    sort: SortBy,
    descending: bool,
    limit: usize,
) -> String {
    hits.sort_by(|left, right| {
        let order = match sort {
            SortBy::Name => std::cmp::Ordering::Equal,
            SortBy::Size => left.size.unwrap_or(0).cmp(&right.size.unwrap_or(0)),
            SortBy::Modified => left
                .modified
                .unwrap_or(i64::MIN)
                .cmp(&right.modified.unwrap_or(i64::MIN)),
        }
        .then_with(|| name_order(&left.path, &right.path));
        if descending { order.reverse() } else { order }
    });
    let total = hits.len();
    let mut text = format!(
        "{total} matches below {} ({} entries searched).\n",
        root.display(),
        report.visited
    );
    report.notes(&mut text);
    if total == 0 {
        return text;
    }
    text.push_str(&format!(
        "Showing {} sorted by {}{}. Columns: kind | bytes | modified (UTC) | path\n",
        total.min(limit),
        sort_name(sort),
        if descending { ", descending" } else { "" },
    ));
    for hit in hits.iter().take(limit) {
        text.push_str(&format!(
            "{} | {} | {} | {}\n",
            kind_word(hit.kind),
            hit.size
                .map_or_else(|| "-".to_owned(), |size| size.to_string()),
            hit.modified.map_or_else(|| "-".to_owned(), date::format),
            clean(&hit.path),
        ));
    }
    if total > limit {
        text.push_str(&format!(
            "{} more matches not shown; narrow the filters or use summarize for totals.\n",
            total - limit
        ));
    }
    text
}

/// The display path of `entry` below `folder`.
fn relative(folder: &VfsPath, entry: &Entry) -> String {
    // Join through `VfsPath` instead of appending `/`: the folder's own display
    // already uses the host's separator, and mixing the two produced paths like
    // `C:\home/sub` on Windows.
    folder
        .join(&entry.display_name)
        .map_or_else(|_| entry.display_name.clone(), |path| path.display())
}

// -------------------------------------------------------------------- walk

/// What a walk saw and what stopped it short.
struct WalkReport {
    visited: usize,
    unreadable: usize,
    /// Whether a folder deeper than the depth limit was left unopened.
    depth_cut: bool,
    max_depth: u8,
    /// Why the walk ended before it ran out of folders.
    stopped: Option<&'static str>,
}

impl WalkReport {
    /// Appends a line for each way the result is incomplete.
    fn notes(&self, text: &mut String) {
        if let Some(reason) = self.stopped {
            text.push_str(&format!(
                "INCOMPLETE: the walk stopped {reason}. Treat every number here as a lower bound.\n"
            ));
        }
        if self.depth_cut {
            text.push_str(&format!(
                "INCOMPLETE: folders deeper than {} levels were not opened.\n",
                self.max_depth
            ));
        }
        if self.unreadable > 0 {
            text.push_str(&format!(
                "INCOMPLETE: {} folders could not be read (permissions or removed meanwhile).\n",
                self.unreadable
            ));
        }
    }
}

/// Walks `root` breadth first, calling `visit` for every entry below it.
///
/// `visit` receives the entry, the folder it was listed from, and the branch:
/// the immediate child of `root` the entry is or sits under, or `None` for a
/// non-folder directly in `root`. Links are not followed. A folder that cannot
/// be read is counted and skipped, except `root` itself, which is an error.
async fn walk(
    vfs: &Arc<dyn Vfs>,
    root: &VfsPath,
    include_hidden: bool,
    max_depth: u8,
    max_visited: usize,
    mut visit: impl FnMut(&Entry, &VfsPath, Option<&str>),
) -> Result<WalkReport, String> {
    let max_visited = walk_visited_limit(max_visited);
    let deadline = Instant::now() + Duration::from_secs(walk_seconds());
    let mut report = WalkReport {
        visited: 0,
        unreadable: 0,
        depth_cut: false,
        max_depth,
        stopped: None,
    };
    let mut queue: VecDeque<(VfsPath, u8, Option<String>)> = VecDeque::new();
    queue.push_back((root.clone(), 0, None));
    while let Some((folder, depth, branch)) = queue.pop_front() {
        if Instant::now() >= deadline {
            report.stopped = Some("after its time limit");
            break;
        }
        let (entries, _) = match scan(vfs, &folder, include_hidden, max_visited).await {
            Ok(scanned) => scanned,
            Err(message) if depth == 0 => return Err(message),
            Err(_) => {
                report.unreadable += 1;
                continue;
            }
        };
        for entry in entries {
            if report.visited >= max_visited {
                report.stopped = Some("at its limit on entries visited");
                return Ok(report);
            }
            report.visited += 1;
            let is_folder = entry.kind == EntryKind::Directory;
            let own_branch = (depth == 0 && is_folder).then(|| entry.display_name.clone());
            visit(&entry, &folder, branch.as_deref().or(own_branch.as_deref()));
            if is_folder {
                if depth < max_depth {
                    let name = entry
                        .path
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    if let Ok(child) = folder.join(name) {
                        queue.push_back((child, depth + 1, branch.clone().or(own_branch)));
                    }
                } else {
                    report.depth_cut = true;
                }
            }
        }
    }
    Ok(report)
}

// -------------------------------------------------------------- disk space

fn disk_text(path: &VfsPath, space: &engine_core::DiskSpace) -> String {
    let used = space.total_bytes.saturating_sub(space.free_bytes);
    let percent = if space.total_bytes == 0 {
        0.0
    } else {
        used as f64 * 100.0 / space.total_bytes as f64
    };
    format!(
        "The volume holding {}: total {}; free {}; used {} ({percent:.1}% full). \
         Free is what this user can write, which a quota can hold below the raw figure.\n",
        path.display(),
        bytes_text(space.total_bytes),
        bytes_text(space.free_bytes),
        bytes_text(used),
    )
}

// ------------------------------------------------------------- text search

/// What `search_text` looks for.
struct TextSearch {
    /// Already lower-cased unless the match is case-sensitive.
    needle: String,
    case_sensitive: bool,
    max_matches: usize,
}

impl TextSearch {
    fn matches(&self, line: &str) -> bool {
        if self.case_sensitive {
            line.contains(&self.needle)
        } else {
            line.to_lowercase().contains(&self.needle)
        }
    }
}

/// Searches the text of the files `query` selects below `root`, or of `root`
/// itself when it is a file.
///
/// The result is file content leaving the machine, so it carries its own size
/// (`content_bytes`) for the Turn's content budget and the Privacy record.
#[allow(clippy::too_many_arguments)]
async fn search_text(
    vfs: &Arc<dyn Vfs>,
    id: StepId,
    root: &VfsPath,
    query: &Query,
    search: &TextSearch,
    include_hidden: bool,
    max_depth: u8,
    max_visited: usize,
) -> ToolResult {
    let mut files: Vec<VfsPath> = Vec::new();
    let mut report = None;
    match vfs.stat(root).await {
        Ok(entry) if entry.kind == EntryKind::File => files.push(root.clone()),
        Ok(_) => {
            let walked = walk(
                vfs,
                root,
                include_hidden,
                max_depth,
                max_visited,
                |entry, _, _| {
                    if entry.kind == EntryKind::File && query.matches(entry) {
                        files.push(entry.path.clone());
                    }
                },
            )
            .await;
            match walked {
                Ok(done) => report = Some(done),
                Err(message) => return error_result(id, message),
            }
        }
        Err(error) => return error_result(id, error.to_string()),
    }
    files.sort_by_key(|path| path.display().to_lowercase());

    let deadline = Instant::now() + Duration::from_secs(read::MAX_WALK_SECONDS);
    let mut lines: Vec<String> = Vec::new();
    let mut scanned_files = 0usize;
    let mut skipped = 0usize;
    let mut read_bytes = 0u64;
    let mut stopped: Option<&str> = None;
    let mut more_matches = false;
    'files: for file in &files {
        if Instant::now() >= deadline {
            stopped = Some("after its time limit");
            break;
        }
        if read_bytes >= read::MAX_SEARCH_TOTAL_BYTES {
            stopped = Some("at its limit on bytes read");
            break;
        }
        let chunk = vfs
            .read(
                file,
                ReadOptions {
                    offset: 0,
                    max_bytes: read::MAX_SEARCH_FILE_BYTES,
                },
            )
            .await;
        let Ok(chunk) = chunk else {
            skipped += 1;
            continue;
        };
        read_bytes = read_bytes.saturating_add(chunk.bytes.len() as u64);
        // A NUL in the first 8 KiB is how most tools tell binary from text.
        if chunk.bytes.iter().take(8192).any(|byte| *byte == 0) {
            skipped += 1;
            continue;
        }
        scanned_files += 1;
        let text = String::from_utf8_lossy(&chunk.bytes);
        for (index, line) in text.lines().enumerate() {
            if !search.matches(line) {
                continue;
            }
            if lines.len() >= search.max_matches {
                more_matches = true;
                break 'files;
            }
            lines.push(format!(
                "{}:{}: {}",
                clean(&file.display()),
                index + 1,
                snippet(line)
            ));
        }
    }

    let mut text = format!(
        "{} matching lines in {} text files searched below {} ({} skipped as binary or unreadable).\n",
        lines.len(),
        scanned_files,
        root.display(),
        skipped,
    );
    if more_matches {
        text.push_str(&format!(
            "STOPPED at {} matches; there are more. Narrow the search with name, extension or path.\n",
            search.max_matches
        ));
    }
    if let Some(reason) = stopped {
        text.push_str(&format!(
            "INCOMPLETE: the search stopped {reason}; later files were not searched.\n"
        ));
    }
    if let Some(report) = &report {
        report.notes(&mut text);
    }
    for line in &lines {
        text.push_str(line);
        text.push('\n');
    }
    ToolResult {
        id,
        content_bytes: text.len() as u64,
        content: text,
        is_error: false,
        path: Some(root.display()),
    }
}

/// One matching line, trimmed and cut so a minified file cannot flood the reply.
fn snippet(line: &str) -> String {
    let line = line.trim();
    let mut cut: String = line.chars().take(read::MAX_SEARCH_SNIPPET).collect();
    if line.chars().count() > read::MAX_SEARCH_SNIPPET {
        cut.push('\u{2026}');
    }
    clean(&cut)
}

// ----------------------------------------------------------------- summary

/// Counts and bytes over a set of entries.
#[derive(Default)]
struct Totals {
    files: u64,
    folders: u64,
    links: u64,
    /// The sum of file sizes: file length, not space used on disk.
    bytes: u64,
    /// Files that reported no size and so add nothing to `bytes`.
    unsized_files: u64,
}

impl Totals {
    fn add(&mut self, entry: &Entry) {
        match entry.kind {
            EntryKind::File => {
                self.files += 1;
                match entry.size {
                    Some(size) => self.bytes = self.bytes.saturating_add(size),
                    None => self.unsized_files += 1,
                }
            }
            EntryKind::Directory => self.folders += 1,
            _ => self.links += 1,
        }
    }

    fn count(&self) -> u64 {
        self.files + self.folders + self.links
    }
}

fn group_key(group_by: GroupBy, entry: &Entry, branch: Option<&str>) -> String {
    match group_by {
        GroupBy::Extension => match entry.kind {
            EntryKind::File => {
                read::extension_of(&entry.display_name).unwrap_or_else(|| "(none)".to_owned())
            }
            _ => "(not a file)".to_owned(),
        },
        GroupBy::Kind => kind_word(entry.kind).to_owned(),
        GroupBy::Child => branch.map_or_else(|| "(files directly here)".to_owned(), clean),
    }
}

fn summary_text(
    root: &VfsPath,
    query: &Query,
    totals: &Totals,
    groups: BTreeMap<String, Totals>,
    group_by: Option<GroupBy>,
    top: usize,
    report: &WalkReport,
) -> String {
    let filtered = query
        != &Query {
            name: None,
            extension: None,
            kind: ai_host::tools::FindKind::Any,
            min_size: None,
            max_size: None,
            modified_after: None,
            modified_before: None,
        };
    let mut text = format!(
        "{} {}: {} files, {} folders, {} links or other. Files total {}. \
         Sizes are file lengths, not disk usage. {} entries searched.\n",
        root.display(),
        if filtered {
            "(filtered)"
        } else {
            "(everything below)"
        },
        totals.files,
        totals.folders,
        totals.links,
        bytes_text(totals.bytes),
        report.visited,
    );
    if totals.unsized_files > 0 {
        text.push_str(&format!(
            "{} files reported no size and count as 0 bytes.\n",
            totals.unsized_files
        ));
    }
    report.notes(&mut text);

    let Some(group_by) = group_by else {
        return text;
    };
    let mut rows: Vec<(String, Totals)> = groups.into_iter().collect();
    rows.sort_by(|left, right| {
        right
            .1
            .bytes
            .cmp(&left.1.bytes)
            .then_with(|| right.1.count().cmp(&left.1.count()))
            .then_with(|| left.0.cmp(&right.0))
    });
    let total = rows.len();
    text.push_str(&format!(
        "By {} (largest {} of {total}). Columns: group | files | folders | bytes\n",
        match group_by {
            GroupBy::Extension => "extension",
            GroupBy::Kind => "kind",
            GroupBy::Child => "child folder",
        },
        top.min(total),
    ));
    for (key, group) in rows.iter().take(top) {
        text.push_str(&format!(
            "{} | {} | {} | {}\n",
            key,
            group.files,
            group.folders,
            bytes_text(group.bytes),
        ));
    }
    if total > top {
        let rest: u64 = rows.iter().skip(top).map(|(_, group)| group.bytes).sum();
        text.push_str(&format!(
            "{} more groups, {} together.\n",
            total - top,
            bytes_text(rest)
        ));
    }
    text
}

// ---------------------------------------------------------------- metadata

/// Everything known about one entry.
fn describe(entry: &Entry) -> String {
    let mut text = format!(
        "name: {}\npath: {}\nkind: {}\n",
        clean(&entry.display_name),
        clean(&entry.path.display()),
        kind_word(entry.kind),
    );
    match (entry.kind, entry.size) {
        (EntryKind::Directory, _) => text
            .push_str("size: a folder has no size of its own; use summarize for what it holds\n"),
        (_, Some(size)) => text.push_str(&format!("size: {}\n", bytes_text(size))),
        (_, None) => text.push_str("size: not reported\n"),
    }
    for (label, time) in [
        ("modified", entry.modified_at),
        ("created", entry.created_at),
        ("accessed", entry.accessed_at),
    ] {
        text.push_str(&format!(
            "{label}: {}\n",
            time.map_or_else(
                || "not reported".to_owned(),
                |time| format!("{} UTC", date::format(time.as_millis()))
            )
        ));
    }
    text.push_str(&format!(
        "read-only: {}\nhidden: {}\n",
        yes_no(entry.readonly),
        yes_no(entry.hidden)
    ));
    if let Some(target) = &entry.symlink_target {
        text.push_str(&format!("link target: {}\n", clean(target)));
    }
    text
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

fn kind_word(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::File => "file",
        EntryKind::Directory => "folder",
        EntryKind::Symlink => "link",
        _ => "other",
    }
}

/// The size column: bytes for anything that has them, `-` for the rest.
fn size_column(entry: &Entry) -> String {
    match (entry.kind, entry.size) {
        (EntryKind::Directory, _) | (_, None) => "-".to_owned(),
        (_, Some(size)) => size.to_string(),
    }
}

fn modified_column(entry: &Entry) -> String {
    entry
        .modified_at
        .map_or_else(|| "-".to_owned(), |time| date::format(time.as_millis()))
}

/// `1234567` as `1,234,567 bytes (1.18 MiB)`.
fn bytes_text(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["KiB", "MiB", "GiB", "TiB", "PiB"];
    let digits = bytes.to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    if bytes < 1024 {
        return format!("{grouped} bytes");
    }
    let mut value = bytes as f64;
    let mut unit = "bytes";
    for next in UNITS {
        if value < 1024.0 {
            break;
        }
        value /= 1024.0;
        unit = next;
    }
    format!("{grouped} bytes ({value:.2} {unit})")
}

/// A name with control characters replaced, so one entry stays on one line.
fn clean(value: &str) -> String {
    value
        .chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

fn ok_result(id: StepId, content: String) -> ToolResult {
    ToolResult {
        id,
        content,
        is_error: false,
        content_bytes: 0,
        path: None,
    }
}

fn error_result(id: StepId, content: String) -> ToolResult {
    ToolResult {
        id,
        content,
        is_error: true,
        content_bytes: 0,
        path: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use engine_core::{
        DirectoryPage, EntryId, FileReadResult, ProviderId, Root, Timestamp, WatchHandle,
        WatchOptions,
    };
    use engine_fs_local::provider::LocalFs;
    use engine_fs_local::testing::{FakePlatform, FakePlatformBuilder};
    use proptest::prelude::*;
    use view_model::assistant::Capability;

    // The VFS shape mirrors `plans.rs`' executor tests: a LocalFs over the
    // in-memory platform, with the Turn scope rooted at `/home`.
    fn home() -> FakePlatformBuilder {
        FakePlatform::builder().dir("home")
    }

    fn engine(builder: FakePlatformBuilder) -> Arc<dyn Vfs> {
        Arc::new(LocalFs::new(
            ProviderId::new("local"),
            Arc::new(builder.build()),
        ))
    }

    fn scope() -> VfsPath {
        VfsPath::new(ProviderId::new("local"), FakePlatform::path("home")).expect("absolute")
    }

    fn vp(name: &str) -> VfsPath {
        scope().join(name).expect("a relative name")
    }

    fn path_text(name: &str) -> String {
        vp(name).display()
    }

    fn request(tool: &str, arguments: &str) -> ToolRequest {
        ToolRequest {
            id: StepId::from_bytes([7; 16]),
            tool: tool.to_owned(),
            arguments: arguments.to_owned(),
            capability: Capability::ReadListing,
            last_edit: false,
        }
    }

    async fn call(
        vfs: &Arc<dyn Vfs>,
        tool: &str,
        arguments: &str,
        show_hidden: bool,
    ) -> ToolResult {
        read_tool(vfs, &scope(), show_hidden, &request(tool, arguments)).await
    }

    /// A test-only VFS that rewrites metadata a real platform may not report:
    /// missing sizes, missing modified times, and distinct modified times.
    struct Remapped {
        inner: Arc<dyn Vfs>,
        map: Box<dyn Fn(Entry) -> Entry + Send + Sync>,
    }

    #[async_trait]
    impl Vfs for Remapped {
        fn provider_id(&self) -> &ProviderId {
            self.inner.provider_id()
        }

        async fn roots(&self) -> engine_core::Result<Vec<Root>> {
            self.inner.roots().await
        }

        async fn list(
            &self,
            path: &VfsPath,
            options: ListOptions,
        ) -> engine_core::Result<DirectoryPage> {
            let mut page = self.inner.list(path, options).await?;
            page.entries = page
                .entries
                .into_iter()
                .map(|entry| (self.map)(entry))
                .collect();
            Ok(page)
        }

        async fn stat(&self, path: &VfsPath) -> engine_core::Result<Entry> {
            Ok((self.map)(self.inner.stat(path).await?))
        }

        async fn read(
            &self,
            path: &VfsPath,
            options: ReadOptions,
        ) -> engine_core::Result<FileReadResult> {
            self.inner.read(path, options).await
        }

        async fn watch(
            &self,
            path: &VfsPath,
            options: WatchOptions,
        ) -> engine_core::Result<WatchHandle> {
            self.inner.watch(path, options).await
        }
    }

    fn remapped(
        inner: Arc<dyn Vfs>,
        map: impl Fn(Entry) -> Entry + Send + Sync + 'static,
    ) -> Arc<dyn Vfs> {
        Arc::new(Remapped {
            inner,
            map: Box::new(map),
        })
    }

    fn sorted_lines(text: &str) -> Vec<String> {
        let mut lines: Vec<String> = text
            .lines()
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect();
        lines.sort();
        lines
    }

    /// The name column of a listing, or the path column of a find result.
    fn table_values(text: &str) -> Vec<String> {
        text.lines()
            .skip_while(|line| !line.starts_with("Showing "))
            .skip(1)
            .take_while(|line| line.contains(" | "))
            .filter_map(|line| {
                line.rsplit_once(" | ")
                    .map(|(_, last)| last.trim().to_owned())
            })
            .collect()
    }

    fn summary_rows(text: &str) -> Vec<String> {
        let mut rows: Vec<String> = text
            .lines()
            .skip_while(|line| !line.starts_with("By "))
            .skip(1)
            .filter(|line| line.contains(" | "))
            .map(str::to_owned)
            .collect();
        rows.sort();
        rows
    }

    fn search_lines_for(text: &str, file: &VfsPath) -> Vec<String> {
        let prefix = format!("{}:", file.display());
        let mut lines: Vec<String> = text
            .lines()
            .filter(|line| line.starts_with(&prefix))
            .map(str::to_owned)
            .collect();
        lines.sort();
        lines
    }

    fn plain_bytes(count: usize) -> Vec<u8> {
        vec![b'a'; count]
    }

    fn number_before(text: &str, suffix: &str) -> u64 {
        let end = text.find(suffix).expect(suffix);
        text[..end]
            .rsplit(' ')
            .next()
            .expect("a number")
            .parse()
            .expect("a number")
    }

    /// The exact byte count at the start of a `bytes_text` rendering.
    fn bytes_of(text: &str) -> u64 {
        let end = text.find(" bytes").expect("a byte count");
        text[..end].replace(',', "").parse().expect("a byte count")
    }

    #[test]
    fn byte_counts_read_in_both_exact_and_human_units() {
        assert_eq!(bytes_text(0), "0 bytes");
        assert_eq!(bytes_text(999), "999 bytes");
        assert_eq!(bytes_text(1_234_567), "1,234,567 bytes (1.18 MiB)");
        assert_eq!(
            bytes_text(3 * 1024 * 1024 * 1024),
            "3,221,225,472 bytes (3.00 GiB)"
        );
    }

    #[test]
    fn a_character_cut_by_the_read_limit_is_not_mistaken_for_binary() {
        let mut bytes = "héllo".as_bytes().to_vec();
        bytes.pop();
        assert_eq!(readable_text(&bytes), Some("héll"));
        assert_eq!(readable_text(b"a\0b"), None);
        assert_eq!(readable_text(&[0xff, 0xfe, b'a']), None);
    }

    #[test]
    fn names_with_control_characters_stay_on_one_line() {
        assert_eq!(clean("a\nb\tc"), "a?b?c");
    }

    // -------------------------------------------------------------- listing

    #[tokio::test]
    async fn list_header_counts_folders_files_links_and_bytes() {
        let vfs = engine(
            home()
                .file("home/a.txt", b"0123456789")
                .file("home/b.md", b"12345")
                .dir("home/sub")
                .symlink("home/link", "a.txt"),
        );
        let result = call(&vfs, "list_folder", "{}", false).await;
        assert!(!result.is_error, "{}", result.content);
        assert!(sorted_lines(&result.content).contains(&format!(
            "{}: 4 entries: 1 folders, 2 files, 1 links or other. \
             The files directly here total 15 bytes.",
            scope().display()
        )));
    }

    #[tokio::test]
    async fn list_sorts_by_name_size_and_modified_in_both_directions() {
        let vfs = engine(
            home()
                .file("home/a.txt", b"aaa")
                .file("home/b.txt", b"a")
                .file("home/c.txt", b"aa")
                .file("home/d.txt", b"aaaa"),
        );
        let vfs = remapped(vfs, |mut entry| {
            entry.modified_at = Some(Timestamp::from_millis(match entry.display_name.as_str() {
                "a.txt" => 3_000,
                "b.txt" => 1_000,
                "c.txt" => 3_000, // ties with a.txt break by name
                "d.txt" => 2_000,
                _ => 0,
            }));
            entry
        });
        let cases = [
            (
                r#"{"sort":"name"}"#,
                vec!["a.txt", "b.txt", "c.txt", "d.txt"],
            ),
            (
                r#"{"sort":"name","descending":true}"#,
                vec!["d.txt", "c.txt", "b.txt", "a.txt"],
            ),
            (
                r#"{"sort":"size"}"#,
                vec!["b.txt", "c.txt", "a.txt", "d.txt"],
            ),
            (
                r#"{"sort":"size","descending":true}"#,
                vec!["d.txt", "a.txt", "c.txt", "b.txt"],
            ),
            (
                r#"{"sort":"modified"}"#,
                vec!["b.txt", "d.txt", "a.txt", "c.txt"],
            ),
            (
                r#"{"sort":"modified","descending":true}"#,
                vec!["c.txt", "a.txt", "d.txt", "b.txt"],
            ),
        ];
        for (arguments, expected) in cases {
            let result = call(&vfs, "list_folder", arguments, false).await;
            assert!(!result.is_error, "{}", result.content);
            assert_eq!(table_values(&result.content), expected, "{arguments}");
        }
    }

    #[tokio::test]
    async fn list_pages_and_reports_the_next_offset() {
        let vfs = engine(home().bulk("home", 5, |_| false));
        let first = call(&vfs, "list_folder", r#"{"limit":2}"#, false).await;
        assert_eq!(table_values(&first.content), ["e00000", "e00001"]);
        assert!(first.content.contains("Showing 1-2 of 5, sorted by name."));
        assert!(first.content.contains("More: call again with offset 2."));

        let second = call(&vfs, "list_folder", r#"{"limit":2,"offset":2}"#, false).await;
        assert_eq!(table_values(&second.content), ["e00002", "e00003"]);
        assert!(second.content.contains("More: call again with offset 4."));

        let last = call(&vfs, "list_folder", r#"{"limit":2,"offset":4}"#, false).await;
        assert_eq!(table_values(&last.content), ["e00004"]);
        assert!(!last.content.contains("More: call again"));
    }

    #[tokio::test]
    async fn list_offset_past_the_end_names_the_folder_size() {
        let vfs = engine(home().file("home/a.txt", b"a").file("home/b.txt", b"b"));
        let result = call(&vfs, "list_folder", r#"{"offset":9}"#, false).await;
        assert!(
            result
                .content
                .contains("offset 9 is past the last entry; the folder has 2.")
        );
        assert!(!result.content.contains("Showing "));
    }

    #[tokio::test]
    async fn empty_folder_has_a_zero_header_and_no_rows() {
        let vfs = engine(home());
        let result = call(&vfs, "list_folder", "{}", false).await;
        assert!(sorted_lines(&result.content).contains(&format!(
            "{}: 0 entries: 0 folders, 0 files, 0 links or other. \
             The files directly here total 0 bytes.",
            scope().display()
        )));
        assert!(!result.content.contains("Showing "));
    }

    #[tokio::test]
    async fn hidden_entries_follow_the_captured_flag() {
        let vfs = engine(
            home()
                .file("home/a.txt", b"a")
                .file("home/.secret.txt", b"secret")
                .hidden("home/.secret.txt"),
        );
        let visible = call(&vfs, "list_folder", "{}", false).await;
        assert_eq!(table_values(&visible.content), ["a.txt"]);
        let all = call(&vfs, "list_folder", "{}", true).await;
        assert_eq!(table_values(&all.content), [".secret.txt", "a.txt"]);

        let found = call(&vfs, "find", "{}", false).await;
        assert_eq!(table_values(&found.content), [path_text("a.txt")]);
        let found_all = call(&vfs, "find", "{}", true).await;
        let mut paths = table_values(&found_all.content);
        paths.sort();
        assert_eq!(paths, [path_text(".secret.txt"), path_text("a.txt")]);
    }

    // ------------------------------------------------------------ one entry

    #[tokio::test]
    async fn stat_of_a_folder_says_it_has_no_size_of_its_own() {
        let vfs = engine(home().dir("home/sub"));
        let result = call(&vfs, "stat", r#"{"path":"sub"}"#, false).await;
        assert!(!result.is_error, "{}", result.content);
        assert!(sorted_lines(&result.content).contains(
            &"size: a folder has no size of its own; use summarize for what it holds".to_owned()
        ));
        assert!(
            result
                .content
                .contains(&format!("path: {}", path_text("sub")))
        );
    }

    // -------------------------------------------------------------- reading

    #[tokio::test]
    async fn read_file_reports_more_and_resumes_at_the_returned_offset() {
        let mut bytes = plain_bytes(64 * 1024);
        bytes.extend_from_slice(b"xyz");
        let vfs = engine(home().file("home/big.txt", bytes));
        let first = call(&vfs, "read_file", r#"{"path":"big.txt"}"#, false).await;
        assert!(!first.is_error);
        assert_eq!(first.content_bytes, 64 * 1024);
        assert_eq!(first.path.as_deref(), Some(path_text("big.txt").as_str()));
        assert!(
            first
                .content
                .contains("[more follows: read again with offset 65536]")
        );

        let second = call(
            &vfs,
            "read_file",
            r#"{"path":"big.txt","offset":65536}"#,
            false,
        )
        .await;
        assert_eq!(second.content, "xyz");
        assert!(!second.content.contains("[more follows"));
    }

    #[tokio::test]
    async fn read_file_drops_a_multibyte_character_cut_at_64_kib() {
        let mut bytes = plain_bytes(64 * 1024 - 1);
        bytes.extend_from_slice("érest".as_bytes());
        let vfs = engine(home().file("home/unicode.txt", bytes));
        let first = call(&vfs, "read_file", r#"{"path":"unicode.txt"}"#, false).await;
        assert_eq!(first.content_bytes, 64 * 1024);
        assert!(
            first
                .content
                .contains("[more follows: read again with offset 65535]")
        );
        assert!(!first.content.contains('é'));

        let second = call(
            &vfs,
            "read_file",
            r#"{"path":"unicode.txt","offset":65535}"#,
            false,
        )
        .await;
        assert_eq!(second.content, "érest");
        assert!(!second.content.contains("[more follows"));
    }

    // ----------------------------------------------------------------- find

    #[tokio::test]
    async fn find_distinguishes_substrings_from_whole_name_globs() {
        let vfs = engine(
            home()
                .file("home/report.txt", b"1")
                .file("home/annual_report.pdf", b"1")
                .file("home/img_0042.jpg", b"1")
                .file("home/my_img_0042.jpg", b"1")
                .file("home/abc", b"1")
                .file("home/ac", b"1"),
        );
        let substring = call(&vfs, "find", r#"{"name":"report"}"#, false).await;
        assert_eq!(
            table_values(&substring.content),
            [path_text("annual_report.pdf"), path_text("report.txt")]
        );
        let glob = call(&vfs, "find", r#"{"name":"img_*.jpg"}"#, false).await;
        assert_eq!(table_values(&glob.content), [path_text("img_0042.jpg")]);
        let question = call(&vfs, "find", r#"{"name":"a?c"}"#, false).await;
        assert_eq!(table_values(&question.content), [path_text("abc")]);
    }

    #[tokio::test]
    async fn find_filters_by_extension_and_size_bounds() {
        let vfs = engine(
            home()
                .file("home/a.txt", plain_bytes(10))
                .file("home/b.txt", plain_bytes(100))
                .file("home/c.md", plain_bytes(5)),
        );
        let matching = call(
            &vfs,
            "find",
            r#"{"extension":"txt","min_size":10,"max_size":10}"#,
            false,
        )
        .await;
        assert_eq!(table_values(&matching.content), [path_text("a.txt")]);
        let none = call(&vfs, "find", r#"{"extension":"txt","max_size":9}"#, false).await;
        assert!(none.content.contains("0 matches below"));
    }

    #[tokio::test]
    async fn find_date_bounds_are_inclusive_after_and_exclusive_before() {
        let boundary = date::parse("2024-01-01T00:00").expect("a parsed boundary");
        let vfs = engine(
            home()
                .file("home/at.txt", b"x")
                .file("home/after.txt", b"x")
                .file("home/before.txt", b"x"),
        );
        let vfs = remapped(vfs, move |mut entry| {
            entry.modified_at = Some(Timestamp::from_millis(match entry.display_name.as_str() {
                "at.txt" => boundary,
                "after.txt" => boundary + 1_000,
                "before.txt" => boundary - 1_000,
                _ => boundary,
            }));
            entry
        });
        let after = call(
            &vfs,
            "find",
            r#"{"modified_after":"2024-01-01T00:00"}"#,
            false,
        )
        .await;
        let mut paths = table_values(&after.content);
        paths.sort();
        assert_eq!(paths, [path_text("after.txt"), path_text("at.txt")]);
        let before = call(
            &vfs,
            "find",
            r#"{"modified_before":"2024-01-01T00:00"}"#,
            false,
        )
        .await;
        assert_eq!(table_values(&before.content), [path_text("before.txt")]);
    }

    #[tokio::test]
    async fn find_excludes_entries_without_a_modified_time_from_a_date_filter() {
        let boundary = date::parse("2024-01-01T00:00").expect("a parsed boundary");
        let vfs = engine(
            home()
                .file("home/undated.txt", b"x")
                .file("home/dated.txt", b"x"),
        );
        let vfs = remapped(vfs, move |mut entry| {
            entry.modified_at =
                (entry.display_name == "dated.txt").then(|| Timestamp::from_millis(boundary));
            entry
        });
        let undated = call(&vfs, "find", "{}", false).await;
        let mut paths = table_values(&undated.content);
        paths.sort();
        assert_eq!(paths, [path_text("dated.txt"), path_text("undated.txt")]);
        let dated = call(
            &vfs,
            "find",
            r#"{"modified_after":"2024-01-01T00:00"}"#,
            false,
        )
        .await;
        assert_eq!(table_values(&dated.content), [path_text("dated.txt")]);
    }

    #[tokio::test]
    async fn find_honours_kind_and_max_depth() {
        let vfs = engine(
            home()
                .file("home/top.txt", b"x")
                .file("home/sub/inner.txt", b"x")
                .file("home/sub/deep/deeper.txt", b"x"),
        );
        let folders = call(&vfs, "find", r#"{"kind":"folder","max_depth":1}"#, false).await;
        // The `deep` folder is listed but not opened at this depth.
        assert_eq!(
            table_values(&folders.content),
            [path_text("sub"), path_text("sub/deep")]
        );
        assert!(
            folders
                .content
                .contains("INCOMPLETE: folders deeper than 1 levels were not opened.")
        );
        let files = call(&vfs, "find", r#"{"kind":"file","max_depth":2}"#, false).await;
        assert_eq!(
            table_values(&files.content),
            [
                path_text("sub/deep/deeper.txt"),
                path_text("sub/inner.txt"),
                path_text("top.txt"),
            ]
        );
    }

    #[tokio::test]
    async fn find_sorts_limits_and_reports_the_remaining_matches() {
        let builder = home()
            .file("home/e1", plain_bytes(1))
            .file("home/e2", plain_bytes(2))
            .file("home/e3", plain_bytes(3))
            .file("home/e4", plain_bytes(4))
            .file("home/e5", plain_bytes(5));
        let vfs = engine(builder);
        let result = call(
            &vfs,
            "find",
            r#"{"sort":"size","descending":true,"limit":2}"#,
            false,
        )
        .await;
        assert_eq!(
            table_values(&result.content),
            [path_text("e5"), path_text("e4")]
        );
        assert!(result.content.contains("3 more matches not shown"));
    }

    #[tokio::test]
    async fn find_counts_an_unreadable_subfolder_but_errors_on_an_unreadable_root() {
        let vfs = engine(
            home()
                .file("home/top.txt", b"t")
                .file("home/sub/x.txt", b"x")
                .deny("home/sub"),
        );
        let result = call(&vfs, "find", "{}", false).await;
        assert!(!result.is_error, "{}", result.content);
        // The denied folder is still listed; only its contents are unreadable.
        let mut paths = table_values(&result.content);
        paths.sort();
        assert_eq!(paths, [path_text("sub"), path_text("top.txt")]);
        assert!(result.content.contains(
            "INCOMPLETE: 1 folders could not be read (permissions or removed meanwhile)."
        ));

        let denied = engine(home().file("home/a.txt", b"a").deny("home"));
        let error = call(&denied, "find", "{}", false).await;
        assert!(error.is_error, "{}", error.content);
    }

    // ------------------------------------------------------------ summarize

    fn summary_fixture() -> Arc<dyn Vfs> {
        engine(
            home()
                .file("home/a.txt", plain_bytes(10))
                .file("home/README", plain_bytes(3))
                .file("home/sub/c.txt", plain_bytes(7))
                .file("home/sub/d.md", plain_bytes(4))
                .file("home/other/e.txt", plain_bytes(2)),
        )
    }

    #[tokio::test]
    async fn summarize_groups_by_extension_kind_and_child() {
        let vfs = summary_fixture();
        let total = call(&vfs, "summarize", "{}", false).await;
        assert!(sorted_lines(&total.content).contains(&format!(
            "{} (everything below): 5 files, 2 folders, 0 links or other. \
             Files total 26 bytes. Sizes are file lengths, not disk usage. 7 entries searched.",
            scope().display()
        )));

        let by_extension = call(&vfs, "summarize", r#"{"group_by":"extension"}"#, false).await;
        assert_eq!(
            summary_rows(&by_extension.content),
            [
                "(none) | 1 | 0 | 3 bytes",
                "(not a file) | 0 | 2 | 0 bytes",
                "md | 1 | 0 | 4 bytes",
                "txt | 3 | 0 | 19 bytes",
            ]
        );
        let by_kind = call(&vfs, "summarize", r#"{"group_by":"kind"}"#, false).await;
        assert_eq!(
            summary_rows(&by_kind.content),
            ["file | 5 | 0 | 26 bytes", "folder | 0 | 2 | 0 bytes"]
        );
        let by_child = call(&vfs, "summarize", r#"{"group_by":"child"}"#, false).await;
        assert_eq!(
            summary_rows(&by_child.content),
            [
                "(files directly here) | 2 | 0 | 13 bytes",
                "other | 1 | 1 | 2 bytes",
                "sub | 2 | 1 | 11 bytes",
            ]
        );
    }

    #[tokio::test]
    async fn summarize_shows_only_the_top_groups_and_the_rest() {
        let vfs = summary_fixture();
        let result = call(
            &vfs,
            "summarize",
            r#"{"group_by":"extension","top":2}"#,
            false,
        )
        .await;
        assert!(result.content.contains("By extension (largest 2 of 4)."));
        assert_eq!(
            summary_rows(&result.content),
            ["md | 1 | 0 | 4 bytes", "txt | 3 | 0 | 19 bytes"]
        );
        assert!(result.content.contains("2 more groups, 3 bytes together."));
    }

    #[tokio::test]
    async fn summarize_counts_files_without_a_size_as_zero() {
        let vfs = remapped(
            engine(
                home()
                    .file("home/README", b"unsized")
                    .file("home/a.txt", plain_bytes(4)),
            ),
            |mut entry| {
                if entry.display_name == "README" {
                    entry.size = None;
                }
                entry
            },
        );
        let result = call(&vfs, "summarize", r#"{"group_by":"extension"}"#, false).await;
        assert!(
            sorted_lines(&result.content)
                .contains(&"1 files reported no size and count as 0 bytes.".to_owned())
        );
        assert!(result.content.contains("Files total 4 bytes."));
        assert_eq!(
            summary_rows(&result.content),
            ["(none) | 1 | 0 | 0 bytes", "txt | 1 | 0 | 4 bytes",]
        );
    }

    #[tokio::test]
    async fn summarize_marks_a_depth_cut_incomplete() {
        let vfs = engine(home().file("home/sub/deep.txt", b"x"));
        let result = call(&vfs, "summarize", r#"{"max_depth":0}"#, false).await;
        assert!(
            result
                .content
                .contains("INCOMPLETE: folders deeper than 0 levels were not opened.")
        );
        assert!(result.content.contains("0 files"));
    }

    #[tokio::test]
    async fn summarize_marks_unreadable_folders_incomplete() {
        let vfs = engine(home().file("home/sub/deep.txt", b"x").deny("home/sub"));
        let result = call(&vfs, "summarize", "{}", false).await;
        assert!(result.content.contains(
            "INCOMPLETE: 1 folders could not be read (permissions or removed meanwhile)."
        ));
        assert!(result.content.contains("0 files"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn summarize_marks_a_visited_cap_incomplete() {
        let _guard = walk_limits::Guard::set(walk_limits::Limits {
            visited: 1,
            seconds: read::MAX_WALK_SECONDS,
        });
        // With a cap of one, the second folder's first entry is the one that
        // trips the limit: a single flat folder would stop after its last row.
        let vfs = engine(home().file("home/a/x.txt", b"x").file("home/b/y.txt", b"y"));
        let result = call(&vfs, "summarize", "{}", false).await;
        assert!(
            result
                .content
                .contains("INCOMPLETE: the walk stopped at its limit on entries visited.")
        );
        assert!(result.content.contains("1 entries searched."));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn summarize_marks_a_time_limit_incomplete() {
        let _guard = walk_limits::Guard::set(walk_limits::Limits {
            visited: read::MAX_SUMMARIZE_VISITED,
            seconds: 0,
        });
        let vfs = engine(home().file("home/a.txt", b"x"));
        let result = call(&vfs, "summarize", "{}", false).await;
        assert!(
            result
                .content
                .contains("INCOMPLETE: the walk stopped after its time limit.")
        );
        assert!(result.content.contains("0 files"));
    }

    // ---------------------------------------------------------- text search

    #[tokio::test]
    async fn search_text_honours_case_sensitivity_and_line_numbers() {
        let vfs = engine(home().file("home/a.txt", b"Hello\nhello\nHELLO\n"));
        let sensitive = call(
            &vfs,
            "search_text",
            r#"{"query":"hello","case_sensitive":true}"#,
            false,
        )
        .await;
        assert_eq!(
            search_lines_for(&sensitive.content, &vp("a.txt")),
            [format!("{}:2: hello", path_text("a.txt"))]
        );
        let insensitive = call(&vfs, "search_text", r#"{"query":"hello"}"#, false).await;
        let mut lines = vec![
            format!("{}:1: Hello", path_text("a.txt")),
            format!("{}:2: hello", path_text("a.txt")),
            format!("{}:3: HELLO", path_text("a.txt")),
        ];
        lines.sort();
        assert_eq!(search_lines_for(&insensitive.content, &vp("a.txt")), lines);
    }

    #[tokio::test]
    async fn search_text_skips_a_nul_in_the_first_8_kib() {
        let mut binary = plain_bytes(9_000);
        binary[100] = 0;
        binary.extend_from_slice(b"needle");
        let vfs = engine(
            home()
                .file("home/binary.txt", binary)
                .file("home/text.txt", b"needle"),
        );
        let result = call(&vfs, "search_text", r#"{"query":"needle"}"#, false).await;
        assert_eq!(
            search_lines_for(&result.content, &vp("text.txt")),
            [format!("{}:1: needle", path_text("text.txt"))]
        );
        assert!(result.content.contains(&format!(
            "1 matching lines in 1 text files searched below \
             {} (1 skipped as binary or unreadable).",
            scope().display()
        )));
        assert!(search_lines_for(&result.content, &vp("binary.txt")).is_empty());
    }

    #[tokio::test]
    async fn search_text_keeps_a_nul_after_the_first_8_kib() {
        let mut bytes = b"needle\n".to_vec();
        bytes.extend_from_slice(&plain_bytes(9_000));
        bytes.push(0);
        let vfs = engine(home().file("home/late.txt", bytes));
        let result = call(&vfs, "search_text", r#"{"query":"needle"}"#, false).await;
        assert_eq!(
            search_lines_for(&result.content, &vp("late.txt")),
            [format!("{}:1: needle", path_text("late.txt"))]
        );
        assert!(result.content.contains("1 text files searched below"));
    }

    #[tokio::test]
    async fn search_text_accepts_a_single_file_path() {
        let vfs = engine(home().file("home/one.txt", b"needle here"));
        let result = call(
            &vfs,
            "search_text",
            r#"{"query":"needle","path":"one.txt"}"#,
            false,
        )
        .await;
        assert_eq!(
            search_lines_for(&result.content, &vp("one.txt")),
            [format!("{}:1: needle here", path_text("one.txt"))]
        );
        assert!(
            result
                .content
                .contains(&format!("below {}", path_text("one.txt")))
        );
        assert_eq!(result.path.as_deref(), Some(path_text("one.txt").as_str()));
    }

    #[tokio::test]
    async fn search_text_reads_only_one_mibibyte_per_file() {
        let mut big = plain_bytes(1024 * 1024);
        big.extend_from_slice(b"needle");
        let vfs = engine(
            home()
                .file("home/big.txt", big)
                .file("home/small.txt", b"needle"),
        );
        let result = call(&vfs, "search_text", r#"{"query":"needle"}"#, false).await;
        assert_eq!(
            search_lines_for(&result.content, &vp("small.txt")),
            [format!("{}:1: needle", path_text("small.txt"))]
        );
        assert!(search_lines_for(&result.content, &vp("big.txt")).is_empty());
        assert!(result.content.contains("2 text files searched below"));
    }

    #[tokio::test]
    async fn search_text_stops_at_200_matches() {
        let lines: String = (1..=201).map(|index| format!("needle {index}\n")).collect();
        let vfs = engine(home().file("home/many.txt", lines));
        let result = call(
            &vfs,
            "search_text",
            r#"{"query":"needle","limit":200}"#,
            false,
        )
        .await;
        assert_eq!(
            search_lines_for(&result.content, &vp("many.txt")).len(),
            200
        );
        assert!(
            result
                .content
                .contains("STOPPED at 200 matches; there are more.")
        );
    }

    #[tokio::test]
    async fn search_text_caps_a_snippet_at_200_characters() {
        let line = format!("needle{}", "x".repeat(300));
        let vfs = engine(home().file("home/long.txt", line));
        let result = call(&vfs, "search_text", r#"{"query":"needle"}"#, false).await;
        let rows = search_lines_for(&result.content, &vp("long.txt"));
        assert_eq!(rows.len(), 1);
        let snippet = rows[0].split_once(": ").expect("a snippet").1;
        assert_eq!(snippet.chars().count(), 201);
        assert!(snippet.ends_with('…'));
    }

    #[tokio::test]
    async fn search_text_sets_content_bytes_and_path() {
        let vfs = engine(home().file("home/a.txt", b"needle"));
        let result = call(&vfs, "search_text", r#"{"query":"needle"}"#, false).await;
        assert_eq!(result.content_bytes, result.content.len() as u64);
        assert_eq!(result.path.as_deref(), Some(scope().display().as_str()));
    }

    // ------------------------------------------------------------- properties

    fn plain_names(max: usize) -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop::sample::select(vec!['a', 'b', 'c', '1', '2', '3']),
            0..max,
        )
        .prop_map(|characters| characters.into_iter().collect())
    }

    proptest! {
        #[test]
        fn sorting_never_loses_or_duplicates_an_entry(
            names in prop::collection::vec(plain_names(6), 0..16),
            sizes in prop::collection::vec(prop::option::of(0u64..1_000), 16),
            times in prop::collection::vec(prop::option::of(-1_000i64..1_000), 16),
            sort in prop_oneof![
                Just(SortBy::Name),
                Just(SortBy::Size),
                Just(SortBy::Modified),
            ],
            descending in any::<bool>(),
        ) {
            let entries: Vec<Entry> = names
                .iter()
                .enumerate()
                .zip(sizes.iter().zip(times.iter()))
                .map(|((index, name), (size, modified))| Entry {
                    id: EntryId::new(format!("e{index}")),
                    path: vp(&format!("f{index}-{name}")),
                    display_name: name.clone(),
                    kind: EntryKind::File,
                    size: *size,
                    modified_at: modified.map(Timestamp::from_millis),
                    created_at: None,
                    accessed_at: None,
                    readonly: false,
                    hidden: false,
                    symlink_target: None,
                    details: Default::default(),
                })
                .collect();
            let mut sorted = entries.clone();
            sort_entries(&mut sorted, sort, descending);
            let mut before: Vec<String> = entries.iter().map(|entry| entry.id.to_string()).collect();
            let mut after: Vec<String> = sorted.iter().map(|entry| entry.id.to_string()).collect();
            before.sort();
            after.sort();
            prop_assert_eq!(before, after);
        }

        #[test]
        fn summarize_totals_equal_the_sum_of_its_groups(
            names in prop::collection::vec(plain_names(6), 0..16),
            sizes in prop::collection::vec(0u64..1_000, 16),
            folders in prop::collection::vec(any::<bool>(), 16),
        ) {
            let mut builder = home();
            for ((index, name), (size, folder)) in names
                .iter()
                .enumerate()
                .zip(sizes.iter().zip(folders.iter()))
            {
                let file = format!("home/f{index}-{name}");
                builder = if *folder {
                    builder.dir(file)
                } else {
                    builder.file(file, plain_bytes(*size as usize))
                };
            }
            let vfs = engine(builder);
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("a test runtime");
            let result = runtime.block_on(call(
                &vfs,
                "summarize",
                r#"{"group_by":"kind","top":50}"#,
                false,
            ));
            prop_assert!(!result.is_error, "{}", result.content);
            let header = result.content.lines().next().expect("a summary header");
            let files = number_before(header, " files,");
            let folders = number_before(header, " folders,");
            let bytes = bytes_of(
                header
                    .split_once("Files total ")
                    .expect("a byte total")
                    .1
                    .split_once(". Sizes are")
                    .expect("a byte total")
                    .0,
            );
            let mut group_files = 0;
            let mut group_folders = 0;
            let mut group_bytes = 0;
            for row in summary_rows(&result.content) {
                let cells: Vec<&str> = row.split(" | ").collect();
                group_files += cells[1].parse::<u64>().expect("file count");
                group_folders += cells[2].parse::<u64>().expect("folder count");
                group_bytes += bytes_of(cells[3]);
            }
            prop_assert_eq!(files, group_files);
            prop_assert_eq!(folders, group_folders);
            prop_assert_eq!(bytes, group_bytes);
        }
    }
}
