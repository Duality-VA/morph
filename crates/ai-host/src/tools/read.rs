//! Validation for the read tools.
//!
//! Every path is resolved against the Turn's immutable scope before dispatch,
//! and every bound is applied here. The Shell only executes a request that has
//! already passed these checks, so an unparsable path, a malformed date or an
//! oversized read never reaches the engine.
//!
//! Bounds: a listing scans at most 20,000 entries and returns a page of at most
//! 1,000; `find` descends at most 8 levels, visits at most 100,000 entries and
//! returns at most 500; `summarize` descends at most 32 levels, visits at most
//! 500,000 entries and stops after 20 seconds, as does `find`; `read_file` returns at most
//! 64 KiB per call. Hidden entries follow the captured flag.

use engine_core::{Entry, EntryKind, VfsPath};

use super::{
    DiskSpaceArgs, FindArgs, FindKind, GroupBy, ListFolderArgs, ReadFileArgs, SearchTextArgs,
    SortBy, StatArgs, SummarizeArgs, date,
};

/// The most entries one listing scans before it reports the rest as unseen.
pub const MAX_LIST_ENTRIES: usize = 20_000;
/// The entries a listing page holds when the model names no limit.
pub const DEFAULT_LIST_PAGE: usize = 200;
/// The most entries one listing page holds.
pub const MAX_LIST_PAGE: usize = 1_000;
/// The deepest `find` descends.
pub const MAX_FIND_DEPTH: u8 = 8;
/// The most entries `find` visits.
pub const MAX_FIND_VISITED: usize = 100_000;
/// The results `find` returns when the model names no limit.
pub const DEFAULT_FIND_RESULTS: usize = 100;
/// The most results `find` returns.
pub const MAX_FIND_RESULTS: usize = 500;
/// The deepest `summarize` descends.
pub const MAX_SUMMARIZE_DEPTH: u8 = 32;
/// The most entries `summarize` visits.
pub const MAX_SUMMARIZE_VISITED: usize = 500_000;
/// The longest `find` or `summarize` walks before it reports a partial result.
pub const MAX_WALK_SECONDS: u64 = 20;
/// The groups `summarize` shows when the model names no limit.
pub const DEFAULT_SUMMARIZE_GROUPS: usize = 15;
/// The most groups `summarize` shows.
pub const MAX_SUMMARIZE_GROUPS: usize = 50;
/// The most bytes `read_file` returns.
pub const MAX_READ_BYTES: u64 = 64 * 1024;
/// The matching lines `search_text` returns when the model names no limit.
pub const DEFAULT_SEARCH_MATCHES: usize = 50;
/// The most matching lines `search_text` returns.
pub const MAX_SEARCH_MATCHES: usize = 200;
/// The most bytes `search_text` reads from one file.
pub const MAX_SEARCH_FILE_BYTES: u64 = 1024 * 1024;
/// The most bytes `search_text` reads in one call.
pub const MAX_SEARCH_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// The longest query `search_text` accepts, in characters.
pub const MAX_SEARCH_QUERY: usize = 200;
/// The longest line of text `search_text` returns, in characters.
pub const MAX_SEARCH_SNIPPET: usize = 200;

/// The filters `find` and `summarize` share, already parsed.
///
/// Dates are Unix milliseconds in UTC. An entry with no modified time never
/// passes a date filter, because it cannot be shown to be inside the range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// A lower-cased name substring.
    pub name: Option<String>,
    /// A lower-cased extension without the dot.
    pub extension: Option<String>,
    /// The entry kind to keep.
    pub kind: FindKind,
    /// The smallest size in bytes.
    pub min_size: Option<u64>,
    /// The largest size in bytes.
    pub max_size: Option<u64>,
    /// Keep entries modified at or after this time.
    pub modified_after: Option<i64>,
    /// Keep entries modified before this time.
    pub modified_before: Option<i64>,
}

