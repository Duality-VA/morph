//! Plugin discovery.
//!
//! Why this file exists: startup must not depend on directory enumeration order, and one bad folder must never stop the rest.
//!
//! Discovery scans the caller's ordered plugin roots, parses each candidate's
//! manifest, checks that the manifest id equals the directory name, and verifies
//! that the entry script resolves to a regular file inside the plugin directory.
//! One bad plugin produces a diagnostic and never stops the scan (`plugin.md`
//! §5.3).

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::RuntimeError;
use crate::diagnostics::{Diagnostic, Severity};
use crate::manifest::{Manifest, ParsedManifest, UnknownKey, entry_path_from, parse_manifest};

/// The result of scanning every plugin root.
#[derive(Clone, Debug, Default)]
pub struct Discovery {
    /// Accepted plugins, sorted by id in ascending byte order.
    pub plugins: Vec<DiscoveredPlugin>,
    /// Runtime diagnostics for rejected candidates and missing or unreadable roots.
    pub diagnostics: Vec<Diagnostic>,
}

/// One accepted plugin.
#[derive(Clone, Debug)]
pub struct DiscoveredPlugin {
    /// The validated manifest.
    pub manifest: Manifest,
    /// The plugin directory.
    pub dir: PathBuf,
    /// Unknown manifest keys, carried so the runtime can record them as warnings.
    pub warnings: Vec<UnknownKey>,
}

/// One plugin directory validated for addition to a running runtime.
///
/// A prepared plugin holds only plain data: the validated manifest, the
/// directory the Shell wrote, and the unknown manifest keys that become
/// warnings. It holds no open file, no Lua state and no worker, so it is `Send`
/// and carries nothing the UI thread could block on (`plugin.md` §13).
#[derive(Clone, Debug)]
pub struct PreparedPlugin {
    /// The validated manifest.
    pub manifest: Manifest,
    /// The plugin directory.
    pub dir: PathBuf,
    /// Unknown manifest keys, recorded as warnings when the plugin is added.
    pub warnings: Vec<UnknownKey>,
}

/// Validates one plugin directory for [`crate::Runtime::add_plugin`].
///
/// The function applies the same bounded manifest and entry checks as
/// [`discover`]: it reads `plugin.toml` through the bounded reader, parses and
/// validates it, proves that the manifest id equals the directory name, and
/// proves that the entry script resolves to a regular file inside the
/// directory. It performs blocking filesystem reads and must not be called on
/// the UI thread.
///
/// # Errors
///
/// Returns every diagnostic that explains why the directory is not a valid
/// plugin. A rejected candidate never stops the caller from retrying with
/// corrected files.
pub fn prepare_plugin(dir: &Path) -> Result<PreparedPlugin, Vec<Diagnostic>> {
    let manifest_path = dir.join("plugin.toml");
    let parsed = load_candidate(dir, &manifest_path)
        .map_err(|error| vec![Diagnostic::runtime(Severity::Error, error.to_string())])?;

    let directory_name = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let id = parsed.manifest.id().as_str();
    if directory_name != id {
        return Err(vec![Diagnostic::runtime(
            Severity::Error,
            format!(
                "plugin id {id:?} in {} does not match its directory name {directory_name:?}",
                manifest_path.display()
            ),
        )]);
    }

    Ok(PreparedPlugin {
        manifest: parsed.manifest,
        dir: dir.to_path_buf(),
        warnings: parsed.warnings,
    })
}

/// A scanned candidate, before id matching and duplicate resolution.
#[derive(Debug)]
pub(crate) struct Candidate {
    /// Index of the root that produced the candidate; lower wins on duplicates.
    pub(crate) root_index: usize,
    /// The candidate's directory.
    pub(crate) dir: PathBuf,
    /// The parsed manifest, or the reason it was rejected.
    pub(crate) parsed: Result<ParsedManifest, RuntimeError>,
}

/// Scans `roots` in order. This function performs blocking filesystem calls and
/// must not be invoked on the UI thread.
pub fn discover(roots: &[PathBuf]) -> Discovery {
    let mut diagnostics = Vec::new();
    let mut candidates = Vec::new();

    for (root_index, root) in roots.iter().enumerate() {
        match crate::bounded_read::list_dir(root) {
            Ok(entries) => {
                for entry in entries {
                    let is_dir = match entry.is_dir {
                        Ok(is_dir) => is_dir,
                        Err(error) => {
                            diagnostics.push(Diagnostic::runtime(
                                Severity::Warning,
                                format!("cannot inspect {}: {error}", entry.path.display()),
                            ));
                            continue;
                        }
                    };
                    if !is_dir {
                        continue;
                    }
                    let dir = entry.path;
                    let manifest_path = dir.join("plugin.toml");
                    match crate::bounded_read::is_file(&manifest_path) {
                        Ok(true) => {}
                        Ok(false) => continue,
                        Err(error) => {
                            diagnostics.push(Diagnostic::runtime(
                                Severity::Warning,
                                format!("cannot inspect {}: {error}", manifest_path.display()),
                            ));
                            continue;
                        }
                    }
                    candidates.push(Candidate {
                        root_index,
                        parsed: load_candidate(&dir, &manifest_path),
                        dir,
                    });
                }
            }
            Err(crate::bounded_read::ReadError::Io(error))
                if error.kind() == ErrorKind::NotFound =>
            {
                diagnostics.push(Diagnostic::runtime(
                    Severity::Info,
                    format!("plugin root {} does not exist; skipping it", root.display()),
                ));
            }
            Err(error) => {
                diagnostics.push(Diagnostic::runtime(
                    Severity::Warning,
                    format!("cannot read plugin root {}: {error}", root.display()),
                ));
            }
        }
    }

    let (plugins, mut planning_diagnostics) = plan(candidates);
    diagnostics.append(&mut planning_diagnostics);

    Discovery {
        plugins,
        diagnostics,
    }
}

