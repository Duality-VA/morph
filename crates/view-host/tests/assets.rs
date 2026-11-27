//! Asset-presence tests: embedded palettes, icon manifest and licences.

use std::collections::BTreeSet;
use std::path::Path;

use view_host::assets::{Assets, icon_bytes};
use view_model::icon::IconName;

const MANIFEST: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../assets/icons/manifest.toml"
));

#[test]
fn every_icon_name_has_a_cached_handle() {
    let assets = Assets::load().expect("assets load");
    for icon in IconName::ALL {
        let handle = assets.icon_handle(icon);
        assert_eq!(handle, assets.icon_handle(icon), "{}", icon.as_str());
    }
}

#[test]
fn bundled_palettes_parse() {
    let assets = Assets::load().expect("both bundled palettes parse");
    assert_eq!(
        assets
            .light
            .get(view_model::tokens::ColorToken::Background)
            .to_hex(),
        "#FFFFFF"
    );
    assert_eq!(
        assets
            .dark
            .get(view_model::tokens::ColorToken::Background)
            .to_hex(),
        "#17191C"
    );
}

#[test]
fn manifest_names_every_icon_and_records_the_version() {
    let manifest: toml::Table = toml::from_str(MANIFEST).expect("manifest is TOML");
    assert_eq!(
        manifest.get("version").and_then(toml::Value::as_str),
        Some("3.53.0")
    );

    let icons = manifest
        .get("icons")
        .and_then(toml::Value::as_table)
        .expect("manifest has an [icons] table");
    let manifest_names = icons.keys().map(String::as_str).collect::<BTreeSet<_>>();
    let expected = IconName::ALL
        .into_iter()
        .map(IconName::as_str)
        .collect::<BTreeSet<_>>();

    assert_eq!(manifest_names, expected);
}

#[test]
fn every_icon_file_and_licence_exists() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");

    for icon in IconName::ALL {
        let path = root.join(format!("assets/icons/{}.svg", icon.as_str()));
        assert!(path.is_file(), "{} is missing", path.display());
        assert!(!icon_bytes(icon).is_empty(), "{} is empty", icon.as_str());
    }

    for path in ["assets/fonts/Inter/OFL.txt", "assets/icons/LICENSE"] {
        let path = root.join(path);
        assert!(path.is_file(), "{} is missing", path.display());
    }
}