impl Query {
    /// Whether `entry` passes every filter that is set.
    pub fn matches(&self, entry: &Entry) -> bool {
        match self.kind {
            FindKind::File if entry.kind != EntryKind::File => return false,
            FindKind::Folder if entry.kind != EntryKind::Directory => return false,
            _ => {}
        }
        if let Some(name) = &self.name
            && !name_matches(name, &entry.display_name.to_lowercase())
        {
            return false;
        }
        if let Some(extension) = &self.extension
            && extension_of(&entry.display_name).as_deref() != Some(extension.as_str())
        {
            return false;
        }
        let size = entry.size.unwrap_or(0);
        if self.min_size.is_some_and(|min| size < min)
            || self.max_size.is_some_and(|max| size > max)
        {
            return false;
        }
        if self.modified_after.is_some() || self.modified_before.is_some() {
            let Some(modified) = entry.modified_at.map(|time| time.as_millis()) else {
                return false;
            };
            if self.modified_after.is_some_and(|after| modified < after)
                || self
                    .modified_before
                    .is_some_and(|before| modified >= before)
            {
                return false;
            }
        }
        true
    }
}

/// Whether `name` fits `pattern`; both are already lower-cased.
///
/// A pattern without `*` or `?` matches any name that contains it. With one,
/// it must match the whole name: `*` is any run of characters, `?` is one.
pub fn name_matches(pattern: &str, name: &str) -> bool {
    if !pattern.contains(['*', '?']) {
        return name.contains(pattern);
    }
    let pattern: Vec<char> = pattern.chars().collect();
    let name: Vec<char> = name.chars().collect();
    let (mut p, mut n) = (0, 0);
    // The last `*` seen and the name position it is currently absorbing to.
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        if p < pattern.len() && (pattern[p] == '?' || pattern[p] == name[n]) {
            p += 1;
            n += 1;
        } else if p < pattern.len() && pattern[p] == '*' {
            star = Some((p, n));
            p += 1;
        } else if let Some((star_p, star_n)) = star {
            p = star_p + 1;
            n = star_n + 1;
            star = Some((star_p, star_n + 1));
        } else {
            return false;
        }
    }
    pattern[p..].iter().all(|c| *c == '*')
}

/// The lower-cased extension of a file name, without the dot.
///
/// A leading dot is part of the name (`.bashrc` has none), and so is a
/// trailing one.
pub fn extension_of(name: &str) -> Option<String> {
    let (stem, extension) = name.rsplit_once('.')?;
    (!stem.is_empty() && !extension.is_empty()).then(|| extension.to_lowercase())
}

/// One validated read request for the Shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadRequest {
    /// List a folder.
    List {
        /// The folder.
        path: VfsPath,
        /// Whether hidden entries are included.
        include_hidden: bool,
        /// The most entries to scan.
        limit: usize,
        /// The order of the page.
        sort: SortBy,
        /// Whether the order is reversed.
        descending: bool,
        /// The entries to skip.
        offset: usize,
        /// The entries in the page.
        page: usize,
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
        /// The byte to start at.
        offset: u64,
        /// The maximum bytes.
        max_bytes: u64,
    },
    /// Search below one folder.
    Find {
        /// The folder to search.
        path: VfsPath,
        /// What a result must match.
        query: Query,
        /// Whether hidden entries are included.
        include_hidden: bool,
        /// The depth limit.
        max_depth: u8,
        /// The visited-entry limit.
        max_visited: usize,
        /// The result limit.
        max_results: usize,
        /// The order of the results.
        sort: SortBy,
        /// Whether the order is reversed.
        descending: bool,
    },
    /// Report the capacity of the volume holding a path.
    DiskSpace {
        /// A path on the volume.
        path: VfsPath,
    },
    /// Search file contents for a string.
    SearchText {
        /// A folder to search below, or one file.
        path: VfsPath,
        /// The text to find.
        text: String,
        /// Whether the case must match exactly.
        case_sensitive: bool,
        /// Which files are searched.
        query: Query,
        /// Whether hidden entries are included.
        include_hidden: bool,
        /// The depth limit.
        max_depth: u8,
        /// The visited-entry limit.
        max_visited: usize,
        /// The most matching lines returned.
        max_matches: usize,
    },
    /// Count and total the entries below one folder.
    Summarize {
        /// The folder to total.
        path: VfsPath,
        /// What an entry must match to be counted.
        query: Query,
        /// Whether hidden entries are included.
        include_hidden: bool,
        /// The depth limit.
        max_depth: u8,
        /// The visited-entry limit.
        max_visited: usize,
        /// How the totals are split.
        group_by: Option<GroupBy>,
        /// The most groups shown.
        top: usize,
    },
}