/// Resolves ids and duplicates over scanned candidates.
///
/// The first candidate per id in root order wins; the rest produce diagnostics.
/// Accepted plugins are sorted by id. Kept pure so the property test can drive
/// it with generated candidate orders.
pub(crate) fn plan(candidates: Vec<Candidate>) -> (Vec<DiscoveredPlugin>, Vec<Diagnostic>) {
    let mut candidates = candidates;
    candidates.sort_by(|left, right| {
        left.root_index
            .cmp(&right.root_index)
            .then_with(|| left.dir.cmp(&right.dir))
    });

    let mut diagnostics = Vec::new();
    let mut accepted: Vec<DiscoveredPlugin> = Vec::new();
    let mut seen: BTreeMap<String, PathBuf> = BTreeMap::new();

    for candidate in candidates {
        match candidate.parsed {
            Err(error) => diagnostics.push(Diagnostic::runtime(Severity::Error, error.to_string())),
            Ok(parsed) => {
                let manifest_path = candidate.dir.join("plugin.toml");
                let directory_name = candidate
                    .dir
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or_default();
                let id = parsed.manifest.id().as_str();

                if directory_name != id {
                    diagnostics.push(Diagnostic::runtime(
                        Severity::Error,
                        format!(
                            "plugin id {id:?} in {} does not match its directory name {directory_name:?}",
                            manifest_path.display()
                        ),
                    ));
                    continue;
                }

                if let Some(first_path) = seen.get(id) {
                    diagnostics.push(Diagnostic::runtime(
                        Severity::Warning,
                        format!(
                            "duplicate plugin id {id:?}: keeping {}, ignoring {}",
                            first_path.display(),
                            manifest_path.display()
                        ),
                    ));
                    continue;
                }

                seen.insert(id.to_owned(), manifest_path);
                accepted.push(DiscoveredPlugin {
                    manifest: parsed.manifest,
                    dir: candidate.dir,
                    warnings: parsed.warnings,
                });
            }
        }
    }

    accepted.sort_by(|left, right| left.manifest.id().cmp(right.manifest.id()));
    (accepted, diagnostics)
}

fn load_candidate(dir: &Path, manifest_path: &Path) -> Result<ParsedManifest, RuntimeError> {
    let text = crate::bounded_read::read_to_string(manifest_path).map_err(|error| {
        RuntimeError::manifest(manifest_path, format!("cannot read the manifest: {error}"))
    })?;
    let parsed = parse_manifest(manifest_path, &text)?;
    resolve_entry(dir, parsed.manifest.entry(), false, None)
        .map_err(|reason| RuntimeError::manifest(manifest_path, reason))?;
    Ok(parsed)
}

/// Resolves a plugin-relative path and proves it stays inside `dir`.
///
/// This is the single containment validator used by discovery (which checks
/// containment only) and by the sandbox (which additionally enforces the exact
/// on-disk case and a source-size cap at load time).
pub(crate) fn resolve_entry(
    dir: &Path,
    entry: &str,
    enforce_case: bool,
    max_bytes: Option<u64>,
) -> Result<PathBuf, String> {
    let canonical_dir = crate::bounded_read::canonicalize(dir)
        .map_err(|error| format!("cannot resolve the plugin directory: {error}"))?;
    let target = dir.join(entry_path_from(entry));
    let canonical = crate::bounded_read::canonicalize(&target)
        .map_err(|error| format!("{entry:?} cannot be resolved: {error}"))?;

    if !canonical.starts_with(&canonical_dir) {
        return Err(format!("{entry:?} resolves outside the plugin directory"));
    }

    let metadata = crate::bounded_read::metadata(&canonical)
        .map_err(|error| format!("{entry:?} cannot be inspected: {error}"))?;
    if !metadata.is_file() {
        return Err(format!("{entry:?} is not a regular file"));
    }
    if let Some(max_bytes) = max_bytes
        && metadata.len() > max_bytes
    {
        return Err(format!("{entry:?} is larger than {max_bytes} bytes"));
    }

    if enforce_case {
        let expected: Vec<String> = entry.split('/').map(str::to_owned).collect();
        check_case(&canonical_dir, &expected, entry)?;
    }
    Ok(canonical)
}

/// Compares the requested components with the names stored on disk.
pub(crate) fn check_case(
    canonical_dir: &Path,
    expected: &[String],
    label: &str,
) -> Result<(), String> {
    let mut current = canonical_dir.to_path_buf();
    for expected in expected {
        let entries = crate::bounded_read::list_dir(&current)
            .map_err(|error| format!("cannot read {}: {error}", current.display()))?;
        let names: Vec<String> = entries
            .into_iter()
            .filter_map(|entry| {
                entry
                    .path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .collect();

        if names.iter().any(|name| name == expected) {
            current.push(expected);
            continue;
        }
        if let Some(actual) = names
            .iter()
            .find(|name| name.eq_ignore_ascii_case(expected))
        {
            return Err(format!(
                "{label:?} is stored as {actual:?} on disk; the manifest says {expected:?}"
            ));
        }
        return Err(format!("{label:?} component {expected:?} was not found"));
    }
    Ok(())
}
