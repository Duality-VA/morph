//! The Project_Store: one JSON record per Plugin_Project.
//!
//! Records live under `<Data_Directory>/plugin-projects/<id>.json` and are read
//! and written on the Async_Runtime through the Vfs. A record whose version or
//! JSON is wrong is skipped with a warning, and its Draft_Directory stays on
//! disk (Requirement 18.6).

use std::sync::Arc;

use engine_core::{EntryKind, ListOptions, ReadOptions, Vfs, VfsPath, WriteMode};
use serde::{Deserialize, Serialize};

/// The record format this build writes.
pub const STORE_VERSION: u32 = 1;

/// One Plugin_Project's record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectRecord {
    /// The format version.
    pub version: u32,
    /// The plugin id.
    pub plugin: String,
    /// The manifest display name, kept so a closed Draft can still be listed.
    #[serde(default)]
    pub name: String,
    /// `generated` or `yours`.
    pub origin: String,
    /// The plugin it was forked from, when it was.
    #[serde(default)]
    pub forked_from: Option<String>,
    /// The Project_Conversation identity as text.
    pub conversation: String,
    /// The content hash of the Saved_Plugin, absent before the first Save.
    #[serde(default)]
    pub saved_hash: Option<String>,
    /// The Starter the project began from.
    pub starter: String,
}

/// Records read from the store, plus what could not be read.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LoadedRecords {
    /// The readable records, in listing order.
    pub records: Vec<ProjectRecord>,
    /// One line per skipped file.
    pub warnings: Vec<String>,
}

/// The store rooted at one folder.
pub struct ProjectStore {
    root: VfsPath,
}

impl ProjectStore {
    /// A store over `<Data_Directory>/plugin-projects`.
    pub fn new(root: VfsPath) -> Self {
        Self { root }
    }

    /// The folder the records live in.
    pub fn root(&self) -> &VfsPath {
        &self.root
    }

    /// Reads every record, skipping the ones this build cannot use.
    pub async fn read_all(&self, vfs: &Arc<dyn Vfs>) -> LoadedRecords {
        let mut loaded = LoadedRecords::default();
        let page = match vfs
            .list(
                &self.root,
                ListOptions {
                    include_hidden: false,
                    follow_symlinks: false,
                    cursor: None,
                    limit: Some(1_000),
                },
            )
            .await
        {
            Ok(page) => page,
            Err(engine_core::EngineError::NotFound { .. }) => return loaded,
            Err(error) => {
                loaded
                    .warnings
                    .push(format!("could not read the project store: {error}"));
                return loaded;
            }
        };
        for entry in page.entries {
            if entry.kind != EntryKind::File || !entry.display_name.ends_with(".json") {
                continue;
            }
            match vfs
                .read(
                    &entry.path,
                    ReadOptions {
                        offset: 0,
                        max_bytes: 64 * 1024,
                    },
                )
                .await
            {
                Ok(read) => match decode(&read.bytes) {
                    Ok(record) => loaded.records.push(record),
                    Err(error) => loaded
                        .warnings
                        .push(format!("{}: {error}", entry.display_name)),
                },
                Err(error) => loaded
                    .warnings
                    .push(format!("{}: {error}", entry.display_name)),
            }
        }
        loaded
    }

    /// Writes one record, replacing an older one with the same id.
    pub async fn write(&self, vfs: &Arc<dyn Vfs>, record: &ProjectRecord) -> Result<(), String> {
        self.ensure_root(vfs).await?;
        let name = format!("{}.json", record.plugin);
        let bytes = encode(record)?;
        let written = match vfs
            .write_file(&self.root, &name, &bytes, WriteMode::Replace)
            .await
        {
            Ok(entry) => Ok(entry),
            Err(engine_core::EngineError::NotFound { .. }) => {
                vfs.write_file(&self.root, &name, &bytes, WriteMode::CreateNew)
                    .await
            }
            Err(error) => Err(error),
        };
        written
            .map(|_| ())
            .map_err(|error| format!("could not write {name}: {error}"))
    }

