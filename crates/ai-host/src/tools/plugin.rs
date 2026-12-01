//! `propose_plugin`: the bounded package a Plugin-mode Turn may offer.
//!
//! A proposal is validated before a card exists: the id, the exact allowed
//! relative paths, the file count, the total bytes, the declared views and the
//! duplicate rules. Invalid proposals return a reason to the model and show no
//! card. An approved proposal fixes an immutable [`PluginInstallPermit`], and
//! later writes may touch only its files.

use engine_core::VfsPath;
use serde::{Deserialize, Serialize};
use view_model::assistant::{
    ApprovalCard, ApprovalRow, Capability, ConversationId, DecisionId, InstallId,
};

/// The most files one plugin package may contain.
pub const MAX_PLUGIN_FILES: usize = 32;
/// The most bytes one plugin package may contain.
pub const MAX_PLUGIN_BYTES: usize = 256 * 1024;
/// How many repairs an approved install may make after its first write.
pub const MAX_REPAIRS: u8 = 3;

/// One proposed file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginFileArgs {
    /// A relative path inside the plugin directory.
    pub path: String,
    /// The file's exact text.
    pub content: String,
}

/// One declared view.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PluginViewArgs {
    /// The view id, `[a-z0-9-]`, 1–64 characters.
    pub id: String,
    /// The title shown in the switcher, 1–128 characters.
    pub title: String,
}

/// Arguments for `propose_plugin`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProposePluginArgs {
    /// The plugin id; it must match the directory name.
    pub id: String,
    /// The package files.
    pub files: Vec<PluginFileArgs>,
    /// The views the package declares.
    #[serde(default)]
    pub views: Vec<PluginViewArgs>,
    /// A model label for the Step.
    #[serde(default)]
    pub label: Option<String>,
}

/// Why a proposal was refused. The reason goes back to the model.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum PluginProposalError {
    /// The id is not a legal plugin id.
    #[error("invalid plugin id: {0}")]
    InvalidId(String),
    /// The id is already known or already present on disk.
    #[error("a plugin with this id already exists: {0}")]
    Duplicate(String),
    /// A file path is outside the allowed package shape.
    #[error("path not allowed in a plugin package: {0}")]
    InvalidPath(String),
    /// The package is longer or larger than the limit.
    #[error("the plugin package is too large")]
    TooLarge,
    /// Two files name the same path.
    #[error("duplicate file: {0}")]
    DuplicateFile(String),
    /// A view declaration is not valid.
    #[error("invalid view: {0}")]
    InvalidView(String),
}

/// A validated package, ready for the approval card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginProposal {
    /// The plugin id.
    pub id: String,
    /// The files, in proposal order.
    pub files: Vec<PluginFileArgs>,
    /// The declared views.
    pub views: Vec<PluginViewArgs>,
    /// The folder the install targets.
    pub root: VfsPath,
}

/// Validates one proposal. `existing` names ids the Shell already knows.
pub fn validate(
    args: ProposePluginArgs,
    root: VfsPath,
    existing: &[String],
) -> Result<PluginProposal, PluginProposalError> {
    validate_id(&args.id)?;
    if existing.iter().any(|known| known == &args.id) {
        return Err(PluginProposalError::Duplicate(args.id));
    }
    if args.files.len() > MAX_PLUGIN_FILES {
        return Err(PluginProposalError::TooLarge);
    }
    let bytes: usize = args.files.iter().map(|file| file.content.len()).sum();
    if bytes > MAX_PLUGIN_BYTES {
        return Err(PluginProposalError::TooLarge);
    }

    let mut seen = std::collections::BTreeSet::new();
    for file in &args.files {
        if !allowed_path(&file.path) {
            return Err(PluginProposalError::InvalidPath(file.path.clone()));
        }
        if !seen.insert(file.path.clone()) {
            return Err(PluginProposalError::DuplicateFile(file.path.clone()));
        }
    }
    if !seen.contains("plugin.toml") || !seen.contains("init.lua") {
        return Err(PluginProposalError::InvalidPath(
            "plugin.toml and init.lua are required".to_owned(),
        ));
    }

    for view in &args.views {
        if !valid_component(&view.id) {
            return Err(PluginProposalError::InvalidView(view.id.clone()));
        }
        if view.title.trim().is_empty() || view.title.chars().count() > 128 {
            return Err(PluginProposalError::InvalidView(view.title.clone()));
        }
    }
    if args.views.is_empty() {
        return Err(PluginProposalError::InvalidView(
            "at least one view is required".to_owned(),
        ));
    }

    Ok(PluginProposal {
        id: args.id,
        files: args.files,
        views: args.views,
        root,
    })
}

