//! The Permission_Gate.
//!
//! Policy is decided from typed arguments, the immutable Turn scope, the mode
//! and grants. Nothing here reads model prose, and a Grant never overrides a
//! mode refusal. `AllowedCall` has no public constructor, so a future tool
//! handler cannot call the Shell before passing this gate.
//!
//! Classification:
//!
//! - in-scope ordinary reads allow;
//! - out-of-scope, symlink-content and ungranted hidden reads ask;
//! - file modifications allow only through an approved Plan or a matching
//!   Grant;
//! - `WritePlugin` never matches a Grant.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use engine_core::{EntryKind, VfsPath};
use view_model::assistant::{
    ApprovalCard, ApprovalDecision, ApprovalRow, Capability, DecisionId, Mode,
};

use crate::provider::{ApprovalRequest, ToolRequest};
use crate::tools::plan::{ApprovedPlan, Plan};

/// The answer a project Tool gets when nothing is open (Requirement 1.9).
pub const NO_PROJECT: &str =
    "No plugin project is open. Call create_plugin, open_plugin or fork_plugin first.";

/// The answer a denied read or write card leaves the model.
pub const DENIED_READ: &str = "The user denied the request";
/// The answer a denied Save or delete card leaves the model.
pub const DENIED_WRITE: &str = "The user denied the request";

/// How long a Grant lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GrantLifetime {
    /// Until the process exits.
    Session,
    /// Persisted for one folder.
    Folder,
}

/// One approved capability for one folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Grant {
    /// Session or persisted.
    pub lifetime: GrantLifetime,
    /// What it allows.
    pub capability: Capability,
    /// The folder every target must lie in.
    pub folder: VfsPath,
}

/// A tool access request the gate classifies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolAccess {
    /// The Step identity.
    pub id: view_model::assistant::StepId,
    /// The tool name.
    pub tool: String,
    /// The capability the tool needs.
    pub capability: Capability,
    /// Every path the call targets.
    pub targets: Vec<VfsPath>,
    /// The kind of the inspected entry, when known.
    pub kind: Option<EntryKind>,
    /// Whether the target is hidden by the captured flag.
    pub hidden: bool,
    /// Whether the target is a link whose content would be read.
    pub symlink: bool,
    /// The typed arguments, for the audit record.
    pub arguments: String,
    /// The open project's Draft_Directory, or the Drafts root for a call that
    /// creates or opens one.
    pub project_root: Option<VfsPath>,
    /// Whether the call reads or changes the open project.
    pub needs_project: bool,
}

/// The gate's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateDecision {
    /// Run the call.
    Allow(AllowedCall),
    /// Ask the person first.
    Ask(ApprovalRequest),
    /// Refuse with a short reason.
    Refuse(Refusal),
}

/// A call that passed the gate. Its only constructor is private to this module.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedCall {
    request: ToolRequest,
}

impl AllowedCall {
    /// The already-decided request handed to the Shell.
    pub fn request(&self) -> &ToolRequest {
        &self.request
    }

    /// Consumes the token, yielding the request.
    pub fn into_request(self) -> ToolRequest {
        self.request
    }
}

/// Why a call was refused. The reason goes back to the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// A short, safe sentence.
    pub reason: String,
}

/// The gate for one Turn.
#[derive(Debug, Clone)]
pub struct PermissionGate {
    scope: VfsPath,
    mode: Mode,
    session_grants: Vec<Grant>,
    folder_grants: Vec<Grant>,
    approved: Vec<ApprovedPlan>,
    offered: HashMap<DecisionId, Plan>,
}

impl PermissionGate {
    /// A gate with no grants for one Turn.
    pub fn new(scope: VfsPath, mode: Mode) -> Self {
        Self {
            scope,
            mode,
            session_grants: Vec::new(),
            folder_grants: Vec::new(),
            approved: Vec::new(),
            offered: HashMap::new(),
        }
    }

    /// The immutable scope.
    pub fn scope(&self) -> &VfsPath {
        &self.scope
    }

    /// The Turn's mode.
    pub fn mode(&self) -> Mode {
        self.mode
    }

