//! Confined Draft IO (Requirement 11).
//!
//! Every Draft path is built by joining a [`DraftRoot`]'s directory with a
//! decoded [`PluginPath`], and the joined path must stay inside that directory.
//! [`SaveTarget`] is the only other writer, and only an approved token builds
//! one.

use std::sync::Arc;

use ai_host::WriteToken;
use ai_host::tools::project::paths::PluginPath;
use engine_core::{EntryKind, ListOptions, ReadOptions, Vfs, VfsPath, WriteMode};

/// Why a path was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfinementError {
    /// The joined path does not start with the root's components.
    #[error("Path not allowed in a plugin: {0}")]
    Outside(String),
    /// The path could not be joined.
    #[error("{0}")]
    Invalid(String),
}

/// The open project's Draft_Directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftRoot {
    dir: VfsPath,
}

impl DraftRoot {
    /// The root over one Draft_Directory.
    pub fn new(dir: VfsPath) -> Self {
        Self { dir }
    }

    /// The root's directory.
    pub fn dir(&self) -> &VfsPath {
        &self.dir
    }

    /// Joins one validated path, refusing anything outside the root.
    pub fn path(&self, relative: &PluginPath) -> Result<VfsPath, ConfinementError> {
        let path = self
            .dir
            .join(relative.as_str())
            .map_err(|error| ConfinementError::Invalid(error.to_string()))?;
        if !path.is_within(&self.dir) {
            return Err(ConfinementError::Outside(relative.as_str().to_owned()));
        }
        Ok(path)
    }

    /// Reads one Draft file.
    pub async fn read(&self, vfs: &Arc<dyn Vfs>, relative: &PluginPath) -> Result<Vec<u8>, String> {
        let path = self.path(relative).map_err(|error| error.to_string())?;
        let mut bytes = Vec::new();
        let mut offset = 0u64;
        loop {
            let read = vfs
                .read(
                    &path,
                    ReadOptions {
                        offset,
                        max_bytes: 256 * 1024,
                    },
                )
                .await
                .map_err(|error| error.to_string())?;
            bytes.extend_from_slice(&read.bytes);
            if read.eof || read.bytes.is_empty() {
                return Ok(bytes);
            }
            offset += read.bytes.len() as u64;
        }
    }

    /// Writes one Draft file, creating its parent when needed.
    pub async fn write(
        &self,
        vfs: &Arc<dyn Vfs>,
        relative: &PluginPath,
        bytes: &[u8],
    ) -> Result<(), String> {
        let path = self.path(relative).map_err(|error| error.to_string())?;
        let parent = path
            .parent()
            .ok_or_else(|| "the file has no parent".to_owned())?;
        if parent != self.dir {
            ensure_dir(vfs, &parent).await?;
        }
        match vfs
            .write_file(&parent, file_name(&path)?, bytes, WriteMode::Replace)
            .await
        {
            Ok(_) => Ok(()),
            Err(engine_core::EngineError::NotFound { .. }) => vfs
                .write_file(&parent, file_name(&path)?, bytes, WriteMode::CreateNew)
                .await
                .map(|_| ())
                .map_err(|error| error.to_string()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Removes one Draft file permanently, inside the Draft only.
    pub async fn remove(&self, vfs: &Arc<dyn Vfs>, relative: &PluginPath) -> Result<(), String> {
        let path = self.path(relative).map_err(|error| error.to_string())?;
        let mut handle = vfs
            .start(engine_core::OperationRequest {
                kind: engine_core::OperationKind::DeletePermanently,
                sources: vec![path],
                destination: None,
            })
            .await
            .map_err(|error| error.to_string())?;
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

    /// Every Draft file as `(plugin-relative path, bytes)`, sorted by path.
    pub async fn files(&self, vfs: &Arc<dyn Vfs>) -> Result<Vec<(String, Vec<u8>)>, String> {
        let mut files = Vec::new();
        for name in ["plugin.toml", "init.lua", "README.md"] {
            if let Ok(relative) = PluginPath::new(name)
                && let Ok(bytes) = self.read(vfs, &relative).await
            {
                files.push((name.to_owned(), bytes));
            }
        }
        for (folder, suffix) in [("views", ".lua"), ("assets", ".svg")] {
            let dir = self.dir.join(folder).map_err(|error| error.to_string())?;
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
                    if entry.kind != EntryKind::File || !entry.display_name.ends_with(suffix) {
                        continue;
                    }
                    let relative = format!("{folder}/{}", entry.display_name);
                    if let Ok(relative) = PluginPath::new(&relative)
                        && let Ok(bytes) = self.read(vfs, &relative).await
                    {
                        files.push((relative.as_str().to_owned(), bytes));
                    }
                }
            }
        }
        files.sort_by(|left, right| left.0.cmp(&right.0));
        Ok(files)
    }
}

/// A Save target, built only from an approved token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveTarget {
    dir: VfsPath,
}

impl SaveTarget {
    /// Builds the target for the token's plugin; the caller already approved it.
    #[allow(dead_code)]
    pub(crate) fn approved(
        user_plugins: &VfsPath,
        token: &WriteToken,
    ) -> Result<Self, ConfinementError> {
        let dir = user_plugins
            .join(token.plugin.as_str())
            .map_err(|error| ConfinementError::Invalid(error.to_string()))?;
        if !dir.is_within(user_plugins) {
            return Err(ConfinementError::Outside(token.plugin.as_str().to_owned()));
        }
        Ok(Self { dir })
    }

