//! Every Starter loads in the Plugin_Host and offers one view.

use std::path::Path;

use ai_host::tools::project::args::StarterArg;
use plugin_host::{LoadStatus, Runtime, RuntimeConfig};

fn write_starter(root: &Path, starter: StarterArg) {
    let directory = root.join(format!("starter-{}", starter.as_str()));
    std::fs::create_dir_all(directory.join("views")).expect("create starter directory");
    for (path, text) in morph::assistant::project::starters::files(starter).expect("a starter") {
        std::fs::write(directory.join(path), text).expect("write starter file");
    }
}

#[test]
fn every_starter_loads_with_one_view() {
    for starter in [
        StarterArg::Table,
        StarterArg::Tree,
        StarterArg::Grid,
        StarterArg::Cards,
        StarterArg::Blank,
        StarterArg::Projects,
    ] {
        let temp = tempfile::tempdir().expect("a temporary directory");
        let root = temp.path().to_path_buf();
        write_starter(&root, starter);
        let (runtime, _responses) = Runtime::start(RuntimeConfig {
            plugin_roots: vec![root],
            ..RuntimeConfig::default()
        });
        let info = runtime
            .plugins()
            .into_iter()
            .find(|info| info.id.as_str() == format!("starter-{}", starter.as_str()))
            .unwrap_or_else(|| panic!("{} did not load", starter.as_str()));
        assert_eq!(info.status, LoadStatus::Loaded, "{}", starter.as_str());
        let diagnostics = runtime.diagnostics(&info.id).expect("diagnostics");
        assert!(
            diagnostics
                .iter()
                .all(|diagnostic| !matches!(diagnostic.severity, plugin_host::Severity::Error)),
            "{} produced an error: {diagnostics:?}",
            starter.as_str()
        );
        let views: Vec<String> = runtime
            .views()
            .into_iter()
            .map(|view| view.address.as_str().to_owned())
            .collect();
        assert_eq!(views.len(), 1, "{}", starter.as_str());
    }
}

/// The git-specific product code lives only in the Starter package
/// (Requirement 48.11 as amended).
#[test]
fn no_rust_source_names_a_git_file() {
    fn scan(directory: &Path, hits: &mut Vec<String>) {
        for entry in std::fs::read_dir(directory).expect("a source directory") {
            let entry = entry.expect("an entry");
            let path = entry.path();
            if path.is_dir() {
                scan(&path, hits);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                let text = std::fs::read_to_string(&path).expect("a source file");
                for needle in ["packed-refs", "logs/HEAD", "DIRC"] {
                    if text.contains(needle) {
                        hits.push(format!("{}: {needle}", path.display()));
                    }
                }
            }
        }
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut hits = Vec::new();
    for crate_dir in std::fs::read_dir(root.join("crates")).expect("the crates folder") {
        let crate_dir = crate_dir.expect("a crate");
        let src = crate_dir.path().join("src");
        if src.is_dir() {
            scan(&src, &mut hits);
        }
    }
    assert!(hits.is_empty(), "git file names in product code: {hits:?}");
}
