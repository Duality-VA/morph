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
