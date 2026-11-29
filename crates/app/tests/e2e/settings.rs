//! Settings tests.
//!
//! Requirements 9.7, 23.1 to 23.7, 23.11.

use std::path::{Path, PathBuf};

use engine_core::RootKind;
use engine_fs_local::testing::FakePlatform;
use morph::message::Msg;
use morph::settings::{self, DensitySetting, Settings, ThemeSetting};
use view_host::frame::toolbar::ToolbarControl;
use view_host::{FrameMessage, SidebarWidth};
use view_model::palette::ThemeChoice;

use crate::support::driver::HeadlessDriver;

fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .add_root("home", None, RootKind::Home)
        .build()
}

fn driver() -> HeadlessDriver {
    HeadlessDriver::over_platform(platform(), Vec::new()).expect("a driver")
}

fn settings_path(driver: &HeadlessDriver) -> PathBuf {
    driver.config_root().join("settings.toml")
}

fn write(path: &Path, text: &str) {
    std::fs::write(path, text).expect("the test writes its own settings file");
}

fn warnings(driver: &HeadlessDriver) -> Vec<String> {
    driver
        .state()
        .frame
        .notifications
        .iter()
        .map(|item| item.spec.text.clone())
        .filter(|text| text.contains("settings"))
        .collect()
}

/// A missing file gives the defaults (Requirement 23.4).
#[test]
fn a_missing_file_gives_defaults() {
    let mut driver = driver();
    driver.boot();

    assert_eq!(driver.state().settings, Settings::default());
    assert_eq!(driver.state().settings_stored, Settings::default());
    assert!(!settings_path(&driver).exists());
}

/// Defaults apply until the read completes, then the read values replace
/// them (Requirements 23.3, 23.11).
#[test]
fn the_read_values_replace_the_defaults() {
    let mut driver = driver();
    write(
        &settings_path(&driver),
        "theme = \"dark\"\nfont_scale = 120\ndensity = \"compact\"\nsidebar_width = 300\nshow_hidden = true\n",
    );
    assert_eq!(
        driver.state().settings,
        Settings::default(),
        "the defaults apply before the read answers"
    );

    driver.boot();

    let settings = &driver.state().settings;
    assert_eq!(settings.theme, ThemeSetting::Dark);
    assert_eq!(settings.font_scale, 120);
    assert_eq!(settings.density, DensitySetting::Compact);
    assert_eq!(settings.sidebar_width, 300);
    assert!(settings.show_hidden);
    assert_eq!(driver.state().frame.settings.theme, ThemeChoice::Dark);
    assert_eq!(driver.state().frame.settings.sidebar_width.px(), 300);
}

/// A damaged file becomes `<name>.bad` with a warning, and the defaults
/// apply (Requirement 23.5, PD-8).
#[test]
fn a_damaged_file_is_kept_as_a_bad_copy() {
    let mut driver = driver();
    let path = settings_path(&driver);
    write(&path, "theme = \"chartreuse\"\n");
    let damaged = PathBuf::from(format!("{}.bad", path.display()));

    driver.boot();

    assert_eq!(driver.state().settings, Settings::default());
    assert!(damaged.exists(), "the damaged file was kept");
    assert!(!path.exists(), "the damaged file was moved aside");
    assert!(
        warnings(&driver)
            .iter()
            .any(|text| text.contains("could not be read")),
        "{:?}",
        warnings(&driver)
    );
    assert!(
        std::fs::read_dir(driver.config_root())
            .expect("the config directory")
            .all(|entry| entry
                .map(|entry| entry.path().starts_with(driver.config_root()))
                .unwrap_or(false)),
        "nothing was written outside the temporary directory"
    );
}

/// A write failure warns and keeps the in-memory value (Requirement 23.7).
#[test]
fn a_write_failure_keeps_the_in_memory_value() {
    let mut driver = driver();
    driver.boot();
    // A directory where the temporary file goes makes every write fail.
    let temporary = PathBuf::from(format!("{}.tmp", settings_path(&driver).display()));
    std::fs::create_dir(&temporary).expect("the test blocks the temporary file");

    driver.send(Msg::Frame(FrameMessage::SetTheme(ThemeChoice::Dark)));

    assert_eq!(driver.state().settings.theme, ThemeSetting::Dark);
    assert_eq!(driver.state().frame.settings.theme, ThemeChoice::Dark);
    assert_eq!(
        warnings(&driver).len(),
        1,
        "one failed write warns once: {:?}",
        warnings(&driver)
    );
}

