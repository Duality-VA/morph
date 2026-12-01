//! Lists a directory through `LocalFs`, or the roots when given no argument.
//!
//! The target is `ls_windows`, not `ls`: `engine-platform-linux` has its own
//! `ls` example, and two example targets with one name collide in `target/`.
//!
//! ```text
//! cargo run -p engine-platform-windows --example ls_windows
//! cargo run -p engine-platform-windows --example ls_windows -- C:\Users
//! ```
//!
//! Exists to prove the platform end to end: roots, listing, metadata and paging
//! all through the same `Vfs` contract the application uses.
//!
//! The crate is Windows-only, so on any other host this example compiles to a
//! stub that explains itself. That keeps `cargo check --all-targets` green on a
//! Linux host, which the story requires.

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    windows_impl::run()
}

#[cfg(not(windows))]
fn main() {
    eprintln!(
        "engine-platform-windows is a Windows-only crate; the ls example has nothing to do here."
    );
}

#[cfg(windows)]
mod windows_impl {
    use std::process::ExitCode;
    use std::sync::Arc;

    use engine_core::{EntryKind, ListOptions, ProviderId, RootKind, Vfs, VfsPath};
    use engine_fs_local::provider::LocalFs;
    use engine_platform_windows::WindowsPlatform;

    fn entry_kind(kind: EntryKind) -> &'static str {
        match kind {
            EntryKind::File => "file",
            EntryKind::Directory => "dir",
            EntryKind::Symlink => "link",
            _ => "other",
        }
    }

    fn root_kind(kind: RootKind) -> &'static str {
        match kind {
            RootKind::Home => "home",
            RootKind::Filesystem => "fs",
            RootKind::Drive => "drive",
            RootKind::Removable => "removable",
            RootKind::Network => "network",
            _ => "other",
        }
    }

    pub(super) fn run() -> ExitCode {
        let runtime = match tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(error) => {
                eprintln!("cannot start the runtime: {error}");
                return ExitCode::FAILURE;
            }
        };

        let provider = ProviderId::new("windows");
        let fs = LocalFs::new(provider.clone(), Arc::new(WindowsPlatform::new()));

        match std::env::args().nth(1) {
            None => match runtime.block_on(fs.roots()) {
                Ok(roots) => {
                    for root in roots {
                        println!(
                            "{:<10} {:<24} {}",
                            root_kind(root.kind),
                            root.display_name,
                            root.path.display()
                        );
                    }
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("{error}");
                    ExitCode::FAILURE
                }
            },
            Some(path) => {
                let target = match VfsPath::new(provider, &path) {
                    Ok(path) => path,
                    Err(error) => {
                        eprintln!("{error}");
                        return ExitCode::FAILURE;
                    }
                };
                let options = ListOptions {
                    include_hidden: false,
                    follow_symlinks: false,
                    cursor: None,
                    limit: Some(500),
                };
                match runtime.block_on(fs.list(&target, options)) {
                    Ok(page) => {
                        let mut entries = page.entries;
                        entries.sort_by(|a, b| a.display_name.cmp(&b.display_name));
                        for entry in entries {
                            println!(
                                "{:<6} {:>12} {}",
                                entry_kind(entry.kind),
                                entry.size.map_or_else(String::new, |size| size.to_string()),
                                entry.display_name
                            );
                        }
                        if page.next_cursor.is_some() {
                            println!(
                                "… more entries in this directory: the listing is paged at 500"
                            );
                        }
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        eprintln!("{error}");
                        ExitCode::FAILURE
                    }
                }
            }
        }
    }
}
