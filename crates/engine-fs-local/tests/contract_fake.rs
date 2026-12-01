//! Runs the contract suite against `FakePlatform`.
//!
//! The fake has every capability, so no case may be skipped.

use engine_fs_local::testing::{
    Capabilities, FakePlatform, Fault, Fixture, FixtureChange, FixtureEnv, FixtureFactory,
    FixtureNode, run_contract_suite,
};

/// Builds each fixture as an in-memory `FakePlatform` tree rooted at
/// `FakePlatform::root()`.
struct FakeFactory;

impl FixtureFactory for FakeFactory {
    type Platform = FakePlatform;

    fn build(&self, fixture: &Fixture) -> FixtureEnv<FakePlatform> {
        let mut builder = FakePlatform::builder();
        for node in fixture.nodes() {
            builder = match node {
                FixtureNode::Dir { path } => builder.dir(path),
                FixtureNode::File {
                    path,
                    bytes,
                    hidden,
                } => {
                    let builder = builder.file(path, bytes);
                    if *hidden {
                        builder.hidden(path)
                    } else {
                        builder
                    }
                }
                FixtureNode::Symlink { path, target } => builder.symlink(path, target),
                FixtureNode::Denied { path } => builder.deny(path),
                FixtureNode::Special { path } => builder.special(path),
                FixtureNode::ReadOnlyFile { path, bytes } => {
                    builder.file(path, bytes).readonly(path)
                }
                FixtureNode::OtherDevice { path } => builder.device(path),
                FixtureNode::RawName { dir, stem, bytes } => {
                    builder.file(dir.join(Fixture::raw_name(stem)), bytes)
                }
            };
        }
        for (path, space) in fixture.volumes() {
            builder = builder.volume(path, space.total, space.available);
        }
        FixtureEnv::new(builder.build(), FakePlatform::root())
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities::all()
    }

    fn supports_disk_space(&self) -> bool {
        true
    }

    fn apply(&self, env: &FixtureEnv<FakePlatform>, change: &FixtureChange) -> Result<(), String> {
        env.platform().apply(change).map_err(|err| err.to_string())
    }

    fn inject_fault(&self, env: &FixtureEnv<FakePlatform>, fault: Fault) -> Result<(), String> {
        env.platform().inject_fault(fault);
        Ok(())
    }
}

#[test]
fn contract_suite_passes_against_the_fake_with_no_skips() {
    let report = run_contract_suite(&FakeFactory);
    assert!(
        report.skipped.is_empty(),
        "skipped cases: {:?}",
        report.skipped
    );
    assert!(!report.passed.is_empty(), "the suite ran no cases");
}