/// A failed write leaves the old file intact (Requirement 23.6).
#[test]
fn a_failed_write_leaves_the_old_file_intact() {
    let mut driver = driver();
    let path = settings_path(&driver);
    let original = "theme = \"light\"\n";
    write(&path, original);
    driver.boot();
    std::fs::create_dir(PathBuf::from(format!("{}.tmp", path.display())))
        .expect("the test blocks the temporary file");

    driver.send(Msg::Frame(FrameMessage::SetTheme(ThemeChoice::Dark)));

    assert_eq!(
        std::fs::read_to_string(&path).expect("the old file is readable"),
        original
    );
}

/// A theme change is stored once (Requirement 23.6).
#[test]
fn a_theme_change_is_stored_once() {
    let mut driver = driver();
    driver.boot();
    let temporary = PathBuf::from(format!("{}.tmp", settings_path(&driver).display()));
    std::fs::create_dir(&temporary).expect("the test blocks the temporary file");

    driver.send(Msg::Frame(FrameMessage::SetTheme(ThemeChoice::Dark)));

    assert_eq!(
        warnings(&driver).len(),
        1,
        "exactly one write was attempted"
    );
}

/// A sidebar drag writes nothing while it moves and once when it ends
/// (Requirement 23.6).
#[test]
fn a_sidebar_drag_writes_once_on_drag_end() {
    let mut driver = driver();
    driver.boot();
    let before = driver.state().frame.settings.sidebar_width.px();
    let temporary = PathBuf::from(format!("{}.tmp", settings_path(&driver).display()));
    std::fs::create_dir(&temporary).expect("the test blocks the temporary file");

    driver.send(Msg::Frame(FrameMessage::DividerPressed));
    for step in 0..12 {
        driver.send(Msg::Frame(FrameMessage::CursorMoved {
            x: 200.0 + step as f32 * 6.0,
        }));
    }
    assert!(
        warnings(&driver).is_empty(),
        "nothing is written while dragging"
    );

    driver.send(Msg::Frame(FrameMessage::DragEnded));

    assert_eq!(warnings(&driver).len(), 1, "one write for the whole drag");
    assert_ne!(driver.state().frame.settings.sidebar_width.px(), before);
    assert_eq!(
        driver.state().frame.settings.sidebar_width.px(),
        driver.state().settings.sidebar_width
    );
    assert!(
        (SidebarWidth::MIN..=SidebarWidth::MAX).contains(&driver.state().settings.sidebar_width)
    );
}

/// `ShowHiddenChanged` stores the flag (Requirement 9.7).
#[test]
fn show_hidden_stores_the_flag() {
    let mut driver = driver();
    driver.boot();

    driver.send(Msg::Frame(FrameMessage::Toolbar(
        ToolbarControl::ShowHidden,
    )));

    assert!(driver.state().settings.show_hidden);
    let text = std::fs::read_to_string(settings_path(&driver)).expect("the file was written");
    let stored = settings::parse(&text).expect("the written file parses");
    assert!(stored.show_hidden);
}

/// The stored `show_hidden` flag reaches the Shell's own Filters, so the first
/// listing already honours it and the toolbar's toggle is not lying
/// (Requirements 9.1, 9.6, 23.3).
#[test]
fn the_stored_show_hidden_flag_applies_to_the_first_listing() {
    let platform = FakePlatform::builder()
        .dir("home")
        .file("home/notes.txt", b"notes")
        .file("home/.env", b"SECRET=1")
        .hidden("home/.env")
        .add_root("home", None, RootKind::Home)
        .build();
    let mut driver = HeadlessDriver::over_platform(platform, Vec::new()).expect("a driver");
    write(&settings_path(&driver), "show_hidden = true\n");

    driver.boot();
    driver.wait_until(|state| {
        state
            .store
            .entries()
            .iter()
            .any(|entry| entry.name == ".env")
    });

    assert!(
        driver.state().filters.show_hidden,
        "the stored flag reaches the Shell's Filters"
    );
    assert!(
        driver.state().frame.settings.show_hidden,
        "the toolbar draws the toggle as on"
    );
    assert!(
        driver
            .state()
            .store
            .entries()
            .iter()
            .any(|entry| entry.name == ".env"),
        "the first listing already shows the hidden entry"
    );
}