    /// Adds a Grant.
    pub fn grant(&mut self, grant: Grant) {
        match grant.lifetime {
            GrantLifetime::Session => self.session_grants.push(grant),
            GrantLifetime::Folder => self.folder_grants.push(grant),
        }
    }

    /// Revokes every Grant with `capability` and `folder`.
    pub fn revoke(&mut self, capability: Capability, folder: &VfsPath) {
        self.session_grants
            .retain(|grant| !(grant.capability == capability && &grant.folder == folder));
        self.folder_grants
            .retain(|grant| !(grant.capability == capability && &grant.folder == folder));
    }

    /// The grants currently held, session first.
    pub fn grants(&self) -> Vec<&Grant> {
        self.session_grants
            .iter()
            .chain(&self.folder_grants)
            .collect()
    }

    /// Stores `plan` behind a new decision id and returns its card.
    pub fn offer(&mut self, plan: Plan) -> ApprovalCard {
        let id = self.mint_decision();
        let card = crate::tools::plan::card(&plan, id);
        self.offered.insert(id, plan);
        card
    }

    /// Resolves an offered Plan. A stale id yields `None`.
    pub fn approve(&mut self, id: DecisionId, decision: ApprovalDecision) -> Option<ApprovedPlan> {
        let plan = self.offered.remove(&id)?;
        let approved = ApprovedPlan::new(plan, decision);
        if decision != ApprovalDecision::Deny {
            self.approved.push(approved.clone());
        }
        Some(approved)
    }

    /// Records a Grant the user just chose on a card.
    pub fn record_grant(
        &mut self,
        lifetime: GrantLifetime,
        capability: Capability,
        folder: VfsPath,
    ) {
        self.grant(Grant {
            lifetime,
            capability,
            folder,
        });
    }

    /// Licenses `plan` under an existing Grant, without a card.
    pub(crate) fn grant_plan(&mut self, plan: Plan) -> ApprovedPlan {
        let approved = ApprovedPlan::new(plan, ApprovalDecision::Approve);
        self.approved.push(approved.clone());
        approved
    }

    /// Classifies one call.
    pub fn decide(&self, access: &ToolAccess) -> GateDecision {
        let refusal = |reason: &str| {
            GateDecision::Refuse(Refusal {
                reason: reason.to_owned(),
            })
        };

        if access.capability == Capability::WritePlugin && self.mode == Mode::Assist {
            return refusal("Plugin tools are not available in Assist mode");
        }
        if access.capability == Capability::EditDraft && self.mode == Mode::Assist {
            return refusal("Plugin tools are not available in Assist mode");
        }
        if access.capability == Capability::ModifyFiles && self.mode == Mode::Plugin {
            return refusal("Plugin mode cannot modify files");
        }

        let contained = access
            .targets
            .iter()
            .all(|target| target.is_within(&self.scope));

        match access.capability {
            Capability::ReadListing | Capability::ReadContents => {
                if (contained && !access.hidden && !access.symlink) || self.matches_grant(access) {
                    return GateDecision::Allow(AllowedCall {
                        request: request_of(access),
                    });
                }
                GateDecision::Ask(self.read_card(access))
            }
            Capability::ModifyFiles => {
                if self.matches_grant(access) || self.covered_by_plan(access) {
                    GateDecision::Allow(AllowedCall {
                        request: request_of(access),
                    })
                } else {
                    GateDecision::Ask(self.modify_card(access))
                }
            }
            Capability::WritePlugin => GateDecision::Ask(ApprovalRequest {
                card: ApprovalCard {
                    id: self.mint_decision(),
                    title: format!("Approve {}", access.tool),
                    rows: access
                        .targets
                        .iter()
                        .map(|target| ApprovalRow {
                            description: target.display(),
                            outside: None,
                            ..Default::default()
                        })
                        .collect(),
                    decision: None,
                    outcomes: Vec::new(),
                },
            }),
            Capability::EditDraft => {
                if access.needs_project && access.project_root.is_none() {
                    return refusal(NO_PROJECT);
                }
                if let Some(target) = access
                    .project_root
                    .as_ref()
                    .and_then(|root| access.targets.iter().find(|target| !target.is_within(root)))
                {
                    return refusal(&format!(
                        "Path not allowed in a plugin: {}",
                        target.display()
                    ));
                }
                GateDecision::Allow(AllowedCall {
                    request: request_of(access),
                })
            }
        }
    }

