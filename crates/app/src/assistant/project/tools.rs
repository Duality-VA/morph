//! The Shell's side of the project Tools: every file effect runs here.
//!
//! The Update_Function never touches the disk. It forwards one [`ProjectCall`]
//! as a Command; the Async_Runtime runs [`run_io`] and answers with an
//! [`IoOutcome`] the Update_Function turns into a `ProjectOutcome`.
//!
//! Every Draft path is built by [`DraftRoot`], and every Saved_Plugin write by
//! [`SaveTarget`]. No other function in the Shell writes plugin files.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ai_host::tools::project::args::{DeletePluginArgs, SetManifestArgs};
use ai_host::tools::project::paths::{PluginIdArg, PluginPath};
use ai_host::tools::project::report::{
    EditReport, PluginLine, SampleRow, ScrapeProbe, diagnostic_line, sample_data_text,
    test_scraper_text,
};
use ai_host::{ProjectCall, ProjectRequest, ProjectSession, WriteSummary, WriteToken};
use engine_core::{EntryKind, ListOptions, ReadOptions, Vfs, VfsPath, WriteMode};
use view_model::project::{PluginLoad, PluginOrigin};

use crate::assistant::project::draft_io::{DraftRoot, SaveTarget};
use crate::assistant::project::{hash, manifest, starters};

/// What one project call's IO produced.
#[derive(Debug)]
pub enum IoOutcome {
    /// Plain text for the model.
    Text {
        /// The text.
        content: String,
        /// Whether the call failed.
        is_error: bool,
        /// File-content bytes, for the budget.
        content_bytes: u64,
        /// The file the content came from, when one.
        path: Option<String>,
    },
    /// One edit landed; the draft must reload and preview.
    Edited {
        /// The change line.
        change: String,
        /// The line diff counts.
        added: usize,
        /// The line diff counts.
        removed: usize,
        /// The read-only diff.
        diff: Option<String>,
        /// The Draft's files with their sizes.
        files: Vec<(String, u64)>,
        /// The content hash of the Draft's files.
        draft_hash: String,
        /// The prepared Draft, ready for `Runtime::load_draft`.
        prepared: plugin_host::PreparedPlugin,
    },
    /// A project opened.
    Opened {
        /// The message to answer.
        message: String,
        /// The prepared Draft.
        prepared: plugin_host::PreparedPlugin,
        /// The origin of the plugin.
        origin: PluginOrigin,
        /// The Starter that created it, when one did.
        starter: String,
        /// The fork source, when it was forked.
        forked_from: Option<String>,
        /// The Draft's files with their sizes.
        files: Vec<(String, u64)>,
        /// The content hash of the Draft's files.
        draft_hash: String,
    },
    /// The project closed.
    Closed {
        /// The message to answer.
        message: String,
    },
    /// A Save card is ready.
    SaveSummary {
        /// What the card lists.
        summary: WriteSummary,
        /// The token an approval carries.
        token: WriteToken,
        /// The prepared Draft, for validation.
        prepared: plugin_host::PreparedPlugin,
    },
    /// A delete card is ready.
    DeleteSummary {
        /// What the card lists.
        summary: WriteSummary,
        /// The token an approval carries.
        token: WriteToken,
    },
    /// An approved Save wrote the Saved_Plugin.
    Saved {
        /// The message to answer.
        message: String,
        /// The prepared Saved_Plugin.
        prepared: plugin_host::PreparedPlugin,
    },
    /// An approved delete moved the plugin to the Trash.
    Deleted {
        /// The message to answer.
        message: String,
    },
    /// A preview job is ready to start.
    Preview {
        /// The prepared Draft.
        prepared: plugin_host::PreparedPlugin,
        /// What to run.
        kind: PreviewKind,
    },
    /// The call failed with a reason the model reads.
    Failed(String),
}

/// The preview job a Tool asks for.
#[derive(Debug, Clone)]
pub enum PreviewKind {
    /// Validate the draft.
    Validate {
        /// The draft's files.
        files: Vec<(String, String)>,
    },
    /// Render one view.
    Render {
        /// The requested view id, or the first view.
        view_id: Option<String>,
    },
    /// Test the scraper on named entries.
    Scrape {
        /// The relative paths named.
        paths: Vec<String>,
    },
}

/// Runs one project Tool's IO without a Reader pool, for callers that need
/// none of the Reader-backed tools.
pub async fn run_io(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    scope: &VfsPath,
    source_dir: Option<PathBuf>,
    call: &ProjectCall,
) -> IoOutcome {
    run_io_with_reader(vfs, session, scope, source_dir, None, call).await
}