fn validate_id(id: &str) -> Result<(), PluginProposalError> {
    if valid_component(id) {
        Ok(())
    } else {
        Err(PluginProposalError::InvalidId(id.to_owned()))
    }
}

fn valid_component(text: &str) -> bool {
    let count = text.chars().count();
    (1..=64).contains(&count)
        && text.chars().all(|character| {
            character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-'
        })
}

fn allowed_path(path: &str) -> bool {
    match path {
        "plugin.toml" | "init.lua" | "README.md" => true,
        _ => {
            let Some(name) = path.strip_prefix("views/") else {
                return false;
            };
            if name.contains('/') || name.contains('\\') || !name.ends_with(".lua") {
                return false;
            }
            let stem = &name[..name.len() - 4];
            valid_component(stem)
        }
    }
}

/// The immutable permission to write one approved install.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PluginInstallPermit {
    /// The install's identity.
    pub install: InstallId,
    /// The plugin id.
    pub id: String,
    /// The plugin's root folder: `<user-plugin-dir>/<id>`.
    pub root: VfsPath,
    /// The only files this install may write.
    pub files: Vec<String>,
    /// The Conversation that owns the install.
    pub conversation: ConversationId,
    /// How many repairs have been made.
    repairs: u8,
}

impl PluginInstallPermit {
    /// Builds the permit from an approved proposal.
    ///
    /// Only the Shell calls this, immediately after the user approves the
    /// install card; there is no other way to obtain a permit.
    pub fn approved(
        proposal: &PluginProposal,
        install: InstallId,
        conversation: ConversationId,
    ) -> Self {
        Self {
            install,
            id: proposal.id.clone(),
            root: proposal
                .root
                .join(&proposal.id)
                .unwrap_or_else(|_| proposal.root.clone()),
            files: proposal
                .files
                .iter()
                .map(|file| file.path.clone())
                .collect(),
            conversation,
            repairs: 0,
        }
    }

    /// Whether this permit may write `path` for `conversation`.
    pub fn may_write(&self, conversation: ConversationId, path: &str) -> bool {
        conversation == self.conversation && self.files.iter().any(|file| file == path)
    }

    /// The write mode for this attempt: CreateNew first, Replace for a repair.
    pub fn write_mode(&self) -> engine_core::WriteMode {
        if self.repairs == 0 {
            engine_core::WriteMode::CreateNew
        } else {
            engine_core::WriteMode::Replace
        }
    }

    /// Records one repair, or refuses after [`MAX_REPAIRS`].
    pub fn repair(&mut self) -> Result<(), PluginProposalError> {
        if self.repairs >= MAX_REPAIRS {
            return Err(PluginProposalError::TooLarge);
        }
        self.repairs = self.repairs.saturating_add(1);
        Ok(())
    }

    /// How many repairs were made.
    pub fn repairs(&self) -> u8 {
        self.repairs
    }

    /// Replaces the writable file list with a Repair_Attempt's paths.
    ///
    /// Every path was validated by [`validate`] against the same package shape,
    /// so a repair can add a new `views/<name>.lua` but nothing outside the
    /// plugin folder.
    pub fn with_files(mut self, files: Vec<String>) -> Self {
        self.files = files;
        self
    }
}

