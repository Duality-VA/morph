//! Plugin discovery.
//!
//! Why this file exists: startup must not depend on directory enumeration order, and one bad folder must never stop the rest.
//!
//! Discovery scans the caller's ordered plugin roots, parses each candidate's
//! manifest, checks that the manifest id equals the directory name, and verifies
//! that the entry script resolves to a regular file inside the plugin directory.
//! One bad plugin produces a diagnostic and never stops the scan (`plugin.md`
//! §5.3).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::RuntimeError;
use crate::diagnostics::{Diagnostic, Severity};
use crate::manifest::{Manifest, ParsedManifest, UnknownKey, parse_manifest};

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

/// A candidate produced by scanning, before id matching and duplicate resolution.
///
/// Exposed for the planning property test; not part of the public API.
#[doc(hidden)]
#[derive(Debug)]
pub struct Candidate {
    /// Index of the root that produced the candidate; lower wins on duplicates.
    pub root_index: usize,
    /// The candidate's directory.
    pub dir: PathBuf,
    /// The parsed manifest, or the reason it was rejected.
    pub parsed: Result<ParsedManifest, RuntimeError>,
}

/// Scans `roots` in order. This function performs blocking filesystem calls and
/// must not be invoked on the UI thread.
pub fn discover(roots: &[PathBuf]) -> Discovery {
    let mut diagnostics = Vec::new();
    let mut candidates = Vec::new();

    for (root_index, root) in roots.iter().enumerate() {
        match std::fs::read_dir(root) {
            Ok(entries) => {
                for entry in entries {
                    let entry = match entry {
                        Ok(entry) => entry,
                        Err(error) => {
                            diagnostics.push(Diagnostic::runtime(
                                Severity::Warning,
                                format!(
                                    "cannot read an entry in plugin root {}: {error}",
                                    root.display()
                                ),
                            ));
                            continue;
                        }
                    };
                    let is_dir = match entry.metadata() {
                        Ok(metadata) => metadata.is_dir(),
                        Err(error) => {
                            diagnostics.push(Diagnostic::runtime(
                                Severity::Warning,
                                format!("cannot inspect {}: {error}", entry.path().display()),
                            ));
                            continue;
                        }
                    };
                    if !is_dir {
                        continue;
                    }
                    let dir = entry.path();
                    let manifest_path = dir.join("plugin.toml");
                    if !manifest_path.is_file() {
                        continue;
                    }
                    candidates.push(Candidate {
                        root_index,
                        parsed: load_candidate(&dir, &manifest_path),
                        dir,
                    });
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {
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
#[doc(hidden)]
pub fn plan(candidates: Vec<Candidate>) -> (Vec<DiscoveredPlugin>, Vec<Diagnostic>) {
    let mut candidates = candidates;
    candidates.sort_by(|left, right| {
        left.root_index
            .cmp(&right.root_index)
            .then_with(|| left.dir.cmp(&right.dir))
    });

    let mut diagnostics = Vec::new();
    let mut accepted: Vec<DiscoveredPlugin> = Vec::new();
    let mut seen: Vec<(String, PathBuf)> = Vec::new();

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

                if let Some((_, first_path)) = seen.iter().find(|(seen_id, _)| seen_id == id) {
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

                seen.push((id.to_owned(), manifest_path));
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
    let text = std::fs::read_to_string(manifest_path).map_err(|error| {
        RuntimeError::manifest(manifest_path, format!("cannot read the manifest: {error}"))
    })?;
    let parsed = parse_manifest(manifest_path, &text)?;
    check_entry(dir, &parsed.manifest)
        .map_err(|reason| RuntimeError::manifest(manifest_path, reason))?;
    Ok(parsed)
}

fn check_entry(dir: &Path, manifest: &Manifest) -> Result<(), String> {
    let canonical_dir = std::fs::canonicalize(dir)
        .map_err(|error| format!("cannot resolve the plugin directory: {error}"))?;
    let entry = manifest.entry_path();
    let target = dir.join(&entry);
    let canonical_target = std::fs::canonicalize(&target)
        .map_err(|error| format!("entry {:?} cannot be resolved: {error}", manifest.entry()))?;

    if !canonical_target.starts_with(&canonical_dir) {
        return Err(format!(
            "entry {:?} resolves outside the plugin directory",
            manifest.entry()
        ));
    }

    let metadata = std::fs::metadata(&canonical_target)
        .map_err(|error| format!("entry {:?} cannot be inspected: {error}", manifest.entry()))?;
    if !metadata.is_file() {
        return Err(format!(
            "entry {:?} is not a regular file",
            manifest.entry()
        ));
    }
    Ok(())
}