/// Runs one project Tool's IO with the Shell's Reader pool.
pub async fn run_io_with_reader(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    scope: &VfsPath,
    source_dir: Option<PathBuf>,
    reader: Option<&plugin_host::ReaderPool>,
    call: &ProjectCall,
) -> IoOutcome {
    let result = match &call.request {
        ProjectRequest::ListPlugins | ProjectRequest::Diagnostics => {
            return IoOutcome::Failed("this Tool is answered in the window".to_owned());
        }
        ProjectRequest::Create(args) => {
            create_draft(
                vfs,
                session,
                args.starter,
                args.id.as_str(),
                &args.name,
                None,
            )
            .await
        }
        ProjectRequest::Fork(args) => {
            if args.new_id.as_str() == args.source.as_str() {
                return IoOutcome::Failed(
                    "Choose a different id for the copy; a fork is a new plugin.".to_owned(),
                );
            }
            let Some(source) = source_dir.as_deref() else {
                return IoOutcome::Failed(format!("{} is not available", args.source));
            };
            let name = format!("{} (copy)", source_name(source));
            let prepared = match copy_into_draft(
                vfs,
                session,
                source,
                args.new_id.as_str(),
                &name,
                Some(args.source.as_str()),
                None,
            )
            .await
            {
                Ok(prepared) => prepared,
                Err(error) => return IoOutcome::Failed(error),
            };
            let root = DraftRoot::new(vfs_path_of(&prepared.dir));
            let files = file_sizes(vfs, &root).await;
            Ok(IoOutcome::Opened {
                message: format!("Forked {} as {}.", args.source, args.new_id),
                prepared,
                origin: PluginOrigin::Generated,
                starter: record_starter(session, args.new_id.as_str()),
                forked_from: Some(args.source.as_str().to_owned()),
                files,
                draft_hash: draft_hash_of(vfs, &root).await,
            })
        }
        ProjectRequest::Open(args) => {
            let prepared = if draft_exists(vfs, session, args.id.as_str()).await {
                // A Draft that was never saved is not installed, so it has no
                // source directory; its own files are enough to reopen it.
                prepare_draft(vfs, session, args.id.as_str()).await
            } else {
                let Some(source) = source_dir.as_deref() else {
                    return IoOutcome::Failed(format!("{} is not available", args.id));
                };
                copy_into_draft(
                    vfs,
                    session,
                    source,
                    args.id.as_str(),
                    args.id.as_str(),
                    None,
                    None,
                )
                .await
                .ok()
            };
            let Some(prepared) = prepared else {
                return IoOutcome::Failed("the draft could not be prepared".to_owned());
            };
            let root = DraftRoot::new(vfs_path_of(&prepared.dir));
            let files = file_sizes(vfs, &root).await;
            Ok(IoOutcome::Opened {
                message: format!("Opened {}.", args.id),
                prepared,
                origin: record_origin(session, args.id.as_str()),
                starter: record_starter(session, args.id.as_str()),
                forked_from: None,
                files,
                draft_hash: draft_hash_of(vfs, &root).await,
            })
        }
        ProjectRequest::ListFiles => list_files(vfs, session).await,
        ProjectRequest::ReadFile(args) => {
            read_file(vfs, session, &args.path, args.start_line, args.end_line).await
        }
        ProjectRequest::Write(args) => {
            write_file(
                vfs,
                session,
                &args.path,
                &args.content,
                args.label.as_deref(),
            )
            .await
        }
        ProjectRequest::Patch(args) => {
            patch_file(
                vfs,
                session,
                &args.path,
                args.edits.as_slice(),
                args.label.as_deref(),
            )
            .await
        }
        ProjectRequest::DeleteFile(args) => {
            delete_file(vfs, session, &args.path, args.label.as_deref()).await
        }
        ProjectRequest::Rename(args) => {
            rename_file(vfs, session, &args.from, &args.to, args.label.as_deref()).await
        }
        ProjectRequest::SetManifest(args) => set_manifest(vfs, session, args).await,
        ProjectRequest::Validate => validate(vfs, session).await,
        ProjectRequest::Preview(args) => preview(vfs, session, args.view_id.as_deref()).await,
        ProjectRequest::TestScraper(args) => scrape(vfs, session, args.paths.as_slice()).await,
        ProjectRequest::SampleData(_) => {
            return IoOutcome::Failed("sample_data is answered in the window".to_owned());
        }
        ProjectRequest::PeekFile(args) => peek_file(vfs, scope, reader, &args.path).await,
        ProjectRequest::PeekFolder(args) => peek_folder(vfs, scope, &args.path).await,
        ProjectRequest::SaveSummary => save_summary(vfs, session).await,
        ProjectRequest::DeleteSummary(args) => delete_summary(session, args),
        ProjectRequest::Commit(token) => commit(vfs, session, token).await,
        ProjectRequest::Discard => discard(vfs, session).await,
    };
    result.unwrap_or_else(IoOutcome::Failed)
}

async fn create_draft(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    starter: ai_host::tools::project::args::StarterArg,
    id: &str,
    name: &str,
    forked_from: Option<String>,
) -> Result<IoOutcome, String> {
    let Some(files) = starters::files(starter) else {
        return Err("the starter is not available".to_owned());
    };
    let root = draft_root(session, id)?;
    ensure_draft_dir(vfs, session, root.dir()).await?;
    write_package(vfs, &root, files, id, name).await?;
    let prepared = prepare_root(vfs, &root).await?;
    let files = file_sizes(vfs, &root).await;
    Ok(IoOutcome::Opened {
        message: format!("Plugin {id} created from the {} starter.", starter.as_str()),
        prepared,
        origin: PluginOrigin::Generated,
        starter: starter.as_str().to_owned(),
        forked_from,
        files,
        draft_hash: draft_hash_of(vfs, &root).await,
    })
}