    /// The target folder.
    pub fn dir(&self) -> &VfsPath {
        &self.dir
    }

    /// Joins one validated path under the target.
    pub fn path(&self, relative: &PluginPath) -> Result<VfsPath, ConfinementError> {
        let path = self
            .dir
            .join(relative.as_str())
            .map_err(|error| ConfinementError::Invalid(error.to_string()))?;
        if !path.is_within(&self.dir) {
            return Err(ConfinementError::Outside(relative.as_str().to_owned()));
        }
        Ok(path)
    }
}

async fn ensure_dir(vfs: &Arc<dyn Vfs>, path: &VfsPath) -> Result<(), String> {
    match vfs.stat(path).await {
        Ok(_) => Ok(()),
        Err(engine_core::EngineError::NotFound { .. }) => {
            let parent = path
                .parent()
                .ok_or_else(|| "the folder has no parent".to_owned())?;
            Box::pin(ensure_dir(vfs, &parent)).await?;
            let name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .ok_or_else(|| "the folder has no name".to_owned())?;
            vfs.create_dir(&parent, &name)
                .await
                .map(|_| ())
                .map_err(|error| error.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

fn file_name(path: &VfsPath) -> Result<&str, String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| "the file has no UTF-8 name".to_owned())
}

#[cfg(test)]
mod tests {
    use engine_core::{ProviderId, Vfs};
    use proptest::prelude::*;
    use std::sync::Arc;

    use super::*;

    fn vfs() -> Arc<dyn Vfs> {
        let platform = engine_fs_local::testing::FakePlatform::builder().build();
        Arc::new(engine_fs_local::provider::LocalFs::new(
            ProviderId::new("local"),
            Arc::new(platform),
        ))
    }

    fn root() -> DraftRoot {
        DraftRoot::new(
            VfsPath::new(
                ProviderId::new("local"),
                std::env::temp_dir().join("morph-ai-draft"),
            )
            .expect("absolute"),
        )
    }

    #[test]
    fn every_package_path_stays_inside_the_root() {
        for text in ["plugin.toml", "init.lua", "README.md", "views/table.lua"] {
            let relative = PluginPath::new(text).expect("valid path");
            let path = root().path(&relative).expect("inside");
            assert!(path.is_within(root().dir()), "{text}");
        }
    }

    #[test]
    fn a_save_target_stays_inside_the_user_plugins() {
        let user = VfsPath::new(
            ProviderId::new("local"),
            std::env::temp_dir().join("morph-ai-plugins"),
        )
        .expect("absolute");
        let token = WriteToken {
            plugin: ai_host::tools::project::paths::PluginIdArg::new("demo").expect("id"),
            draft_hash: None,
        };
        let target = SaveTarget::approved(&user, &token).expect("approved");
        let relative = PluginPath::new("views/table.lua").expect("path");
        assert!(
            target
                .path(&relative)
                .expect("inside")
                .is_within(&target.dir)
        );
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(200))]

        // Feature: plugin-mode, Property 4: Every plugin write stays inside its root
        #[test]
        fn every_decoded_path_is_inside_its_root(text in "[-A-Za-z0-9_./\\\\ ]{0,40}") {
            let root = root();
            if let Ok(relative) = PluginPath::new(&text) {
                let path = root.path(&relative).expect("a decoded path joins");
                prop_assert!(path.is_within(root.dir()));
            }
        }
    }

    #[tokio::test]
    async fn a_draft_file_round_trips_and_a_removal_makes_it_absent() {
        let vfs = vfs();
        let root = root();
        let path = PluginPath::new("views/table.lua").expect("path");
        root.write(&vfs, &path, b"return {}").await.expect("write");
        assert_eq!(root.read(&vfs, &path).await.expect("read"), b"return {}");
        let files = root.files(&vfs).await.expect("files");
        assert!(files.iter().any(|(name, _)| name == "views/table.lua"));
        root.remove(&vfs, &path).await.expect("remove");
        assert!(root.read(&vfs, &path).await.is_err());
    }
}
