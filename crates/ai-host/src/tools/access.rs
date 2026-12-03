//! Decoding one typed tool call into what the Permission_Gate needs.
//!
//! Only typed arguments are read: the gate never sees model prose. A call that
//! does not decode into its own struct, or whose paths do not resolve, is
//! reported to the model and never reaches the gate or the Shell
//! (Requirements 16.8, 19.1).

use engine_core::VfsPath;
use view_model::assistant::{PlanId, StepId};

use super::plan::{self, Plan};
use super::project::args::{
    ApiReferenceArgs, CreatePluginArgs, DeletePluginArgs, DeletePluginFileArgs, DiscardDraftArgs,
    ForkPluginArgs, GetDiagnosticsArgs, ListPluginFilesArgs, ListPluginsArgs, OpenPluginArgs,
    PatchPluginFileArgs, PeekFileArgs, PeekFolderArgs, PreviewRenderArgs, ReadPluginFileArgs,
    RenamePluginFileArgs, SampleDataArgs, SavePluginArgs, SetManifestArgs, TestScraperArgs,
    ValidatePluginArgs, WritePluginFileArgs,
};
use super::project::paths::PluginPath;
use super::read::{self, ToolInputError};
use super::{
    DiskSpaceArgs, FindArgs, ListFolderArgs, ProposePlanArgs, ReadFileArgs, SearchTextArgs,
    StatArgs, SummarizeArgs,
};
use crate::permission::ToolAccess;
use crate::project::{ProjectRequest, ProjectSession};
use view_model::assistant::Capability;

/// One decoded call.
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    /// A read tool the gate classifies by path.
    Read {
        /// The gate's view of the call.
        access: ToolAccess,
    },
    /// A Plan the gate offers as an Approval_Card.
    Plan {
        /// The gate's view of the call.
        access: ToolAccess,
        /// The parsed operations.
        plan: Plan,
    },
    /// A project Tool the gate classifies by its Draft target.
    Project {
        /// The gate's view of the call.
        access: ToolAccess,
        /// The typed request the Shell runs.
        request: ProjectRequest,
    },
    /// `api_reference`, answered inside `ai-host`.
    Reference {
        /// The gate's view of the call.
        access: ToolAccess,
        /// The requested topic.
        topic: String,
        /// The page's byte offset.
        offset: usize,
    },
}

impl Call {
    /// The gate's view of the call, when it has one.
    pub fn access(&self) -> Option<&ToolAccess> {
        match self {
            Self::Read { access }
            | Self::Plan { access, .. }
            | Self::Project { access, .. }
            | Self::Reference { access, .. } => Some(access),
        }
    }

    /// The tool name.
    pub fn tool(&self) -> &'static str {
        match self {
            Self::Read { access }
            | Self::Plan { access, .. }
            | Self::Project { access, .. }
            | Self::Reference { access, .. } => access_tool_name(&access.tool),
        }
    }
}

fn access_tool_name(tool: &str) -> &'static str {
    match tool {
        "list_folder" => "list_folder",
        "stat" => "stat",
        "read_file" => "read_file",
        "find" => "find",
        "summarize" => "summarize",
        "disk_space" => "disk_space",
        "search_text" => "search_text",
        "propose_plan" => "propose_plan",
        "list_plugins" => "list_plugins",
        "create_plugin" => "create_plugin",
        "open_plugin" => "open_plugin",
        "fork_plugin" => "fork_plugin",
        "list_plugin_files" => "list_plugin_files",
        "read_plugin_file" => "read_plugin_file",
        "write_plugin_file" => "write_plugin_file",
        "patch_plugin_file" => "patch_plugin_file",
        "delete_plugin_file" => "delete_plugin_file",
        "rename_plugin_file" => "rename_plugin_file",
        "set_manifest" => "set_manifest",
        "get_diagnostics" => "get_diagnostics",
        "validate_plugin" => "validate_plugin",
        "preview_render" => "preview_render",
        "sample_data" => "sample_data",
        "peek_file" => "peek_file",
        "peek_folder" => "peek_folder",
        "test_scraper" => "test_scraper",
        "api_reference" => "api_reference",
        "save_plugin" => "save_plugin",
        "discard_draft" => "discard_draft",
        "delete_plugin" => "delete_plugin",
        _ => "unknown",
    }
}