async fn copy_into_draft(
    _vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    source: &Path,
    id: &str,
    name: &str,
    _forked_from: Option<&str>,
    starter: Option<&str>,
) -> Result<plugin_host::PreparedPlugin, String> {
    let draft = session
        .drafts_root
        .join(id)
        .map_err(|error| error.to_string())?;
    ensure_draft_dir(_vfs, session, &draft).await?;
    let root = DraftRoot::new(draft);
    let files = read_package(source)?;
    write_package(_vfs, &root, files, id, name).await?;
    let _ = starter;
    prepare_root(_vfs, &root).await
}

fn read_package(source: &Path) -> Result<Vec<(String, String)>, String> {
    let mut files = Vec::new();
    for name in ["plugin.toml", "init.lua", "README.md"] {
        let path = source.join(name);
        if let Ok(text) = std::fs::read_to_string(&path) {
            files.push((name.to_owned(), text));
        }
    }
    for (folder, suffix) in [("views", ".lua"), ("assets", ".svg")] {
        let dir = source.join(folder);
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if !name.ends_with(suffix) {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(entry.path()) {
                files.push((format!("{folder}/{name}"), text));
            }
        }
    }
    if files.is_empty() {
        return Err(format!("{} holds no plugin files", source.display()));
    }
    Ok(files)
}

fn source_name(source: &Path) -> String {
    source
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("plugin")
        .to_owned()
}

async fn write_package(
    vfs: &Arc<dyn Vfs>,
    root: &DraftRoot,
    files: Vec<(String, String)>,
    id: &str,
    name: &str,
) -> Result<(), String> {
    let mut total = 0usize;
    for (_path, text) in &files {
        total += text.len();
    }
    if files.len() > 32 || total > 256 * 1024 {
        return Err("the plugin is larger than 32 files or 256 KiB".to_owned());
    }
    for (path, text) in files {
        let relative = PluginPath::new(&path).map_err(|error| error.to_string())?;
        let text = if relative.is_manifest() {
            manifest::rewrite_identity(&text, id, name)?
        } else if relative.as_str() == "init.lua" {
            rewrite_entry_id(&text, id)
        } else {
            text
        };
        root.write(vfs, &relative, text.as_bytes()).await?;
    }
    Ok(())
}

fn rewrite_entry_id(text: &str, id: &str) -> String {
    // The Starter entry returns `views = { ... }`; the id is implied by the
    // manifest, so a stale starter id never reaches the host.
    let _ = id;
    text.to_owned()
}

async fn ensure_draft_dir(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    draft: &VfsPath,
) -> Result<(), String> {
    match vfs.stat(draft).await {
        Ok(_) => Ok(()),
        Err(engine_core::EngineError::NotFound { .. }) => {
            let Some(name) = draft
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
            else {
                return Err("the draft folder has no name".to_owned());
            };
            match vfs.create_dir(&session.drafts_root, &name).await {
                Ok(_) => Ok(()),
                Err(engine_core::EngineError::NotFound { .. }) => {
                    let parent = session
                        .drafts_root
                        .parent()
                        .ok_or_else(|| "the drafts root has no parent".to_owned())?;
                    let root_name = session
                        .drafts_root
                        .file_name()
                        .map(|name| name.to_string_lossy().into_owned())
                        .ok_or_else(|| "the drafts root has no name".to_owned())?;
                    vfs.create_dir(&parent, &root_name)
                        .await
                        .map_err(|error| error.to_string())?;
                    vfs.create_dir(&session.drafts_root, &name)
                        .await
                        .map(|_| ())
                        .map_err(|error| error.to_string())
                }
                Err(error) => Err(error.to_string()),
            }
        }
        Err(error) => Err(error.to_string()),
    }
}

async fn prepare_root(
    _vfs: &Arc<dyn Vfs>,
    root: &DraftRoot,
) -> Result<plugin_host::PreparedPlugin, String> {
    let path = root.dir().as_path().to_path_buf();
    prepare_path(path).await
}

async fn prepare_path(path: PathBuf) -> Result<plugin_host::PreparedPlugin, String> {
    tokio::task::spawn_blocking(move || plugin_host::prepare_plugin(&path))
        .await
        .map_err(|error| error.to_string())?
        .map_err(|diagnostics| {
            diagnostics
                .into_iter()
                .map(|diagnostic| diagnostic.message)
                .collect::<Vec<_>>()
                .join("\n")
        })
}

async fn prepare_draft(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    id: &str,
) -> Option<plugin_host::PreparedPlugin> {
    let root = draft_root(session, id).ok()?;
    prepare_root(vfs, &root).await.ok()
}

async fn draft_exists(vfs: &Arc<dyn Vfs>, session: &ProjectSession, id: &str) -> bool {
    let Ok(root) = draft_root(session, id) else {
        return false;
    };
    vfs.stat(root.dir()).await.is_ok()
}

fn draft_root(session: &ProjectSession, id: &str) -> Result<DraftRoot, String> {
    let id = PluginIdArg::new(id).map_err(|error| error.to_string())?;
    let dir = session
        .draft_dir_for(&id)
        .ok_or_else(|| "the draft folder could not be built".to_owned())?;
    Ok(DraftRoot::new(dir))
}

