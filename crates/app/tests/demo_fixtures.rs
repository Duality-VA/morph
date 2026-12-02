//! The demo fixture generator is deterministic and matches what is committed.
//!
//! Requirement 38.8: the generator runs real git plumbing only to build test
//! data. When git is absent, only the `projects-src/` comparison is skipped.

mod generator {
    include!("../examples/demo_fixtures.rs");
}

use std::path::{Path, PathBuf};

fn demo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/fixtures/demo")
}

fn files(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("an entry").path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

#[test]
fn the_generator_reproduces_the_committed_fixtures() {
    let temporary = tempfile::tempdir().expect("a temporary folder");
    // A missing git stops after bills, office and games; the projects-src
    // comparison is skipped in that case.
    let _ = generator::generate(temporary.path());
    let generated = temporary.path();
    for folder in ["bills", "office", "games"] {
        compare_tree(&demo_root().join(folder), &generated.join(folder));
    }
    if generated.join("projects-src").is_dir() {
        compare_tree(
            &demo_root().join("projects-src"),
            &generated.join("projects-src"),
        );
    } else {
        eprintln!("skipping projects-src: git is not available to the generator");
    }
}

fn compare_tree(committed: &Path, generated: &Path) {
    let mut expected = Vec::new();
    files(committed, &mut expected);
    expected.sort();
    let mut actual = Vec::new();
    files(generated, &mut actual);
    actual.sort();
    assert_eq!(
        expected
            .iter()
            .map(|path| path.strip_prefix(committed).expect("under the root"))
            .collect::<Vec<_>>(),
        actual
            .iter()
            .map(|path| path.strip_prefix(generated).expect("under the root"))
            .collect::<Vec<_>>(),
        "the generator changed the file list of {}",
        committed.display()
    );
    for (expected_path, actual_path) in expected.iter().zip(&actual) {
        let expected_bytes = std::fs::read(expected_path).expect("a committed fixture");
        let actual_bytes = std::fs::read(actual_path).expect("a generated fixture");
        assert_eq!(
            expected_bytes,
            actual_bytes,
            "{} differs; re-run `cargo run -p morph --example demo_fixtures`",
            expected_path.display()
        );
    }
}