    /// Deletes one record, for a Draft that was discarded.
    pub async fn remove(&self, vfs: &Arc<dyn Vfs>, plugin: &str) -> Result<(), String> {
        let file = self
            .root
            .join(format!("{plugin}.json"))
            .map_err(|error| error.to_string())?;
        let mut handle = vfs
            .start(engine_core::OperationRequest {
                kind: engine_core::OperationKind::DeletePermanently,
                sources: vec![file],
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

    async fn ensure_root(&self, vfs: &Arc<dyn Vfs>) -> Result<(), String> {
        match vfs.stat(&self.root).await {
            Ok(_) => return Ok(()),
            Err(engine_core::EngineError::NotFound { .. }) => {}
            Err(error) => return Err(error.to_string()),
        }
        let parent = self
            .root
            .parent()
            .ok_or_else(|| "the project store has no parent".to_owned())?;
        let Some(name) = self
            .root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
        else {
            return Err("the project store has no name".to_owned());
        };
        vfs.create_dir(&parent, &name)
            .await
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

/// The hex text the Project_Store writes for a Conversation id.
pub fn conversation_text(id: view_model::assistant::ConversationId) -> String {
    id.as_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Parses the hex text back into a Conversation id.
pub fn conversation_id(text: &str) -> Option<view_model::assistant::ConversationId> {
    if text.len() != 32 {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (index, chunk) in text.as_bytes().chunks(2).enumerate() {
        let chunk = std::str::from_utf8(chunk).ok()?;
        bytes[index] = u8::from_str_radix(chunk, 16).ok()?;
    }
    Some(view_model::assistant::ConversationId::from_bytes(bytes))
}

/// The JSON text of one record.
pub fn encode(record: &ProjectRecord) -> Result<Vec<u8>, String> {
    serde_json::to_vec_pretty(record).map_err(|error| error.to_string())
}

/// Parses one record, refusing another version.
pub fn decode(bytes: &[u8]) -> Result<ProjectRecord, String> {
    let record: ProjectRecord =
        serde_json::from_slice(bytes).map_err(|error| format!("invalid JSON: {error}"))?;
    if record.version != STORE_VERSION {
        return Err(format!(
            "unsupported project record version {}",
            record.version
        ));
    }
    Ok(record)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn record() -> ProjectRecord {
        ProjectRecord {
            version: STORE_VERSION,
            plugin: "demo".to_owned(),
            name: "Demo".to_owned(),
            origin: "generated".to_owned(),
            forked_from: None,
            conversation: "c-01".to_owned(),
            saved_hash: None,
            starter: "table".to_owned(),
        }
    }

    #[test]
    fn a_record_round_trips() {
        let bytes = encode(&record()).expect("encoded");
        assert_eq!(decode(&bytes).expect("decoded"), record());
    }

    #[test]
    fn another_version_is_refused() {
        let mut record = record();
        record.version = 2;
        let bytes = encode(&record).expect("encoded");
        assert!(decode(&bytes).is_err());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 28: Project records round-trip
        #[test]
        fn every_record_round_trips(
            plugin in "[a-z0-9-]{1,20}",
            origin in prop_oneof![Just("generated".to_owned()), Just("yours".to_owned())],
            forked in prop::option::of("[a-z0-9-]{1,20}"),
            conversation in "[a-z0-9-]{1,20}",
            hash in prop::option::of("[a-f0-9]{16}"),
            starter in prop_oneof![Just("table".to_owned()), Just("tree".to_owned()), Just("grid".to_owned()), Just("cards".to_owned()), Just("blank".to_owned())],
        ) {
            let record = ProjectRecord {
                version: STORE_VERSION,
                plugin,
                name: "Demo".to_owned(),
                origin,
                forked_from: forked,
                conversation,
                saved_hash: hash,
                starter,
            };
            let bytes = encode(&record).expect("encoded");
            prop_assert_eq!(decode(&bytes).expect("decoded"), record);
        }
    }
}