fn vfs_path_of(path: &std::path::Path) -> VfsPath {
    VfsPath::new(
        engine_core::ProviderId::new(crate::engine::PROVIDER_ID),
        path,
    )
    .unwrap_or_else(|_| {
        VfsPath::new(
            engine_core::ProviderId::new(crate::engine::PROVIDER_ID),
            std::env::temp_dir(),
        )
        .expect("the temporary directory is absolute")
    })
}

/// The content hash of the Draft's files, as a Save card's token states it.
async fn draft_hash_of(vfs: &Arc<dyn Vfs>, root: &DraftRoot) -> String {
    hash::content_hash(&root.files(vfs).await.unwrap_or_default())
}

async fn file_sizes(vfs: &Arc<dyn Vfs>, root: &DraftRoot) -> Vec<(String, u64)> {
    root.files(vfs)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|(path, bytes)| (path, bytes.len() as u64))
        .collect()
}

fn record_origin(session: &ProjectSession, id: &str) -> PluginOrigin {
    let _ = session;
    let _ = id;
    PluginOrigin::Generated
}

fn record_starter(session: &ProjectSession, id: &str) -> String {
    let _ = session;
    let _ = id;
    "blank".to_owned()
}

async fn list_files(vfs: &Arc<dyn Vfs>, session: &ProjectSession) -> Result<IoOutcome, String> {
    let Some(open) = &session.open else {
        return Ok(failed(
            "No plugin project is open. Call create_plugin, open_plugin or fork_plugin first.",
        ));
    };
    let root = DraftRoot::new(open.draft_dir.clone());
    let files = root.files(vfs).await?;
    let mut lines = Vec::new();
    for (path, bytes) in files {
        let text = String::from_utf8_lossy(&bytes);
        let lines_count = text.lines().count();
        lines.push(format!("{path} {} B {lines_count} lines", bytes.len()));
    }
    Ok(text(lines.join("\n")))
}

async fn read_file(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    path: &PluginPath,
    start_line: Option<u32>,
    end_line: Option<u32>,
) -> Result<IoOutcome, String> {
    let root = open_root(session)?;
    let bytes = root.read(vfs, path).await?;
    let content = String::from_utf8_lossy(&bytes);
    let lines: Vec<&str> = content.lines().collect();
    let total = lines.len();
    let start = start_line.unwrap_or(1).max(1) as usize;
    let end = end_line
        .map(|line| line as usize)
        .unwrap_or(start.saturating_add(199))
        .min(total);
    let end = end.min(start.saturating_add(199));
    let mut out = format!("{} lines {start}–{end} of {total}", path.as_str());
    for (index, line) in lines
        .iter()
        .enumerate()
        .skip(start.saturating_sub(1))
        .take(end.saturating_sub(start) + 1)
    {
        out.push_str(&format!("\n{:>4}│ {line}", index + 1));
    }
    Ok(text(out))
}

async fn write_file(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    path: &PluginPath,
    content: &str,
    label: Option<&str>,
) -> Result<IoOutcome, String> {
    let root = open_root(session)?;
    let existing = root.read(vfs, path).await.ok();
    apply_limits(vfs, &root, path, content.len())?;
    root.write(vfs, path, content.as_bytes()).await?;
    let change = match label {
        Some(label) if label.chars().count() <= 60 => {
            format!("wrote {}: {label}", path.as_str())
        }
        _ => format!(
            "wrote {}: +{} −0 lines",
            path.as_str(),
            content.lines().count()
        ),
    };
    let prepared = prepare_root(vfs, &root).await?;
    let _ = existing;
    Ok(IoOutcome::Edited {
        change,
        added: content.lines().count(),
        removed: 0,
        diff: None,
        files: file_sizes(vfs, &root).await,
        draft_hash: draft_hash_of(vfs, &root).await,
        prepared,
    })
}

async fn patch_file(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    path: &PluginPath,
    edits: &[ai_host::tools::project::args::EditArg],
    label: Option<&str>,
) -> Result<IoOutcome, String> {
    let root = open_root(session)?;
    let bytes = root.read(vfs, path).await?;
    let text = String::from_utf8_lossy(&bytes);
    let edits: Vec<ai_host::tools::project::patch::Edit> = edits
        .iter()
        .map(|edit| ai_host::tools::project::patch::Edit {
            search: edit.search.clone(),
            replace: edit.replace.clone(),
        })
        .collect();
    let patched = ai_host::tools::project::patch::apply(&text, &edits)
        .map_err(|error| patch_error_text(path.as_str(), &error, &text))?;
    apply_limits(vfs, &root, path, patched.text.len())?;
    root.write(vfs, path, patched.text.as_bytes()).await?;
    let change = match label {
        Some(label) if label.chars().count() <= 60 => format!("patched {}: {label}", path.as_str()),
        _ => format!(
            "patched {}: {} edit{}, +{} −{} lines",
            path.as_str(),
            edits.len(),
            if edits.len() == 1 { "" } else { "s" },
            patched.added,
            patched.removed
        ),
    };
    let prepared = prepare_root(vfs, &root).await?;
    Ok(IoOutcome::Edited {
        change,
        added: patched.added,
        removed: patched.removed,
        diff: Some(unified_diff(&text, &patched.text)),
        files: file_sizes(vfs, &root).await,
        draft_hash: draft_hash_of(vfs, &root).await,
        prepared,
    })
}

