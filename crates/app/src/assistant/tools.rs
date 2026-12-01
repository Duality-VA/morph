//! The Engine side of the install writer and link resolution; the read tools
//! live in `read_tools` and are re-exported here.
//!
//! Everything here runs on the Async_Runtime: an install writes its package with `Vfs::write_file` and then
//! validates the folder with the blocking `prepare_plugin`, and an inline-code
//! link is only marked resolved when a fresh `stat` finds it inside the scope
//! (Requirements 15.2, 15.8-15.12, 24.5, 24.7, 13.7).

use std::sync::Arc;

use ai_host::PluginInstallPermit;
use ai_host::tools::read;
use engine_core::{Vfs, VfsPath};

pub use super::read_tools::read_tool;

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
