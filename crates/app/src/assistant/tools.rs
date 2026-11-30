//! The Engine side of the read tools, the install writer and link resolution.
//!
//! Everything here runs on the Async_Runtime: the read tools map onto bounded
//! `Vfs` calls, an install writes its package with `Vfs::write_file` and then
//! validates the folder with the blocking `prepare_plugin`, and an inline-code
//! link is only marked resolved when a fresh `stat` finds it inside the scope
//! (Requirements 15.2, 15.8-15.12, 24.5, 24.7, 13.7).

use std::collections::VecDeque;
use std::sync::Arc;

use ai_host::tools::read::{self, ReadRequest};
use ai_host::{PluginInstallPermit, ToolRequest, ToolResult};
use engine_core::{Entry, EntryKind, ListOptions, ReadOptions, Vfs, VfsPath};
use view_model::assistant::StepId;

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
        } => match list_names(vfs, &path, include_hidden, limit).await {
            Ok((mut names, truncated)) => {
                names.sort();
                if truncated {
                    names.push(format!(
                        "… {} more entries not shown",
                        read::MAX_LIST_ENTRIES
                    ));
                }
                ok_result(request.id, names.join("\n"))
            }
            Err(message) => error_result(request.id, message),
        },
        ReadRequest::Stat { path } => match vfs.stat(&path).await {
            Ok(entry) => ok_result(request.id, describe(&entry)),
            Err(error) => error_result(request.id, error.to_string()),
        },
        ReadRequest::Read { path, max_bytes } => match vfs
            .read(
                &path,
                ReadOptions {
                    offset: 0,
                    max_bytes,
                },
            )
            .await
        {
            Ok(read) => {
                let bytes = read.bytes.len() as u64;
                let text = match std::str::from_utf8(&read.bytes) {
                    Ok(text) if !read.bytes.contains(&0) => text.to_owned(),
                    _ => format!("binary file, {bytes} bytes"),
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
            name,
            min_size,
            max_size,
            kind,
            include_hidden,
            max_depth,
            max_visited,
            max_results,
        } => {
            let found = find(
                vfs,
                &path,
                find_filter(&name, &min_size, &max_size, kind),
                include_hidden,
                max_depth,
                max_visited,
                max_results,
            )
            .await;
            match found {
                Ok((mut lines, truncated)) => {
                    lines.sort();
                    if truncated {
                        lines.push("… more entries not shown".to_owned());
                    }
                    ok_result(request.id, lines.join("\n"))
                }
                Err(message) => error_result(request.id, message),
            }
        }
    }
}

/// The text filter `find` applies.
fn find_filter(
    name: &Option<String>,
    min_size: &Option<u64>,
    max_size: &Option<u64>,
    kind: ai_host::tools::FindKind,
) -> Filter {
    Filter {
        name: name.as_ref().map(|name| name.to_lowercase()),
        min_size: *min_size,
        max_size: *max_size,
        kind,
    }
}

struct Filter {
    name: Option<String>,
    min_size: Option<u64>,
    max_size: Option<u64>,
    kind: ai_host::tools::FindKind,
}

impl Filter {
    fn matches(&self, entry: &Entry) -> bool {
        use ai_host::tools::FindKind;
        match self.kind {
            FindKind::File if entry.kind != EntryKind::File => return false,
            FindKind::Folder if entry.kind != EntryKind::Directory => return false,
            _ => {}
        }
        if let Some(name) = &self.name
            && !entry.display_name.to_lowercase().contains(name)
        {
            return false;
        }
        let size = entry.size.unwrap_or(0);
        if self.min_size.is_some_and(|min| size < min) {
            return false;
        }
        if self.max_size.is_some_and(|max| size > max) {
            return false;
        }
        true
    }
}

/// One paged listing, sorted by the caller.
async fn list_names(
    vfs: &Arc<dyn Vfs>,
    path: &VfsPath,
    include_hidden: bool,
    limit: usize,
) -> Result<(Vec<String>, bool), String> {
    let mut names = Vec::new();
    let mut cursor = None;
    let mut truncated = false;
    loop {
        let page = vfs
            .list(
                path,
                ListOptions {
                    include_hidden,
                    follow_symlinks: false,
                    cursor: cursor.take(),
                    limit: Some(u32::try_from(limit).unwrap_or(u32::MAX)),
                },
            )
            .await
            .map_err(|error| error.to_string())?;
        for entry in page.entries {
            if names.len() >= limit {
                truncated = true;
                break;
            }
            names.push(entry.display_name);
        }
        if truncated || page.next_cursor.is_none() || names.len() >= limit {
            break;
        }
        cursor = page.next_cursor;
    }
    Ok((names, truncated))
}

