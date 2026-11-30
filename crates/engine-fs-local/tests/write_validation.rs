//! Property 38: write validation precedes platform effects.
//!
//! Feature: ai-panel, Property 38: Write validation precedes platform effects
//! **Validates: Requirements 25.4**

use std::sync::{Arc, OnceLock};

use engine_core::{EngineError, NameRule, ProviderId, Vfs, VfsPath, WriteMode};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::testing::{CountingPlatform, FakePlatform, PlatformOp, RecordedCall};
use proptest::prelude::*;
use tokio::runtime::{Builder, Runtime};

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .expect("tokio runtime must build for property tests")
    })
}

fn local() -> ProviderId {
    ProviderId::new("local")
}

fn dir_path() -> VfsPath {
    VfsPath::new(local(), FakePlatform::path("d")).expect("fake paths are absolute")
}

/// A name every platform refuses, with the rule it breaks.
fn invalid_name() -> impl Strategy<Value = (&'static str, NameRule)> {
    prop_oneof![
        Just(("", NameRule::Empty)),
        Just(("a/b", NameRule::Separator)),
        Just(("a\0b", NameRule::Nul)),
        Just((".", NameRule::DotOrDotDot)),
        Just(("..", NameRule::DotOrDotDot)),
    ]
}

type Observed = CountingPlatform<FakePlatform>;

fn provider() -> (LocalFs<Observed>, Arc<Observed>) {
    let platform = Arc::new(CountingPlatform::new(
        FakePlatform::builder().dir("d").build(),
    ));
    let fs = LocalFs::new(local(), Arc::clone(&platform));
    (fs, platform)
}

/// Every call with a filesystem effect, excluding the pure name query.
fn effectful_calls(platform: &Observed) -> Vec<RecordedCall> {
    platform
        .calls()
        .into_iter()
        .filter(|call| call.op != PlatformOp::ValidateName)
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn invalid_names_have_no_platform_effect((name, rule) in invalid_name()) {
        let (fs, platform) = provider();

        let result = runtime().block_on(fs.write_file(&dir_path(), name, b"bytes", WriteMode::CreateNew));

        match result {
            Err(EngineError::InvalidName { name: rejected, reason }) => {
                prop_assert_eq!(rejected, name.to_owned());
                prop_assert_eq!(reason, rule);
            }
            other => prop_assert!(false, "expected InvalidName, got {other:?}"),
        }
        let effects = effectful_calls(&platform);
        prop_assert!(effects.is_empty(), "unexpected platform effects: {effects:?}");
    }
}

/// The 1 MiB + 1 vector is validated before any platform effect.
#[test]
fn oversized_writes_have_no_platform_effect() {
    let (fs, platform) = provider();
    let bytes = vec![0u8; (1024 * 1024) + 1];

    let result =
        runtime().block_on(fs.write_file(&dir_path(), "large", &bytes, WriteMode::CreateNew));

    match result {
        Err(EngineError::TooLarge {
            operation,
            limit,
            actual,
        }) => {
            assert_eq!(operation, "write_file");
            assert_eq!(limit, 1024 * 1024);
            assert_eq!(actual, (1024 * 1024) + 1);
        }
        other => panic!("expected TooLarge, got {other:?}"),
    }
    let effects = effectful_calls(&platform);
    assert!(
        effects.is_empty(),
        "unexpected platform effects: {effects:?}"
    );
}
