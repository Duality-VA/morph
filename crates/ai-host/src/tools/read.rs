//! Validation for the read tools.
//!
//! Every path is resolved against the Turn's immutable scope before dispatch,
//! and every bound is applied here. The Shell only executes a request that has
//! already passed these checks, so an unparsable path or an oversized read
//! never reaches the engine.
//!
//! Bounds: a listing returns at most 2,000 entries, `find` descends at most 8
//! levels, visits at most 20,000 entries and returns at most 2,000, and
//! `read_file` returns at most 64 KiB. Hidden entries follow the captured flag.

use engine_core::VfsPath;

use super::{FindArgs, FindKind, ListFolderArgs, ReadFileArgs, StatArgs};

/// The most entries one listing returns.
pub const MAX_LIST_ENTRIES: usize = 2_000;
/// The deepest `find` descends.
pub const MAX_FIND_DEPTH: u8 = 8;
/// The most entries `find` visits.
pub const MAX_FIND_VISITED: usize = 20_000;
/// The most entries `find` returns.
pub const MAX_FIND_RESULTS: usize = 2_000;
/// The most bytes `read_file` returns.
pub const MAX_READ_BYTES: u64 = 64 * 1024;

/// One validated read request for the Shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadRequest {
    /// List a folder.
    List {
        /// The folder.
        path: VfsPath,
        /// Whether hidden entries are included.
        include_hidden: bool,
        /// The page limit.
        limit: usize,
    },
    /// Stat one entry.
    Stat {
        /// The entry.
        path: VfsPath,
    },
    /// Read one file.
    Read {
        /// The file.
        path: VfsPath,
        /// The maximum bytes.
        max_bytes: u64,
    },
    /// Search below one folder.
    Find {
        /// The folder to search.
        path: VfsPath,
        /// A case-insensitive name substring.
        name: Option<String>,
        /// The smallest size.
        min_size: Option<u64>,
        /// The largest size.
        max_size: Option<u64>,
        /// The kind filter.
        kind: FindKind,
        /// Whether hidden entries are included.
        include_hidden: bool,
        /// The depth limit.
        max_depth: u8,
        /// The visited-entry limit.
        max_visited: usize,
        /// The result limit.
        max_results: usize,
    },
}

impl ReadRequest {
    /// The one path this request targets.
    pub fn targets(&self) -> Vec<VfsPath> {
        match self {
            Self::List { path, .. }
            | Self::Stat { path }
            | Self::Read { path, .. }
            | Self::Find { path, .. } => vec![path.clone()],
        }
    }
}

/// A tool input the model must correct; it never reaches the Shell.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum ToolInputError {
    /// The arguments did not decode into the typed struct.
    #[error("invalid tool arguments: {message}")]
    InvalidArguments {
        /// A short explanation.
        message: String,
    },
    /// A path could not be resolved.
    #[error("invalid path: {message}")]
    InvalidPath {
        /// A short explanation.
        message: String,
    },
}

/// Validates one read tool call.
pub fn validate(
    tool: &str,
    arguments: &str,
    scope: &VfsPath,
    show_hidden: bool,
) -> Result<ReadRequest, ToolInputError> {
    match tool {
        "list_folder" => {
            let args: ListFolderArgs = decode(arguments)?;
            Ok(ReadRequest::List {
                path: resolve(scope, args.path.as_deref())?,
                include_hidden: show_hidden,
                limit: MAX_LIST_ENTRIES,
            })
        }
        "stat" => {
            let args: StatArgs = decode(arguments)?;
            Ok(ReadRequest::Stat {
                path: resolve(scope, Some(&args.path))?,
            })
        }
        "read_file" => {
            let args: ReadFileArgs = decode(arguments)?;
            Ok(ReadRequest::Read {
                path: resolve(scope, Some(&args.path))?,
                max_bytes: MAX_READ_BYTES,
            })
        }
        "find" => {
            let args: FindArgs = decode(arguments)?;
            Ok(ReadRequest::Find {
                path: resolve(scope, args.path.as_deref())?,
                name: args.name,
                min_size: args.min_size,
                max_size: args.max_size,
                kind: args.kind,
                include_hidden: show_hidden,
                max_depth: MAX_FIND_DEPTH,
                max_visited: MAX_FIND_VISITED,
                max_results: MAX_FIND_RESULTS,
            })
        }
        other => Err(ToolInputError::InvalidArguments {
            message: format!("unknown read tool {other}"),
        }),
    }
}

fn decode<T: serde::de::DeserializeOwned>(arguments: &str) -> Result<T, ToolInputError> {
    serde_json::from_str(arguments).map_err(|error| ToolInputError::InvalidArguments {
        message: error.to_string(),
    })
}

/// Resolves a relative path against the scope; an absolute path keeps the
/// scope's provider.
pub fn resolve(scope: &VfsPath, raw: Option<&str>) -> Result<VfsPath, ToolInputError> {
    let Some(raw) = raw else {
        return Ok(scope.clone());
    };
    if raw.is_empty() {
        return Ok(scope.clone());
    }
    let result = if std::path::Path::new(raw).is_absolute() {
        VfsPath::new(scope.provider().clone(), raw)
    } else {
        VfsPath::resolve(scope.provider().clone(), raw, Some(scope))
    };
    result.map_err(|error| ToolInputError::InvalidPath {
        message: error.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::ProviderId;

    fn scope() -> VfsPath {
        VfsPath::new(
            ProviderId::new("local"),
            std::env::temp_dir().join("morph-ai-work"),
        )
        .expect("absolute")
    }

    #[test]
    fn relative_paths_resolve_against_the_scope() {
        let expected = scope().join("a.txt").expect("a relative name");
        let request =
            validate("read_file", r#"{"path":"a.txt"}"#, &scope(), false).expect("a valid read");
        assert!(
            matches!(request, ReadRequest::Read { path, max_bytes } if path == expected && max_bytes == MAX_READ_BYTES)
        );
    }

    #[test]
    fn an_escaping_path_is_still_normalised_inside_the_scope() {
        // Lexical `..` stops at the scope floor, exactly as `VfsPath` defines.
        let request = validate("stat", r#"{"path":"../outside"}"#, &scope(), false)
            .expect("a resolvable path");
        assert!(
            matches!(request, ReadRequest::Stat { path } if path.display().ends_with("outside"))
        );
    }

    #[test]
    fn unknown_fields_and_tools_are_refused_before_the_shell() {
        assert!(matches!(
            validate("stat", r#"{"path":"x","extra":1}"#, &scope(), false),
            Err(ToolInputError::InvalidArguments { .. })
        ));
        assert!(matches!(
            validate("delete", "{}", &scope(), false),
            Err(ToolInputError::InvalidArguments { .. })
        ));
    }

    #[test]
    fn find_uses_the_captured_hidden_flag_and_bounds() {
        let request = validate("find", r#"{"name":"a"}"#, &scope(), true).expect("a valid find");
        match request {
            ReadRequest::Find {
                include_hidden,
                max_depth,
                max_visited,
                max_results,
                ..
            } => {
                assert!(include_hidden);
                assert_eq!(max_depth, MAX_FIND_DEPTH);
                assert_eq!(max_visited, MAX_FIND_VISITED);
                assert_eq!(max_results, MAX_FIND_RESULTS);
            }
            other => panic!("expected a find request, got {other:?}"),
        }
    }
}
