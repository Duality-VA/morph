//! Property 37: `CreateNew` writes exactly once or changes nothing.
//!
//! Feature: ai-panel, Property 37: CreateNew writes exactly once or changes
//! nothing
//! **Validates: Requirements 25.2**

use std::sync::{Arc, OnceLock};

use engine_core::{EngineError, EntryKind, ProviderId, ReadOptions, Vfs, VfsPath, WriteMode};
use engine_fs_local::provider::LocalFs;
use engine_fs_local::testing::FakePlatform;
use proptest::prelude::*;
use tokio::runtime::{Builder, Runtime};

fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        Builder::new_multi_thread()
            .worker_threads(2)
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

/// What already sits at the target name.
#[derive(Debug, Clone, Copy)]
enum Occupied {
    Nothing,
    File,
    Folder,
    Link,
}

fn occupied() -> impl Strategy<Value = Occupied> {
    prop_oneof![
        Just(Occupied::Nothing),
        Just(Occupied::File),
        Just(Occupied::Folder),
        Just(Occupied::Link),
    ]
}

/// The names in `d`, sorted.
fn names(fs: &LocalFs<FakePlatform>) -> Vec<String> {
    runtime()
        .block_on(fs.list(
            &dir_path(),
            engine_core::ListOptions {
                include_hidden: true,
                follow_symlinks: false,
                cursor: None,
                limit: None,
            },
        ))
        .expect("listing the fake directory")
        .entries
        .into_iter()
        .map(|entry| entry.display_name)
        .collect()
}

fn read(fs: &LocalFs<FakePlatform>, path: &VfsPath) -> Vec<u8> {
    runtime()
        .block_on(fs.read(
            path,
            ReadOptions {
                offset: 0,
                max_bytes: 2 * 1024 * 1024,
            },
        ))
        .expect("reading a fake file")
        .bytes
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    #[test]
    fn create_new_writes_once_or_changes_nothing(
        bytes in prop::collection::vec(any::<u8>(), 0..=4096),
        existing in occupied(),
    ) {
        let builder = FakePlatform::builder().dir("d");
        let builder = match existing {
            Occupied::Nothing => builder,
            Occupied::File => builder.file("d/target", b"initial"),
            Occupied::Folder => builder.dir("d/target"),
            Occupied::Link => builder.file("d/other", b"linked").symlink("d/target", "d/other"),
        };
        let fs = LocalFs::new(local(), Arc::new(builder.build()));
        let dir = dir_path();
        let target = dir.join("target").expect("the target name is valid");
        let before_names = names(&fs);

        let result = runtime().block_on(fs.write_file(&dir, "target", &bytes, WriteMode::CreateNew));

        match existing {
            Occupied::Nothing => {
                let entry = result.expect("CreateNew on an absent name must succeed");
                prop_assert_eq!(entry.path.clone(), target.clone());
                prop_assert_eq!(entry.display_name.as_str(), "target");
                prop_assert_eq!(entry.kind, EntryKind::File);
                prop_assert_eq!(entry.size, Some(bytes.len() as u64));
                prop_assert_eq!(read(&fs, &target), bytes);
                prop_assert_eq!(names(&fs), vec!["target".to_owned()]);
            }
            Occupied::File => {
                let refused = matches!(result, Err(EngineError::AlreadyExists { .. }));
                prop_assert!(refused);
                prop_assert_eq!(read(&fs, &target), b"initial".to_vec());
                prop_assert_eq!(names(&fs), before_names);
            }
            Occupied::Folder => {
                let refused = matches!(result, Err(EngineError::AlreadyExists { .. }));
                prop_assert!(refused);
                prop_assert_eq!(names(&fs), before_names);
            }
            Occupied::Link => {
                let refused = matches!(result, Err(EngineError::AlreadyExists { .. }));
                prop_assert!(refused);
                // The link is still a link and its target is untouched.
                let entry = runtime().block_on(fs.stat(&target)).expect("stat the link");
                prop_assert_eq!(entry.kind, EntryKind::Symlink);
                prop_assert_eq!(
                    read(&fs, &dir.join("other").expect("the linked name")),
                    b"linked".to_vec()
                );
                prop_assert_eq!(names(&fs), before_names);
            }
        }
    }
}
