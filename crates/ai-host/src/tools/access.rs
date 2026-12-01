//! Decoding one typed tool call into what the Permission_Gate needs.
//!
//! Only typed arguments are read: the gate never sees model prose. A call that
//! does not decode into its own struct, or whose paths do not resolve, is
//! reported to the model and never reaches the gate or the Shell
//! (Requirements 16.8, 19.1).

use engine_core::VfsPath;
use view_model::assistant::{PlanId, StepId};

use super::plan::{self, Plan};
use super::plugin::ProposePluginArgs;
use super::read::{self, ToolInputError};
use super::{
    DiskSpaceArgs, FindArgs, ListFolderArgs, ProposePlanArgs, ReadFileArgs, SearchTextArgs,
    StatArgs, SummarizeArgs,
};
use crate::permission::ToolAccess;

/// One decoded call.
#[derive(Debug, Clone, PartialEq, Eq)]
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
    /// A plugin package the gate offers as an install card.
    Plugin {
        /// The validated-shape arguments, before the runtime duplicate check.
        args: ProposePluginArgs,
    },
}

impl Call {
    /// The gate's view of the call, when it has one.
    pub fn access(&self) -> Option<&ToolAccess> {
        match self {
            Self::Read { access } | Self::Plan { access, .. } => Some(access),
            Self::Plugin { .. } => None,
        }
    }

    /// The tool name.
    pub fn tool(&self) -> &'static str {
        match self {
            Self::Read { access } | Self::Plan { access, .. } => access_tool_name(&access.tool),
            Self::Plugin { .. } => "propose_plugin",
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
        _ => "unknown",
    }
}

/// Decodes one call against the immutable Turn scope.
pub fn decode(
    id: StepId,
    tool: &str,
    arguments: &str,
    scope: &VfsPath,
    show_hidden: bool,
) -> Result<Call, ToolInputError> {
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
        "propose_plugin" => {
            let args: ProposePluginArgs = decode_args(arguments)?;
            Ok(Call::Plugin { args })
        }
        other => Err(ToolInputError::InvalidArguments {
            message: format!("unknown tool {other}"),
        }),
    }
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
        capability: capability_of(tool),
        targets: targets.to_vec(),
        // The gate classifies from typed arguments only. Whether an entry is
        // hidden or a link is the Shell's knowledge and is checked there by the
        // engine's own rules; the gate's path rule is normalised containment.
        kind: None,
        hidden: false,
        symlink: false,
        arguments: arguments.to_owned(),
    }
}

/// The capability a tool needs.
pub fn capability_of(tool: &str) -> view_model::assistant::Capability {
    use view_model::assistant::Capability;
    match tool {
        "list_folder" | "stat" | "find" | "summarize" | "disk_space" => Capability::ReadListing,
        "read_file" | "search_text" => Capability::ReadContents,
        "propose_plan" => Capability::ModifyFiles,
        _ => Capability::WritePlugin,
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

    #[test]
    fn reads_decode_to_their_resolved_targets() {
        let call = decode(step(), "read_file", r#"{"path":"a.txt"}"#, &scope(), false)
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
                decode(step(), tool, arguments, &scope(), false).is_err(),
                "{tool} accepted {arguments}"
            );
        }
    }

    fn assert_read_call(tool: &str, arguments: &str, target: &str, capability: Capability) {
        let call = decode(step(), tool, arguments, &scope(), false).expect("a valid read");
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
        let call =
            decode(step(), "find", r#"{"kind":"folder"}"#, &scope(), false).expect("a valid find");
        assert_eq!(
            call.access().expect("access").capability,
            Capability::ReadListing
        );
    }
}
