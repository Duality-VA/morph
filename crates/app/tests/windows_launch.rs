//! The Windows `.cmd` launch path (Requirement 49.6).
//!
//! Each launch either delivers the exact path or is refused as unsafe, and no
//! other command runs. This test only compiles and runs on Windows.

#![cfg(windows)]

use std::ffi::OsString;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use morph::open_with::{LaunchError, Launcher, SystemLauncher};

fn write_launcher(directory: &std::path::Path) -> PathBuf {
    let script = directory.join("capture.cmd");
    std::fs::write(&script, "@echo off\r\n>\"%~dp0seen.txt\" echo %~1\r\n")
        .expect("the launcher script");
    script
}

#[test]
fn a_cmd_launcher_delivers_the_path_or_refuses_it_safely() {
    let directory = tempfile::tempdir().expect("a temporary directory");
    let program = write_launcher(directory.path());
    let runtime = tokio::runtime::Runtime::new().expect("a runtime");
    let _guard = runtime.enter();
    let launcher = SystemLauncher;
    for name in [
        "plain.txt",
        "with space.txt",
        "amp & and caret ^ and percent %.txt",
        "quote \" and pipe |.txt",
    ] {
        let _ = std::fs::remove_file(directory.path().join("seen.txt"));
        let path = directory.path().join(name);
        let argument = OsString::from(path.as_os_str());
        match launcher.start(&program, &argument) {
            Err(LaunchError::Unsafe) => continue,
            Err(error) => panic!("{name}: unexpected launch error {error}"),
            Ok(()) => {}
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline && !directory.path().join("seen.txt").exists() {
            std::thread::sleep(Duration::from_millis(20));
        }
        let seen = std::fs::read_to_string(directory.path().join("seen.txt"))
            .unwrap_or_else(|_| panic!("{name}: the launcher did not run"));
        assert!(
            seen.trim().ends_with(name),
            "{name}: the launcher saw {seen:?}"
        );
    }
}