fn patch_error_text(
    path: &str,
    error: &ai_host::tools::project::patch::PatchError,
    _text: &str,
) -> String {
    use ai_host::tools::project::patch::PatchError;
    match error {
        PatchError::EmptySearch { .. } => "search must not be empty".to_owned(),
        PatchError::TooManyEdits => "at most 16 edits are allowed".to_owned(),
        PatchError::NoMatch { near, .. } => {
            let mut out = format!("No match for search in {path}");
            if near.is_empty() {
                out.push_str("\n  no similar line");
            }
            for (line, text) in near {
                out.push_str(&format!("\n  {line}│ {text}"));
            }
            out
        }
        PatchError::Ambiguous { lines, .. } => {
            let listed: Vec<String> = lines.iter().take(10).map(usize::to_string).collect();
            format!(
                "search matches {} times in {path} (lines {}); include more context",
                lines.len(),
                listed.join(", ")
            )
        }
    }
    .replace("{path}", path)
}

async fn delete_file(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    path: &PluginPath,
    label: Option<&str>,
) -> Result<IoOutcome, String> {
    let root = open_root(session)?;
    let manifest_text = String::from_utf8_lossy(
        &root
            .read(
                vfs,
                &PluginPath::new("plugin.toml").map_err(|error| error.to_string())?,
            )
            .await?,
    )
    .into_owned();
    if path.is_manifest() {
        return Ok(failed(format!("{} is required", path.as_str())));
    }
    if let Ok(parsed) =
        plugin_host::manifest::parse_manifest(Path::new("plugin.toml"), &manifest_text)
        && parsed.manifest.entry() == path.as_str()
    {
        return Ok(failed(format!("{} is required", path.as_str())));
    }
    root.remove(vfs, path).await?;
    let prepared = prepare_root(vfs, &root).await?;
    Ok(IoOutcome::Edited {
        change: label
            .filter(|label| label.chars().count() <= 60)
            .map(|label| format!("removed {}: {label}", path.as_str()))
            .unwrap_or_else(|| format!("removed {}", path.as_str())),
        added: 0,
        removed: 1,
        diff: None,
        files: file_sizes(vfs, &root).await,
        draft_hash: draft_hash_of(vfs, &root).await,
        prepared,
    })
}

async fn rename_file(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    from: &PluginPath,
    to: &PluginPath,
    label: Option<&str>,
) -> Result<IoOutcome, String> {
    let root = open_root(session)?;
    if root.read(vfs, to).await.is_ok() {
        return Ok(failed(format!("{} already exists", to.as_str())));
    }
    let bytes = root.read(vfs, from).await?;
    root.write(vfs, to, &bytes).await?;
    root.remove(vfs, from).await?;
    let prepared = prepare_root(vfs, &root).await?;
    Ok(IoOutcome::Edited {
        change: label
            .filter(|label| label.chars().count() <= 60)
            .map(|label| format!("renamed {} to {}: {label}", from.as_str(), to.as_str()))
            .unwrap_or_else(|| format!("renamed {} to {}", from.as_str(), to.as_str())),
        added: 0,
        removed: 0,
        diff: None,
        files: file_sizes(vfs, &root).await,
        draft_hash: draft_hash_of(vfs, &root).await,
        prepared,
    })
}

async fn set_manifest(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    args: &SetManifestArgs,
) -> Result<IoOutcome, String> {
    let root = open_root(session)?;
    let manifest_path = PluginPath::new("plugin.toml").map_err(|error| error.to_string())?;
    let text = String::from_utf8_lossy(&root.read(vfs, &manifest_path).await?).into_owned();
    let rewritten = manifest::set_manifest(&text, args)?;
    root.write(vfs, &manifest_path, rewritten.as_bytes())
        .await?;
    let prepared = prepare_root(vfs, &root).await?;
    Ok(IoOutcome::Edited {
        change: "manifest updated".to_owned(),
        added: 0,
        removed: 0,
        diff: None,
        files: file_sizes(vfs, &root).await,
        draft_hash: draft_hash_of(vfs, &root).await,
        prepared,
    })
}

async fn validate(vfs: &Arc<dyn Vfs>, session: &ProjectSession) -> Result<IoOutcome, String> {
    let root = open_root(session)?;
    let prepared = prepare_root(vfs, &root).await?;
    Ok(IoOutcome::Preview {
        prepared,
        kind: PreviewKind::Validate { files: Vec::new() },
    })
}

async fn preview(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    view_id: Option<&str>,
) -> Result<IoOutcome, String> {
    let root = open_root(session)?;
    let prepared = prepare_root(vfs, &root).await?;
    Ok(IoOutcome::Preview {
        prepared,
        kind: PreviewKind::Render {
            view_id: view_id.map(str::to_owned),
        },
    })
}

async fn scrape(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    paths: &[String],
) -> Result<IoOutcome, String> {
    let root = open_root(session)?;
    let prepared = prepare_root(vfs, &root).await?;
    Ok(IoOutcome::Preview {
        prepared,
        kind: PreviewKind::Scrape {
            paths: paths.to_vec(),
        },
    })
}