/// Decodes one call against the immutable Turn scope and the open project.
pub fn decode(
    id: StepId,
    tool: &str,
    arguments: &str,
    scope: &VfsPath,
    show_hidden: bool,
    project: &ProjectSession,
) -> Result<Call, ToolInputError> {
    let Some(capability) = capability_of(tool) else {
        return Err(ToolInputError::InvalidArguments {
            message: format!("Unknown tool {tool}"),
        });
    };
    let project_scoped = matches!(tool, "preview_render" | "sample_data" | "test_scraper");
    if capability == Capability::EditDraft
        || capability == Capability::WritePlugin
        || project_scoped
    {
        return decode_project(id, tool, arguments, scope, project, capability);
    }
    match tool {
        "list_folder" => {
            let _: ListFolderArgs = decode_args(arguments)?;
            let request = read::validate(tool, arguments, scope, show_hidden)?;
            let targets = request.targets();
            Ok(Call::Read {
                access: access_of(id, tool, &targets, show_hidden, arguments),
            })
        }
        "stat" => {
            let _: StatArgs = decode_args(arguments)?;
            let request = read::validate(tool, arguments, scope, show_hidden)?;
            let targets = request.targets();
            Ok(Call::Read {
                access: access_of(id, tool, &targets, show_hidden, arguments),
            })
        }
        "read_file" => {
            let _: ReadFileArgs = decode_args(arguments)?;
            let request = read::validate(tool, arguments, scope, show_hidden)?;
            let targets = request.targets();
            Ok(Call::Read {
                access: access_of(id, tool, &targets, show_hidden, arguments),
            })
        }
        "find" => {
            let _: FindArgs = decode_args(arguments)?;
            let request = read::validate(tool, arguments, scope, show_hidden)?;
            let targets = request.targets();
            Ok(Call::Read {
                access: access_of(id, tool, &targets, show_hidden, arguments),
            })
        }
        "disk_space" => {
            let _: DiskSpaceArgs = decode_args(arguments)?;
            let request = read::validate(tool, arguments, scope, show_hidden)?;
            let targets = request.targets();
            Ok(Call::Read {
                access: access_of(id, tool, &targets, show_hidden, arguments),
            })
        }
        "search_text" => {
            let _: SearchTextArgs = decode_args(arguments)?;
            let request = read::validate(tool, arguments, scope, show_hidden)?;
            let targets = request.targets();
            Ok(Call::Read {
                access: access_of(id, tool, &targets, show_hidden, arguments),
            })
        }
        "summarize" => {
            let _: SummarizeArgs = decode_args(arguments)?;
            let request = read::validate(tool, arguments, scope, show_hidden)?;
            let targets = request.targets();
            Ok(Call::Read {
                access: access_of(id, tool, &targets, show_hidden, arguments),
            })
        }
        "propose_plan" => {
            let args: ProposePlanArgs = decode_args(arguments)?;
            let plan = plan::parse(PlanId::from_bytes([0; 16]), scope, args.operations).map_err(
                |error| ToolInputError::InvalidArguments {
                    message: error.to_string(),
                },
            )?;
            let targets: Vec<VfsPath> = plan
                .operations
                .iter()
                .flat_map(|operation| operation.targets().into_iter().cloned())
                .collect();
            Ok(Call::Plan {
                access: access_of(id, tool, &targets, show_hidden, arguments),
                plan,
            })
        }
        "peek_file" => {
            let args: PeekFileArgs = decode_args(arguments)?;
            let target = read::resolve(scope, Some(&args.path))?;
            Ok(Call::Project {
                access: access_of(id, tool, &[target], show_hidden, arguments),
                request: ProjectRequest::PeekFile(args),
            })
        }
        "peek_folder" => {
            let args: PeekFolderArgs = decode_args(arguments)?;
            let target = read::resolve(scope, Some(&args.path))?;
            Ok(Call::Project {
                access: access_of(id, tool, &[target], show_hidden, arguments),
                request: ProjectRequest::PeekFolder(args),
            })
        }
        other => Err(ToolInputError::InvalidArguments {
            message: format!("unknown tool {other}"),
        }),
    }
}

