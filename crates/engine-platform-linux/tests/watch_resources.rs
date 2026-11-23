//! Requirement 17.7: one `#[test]`, its own test binary, so no other test's
//! watches or threads can perturb the counts.
//!
//! The test counts three things before and after opening three watches through
//! the provider: `anon_inode:inotify` and `anon_inode:[eventfd]` links in
//! `/proc/self/fd`, and `morph-watch` entries in `/proc/self/task/*/comm`.
//! After `close()` it polls for at most 5 s for all three counts to return to
//! the baseline; the eventfd count is what catches a waker that outlives its
//! watch.

#![cfg(target_os = "linux")]

use std::fs;
use std::sync::Arc;
use std::time::{Duration, Instant};

use engine_core::{ProviderId, Vfs, VfsPath, WatchOptions};
use engine_fs_local::provider::LocalFs;
use engine_platform_linux::LinuxPlatform;
use tempfile::TempDir;

/// How long the release may take (Requirement 17.5).
const RELEASE_LIMIT: Duration = Duration::from_secs(5);

/// How many inotify-links of this process are open.
fn inotify_fds() -> usize {
    let Ok(entries) = fs::read_dir("/proc/self/fd") else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            fs::read_link(entry.path())
                .map(|target| target == std::path::Path::new("anon_inode:inotify"))
                .unwrap_or(false)
        })
        .count()
}

/// How many eventfd links of this process are open.
fn eventfd_fds() -> usize {
    let Ok(entries) = fs::read_dir("/proc/self/fd") else {
        return 0;
    };
    entries
        .filter_map(Result::ok)
        .filter(|entry| {
            fs::read_link(entry.path())
                .map(|target| target == std::path::Path::new("anon_inode:[eventfd]"))
                .unwrap_or(false)
        })
        .count()
}

/// How many threads of this process are named `morph-watch`.
fn watch_threads() -> usize {
    let Ok(tasks) = fs::read_dir("/proc/self/task") else {
        return 0;
    };
    tasks
        .filter_map(Result::ok)
        .filter(|task| {
            fs::read_to_string(task.path().join("comm"))
                .map(|name| name.trim_end() == "morph-watch")
                .unwrap_or(false)
        })
        .count()
}

#[test]
fn three_watches_allocate_and_release_their_resources() {
    let baseline_fds = inotify_fds();
    let baseline_eventfds = eventfd_fds();
    let baseline_threads = watch_threads();

    let mut dirs = Vec::new();
    let mut paths = Vec::new();
    for index in 0..3 {
        let dir = TempDir::new().expect("temp dir");
        fs::write(dir.path().join(format!("f{index}")), b"x").expect("write");
        paths.push(
            VfsPath::new(ProviderId::new("local"), dir.path())
                .unwrap_or_else(|err| panic!("path rejected: {err}")),
        );
        dirs.push(dir);
    }

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .expect("runtime");
    let platform = Arc::new(LinuxPlatform::new());
    let fs = LocalFs::new(ProviderId::new("local"), platform);

    let mut handles = Vec::new();
    runtime.block_on(async {
        for path in &paths {
            let handle = fs
                .watch(path, WatchOptions::default())
                .await
                .expect("watch must open");
            handles.push(handle);
        }
    });

    // The thread is spawned before `watch` returns, and the inotify descriptor
    // is created during it, so a short wait is enough. Poll for the full 5 s
    // anyway, never deciding from one check.
    let deadline = Instant::now() + RELEASE_LIMIT;
    while inotify_fds() != baseline_fds + 3
        || eventfd_fds() != baseline_eventfds + 3
        || watch_threads() != baseline_threads + 3
    {
        assert!(
            Instant::now() < deadline,
            "expected {} inotify and {} eventfd descriptors and {} watch threads, got {} and {} and {}",
            baseline_fds + 3,
            baseline_eventfds + 3,
            baseline_threads + 3,
            inotify_fds(),
            eventfd_fds(),
            watch_threads()
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    for handle in &mut handles {
        handle.close();
    }

    let deadline = Instant::now() + RELEASE_LIMIT;
    loop {
        let fds = inotify_fds();
        let eventfds = eventfd_fds();
        let threads = watch_threads();
        if fds == baseline_fds && eventfds == baseline_eventfds && threads == baseline_threads {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "resources did not return to the baseline within {RELEASE_LIMIT:?}: \
             {fds} inotify descriptors (baseline {baseline_fds}), \
             {eventfds} eventfd descriptors (baseline {baseline_eventfds}), \
             {threads} watch threads (baseline {baseline_threads})"
        );
        std::thread::sleep(Duration::from_millis(10));
    }

    drop(handles);
    drop(dirs);
}