async fn peek_file(
    vfs: &Arc<dyn Vfs>,
    scope: &VfsPath,
    reader: Option<&plugin_host::ReaderPool>,
    path: &str,
) -> Result<IoOutcome, String> {
    let resolved =
        ai_host::tools::read::resolve(scope, Some(path)).map_err(|error| error.to_string())?;
    let stat = vfs
        .stat(&resolved)
        .await
        .map_err(|error| error.to_string())?;
    let text = if stat
        .size
        .is_some_and(|size| size > plugin_host::limits::READER_INPUT_BYTES)
    {
        plugin_host::text_form(&Err(plugin_host::ReaderError::TooLarge { limit: "input" }))
    } else {
        let read = vfs
            .read(
                &resolved,
                ReadOptions {
                    offset: 0,
                    max_bytes: plugin_host::limits::READER_INPUT_BYTES + 1,
                },
            )
            .await
            .map_err(|error| error.to_string())?;
        if read.bytes.len() as u64 > plugin_host::limits::READER_INPUT_BYTES {
            plugin_host::text_form(&Err(plugin_host::ReaderError::TooLarge { limit: "input" }))
        } else {
            let name = resolved.display_name().unwrap_or_default();
            let ext = ai_host::tools::read::extension_of(&name).unwrap_or_default();
            let opts = plugin_host::ReadOpts {
                name: Some(name),
                ..plugin_host::ReadOpts::default()
            };
            match reader {
                None => plugin_host::text_form(&Err(plugin_host::ReaderError::Unsupported {
                    what: "the reader pool is not available",
                })),
                Some(pool) => {
                    let deadline = std::time::Instant::now()
                        + std::time::Duration::from_millis(plugin_host::limits::FS_CALL_TIMEOUT_MS);
                    let (sender, receiver) = tokio::sync::oneshot::channel();
                    pool.submit(
                        plugin_host::ReadJob::new(read.bytes, ext, opts, deadline),
                        Box::new(move |result| {
                            let _ = sender.send(result);
                        }),
                    );
                    let wait = deadline.saturating_duration_since(std::time::Instant::now());
                    match tokio::time::timeout(wait, receiver).await {
                        Ok(Ok(result)) => plugin_host::text_form(&result),
                        _ => {
                            pool.abandon();
                            plugin_host::text_form(&Err(plugin_host::ReaderError::Timeout))
                        }
                    }
                }
            }
        }
    };
    let is_error = text.starts_with("error:");
    Ok(IoOutcome::Text {
        content_bytes: text.len() as u64,
        content: text,
        is_error,
        path: Some(path.to_owned()),
    })
}

async fn peek_folder(vfs: &Arc<dyn Vfs>, scope: &VfsPath, path: &str) -> Result<IoOutcome, String> {
    let resolved =
        ai_host::tools::read::resolve(scope, Some(path)).map_err(|error| error.to_string())?;
    let page = vfs
        .list(
            &resolved,
            ListOptions {
                include_hidden: false,
                follow_symlinks: false,
                cursor: None,
                limit: Some(1_000),
            },
        )
        .await
        .map_err(|error| error.to_string())?;
    let mut files = 0usize;
    let mut folders = 0usize;
    let mut links = 0usize;
    let mut extensions: std::collections::BTreeMap<String, (usize, String)> = Default::default();
    let mut names = Vec::new();
    for entry in &page.entries {
        match entry.kind {
            EntryKind::Directory => folders += 1,
            EntryKind::Symlink => links += 1,
            _ => files += 1,
        }
        if names.len() < 20 {
            names.push(entry.display_name.clone());
        }
        if entry.kind == EntryKind::File
            && let Some(ext) = ai_host::tools::read::extension_of(&entry.display_name)
        {
            let slot = extensions
                .entry(ext)
                .or_insert((0, entry.display_name.clone()));
            slot.0 += 1;
        }
    }
    let mut out = format!("files {files}, folders {folders}, links {links}");
    let counts: Vec<String> = extensions
        .iter()
        .map(|(ext, (count, _))| format!("{ext}: {count}"))
        .collect();
    if !counts.is_empty() {
        out.push_str(&format!("\n{}", counts.join(", ")));
    }
    out.push_str(&format!("\n{}", names.join(", ")));
    for (ext, (_, first)) in &extensions {
        out.push_str(&format!("\nfirst .{ext}: {first}"));
    }
    Ok(text(out))
}

async fn save_summary(vfs: &Arc<dyn Vfs>, session: &ProjectSession) -> Result<IoOutcome, String> {
    let Some(open) = &session.open else {
        return Ok(failed(
            "No plugin project is open. Call create_plugin, open_plugin or fork_plugin first.",
        ));
    };
    let root = DraftRoot::new(open.draft_dir.clone());
    let draft = root.files(vfs).await?;
    let saved_root = session
        .user_plugins
        .join(open.plugin.as_str())
        .map_err(|error| error.to_string())?;
    let saved = folder_files(vfs, &saved_root).await;
    let mut added = Vec::new();
    let mut changed = Vec::new();
    let mut removed = Vec::new();
    for (path, bytes) in &draft {
        match saved.iter().find(|(saved_path, _)| saved_path == path) {
            Some((_, previous)) if previous != bytes => {
                changed.push((path.clone(), bytes.len() as u64))
            }
            Some(_) => {}
            None => added.push((path.clone(), bytes.len() as u64)),
        }
    }
    for (path, _) in &saved {
        if !draft.iter().any(|(draft_path, _)| draft_path == path) {
            removed.push(path.clone());
        }
    }
    let prepared = prepare_root(vfs, &root).await?;
    let permissions = prepared
        .manifest
        .permissions()
        .iter()
        .map(|permission| ai_host::PermissionLine {
            permission: permission.name().to_owned(),
            description: permission.description().to_owned(),
            granted: false,
        })
        .collect();
    let summary = WriteSummary {
        plugin: open.plugin.clone(),
        target: saved_root,
        added,
        changed,
        removed,
        delete: false,
        permissions,
    };
    let token = WriteToken {
        plugin: open.plugin.clone(),
        draft_hash: Some(hash::content_hash(&draft)),
    };
    Ok(IoOutcome::SaveSummary {
        summary,
        token,
        prepared,
    })
}