impl ReadRequest {
    /// The one path this request targets.
    pub fn targets(&self) -> Vec<VfsPath> {
        match self {
            Self::List { path, .. }
            | Self::Stat { path }
            | Self::Read { path, .. }
            | Self::Find { path, .. }
            | Self::DiskSpace { path }
            | Self::SearchText { path, .. }
            | Self::Summarize { path, .. } => vec![path.clone()],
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
                sort: args.sort.unwrap_or_default(),
                descending: args.descending,
                offset: args.offset,
                page: clamp(args.limit, DEFAULT_LIST_PAGE, MAX_LIST_PAGE),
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
                offset: args.offset.unwrap_or(0),
                max_bytes: MAX_READ_BYTES,
            })
        }
        "find" => {
            let args: FindArgs = decode(arguments)?;
            Ok(ReadRequest::Find {
                path: resolve(scope, args.path.as_deref())?,
                query: query(
                    args.name,
                    args.extension,
                    args.kind,
                    args.min_size,
                    args.max_size,
                    args.modified_after.as_deref(),
                    args.modified_before.as_deref(),
                )?,
                include_hidden: show_hidden,
                max_depth: args.max_depth.unwrap_or(MAX_FIND_DEPTH).min(MAX_FIND_DEPTH),
                max_visited: MAX_FIND_VISITED,
                max_results: clamp(args.limit, DEFAULT_FIND_RESULTS, MAX_FIND_RESULTS),
                sort: args.sort.unwrap_or(SortBy::Name),
                descending: args.descending,
            })
        }
        "disk_space" => {
            let args: DiskSpaceArgs = decode(arguments)?;
            Ok(ReadRequest::DiskSpace {
                path: resolve(scope, args.path.as_deref())?,
            })
        }
        "search_text" => {
            let args: SearchTextArgs = decode(arguments)?;
            let text = args.query.trim().to_owned();
            if text.is_empty() || text.chars().count() > MAX_SEARCH_QUERY {
                return Err(ToolInputError::InvalidArguments {
                    message: format!("query must be 1 to {MAX_SEARCH_QUERY} characters"),
                });
            }
            Ok(ReadRequest::SearchText {
                path: resolve(scope, args.path.as_deref())?,
                text,
                case_sensitive: args.case_sensitive,
                query: query(
                    args.name,
                    args.extension,
                    FindKind::File,
                    None,
                    None,
                    args.modified_after.as_deref(),
                    args.modified_before.as_deref(),
                )?,
                include_hidden: show_hidden,
                max_depth: args.max_depth.unwrap_or(MAX_FIND_DEPTH).min(MAX_FIND_DEPTH),
                max_visited: MAX_FIND_VISITED,
                max_matches: clamp(args.limit, DEFAULT_SEARCH_MATCHES, MAX_SEARCH_MATCHES),
            })
        }
        "summarize" => {
            let args: SummarizeArgs = decode(arguments)?;
            Ok(ReadRequest::Summarize {
                path: resolve(scope, args.path.as_deref())?,
                query: query(
                    args.name,
                    args.extension,
                    args.kind,
                    args.min_size,
                    args.max_size,
                    args.modified_after.as_deref(),
                    args.modified_before.as_deref(),
                )?,
                include_hidden: show_hidden,
                max_depth: args
                    .max_depth
                    .unwrap_or(MAX_SUMMARIZE_DEPTH)
                    .min(MAX_SUMMARIZE_DEPTH),
                max_visited: MAX_SUMMARIZE_VISITED,
                group_by: args.group_by,
                top: clamp(args.top, DEFAULT_SUMMARIZE_GROUPS, MAX_SUMMARIZE_GROUPS),
            })
        }
        other => Err(ToolInputError::InvalidArguments {
            message: format!("unknown read tool {other}"),
        }),
    }
}