#[allow(clippy::too_many_arguments)]
async fn find(
    vfs: &Arc<dyn Vfs>,
    root: &VfsPath,
    filter: Filter,
    include_hidden: bool,
    max_depth: u8,
    max_visited: usize,
    max_results: usize,
) -> Result<(Vec<String>, bool), String> {
    let mut queue = VecDeque::new();
    queue.push_back((root.clone(), 0u8));
    let mut visited = 0usize;
    let mut lines = Vec::new();
    let mut truncated = false;
    while let Some((folder, depth)) = queue.pop_front() {
        if visited >= max_visited {
            truncated = true;
            break;
        }
        let page = vfs
            .list(
                &folder,
                ListOptions {
                    include_hidden,
                    follow_symlinks: false,
                    cursor: None,
                    limit: Some(read::MAX_LIST_ENTRIES as u32),
                },
            )
            .await
            .map_err(|error| error.to_string())?;
        for entry in page.entries {
            visited = visited.saturating_add(1);
            if filter.matches(&entry) {
                if lines.len() >= max_results {
                    truncated = true;
                } else {
                    lines.push(relative(&folder, &entry));
                }
            }
            // Links are never followed, so only a real folder is descended.
            if entry.kind == EntryKind::Directory && depth < max_depth {
                let name = entry
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if let Ok(child) = folder.join(name) {
                    queue.push_back((child, depth + 1));
                }
            }
        }
    }
    Ok((lines, truncated))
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

/// A one-line description of an entry.
fn describe(entry: &Entry) -> String {
    let kind = match entry.kind {
        engine_core::EntryKind::File => "file",
        engine_core::EntryKind::Directory => "folder",
        engine_core::EntryKind::Symlink => "link",
        _ => "entry",
    };
    match entry.size {
        Some(size) => format!("{} {kind}, {size} bytes", entry.display_name),
        None => format!("{} {kind}", entry.display_name),
    }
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

/// Writes one approved plugin install into its folder.
///
/// The first write of an install uses `CreateNew`; a Repair_Attempt replaces the
/// same files. The folder and its `views/` child are created first, and the
/// package is validated by the blocking `prepare_plugin` before it is added to
/// the runtime (Requirements 24.5, 24.11, 25.7).
pub async fn write_install(
    vfs: &Arc<dyn Vfs>,
    permit: &PluginInstallPermit,
    files: &[(String, String)],
) -> Result<PreparedInstall, String> {
    let root = permit.root.clone();
    ensure_folder(
        vfs,
        &root.parent().ok_or("the install folder has no parent")?,
    )
    .await?;
    ensure_folder(vfs, &root).await?;
    let views = root.join("views").map_err(|error| error.to_string())?;

    let mode = permit.write_mode();
    for (path, content) in files {
        if !permit.may_write(permit.conversation, path) {
            return Err(format!("{path} is not part of this install"));
        }
        let (parent, name) = match path.split_once('/') {
            Some(("views", name)) => {
                ensure_folder(vfs, &views).await?;
                (views.clone(), name.to_owned())
            }
            Some(_) => return Err(format!("{path} is not allowed in a plugin package")),
            None => (root.clone(), path.clone()),
        };
        let bytes = content.as_bytes();
        if let Err(error) = vfs.write_file(&parent, &name, bytes, mode).await {
            // A repair may rewrite only what already exists; a missing file is
            // created so a corrected package can add it.
            if matches!(error, engine_core::EngineError::NotFound { .. }) {
                vfs.write_file(&parent, &name, bytes, engine_core::WriteMode::CreateNew)
                    .await
                    .map_err(|error| error.to_string())?;
            } else {
                return Err(error.to_string());
            }
        }
    }
    Ok(PreparedInstall { folder: root })
}

/// The folder an install wrote into.
pub struct PreparedInstall {
    /// The plugin's root folder.
    pub folder: VfsPath,
}

async fn ensure_folder(vfs: &Arc<dyn Vfs>, path: &VfsPath) -> Result<(), String> {
    match vfs.stat(path).await {
        Ok(_) => Ok(()),
        Err(engine_core::EngineError::NotFound { .. }) => {
            let parent = path.parent().ok_or("a folder has no parent")?;
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            match name {
                Some(name) => vfs
                    .create_dir(&parent, &name)
                    .await
                    .map(|_| ())
                    .map_err(|error| error.to_string()),
                None => Err(format!("{} has no name", path.display())),
            }
        }
        Err(error) => Err(error.to_string()),
    }
}

/// The inline code spans that resolve to an entry inside `scope`.
pub async fn resolve_links(vfs: &Arc<dyn Vfs>, scope: &VfsPath, texts: &[String]) -> Vec<String> {
    let mut resolved = Vec::new();
    for text in texts {
        let Ok(path) = read::resolve(scope, Some(text)) else {
            continue;
        };
        if !path.is_within(scope) {
            continue;
        }
        if vfs.stat(&path).await.is_ok() {
            resolved.push(text.clone());
        }
    }
    resolved
}