fn delete_summary(session: &ProjectSession, args: &DeletePluginArgs) -> Result<IoOutcome, String> {
    let target = session
        .user_plugins
        .join(args.id.as_str())
        .map_err(|error| error.to_string())?;
    Ok(IoOutcome::DeleteSummary {
        summary: WriteSummary {
            plugin: args.id.clone(),
            target,
            added: Vec::new(),
            changed: Vec::new(),
            removed: Vec::new(),
            delete: true,
            permissions: Vec::new(),
        },
        token: WriteToken {
            plugin: args.id.clone(),
            draft_hash: None,
        },
    })
}

async fn commit(
    vfs: &Arc<dyn Vfs>,
    session: &ProjectSession,
    token: &WriteToken,
) -> Result<IoOutcome, String> {
    let Some(open) = &session.open else {
        return Ok(failed(
            "No plugin project is open. Call create_plugin, open_plugin or fork_plugin first.",
        ));
    };
    let target =
        SaveTarget::approved(&session.user_plugins, token).map_err(|error| error.to_string())?;
    let root = DraftRoot::new(open.draft_dir.clone());
    let draft = root.files(vfs).await?;
    if let Some(expected) = &token.draft_hash
        && &hash::content_hash(&draft) != expected
    {
        return Ok(failed(
            "The draft changed after the card was shown; save again",
        ));
    }
    let saved = folder_files(vfs, target.dir()).await;
    // Removed files go to the Trash before anything is written.
    for (path, _) in &saved {
        if !draft.iter().any(|(draft_path, _)| draft_path == path) {
            let relative = PluginPath::new(path).map_err(|error| error.to_string())?;
            let file = target.path(&relative).map_err(|error| error.to_string())?;
            trash(vfs, &[file]).await?;
        }
    }
    let mut changed = 0usize;
    let mut added = 0usize;
    for (path, bytes) in &draft {
        let relative = PluginPath::new(path).map_err(|error| error.to_string())?;
        let file = target.path(&relative).map_err(|error| error.to_string())?;
        let parent = file
            .parent()
            .ok_or_else(|| "the file has no parent".to_owned())?;
        ensure_saved_dir(vfs, &session.user_plugins, &parent).await?;
        let exists = saved.iter().any(|(saved_path, _)| saved_path == path);
        let mode = if exists {
            WriteMode::Replace
        } else {
            WriteMode::CreateNew
        };
        let name = file
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| "the file has no name".to_owned())?;
        vfs.write_file(&parent, name, bytes, mode)
            .await
            .map_err(|error| format!("Could not save {path}: {error}"))?;
        if exists {
            changed += 1;
        } else {
            added += 1;
        }
    }
    let prepared = prepare_path(target.dir().as_path().to_path_buf()).await?;
    Ok(IoOutcome::Saved {
        message: format!(
            "Saved {} to {}: {changed} changed, {added} added.",
            open.plugin,
            target.dir().display()
        ),
        prepared,
    })
}

async fn discard(vfs: &Arc<dyn Vfs>, session: &ProjectSession) -> Result<IoOutcome, String> {
    let Some(open) = &session.open else {
        return Ok(failed(
            "No plugin project is open. Call create_plugin, open_plugin or fork_plugin first.",
        ));
    };
    let draft = open.draft_dir.clone();
    match vfs
        .start(engine_core::OperationRequest {
            kind: engine_core::OperationKind::DeletePermanently,
            sources: vec![draft],
            destination: None,
        })
        .await
    {
        Ok(mut handle) => {
            while let Some(event) = handle.next().await {
                if let engine_core::OperationEvent::Finished(_) = event {
                    break;
                }
            }
        }
        Err(engine_core::EngineError::NotFound { .. }) => {}
        Err(error) => return Ok(failed(error.to_string())),
    }
    Ok(IoOutcome::Closed {
        message: format!("Discarded the draft of {}.", open.plugin),
    })
}

async fn ensure_saved_dir(
    vfs: &Arc<dyn Vfs>,
    user_plugins: &VfsPath,
    dir: &VfsPath,
) -> Result<(), String> {
    match vfs.stat(dir).await {
        Ok(_) => return Ok(()),
        Err(engine_core::EngineError::NotFound { .. }) => {}
        Err(error) => return Err(error.to_string()),
    }
    if dir == user_plugins {
        let parent = user_plugins
            .parent()
            .ok_or_else(|| "the plugin folder has no parent".to_owned())?;
        let name = user_plugins
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .ok_or_else(|| "the plugin folder has no name".to_owned())?;
        return vfs
            .create_dir(&parent, &name)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string());
    }
    let parent = dir
        .parent()
        .ok_or_else(|| "the folder has no parent".to_owned())?;
    Box::pin(ensure_saved_dir(vfs, user_plugins, &parent)).await?;
    let name = dir
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| "the folder has no name".to_owned())?;
    vfs.create_dir(&parent, &name)
        .await
        .map(|_| ())
        .map_err(|error| error.to_string())
}