/// `requested`, or `default` when absent, held between 1 and `max`.
fn clamp(requested: Option<usize>, default: usize, max: usize) -> usize {
    requested.unwrap_or(default).clamp(1, max)
}

/// A call's arguments as compact JSON without the `label`, which names a step
/// for the person and says nothing about the call. Text that is not a JSON
/// object is returned as it is.
pub fn arguments_without_label(arguments: &str) -> String {
    match serde_json::from_str::<serde_json::Value>(arguments) {
        Ok(serde_json::Value::Object(mut map)) => {
            map.remove("label");
            serde_json::Value::Object(map).to_string()
        }
        _ => arguments.to_owned(),
    }
}

/// Parses the shared filters; a malformed date is the model's to correct.
fn query(
    name: Option<String>,
    extension: Option<String>,
    kind: FindKind,
    min_size: Option<u64>,
    max_size: Option<u64>,
    modified_after: Option<&str>,
    modified_before: Option<&str>,
) -> Result<Query, ToolInputError> {
    let when = |field: &str, raw: Option<&str>| -> Result<Option<i64>, ToolInputError> {
        raw.map(|raw| {
            date::parse(raw).ok_or_else(|| ToolInputError::InvalidArguments {
                message: format!(
                    "{field} must be YYYY-MM-DD or YYYY-MM-DDTHH:MM in UTC, not {raw:?}"
                ),
            })
        })
        .transpose()
    };
    Ok(Query {
        name: name.map(|name| name.to_lowercase()),
        extension: extension
            .map(|extension| extension.trim_start_matches('.').to_lowercase())
            .filter(|extension| !extension.is_empty()),
        kind,
        min_size,
        max_size,
        modified_after: when("modified_after", modified_after)?,
        modified_before: when("modified_before", modified_before)?,
    })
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
    use engine_core::{EntryId, ProviderId, Timestamp};
    use proptest::prelude::*;

    fn entry(kind: EntryKind, name: &str, size: Option<u64>, modified: Option<i64>) -> Entry {
        let path = VfsPath::new(ProviderId::new("local"), std::env::temp_dir().join(name))
            .expect("absolute");
        Entry {
            id: EntryId::new(name),
            path,
            display_name: name.to_owned(),
            kind,
            size,
            modified_at: modified.map(Timestamp::from_millis),
            created_at: None,
            accessed_at: None,
            readonly: false,
            hidden: false,
            symlink_target: None,
            details: Default::default(),
        }
    }

    fn query() -> Query {
        Query {
            name: None,
            extension: None,
            kind: FindKind::Any,
            min_size: None,
            max_size: None,
            modified_after: None,
            modified_before: None,
        }
    }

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
            matches!(request, ReadRequest::Read { path, max_bytes, offset: 0 } if path == expected && max_bytes == MAX_READ_BYTES)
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
                assert_eq!(max_results, DEFAULT_FIND_RESULTS);
            }
            other => panic!("expected a find request, got {other:?}"),
        }
    }

    #[test]
    fn page_sizes_are_clamped_to_their_hard_maximum() {
        let list = validate("list_folder", r#"{"limit":999999}"#, &scope(), false)
            .expect("a valid listing");
        assert!(matches!(list, ReadRequest::List { page, .. } if page == MAX_LIST_PAGE));
        let find = validate("find", r#"{"limit":0,"max_depth":200}"#, &scope(), false)
            .expect("a valid find");
        assert!(matches!(
            find,
            ReadRequest::Find { max_results: 1, max_depth, .. } if max_depth == MAX_FIND_DEPTH
        ));
    }

    #[test]
    fn a_malformed_date_is_refused_before_the_shell() {
        let error = validate(
            "summarize",
            r#"{"modified_after":"last week"}"#,
            &scope(),
            false,
        )
        .expect_err("not a date");
        assert!(error.to_string().contains("modified_after"));
        let ok = validate(
            "summarize",
            r#"{"modified_after":"2026-11-01","group_by":"extension"}"#,
            &scope(),
            false,
        )
        .expect("a valid summary");
        assert!(matches!(
            ok,
            ReadRequest::Summarize { query, top, .. }
                if query.modified_after.is_some() && top == DEFAULT_SUMMARIZE_GROUPS
        ));
    }

    #[test]
    fn a_step_label_is_not_part_of_the_call() {
        assert_eq!(
            arguments_without_label(r#"{"path":"docs","label":"Listing docs"}"#),
            r#"{"path":"docs"}"#
        );
        assert_eq!(arguments_without_label("not json"), "not json");
    }

    #[test]
    fn extensions_ignore_case_and_leading_dots() {
        assert_eq!(extension_of("Photo.PNG").as_deref(), Some("png"));
        assert_eq!(extension_of("archive.tar.gz").as_deref(), Some("gz"));
        assert_eq!(extension_of(".bashrc"), None);
        assert_eq!(extension_of("README"), None);
        assert_eq!(extension_of("trailing."), None);
    }

    #[test]
    fn name_patterns_match_the_whole_name_and_plain_words_match_a_part() {
        assert!(name_matches("report", "annual report 2026.pdf"));
        assert!(name_matches("img_*.jpg", "img_0042.jpg"));
        assert!(!name_matches("img_*.jpg", "my img_0042.jpg"));
        assert!(name_matches("*.tar.gz", "backup.tar.gz"));
        assert!(name_matches("a?c", "abc"));
        assert!(!name_matches("a?c", "ac"));
        assert!(name_matches("*", ""));
        assert!(name_matches("a*b*c", "a--b--c"));
        assert!(!name_matches("a*b*c", "a--b--d"));
    }

    #[test]
    fn a_date_filter_excludes_entries_without_a_modified_time() {
        let undated = entry(EntryKind::File, "undated.txt", Some(1), None);
        let dated = entry(EntryKind::File, "dated.txt", Some(1), Some(1_000));
        let after = Query {
            modified_after: Some(1_000),
            ..query()
        };
        assert!(!after.matches(&undated));
        // The lower bound includes an entry modified at that exact instant.
        assert!(after.matches(&dated));
        let before = Query {
            modified_before: Some(1_000),
            ..query()
        };
        assert!(!before.matches(&undated));
        // The upper bound excludes an entry modified at that exact instant.
        assert!(!before.matches(&dated));
        assert!(query().matches(&undated));
    }

    #[test]
    fn a_folder_has_no_size_of_its_own_for_filters() {
        let folder = entry(EntryKind::Directory, "docs", None, None);
        assert!(query().matches(&folder));
        let zero = Query {
            min_size: Some(0),
            max_size: Some(0),
            ..query()
        };
        assert!(zero.matches(&folder));
        let nonzero = Query {
            min_size: Some(1),
            ..query()
        };
        assert!(!nonzero.matches(&folder));
    }

    fn plain_characters(max: usize) -> impl Strategy<Value = String> {
        prop::collection::vec(
            prop::sample::select(vec!['a', 'b', 'c', ' ', '-', '.', ',']),
            0..max,
        )
        .prop_map(|characters| characters.into_iter().collect())
    }

    proptest! {
        #[test]
        fn a_pattern_without_a_wildcard_is_a_substring_match(
            pattern in plain_characters(12),
            name in plain_characters(24),
        ) {
            prop_assert!(!pattern.contains(['*', '?']));
            prop_assert_eq!(name_matches(&pattern, &name), name.contains(&pattern));
        }
    }

    #[test]
    fn a_search_needs_a_bounded_non_empty_query() {
        assert!(validate("search_text", r#"{"query":"  "}"#, &scope(), false).is_err());
        let long = "x".repeat(MAX_SEARCH_QUERY + 1);
        assert!(
            validate(
                "search_text",
                &format!(r#"{{"query":"{long}"}}"#),
                &scope(),
                false
            )
            .is_err()
        );
        let ok = validate(
            "search_text",
            r#"{"query":"invoice","limit":9999}"#,
            &scope(),
            false,
        )
        .expect("a valid search");
        assert!(matches!(
            ok,
            ReadRequest::SearchText { max_matches, .. } if max_matches == MAX_SEARCH_MATCHES
        ));
    }
}
