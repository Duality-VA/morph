//! Revert, discard and delete helpers (Requirements 10.7 to 10.9).
//!
//! Revert copies the Saved_Plugin over the Draft after the Panel confirmed it.
//! Discard removes the Draft permanently and keeps the conversation. Delete
//! moves the Saved_Plugin to the Trash and only then removes it from the
//! runtime.

use std::sync::Arc;

use ai_host::tools::project::paths::PluginPath;
use ai_host::{ProjectSession, WriteToken};
use engine_core::{Vfs, VfsPath};

use crate::assistant::project::draft_io::{DraftRoot, SaveTarget};
use crate::assistant::project::tools::folder_files;

/// Copies the Saved_Plugin's files over the Draft and removes Draft files it
/// does not have.
pub async fn revert(vfs: &Arc<dyn Vfs>, session: &ProjectSession) -> Result<(), String> {
    let Some(open) = &session.open else {
        return Err("no plugin project is open".to_owned());
    };
    let token = WriteToken {
        plugin: open.plugin.clone(),
        draft_hash: None,
    };
    let saved =
        SaveTarget::approved(&session.user_plugins, &token).map_err(|error| error.to_string())?;
    if vfs.stat(saved.dir()).await.is_err() {
        return Err("the project was never saved".to_owned());
    }
    let root = DraftRoot::new(open.draft_dir.clone());
    let saved_files = folder_files(vfs, saved.dir()).await;
    for (path, bytes) in &saved_files {
        let relative = PluginPath::new(path).map_err(|error| error.to_string())?;
        root.write(vfs, &relative, bytes).await?;
    }
    for (path, _) in root.files(vfs).await? {
        if !saved_files.iter().any(|(saved, _)| saved == &path) {
            let relative = PluginPath::new(&path).map_err(|error| error.to_string())?;
            root.remove(vfs, &relative).await?;
        }
    }
    Ok(())
}

/// Moves one Saved_Plugin folder to the Trash.
pub async fn trash_plugin(vfs: &Arc<dyn Vfs>, folder: &VfsPath) -> Result<(), String> {
    let mut handle = vfs
        .start(engine_core::OperationRequest {
            kind: engine_core::OperationKind::Trash,
            sources: vec![folder.clone()],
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
