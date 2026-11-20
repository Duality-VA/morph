//! `ls`: lists a real directory through `LocalFs<LinuxPlatform>`.
//!
//! Run it with
//!
//! ```text
//! cargo run -p engine-platform-linux --example ls -- /some/directory
//! ```
//!
//! Exit codes: `0` on success, `1` when listing fails or the path is malformed
//! (the typed error is printed), and `2` when no argument was given.
//!
//! On a non-Linux target the example still compiles, prints "Linux only", and
//! exits non-zero, because the crate itself is empty there.

#[cfg(target_os = "linux")]
mod linux {
    use std::path::Path;
    use std::process::ExitCode;
    use std::sync::Arc;

    use engine_core::{Entry, EntryKind, ListOptions, ProviderId, Result, Vfs, VfsPath};
    use engine_fs_local::provider::LocalFs;
    use engine_platform_linux::LinuxPlatform;

    #[tokio::main]
    pub(crate) async fn main() -> ExitCode {
        let mut arguments = std::env::args_os();
        let _program = arguments.next();
        let Some(argument) = arguments.next() else {
            eprintln!("usage: ls <directory>");
            return ExitCode::from(2);
        };

        // Make the argument absolute: `VfsPath` rejects a relative path,
        // because resolving one would depend on the process working directory.
        let absolute = match std::path::absolute(&argument) {
            Ok(path) => path,
            Err(err) => {
                eprintln!("ls: {}: {err}", Path::new(&argument).display());
                return ExitCode::from(1);
            }
        };
        let path = match VfsPath::new(ProviderId::new("local"), &absolute) {
            Ok(path) => path,
            Err(err) => {
                eprintln!("ls: {err}");
                return ExitCode::from(1);
            }
        };

        match entries(&path).await {
            Ok(mut entries) => {
                // Sorted for readability; neither the engine nor the platform
                // promises an order.
                entries.sort_by(|left, right| left.display_name.cmp(&right.display_name));
                for entry in &entries {
                    println!("{}", line(entry));
                }
                ExitCode::SUCCESS
            }
            Err(err) => {
                eprintln!("ls: {err}");
                ExitCode::from(1)
            }
        }
    }

    /// One line per entry: kind, size (or `-`), display name.
    fn line(entry: &Entry) -> String {
        // `EntryKind` is non-exhaustive, so an unknown future kind is "other".
        let kind = match entry.kind {
            EntryKind::File => "file",
            EntryKind::Directory => "dir",
            EntryKind::Symlink => "link",
            _ => "other",
        };
        let size = entry
            .size
            .map_or_else(|| "-".to_owned(), |size| size.to_string());
        format!("{kind:<5} {size:>12} {}", entry.display_name)
    }

    /// Every visible entry of `path`, paging to exhaustion.
    async fn entries(path: &VfsPath) -> Result<Vec<Entry>> {
        let provider = LocalFs::new(ProviderId::new("local"), Arc::new(LinuxPlatform::new()));
        let mut entries = Vec::new();
        let mut cursor = None;
        loop {
            let page = provider
                .list(
                    path,
                    ListOptions {
                        include_hidden: false,
                        follow_symlinks: false,
                        cursor: cursor.take(),
                        limit: None,
                    },
                )
                .await?;
            entries.extend(page.entries);
            cursor = page.next_cursor;
            if cursor.is_none() {
                return Ok(entries);
            }
        }
    }
}

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() -> std::process::ExitCode {
    eprintln!("engine-platform-linux: the ls example is Linux only");
    std::process::ExitCode::from(1)
}