    fn matches_grant(&self, access: &ToolAccess) -> bool {
        if matches!(
            access.capability,
            Capability::WritePlugin | Capability::EditDraft
        ) {
            return false;
        }
        self.session_grants
            .iter()
            .chain(&self.folder_grants)
            .any(|grant| {
                grant.capability == access.capability
                    && access
                        .targets
                        .iter()
                        .all(|target| target.is_within(&grant.folder))
            })
    }

    fn covered_by_plan(&self, access: &ToolAccess) -> bool {
        self.approved.iter().any(|plan| {
            plan.decision != ApprovalDecision::Deny
                && access.targets.iter().all(|target| {
                    plan.operations
                        .iter()
                        .any(|operation| operation.targets().contains(&target))
                })
        })
    }

    fn read_card(&self, access: &ToolAccess) -> ApprovalRequest {
        ApprovalRequest {
            card: ApprovalCard {
                id: self.mint_decision(),
                title: format!("Allow {} outside the current folder?", access.tool),
                rows: access
                    .targets
                    .iter()
                    .map(|target| ApprovalRow {
                        description: target.display(),
                        outside: (!target.is_within(&self.scope))
                            .then(|| format!("Outside {}", target.display())),
                        ..Default::default()
                    })
                    .collect(),
                decision: None,
                outcomes: Vec::new(),
            },
        }
    }

    fn modify_card(&self, access: &ToolAccess) -> ApprovalRequest {
        ApprovalRequest {
            card: ApprovalCard {
                id: self.mint_decision(),
                title: format!("Approve {}", access.tool),
                rows: access
                    .targets
                    .iter()
                    .map(|target| ApprovalRow {
                        description: target.display(),
                        outside: (!target.is_within(&self.scope))
                            .then(|| format!("Outside {}", target.display())),
                        ..Default::default()
                    })
                    .collect(),
                decision: None,
                outcomes: Vec::new(),
            },
        }
    }

    fn mint_decision(&self) -> DecisionId {
        fresh_decision_id()
    }
}

/// A decision id that no other card ever carries: not one of an earlier Turn,
/// not one of an earlier session whose chat is open now.
///
/// The transcript finds a card by its id and replaces a card it already holds,
/// so two cards with the same id make the new question take the old one's
/// place, far above the Turn that asked it. The first half is the time the
/// process started, the second a counter.
pub fn fresh_decision_id() -> DecisionId {
    use std::sync::OnceLock;
    use std::time::{SystemTime, UNIX_EPOCH};
    static STARTED: OnceLock<u64> = OnceLock::new();
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let started = *STARTED.get_or_init(|| {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|elapsed| u64::try_from(elapsed.as_nanos()).ok())
            .unwrap_or(0)
    });
    let mut bytes = [0u8; 16];
    bytes[..8].copy_from_slice(&started.to_be_bytes());
    bytes[8..].copy_from_slice(&NEXT.fetch_add(1, Ordering::Relaxed).to_be_bytes());
    DecisionId::from_bytes(bytes)
}