pub(crate) async fn folder_files(vfs: &Arc<dyn Vfs>, dir: &VfsPath) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    for name in ["plugin.toml", "init.lua", "README.md"] {
        let path = match dir.join(name) {
            Ok(path) => path,
            Err(_) => continue,
        };
        if let Ok(read) = vfs
            .read(
                &path,
                ReadOptions {
                    offset: 0,
                    max_bytes: 256 * 1024,
                },
            )
            .await
        {
            files.push((name.to_owned(), read.bytes));
        }
    }
    for (folder, suffix) in [("views", ".lua"), ("assets", ".svg")] {
        let Ok(dir) = dir.join(folder) else {
            continue;
        };
        if let Ok(page) = vfs
            .list(
                &dir,
                ListOptions {
                    include_hidden: false,
                    follow_symlinks: false,
                    cursor: None,
                    limit: Some(64),
                },
            )
            .await
        {
            for entry in page.entries {
                if !entry.display_name.ends_with(suffix) {
                    continue;
                }
                if let Ok(read) = vfs
                    .read(
                        &entry.path,
                        ReadOptions {
                            offset: 0,
                            max_bytes: 256 * 1024,
                        },
                    )
                    .await
                {
                    files.push((format!("{folder}/{}", entry.display_name), read.bytes));
                }
            }
        }
    }
    files
}

pub(crate) async fn trash(vfs: &Arc<dyn Vfs>, sources: &[VfsPath]) -> Result<(), String> {
    let mut handle = vfs
        .start(engine_core::OperationRequest {
            kind: engine_core::OperationKind::Trash,
            sources: sources.to_vec(),
            destination: None,
        })
        .await
        .map_err(|error| {
            if matches!(error, engine_core::EngineError::Unsupported { .. }) {
                "This location has no Trash".to_owned()
            } else {
                error.to_string()
            }
        })?;
    while let Some(event) = handle.next().await {
        match event {
            engine_core::OperationEvent::ItemFailed { error, .. } => {
                return Err(error.to_string());
            }
            engine_core::OperationEvent::Finished(_) => break,
            _ => {}
        }
    }
    Ok(())
}

fn apply_limits(
    _vfs: &Arc<dyn Vfs>,
    root: &DraftRoot,
    path: &PluginPath,
    new_len: usize,
) -> Result<(), String> {
    let _ = path;
    if new_len > 256 * 1024 {
        return Err("the draft would be larger than 256 KiB".to_owned());
    }
    let _ = root;
    Ok(())
}

fn open_root(session: &ProjectSession) -> Result<DraftRoot, String> {
    let Some(open) = &session.open else {
        return Err(
            "No plugin project is open. Call create_plugin, open_plugin or fork_plugin first."
                .to_owned(),
        );
    };
    Ok(DraftRoot::new(open.draft_dir.clone()))
}

fn failed(message: impl Into<String>) -> IoOutcome {
    IoOutcome::Text {
        content: message.into(),
        is_error: true,
        content_bytes: 0,
        path: None,
    }
}

fn text(content: String) -> IoOutcome {
    IoOutcome::Text {
        content_bytes: content.len() as u64,
        content,
        is_error: false,
        path: None,
    }
}

fn unified_diff(before: &str, after: &str) -> String {
    let mut out = String::from("--- before\n+++ after\n");
    for line in before.lines() {
        if !after.lines().any(|candidate| candidate == line) {
            out.push_str(&format!("-{line}\n"));
        }
    }
    for line in after.lines() {
        if !before.lines().any(|candidate| candidate == line) {
            out.push_str(&format!("+{line}\n"));
        }
    }
    ai_host::tools::project::report::cap_diff(&out)
}

/// Builds `test_scraper` text from probes.
pub fn scraper_text(probes: &[ScrapeProbe]) -> String {
    test_scraper_text(probes)
}

/// Builds `sample_data` text from rows.
pub fn sample_text(rows: &[SampleRow]) -> String {
    sample_data_text(rows)
}

/// Builds one plugin row for `list_plugins`.
pub fn plugin_line(
    id: &str,
    name: &str,
    origin: PluginOrigin,
    load: PluginLoad,
    views: Vec<String>,
    has_draft: bool,
    unsaved: bool,
) -> PluginLine {
    PluginLine {
        id: id.to_owned(),
        name: name.to_owned(),
        origin,
        load,
        views,
        has_draft,
        unsaved,
    }
}

/// Renders one Edit_Report.
pub fn render_report(report: &EditReport) -> String {
    report.render(ai_host::tools::project::report::RESULT_CAP)
}

/// Renders diagnostics as the model reads them.
pub fn diagnostics_text(diagnostics: &[ai_host::DiagnosticDto]) -> String {
    diagnostics
        .iter()
        .map(diagnostic_line)
        .collect::<Vec<_>>()
        .join("\n")
}