/// Decodes one project Tool, with its Draft targets built by joining the open
/// project's Draft_Directory and a validated [`PluginPath`].
fn decode_project(
    id: StepId,
    tool: &str,
    arguments: &str,
    scope: &VfsPath,
    project: &ProjectSession,
    capability: Capability,
) -> Result<Call, ToolInputError> {
    let open_root = project.open.as_ref().map(|open| open.draft_dir.clone());
    let under_draft = |path: &PluginPath| -> Vec<VfsPath> {
        project
            .open
            .as_ref()
            .and_then(|open| open.draft_dir.join(path.as_str()).ok())
            .into_iter()
            .collect()
    };
    let under_drafts_root =
        |id: &str| -> Vec<VfsPath> { project.drafts_root.join(id).ok().into_iter().collect() };
    let edit = |targets: Vec<VfsPath>, root: Option<VfsPath>, needs_project: bool| ToolAccess {
        id,
        tool: tool.to_owned(),
        capability,
        targets,
        kind: None,
        hidden: false,
        symlink: false,
        arguments: arguments.to_owned(),
        project_root: root,
        needs_project,
    };
    let request = match tool {
        "list_plugins" => {
            let _: ListPluginsArgs = decode_args(arguments)?;
            return Ok(Call::Project {
                access: edit(Vec::new(), Some(project.drafts_root.clone()), false),
                request: ProjectRequest::ListPlugins,
            });
        }
        "create_plugin" => {
            let args: CreatePluginArgs = decode_args(arguments)?;
            return Ok(Call::Project {
                access: edit(
                    under_drafts_root(args.id.as_str()),
                    Some(project.drafts_root.clone()),
                    false,
                ),
                request: ProjectRequest::Create(args),
            });
        }
        "open_plugin" => {
            let args: OpenPluginArgs = decode_args(arguments)?;
            let targets = under_drafts_root(args.id.as_str());
            return Ok(Call::Project {
                access: edit(targets, Some(project.drafts_root.clone()), false),
                request: ProjectRequest::Open(args),
            });
        }
        "fork_plugin" => {
            let args: ForkPluginArgs = decode_args(arguments)?;
            let targets = under_drafts_root(args.new_id.as_str());
            return Ok(Call::Project {
                access: edit(targets, Some(project.drafts_root.clone()), false),
                request: ProjectRequest::Fork(args),
            });
        }
        "list_plugin_files" => {
            let _: ListPluginFilesArgs = decode_args(arguments)?;
            ProjectRequest::ListFiles
        }
        "read_plugin_file" => {
            let args: ReadPluginFileArgs = decode_args(arguments)?;
            let targets = under_draft(&args.path);
            return Ok(Call::Project {
                access: edit(targets, open_root, true),
                request: ProjectRequest::ReadFile(args),
            });
        }
        "write_plugin_file" => {
            let args: WritePluginFileArgs = decode_args(arguments)?;
            let targets = under_draft(&args.path);
            return Ok(Call::Project {
                access: edit(targets, open_root, true),
                request: ProjectRequest::Write(args),
            });
        }
        "patch_plugin_file" => {
            let args: PatchPluginFileArgs = decode_args(arguments)?;
            let targets = under_draft(&args.path);
            return Ok(Call::Project {
                access: edit(targets, open_root, true),
                request: ProjectRequest::Patch(args),
            });
        }
        "delete_plugin_file" => {
            let args: DeletePluginFileArgs = decode_args(arguments)?;
            let targets = under_draft(&args.path);
            return Ok(Call::Project {
                access: edit(targets, open_root, true),
                request: ProjectRequest::DeleteFile(args),
            });
        }
        "rename_plugin_file" => {
            let args: RenamePluginFileArgs = decode_args(arguments)?;
            let mut targets = under_draft(&args.from);
            targets.extend(under_draft(&args.to));
            return Ok(Call::Project {
                access: edit(targets, open_root, true),
                request: ProjectRequest::Rename(args),
            });
        }
        "set_manifest" => {
            let args: SetManifestArgs = decode_args(arguments)?;
            let manifest = PluginPath::try_from("plugin.toml".to_owned())
                .map_err(|message| ToolInputError::InvalidArguments { message })?;
            let targets = under_draft(&manifest);
            return Ok(Call::Project {
                access: edit(targets, open_root, true),
                request: ProjectRequest::SetManifest(args),
            });
        }
        "get_diagnostics" => {
            let _: GetDiagnosticsArgs = decode_args(arguments)?;
            ProjectRequest::Diagnostics
        }
        "validate_plugin" => {
            let _: ValidatePluginArgs = decode_args(arguments)?;
            ProjectRequest::Validate
        }
        "preview_render" => {
            let args: PreviewRenderArgs = decode_args(arguments)?;
            return Ok(Call::Project {
                access: access_of(id, tool, std::slice::from_ref(scope), false, arguments),
                request: ProjectRequest::Preview(args),
            });
        }
        "sample_data" => {
            let args: SampleDataArgs = decode_args(arguments)?;
            return Ok(Call::Project {
                access: access_of(id, tool, std::slice::from_ref(scope), false, arguments),
                request: ProjectRequest::SampleData(args),
            });
        }
        "test_scraper" => {
            let args: TestScraperArgs = decode_args(arguments)?;
            let mut targets = Vec::new();
            for path in args.paths.as_slice() {
                targets.push(read::resolve(scope, Some(path))?);
            }
            return Ok(Call::Project {
                access: access_of(id, tool, &targets, false, arguments),
                request: ProjectRequest::TestScraper(args),
            });
        }
        "api_reference" => {
            let args: ApiReferenceArgs = decode_args(arguments)?;
            return Ok(Call::Reference {
                access: edit(Vec::new(), Some(project.drafts_root.clone()), false),
                topic: args.topic,
                offset: args.offset.unwrap_or(0) as usize,
            });
        }
        "save_plugin" => {
            let _: SavePluginArgs = decode_args(arguments)?;
            return Ok(Call::Project {
                access: edit(
                    vec![project.user_plugins.clone()],
                    Some(project.user_plugins.clone()),
                    false,
                ),
                request: ProjectRequest::SaveSummary,
            });
        }
        "delete_plugin" => {
            let args: DeletePluginArgs = decode_args(arguments)?;
            let targets = project
                .user_plugins
                .join(args.id.as_str())
                .ok()
                .into_iter()
                .collect();
            return Ok(Call::Project {
                access: edit(targets, Some(project.user_plugins.clone()), false),
                request: ProjectRequest::DeleteSummary(args),
            });
        }
        "discard_draft" => {
            let _: DiscardDraftArgs = decode_args(arguments)?;
            ProjectRequest::Discard
        }
        other => {
            return Err(ToolInputError::InvalidArguments {
                message: format!("unknown tool {other}"),
            });
        }
    };
    Ok(Call::Project {
        access: edit(open_root.iter().cloned().collect(), open_root, true),
        request,
    })
}

