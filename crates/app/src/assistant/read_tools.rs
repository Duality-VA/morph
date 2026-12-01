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
    let name = &entry.display_name;
    let base = folder.display();
    if base == "/" || base.is_empty() {
        format!("/{name}")
    } else {
        format!("{}/{}", base.trim_end_matches('/'), name)
    }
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
    let deadline = Instant::now() + Duration::from_secs(read::MAX_WALK_SECONDS);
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
}