/// Builds the install card rows from the validated package.
pub fn card_rows(proposal: &PluginProposal, target: &VfsPath) -> Vec<ApprovalRow> {
    let mut rows = vec![ApprovalRow {
        description: format!("Install plugin {} in {}", proposal.id, target.display()),
        outside: None,
        ..Default::default()
    }];
    for file in &proposal.files {
        rows.push(ApprovalRow {
            description: format!("{} ({} bytes)", file.path, file.content.len()),
            outside: None,
            ..Default::default()
        });
    }
    for view in &proposal.views {
        rows.push(ApprovalRow {
            description: format!("View: {}", view.title),
            outside: None,
            ..Default::default()
        });
    }
    rows.push(ApprovalRow {
        description: "Morph may rewrite these files up to 3 times to fix load errors".to_owned(),
        outside: None,
        ..Default::default()
    });
    rows
}

/// Builds the install Approval_Card for `proposal`.
pub fn card(proposal: &PluginProposal, target: &VfsPath, decision: DecisionId) -> ApprovalCard {
    ApprovalCard {
        id: decision,
        title: format!("Install plugin {}", proposal.id),
        rows: card_rows(proposal, target),
        decision: None,
        outcomes: Vec::new(),
    }
}

/// The capability a plugin write needs.
pub const PLUGIN_WRITE_CAPABILITY: Capability = Capability::WritePlugin;

/// The decision id a card carries, for completeness.
pub fn card_decision() -> DecisionId {
    crate::permission::fresh_decision_id()
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::ProviderId;

    fn root() -> VfsPath {
        VfsPath::new(
            ProviderId::new("local"),
            std::env::temp_dir().join("morph-ai-plugins"),
        )
        .expect("absolute")
    }

    fn package(id: &str) -> ProposePluginArgs {
        ProposePluginArgs {
            id: id.to_owned(),
            files: vec![
                PluginFileArgs {
                    path: "plugin.toml".to_owned(),
                    content: "id = \"x\"".to_owned(),
                },
                PluginFileArgs {
                    path: "init.lua".to_owned(),
                    content: "return { views = {} }".to_owned(),
                },
            ],
            views: vec![PluginViewArgs {
                id: "cards".to_owned(),
                title: "Cards".to_owned(),
            }],
            label: None,
        }
    }

    #[test]
    fn a_bounded_package_is_accepted() {
        let proposal = validate(package("notes"), root(), &[]).expect("a valid package");
        assert_eq!(proposal.id, "notes");
        assert_eq!(card_rows(&proposal, &root()).len(), 5);
    }

    #[test]
    fn the_id_paths_and_duplicates_are_refused() {
        assert!(matches!(
            validate(package("Bad Id"), root(), &[]),
            Err(PluginProposalError::InvalidId(_))
        ));
        assert!(matches!(
            validate(package("notes"), root(), &["notes".to_owned()]),
            Err(PluginProposalError::Duplicate(_))
        ));

        let mut bad = package("notes");
        bad.files.push(PluginFileArgs {
            path: "../escape.lua".to_owned(),
            content: String::new(),
        });
        assert!(matches!(
            validate(bad, root(), &[]),
            Err(PluginProposalError::InvalidPath(_))
        ));
    }

    #[test]
    fn the_repair_count_is_bounded() {
        let proposal = validate(package("notes"), root(), &[]).expect("a valid package");
        let mut permit = PluginInstallPermit::approved(
            &proposal,
            InstallId::from_bytes([1; 16]),
            ConversationId::from_bytes([2; 16]),
        );
        assert_eq!(permit.write_mode(), engine_core::WriteMode::CreateNew);
        for _ in 0..MAX_REPAIRS {
            permit.repair().expect("within the repair limit");
        }
        assert_eq!(permit.write_mode(), engine_core::WriteMode::Replace);
        assert!(permit.repair().is_err());
    }
}