fn request_of(access: &ToolAccess) -> ToolRequest {
    ToolRequest {
        id: access.id,
        tool: access.tool.clone(),
        arguments: access.arguments.clone(),
        capability: access.capability,
        last_edit: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn no_two_cards_ever_share_an_id_whichever_turn_or_gate_made_them() {
        let ids: std::collections::HashSet<_> = (0..200).map(|_| fresh_decision_id()).collect();
        assert_eq!(ids.len(), 200);
        // Two gates stand for two Turns; their first cards must differ.
        // A real absolute path, because `/lab` is not absolute on Windows.
        let lab = std::env::temp_dir().join("morph-ai-lab");
        let first = PermissionGate::new(
            engine_core::VfsPath::new(engine_core::ProviderId::new("local"), &lab).expect("abs"),
            Mode::Assist,
        );
        let second = PermissionGate::new(
            engine_core::VfsPath::new(engine_core::ProviderId::new("local"), &lab).expect("abs"),
            Mode::Assist,
        );
        assert_ne!(first.mint_decision(), second.mint_decision());
    }
    use engine_core::ProviderId;

    fn scope() -> VfsPath {
        VfsPath::new(
            ProviderId::new("local"),
            std::env::temp_dir().join("morph-ai-work"),
        )
        .expect("absolute")
    }

    fn target(relative: &str) -> VfsPath {
        scope().join(relative).expect("a relative path")
    }

    fn access(capability: Capability, path: VfsPath) -> ToolAccess {
        ToolAccess {
            id: view_model::assistant::StepId::from_bytes([1; 16]),
            tool: "tool".to_owned(),
            capability,
            targets: vec![path],
            kind: Some(EntryKind::File),
            hidden: false,
            symlink: false,
            arguments: "{}".to_owned(),
            project_root: None,
            needs_project: false,
        }
    }

    #[test]
    fn mode_refusals_precede_grants() {
        let mut gate = PermissionGate::new(scope(), Mode::Assist);
        gate.grant(Grant {
            lifetime: GrantLifetime::Session,
            capability: Capability::WritePlugin,
            folder: scope(),
        });
        let decision = gate.decide(&access(Capability::WritePlugin, target("p")));
        assert!(matches!(decision, GateDecision::Refuse(_)));

        let gate = PermissionGate::new(scope(), Mode::Plugin);
        let decision = gate.decide(&access(Capability::ModifyFiles, target("f")));
        assert!(matches!(decision, GateDecision::Refuse(_)));
    }

    #[test]
    fn ordinary_reads_allow_and_outside_reads_ask() {
        let gate = PermissionGate::new(scope(), Mode::Assist);
        assert!(matches!(
            gate.decide(&access(Capability::ReadContents, target("a.txt"))),
            GateDecision::Allow(_)
        ));
        let outside = VfsPath::new(
            ProviderId::new("local"),
            std::env::temp_dir().join("morph-ai-other"),
        )
        .expect("absolute");
        assert!(matches!(
            gate.decide(&access(Capability::ReadContents, outside)),
            GateDecision::Ask(_)
        ));
    }

    #[test]
    fn a_read_grant_allows_reads_inside_its_folder_only() {
        let outside = VfsPath::new(
            ProviderId::new("local"),
            std::env::temp_dir().join("morph-ai-granted"),
        )
        .expect("absolute");
        let mut gate = PermissionGate::new(scope(), Mode::Assist);
        gate.grant(Grant {
            lifetime: GrantLifetime::Folder,
            capability: Capability::ReadListing,
            folder: outside.clone(),
        });
        assert!(matches!(
            gate.decide(&access(
                Capability::ReadListing,
                outside.join("icons").expect("a child")
            )),
            GateDecision::Allow(_)
        ));
        // Listing a folder does not imply reading its files.
        assert!(matches!(
            gate.decide(&access(
                Capability::ReadContents,
                outside.join("README.md").expect("a child")
            )),
            GateDecision::Ask(_)
        ));
        // A different folder still asks.
        let other = VfsPath::new(
            ProviderId::new("local"),
            std::env::temp_dir().join("morph-ai-other-granted"),
        )
        .expect("absolute");
        assert!(matches!(
            gate.decide(&access(Capability::ReadListing, other)),
            GateDecision::Ask(_)
        ));
    }

    #[test]
    fn a_grant_allows_writes_inside_its_folder_only() {
        let mut gate = PermissionGate::new(scope(), Mode::Assist);
        gate.grant(Grant {
            lifetime: GrantLifetime::Folder,
            capability: Capability::ModifyFiles,
            folder: target("sub"),
        });
        assert!(matches!(
            gate.decide(&access(Capability::ModifyFiles, target("sub/a"))),
            GateDecision::Allow(_)
        ));
        assert!(matches!(
            gate.decide(&access(Capability::ModifyFiles, target("b"))),
            GateDecision::Ask(_)
        ));
    }

    fn drafts_root() -> VfsPath {
        VfsPath::new(
            ProviderId::new("local"),
            std::env::temp_dir().join("morph-ai-drafts"),
        )
        .expect("absolute")
    }

    fn draft_dir() -> VfsPath {
        drafts_root().join("demo").expect("a plugin id")
    }

    fn project_access(
        capability: Capability,
        targets: Vec<VfsPath>,
        root: Option<VfsPath>,
        needs_project: bool,
    ) -> ToolAccess {
        ToolAccess {
            id: view_model::assistant::StepId::from_bytes([3; 16]),
            tool: "write_plugin_file".to_owned(),
            capability,
            targets,
            kind: None,
            hidden: false,
            symlink: false,
            arguments: "{}".to_owned(),
            project_root: root,
            needs_project,
        }
    }

    fn target_forms() -> impl proptest::prelude::Strategy<Value = String> {
        use proptest::prelude::*;
        prop_oneof![
            Just("../demo/init.lua".to_owned()),
            Just("../../escape.lua".to_owned()),
            Just("/etc/passwd".to_owned()),
            Just("plugin-drafts/x/../y/init.lua".to_owned()),
            Just("views/../init.lua".to_owned()),
            "[a-z0-9/._-]{0,30}",
            "[A-Za-z0-9/._ -]{0,30}",
        ]
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        // Feature: plugin-mode, Property 8: The gate never approves Draft edits outside the Draft, and always asks for Save and delete
        #[test]
        fn a_draft_edit_is_allowed_only_inside_the_draft(
            raw in target_forms(),
            needs_project in proptest::prelude::any::<bool>(),
        ) {
            use proptest::prelude::*;
            let gate = PermissionGate::new(
                VfsPath::new(ProviderId::new("local"), std::env::temp_dir()).expect("absolute"),
                Mode::Plugin,
            );
            let joined = draft_dir().join(&raw).ok();
            let target = joined.unwrap_or_else(draft_dir);
            let access = project_access(
                Capability::EditDraft,
                vec![target.clone()],
                Some(draft_dir()),
                needs_project,
            );
            let decision = gate.decide(&access);
            if target.is_within(&draft_dir()) {
                prop_assert!(matches!(decision, GateDecision::Allow(_)), "{raw:?}");
            } else {
                prop_assert!(matches!(decision, GateDecision::Refuse(_)), "{raw:?}");
            }
        }

        // Feature: plugin-mode, Property 8: The gate never approves Draft edits outside the Draft, and always asks for Save and delete
        #[test]
        fn a_closed_project_refuses_file_edits_but_lists_plugins(_seed in 0u8..16) {
            let gate = PermissionGate::new(
                VfsPath::new(ProviderId::new("local"), std::env::temp_dir()).expect("absolute"),
                Mode::Plugin,
            );
            let access =
                project_access(Capability::EditDraft, Vec::new(), None, true);
            match gate.decide(&access) {
                GateDecision::Refuse(refusal) => {
                    prop_assert_eq!(refusal.reason, NO_PROJECT);
                }
                other => prop_assert!(false, "expected a refusal, got {other:?}"),
            }
        }

        // Feature: plugin-mode, Property 8: The gate never approves Draft edits outside the Draft, and always asks for Save and delete
        #[test]
        fn save_and_delete_always_ask_and_assist_refuses(_seed in 0u8..16) {
            let plugin = PermissionGate::new(
                VfsPath::new(ProviderId::new("local"), std::env::temp_dir()).expect("absolute"),
                Mode::Plugin,
            );
            let access = project_access(
                Capability::WritePlugin,
                vec![draft_dir()],
                Some(draft_dir()),
                false,
            );
            prop_assert!(matches!(plugin.decide(&access), GateDecision::Ask(_)));

            let assist = PermissionGate::new(
                VfsPath::new(ProviderId::new("local"), std::env::temp_dir()).expect("absolute"),
                Mode::Assist,
            );
            prop_assert!(matches!(assist.decide(&access), GateDecision::Refuse(_)));
            let edit = project_access(Capability::EditDraft, Vec::new(), None, false);
            prop_assert!(matches!(assist.decide(&edit), GateDecision::Refuse(_)));
        }
    }
}