fn decode_args<T: serde::de::DeserializeOwned>(arguments: &str) -> Result<T, ToolInputError> {
    serde_json::from_str(arguments).map_err(|error| ToolInputError::InvalidArguments {
        message: error.to_string(),
    })
}

/// The gate's view of a resolved call.
pub fn access_of(
    id: StepId,
    tool: &str,
    targets: &[VfsPath],
    _show_hidden: bool,
    arguments: &str,
) -> ToolAccess {
    ToolAccess {
        id,
        tool: tool.to_owned(),
        capability: capability_of(tool).unwrap_or(Capability::ReadListing),
        targets: targets.to_vec(),
        // The gate classifies from typed arguments only. Whether an entry is
        // hidden or a link is the Shell's knowledge and is checked there by the
        // engine's own rules; the gate's path rule is normalised containment.
        kind: None,
        hidden: false,
        symlink: false,
        arguments: arguments.to_owned(),
        project_root: None,
        needs_project: false,
    }
}

/// The capability a tool needs, or `None` when no Mode offers the name.
pub fn capability_of(tool: &str) -> Option<Capability> {
    match tool {
        "list_folder" | "stat" | "find" | "summarize" | "disk_space" | "peek_folder" => {
            Some(Capability::ReadListing)
        }
        "read_file" | "search_text" | "preview_render" | "sample_data" | "peek_file"
        | "test_scraper" => Some(Capability::ReadContents),
        "propose_plan" => Some(Capability::ModifyFiles),
        "save_plugin" | "delete_plugin" => Some(Capability::WritePlugin),
        "list_plugins" | "create_plugin" | "open_plugin" | "fork_plugin" | "list_plugin_files"
        | "read_plugin_file" | "write_plugin_file" | "patch_plugin_file" | "delete_plugin_file"
        | "rename_plugin_file" | "set_manifest" | "get_diagnostics" | "validate_plugin"
        | "api_reference" | "discard_draft" => Some(Capability::EditDraft),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::ProviderId;
    use view_model::assistant::Capability;

    fn scope() -> VfsPath {
        VfsPath::new(
            ProviderId::new("local"),
            std::env::temp_dir().join("morph-ai-work"),
        )
        .expect("absolute")
    }

    fn step() -> StepId {
        StepId::from_bytes([7; 16])
    }

    fn project() -> ProjectSession {
        ProjectSession {
            drafts_root: scope().join("plugin-drafts").expect("relative"),
            user_plugins: scope().join("plugins").expect("relative"),
            open: None,
        }
    }

    #[test]
    fn reads_decode_to_their_resolved_targets() {
        let call = decode(
            step(),
            "read_file",
            r#"{"path":"a.txt"}"#,
            &scope(),
            false,
            &project(),
        )
        .expect("a valid read");
        let access = call.access().expect("a read access");
        assert_eq!(access.capability, Capability::ReadContents);
        assert_eq!(
            access.targets,
            vec![scope().join("a.txt").expect("relative")]
        );
    }

    #[test]
    fn a_plan_decodes_to_its_operation_targets() {
        let call = decode(
            step(),
            "propose_plan",
            r#"{"operations":[{"kind":"trash","source":"old.log"}]}"#,
            &scope(),
            false,
            &project(),
        )
        .expect("a valid plan");
        let Call::Plan { access, plan } = &call else {
            panic!("expected a plan");
        };
        assert_eq!(plan.operations.len(), 1);
        assert_eq!(access.capability, Capability::ModifyFiles);
        assert_eq!(
            access.targets,
            vec![scope().join("old.log").expect("relative")]
        );
    }

    #[test]
    fn malformed_arguments_never_become_a_call() {
        for (tool, arguments) in [
            ("stat", "{}"),
            ("stat", r#"{"path":"a","extra":1}"#),
            ("read_file", "not json"),
            ("propose_plugin", r#"{"id":"x"}"#),
            ("delete", "{}"),
        ] {
            assert!(
                decode(step(), tool, arguments, &scope(), false, &project()).is_err(),
                "{tool} accepted {arguments}"
            );
        }
    }

    fn assert_read_call(tool: &str, arguments: &str, target: &str, capability: Capability) {
        let call =
            decode(step(), tool, arguments, &scope(), false, &project()).expect("a valid read");
        assert!(matches!(&call, Call::Read { .. }), "{tool} is a read");
        assert_eq!(call.tool(), tool);
        let access = call.access().expect("a read access");
        assert_eq!(access.id, step());
        assert_eq!(access.tool, tool);
        assert_eq!(access.capability, capability);
        assert_eq!(
            access.targets,
            vec![scope().join(target).expect("relative")]
        );
        assert_eq!(access.arguments, arguments);
    }

    #[test]
    fn search_text_maps_to_a_contents_read() {
        assert_read_call(
            "search_text",
            r#"{"query":"needle","path":"notes/a.txt"}"#,
            "notes/a.txt",
            Capability::ReadContents,
        );
    }

    #[test]
    fn summarize_maps_to_a_listing_read() {
        assert_read_call(
            "summarize",
            r#"{"path":"notes","group_by":"extension","top":5}"#,
            "notes",
            Capability::ReadListing,
        );
    }

    #[test]
    fn disk_space_maps_to_a_listing_read() {
        assert_read_call(
            "disk_space",
            r#"{"path":"notes"}"#,
            "notes",
            Capability::ReadListing,
        );
    }

    #[test]
    fn find_kind_is_part_of_the_typed_arguments() {
        let call = decode(
            step(),
            "find",
            r#"{"kind":"folder"}"#,
            &scope(),
            false,
            &project(),
        )
        .expect("a valid find");
        assert_eq!(
            call.access().expect("access").capability,
            Capability::ReadListing
        );
    }
}
