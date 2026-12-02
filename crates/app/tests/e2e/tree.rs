//! Tree expansion.
//!
//! Requirements 13.2, 13.3, 13.4, 13.5, 13.6.

use engine_core::RootKind;
use engine_fs_local::testing::{FakePlatform, FixtureChange};
use morph::message::Msg;
use plugin_host::SessionId as HostSessionId;
use view_host::template::TemplateMessage;
use view_model::action::SessionId as StoreSessionId;

use crate::support::driver::HeadlessDriver;
use crate::support::{fixtures, host_id, store_id};

/// A Home folder with a folder holding a file and a nested folder, and one
/// empty folder.
fn platform() -> FakePlatform {
    FakePlatform::builder()
        .dir("home")
        .file("home/tree/child.txt", b"child")
        .dir("home/tree/nested")
        .file("home/tree/nested/deep.txt", b"deep")
        .dir("home/empty")
        .add_root("home", None, RootKind::Home)
        .build()
}

fn driver() -> HeadlessDriver {
    let mut driver =
        HeadlessDriver::over_platform(platform(), vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());
    driver
}

/// Toggles the chevron of the store entry with this name.
fn toggle(driver: &mut HeadlessDriver, id: &StoreSessionId) {
    driver.send(Msg::Template(TemplateMessage::ChevronToggled(id.clone())));
}

/// Expands the folder with this display name.
fn expand(driver: &mut HeadlessDriver, name: &str) {
    let id = store_id(driver, name).unwrap_or_else(|| panic!("no row named {name}"));
    toggle(driver, &id);
}

/// The Shell_Entry_List Session_Id of a child of `folder`.
fn child_id(driver: &HeadlessDriver, folder: &HostSessionId, name: &str) -> Option<HostSessionId> {
    driver
        .state()
        .entries
        .children
        .iter()
        .find(|(id, _)| id == folder)
        .and_then(|(_, children)| {
            children
                .iter()
                .find(|(_, entry)| entry.display_name == name)
                .map(|(id, _)| id.clone())
        })
}

/// The stored children of `folder` as display names.
fn stored(driver: &HeadlessDriver, folder: &HostSessionId) -> Option<Vec<String>> {
    driver
        .state()
        .store
        .children(&StoreSessionId::from(folder.clone()))
        .map(|children| {
            let mut names: Vec<String> = children.iter().map(|entry| entry.name.clone()).collect();
            names.sort();
            names
        })
}

/// The runtime diagnostics' messages.
fn warnings(driver: &HeadlessDriver) -> Vec<String> {
    driver
        .state()
        .plugin
        .as_ref()
        .expect("the runtime")
        .runtime_diagnostics()
        .into_iter()
        .map(|diagnostic| diagnostic.message)
        .collect()
}

/// An expanded folder's children are stored and a collapse of its parent drops
/// them all (Requirement 13.4).
#[test]
fn a_collapse_drops_nested_children() {
    let mut driver = driver();
    expand(&mut driver, "tree");

    let tree = host_id(&driver, "tree").expect("the folder is listed");
    let nested = child_id(&driver, &tree, "nested").expect("nested was listed");
    toggle(&mut driver, &StoreSessionId::from(nested.clone()));

    assert_eq!(
        stored(&driver, &tree),
        Some(vec!["child.txt".to_owned(), "nested".to_owned()])
    );
    assert_eq!(stored(&driver, &nested), Some(vec!["deep.txt".to_owned()]));

    toggle(&mut driver, &StoreSessionId::from(tree.clone()));

    assert_eq!(
        stored(&driver, &tree),
        None,
        "the folder's children are gone"
    );
    assert_eq!(
        stored(&driver, &nested),
        None,
        "the nested children are gone"
    );
    assert!(!driver.state().expanded.contains(&tree));
    assert!(!driver.state().expanded.contains(&nested));
}

/// A collapse the host refuses still drops the children and files one Warning
/// (Requirement 13.4).
#[test]
fn a_refused_collapse_still_drops_the_children() {
    let mut driver = driver();
    expand(&mut driver, "empty");

    let empty = host_id(&driver, "empty").expect("the folder is listed");
    // The host holds no children key for a folder expanded while it was
    // empty, so the Shell is the only side holding rows.
    assert_eq!(stored(&driver, &empty), None);
    driver.state_mut().store.set_children(
        StoreSessionId::from(empty.clone()),
        vec![view_host::template::FixtureStore::file("seed", "seed.txt")],
    );

    toggle(&mut driver, &StoreSessionId::from(empty.clone()));

    assert_eq!(stored(&driver, &empty), None, "the children were dropped");
    assert!(!driver.state().expanded.contains(&empty));
    assert!(
        warnings(&driver)
            .iter()
            .any(|message| message.contains("could not be collapsed")),
        "the refusal is a Warning: {:?}",
        warnings(&driver)
    );
}

/// A page the host refuses because the folder is more than 16 levels deep
/// files one Warning naming it, and every other row keeps its children
/// (Requirement 13.3).
#[test]
fn the_sixteenth_level_is_refused_with_one_warning() {
    let mut builder = FakePlatform::builder().dir("home");
    let mut path = String::from("home");
    for level in 0..16 {
        path = format!("{path}/l{level}");
        builder = builder.dir(&path);
    }
    builder = builder.file(
        "home/l0/l1/l2/l3/l4/l5/l6/l7/l8/l9/l10/l11/l12/l13/l14/l15/leaf.txt",
        b"leaf",
    );
    let platform = builder.add_root("home", None, RootKind::Home).build();
    let mut driver =
        HeadlessDriver::over_platform(platform, vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());

    // The template expands rows to depth 15, which lists the folder at model
    // depth 16 as a child.
    let mut previous = host_id(&driver, "l0").expect("l0 is listed");
    toggle(&mut driver, &StoreSessionId::from(previous.clone()));
    for level in 0..14 {
        let next = child_id(&driver, &previous, &format!("l{}", level + 1))
            .unwrap_or_else(|| panic!("l{} was not listed", level + 1));
        toggle(&mut driver, &StoreSessionId::from(next.clone()));
        assert!(
            stored(&driver, &next).is_some(),
            "l{} keeps its children",
            level + 1
        );
        previous = next;
    }

    let (deepest, deepest_path) = driver
        .state()
        .entries
        .children
        .iter()
        .find(|(id, _)| id == &previous)
        .and_then(|(_, children)| {
            children
                .iter()
                .find(|(_, entry)| entry.display_name == "l15")
                .map(|(id, entry)| (id.clone(), entry.path.clone()))
        })
        .expect("l15 was listed at model depth 16");

    let leaf = engine_core::Entry {
        id: engine_core::EntryId::new(deepest_path.display()),
        path: deepest_path
            .join("leaf.txt")
            .expect("the leaf is below the deepest folder"),
        display_name: "leaf.txt".to_owned(),
        kind: engine_core::EntryKind::File,
        size: None,
        modified_at: None,
        created_at: None,
        accessed_at: None,
        readonly: false,
        hidden: false,
        symlink_target: None,
        details: Default::default(),
    };
    let generation = driver.state().load_generation;
    let page = engine_core::DirectoryPage {
        path: deepest_path.clone(),
        entries: vec![leaf],
        next_cursor: None,
    };
    driver.send(Msg::Reply(morph::message::Reply::ChildListed {
        generation,
        dir: deepest.clone(),
        path: deepest_path,
        reopen: false,
        result: Ok(page),
    }));

    let warnings = warnings(&driver);
    assert_eq!(
        warnings
            .iter()
            .filter(|message| message.contains("could not be expanded"))
            .count(),
        1,
        "exactly one Warning: {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|message| message.contains("l15") && message.contains("16 levels")),
        "the Warning names the folder and the reason: {warnings:?}"
    );
    assert_eq!(
        stored(&driver, &deepest),
        None,
        "the refused page was dropped"
    );
    assert!(
        stored(&driver, &previous).is_some(),
        "the parent keeps its children"
    );
}

/// A listing failure files one Warning naming the folder
/// (Requirement 13.2).
#[test]
fn a_failed_child_listing_files_one_warning() {
    let platform = FakePlatform::builder()
        .dir("home")
        .file("home/tree/child.txt", b"child")
        .dir("home/tree/nested")
        .file("home/tree/nested/deep.txt", b"deep")
        .deny("home/tree")
        .add_root("home", None, RootKind::Home)
        .build();
    let mut driver =
        HeadlessDriver::over_platform(platform, vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());

    let tree = host_id(&driver, "tree").expect("the folder is listed");
    toggle(&mut driver, &StoreSessionId::from(tree.clone()));

    let warnings = warnings(&driver);
    assert!(
        warnings
            .iter()
            .any(|message| message.contains("tree") && message.contains("could not be expanded")),
        "the failure is a Warning naming the folder: {warnings:?}"
    );
    assert!(
        host_id(&driver, "tree").is_some(),
        "every other row is unchanged"
    );
}

/// A removed expanded folder loses its children (Requirement 13.5).
#[test]
fn a_removed_expanded_folder_loses_its_children() {
    let mut driver = driver();
    expand(&mut driver, "tree");
    let tree = host_id(&driver, "tree").expect("the folder is listed");
    assert!(stored(&driver, &tree).is_some());

    driver.apply(&FixtureChange::Remove {
        path: "home/tree".into(),
    });
    driver.wait_for_watch_events(1);

    assert_eq!(stored(&driver, &tree), None);
    assert!(!driver.state().expanded.contains(&tree));
    assert!(
        host_id(&driver, "tree").is_none(),
        "the entry itself is gone"
    );
}

/// A renamed expanded folder keeps its children under the new id
/// (Requirement 13.6).
#[test]
fn a_renamed_expanded_folder_keeps_its_children() {
    let mut driver = driver();
    expand(&mut driver, "tree");
    let tree = host_id(&driver, "tree").expect("the folder is listed");
    assert!(stored(&driver, &tree).is_some());

    driver.apply(&FixtureChange::Rename {
        from: "home/tree".into(),
        to: "home/moved".into(),
    });
    driver.wait_for_watch_events(1);

    let moved = host_id(&driver, "moved").expect("the folder is listed under its new name");
    assert_ne!(moved, tree, "the host issued a new Session_Id");
    assert_eq!(
        stored(&driver, &moved),
        Some(vec!["child.txt".to_owned(), "nested".to_owned()])
    );
    assert_eq!(stored(&driver, &tree), None, "the old id lost its children");
    assert!(driver.state().expanded.contains(&moved));
    assert!(!driver.state().expanded.contains(&tree));

    let template = driver.state().template.as_ref().expect("the template");
    assert!(
        template.expanded().contains(&StoreSessionId::from(moved)),
        "the template stays expanded under the new id"
    );
}

/// A folder whose listing fails is not left expanded, so the next chevron press
/// lists it again instead of being a silent no-op (Requirement 13.2).
#[test]
fn a_folder_that_cannot_be_listed_is_not_left_expanded() {
    let platform = FakePlatform::builder()
        .dir("home")
        .dir("home/tree")
        .file("home/tree/child.txt", b"child")
        .deny("home/tree")
        .add_root("home", None, RootKind::Home)
        .build();
    let mut driver =
        HeadlessDriver::over_platform(platform, vec![fixtures::tree_root()]).expect("a driver");
    driver.boot();
    driver.wait_until(|state| state.template.is_some());

    expand(&mut driver, "tree");

    let folder = host_id(&driver, "tree").expect("the folder is listed");
    assert!(
        !driver.state().expanded.contains(&folder),
        "the failed expansion is not remembered"
    );
    assert_eq!(stored(&driver, &folder), None, "no children were stored");
    assert!(
        warnings(&driver)
            .iter()
            .any(|message| message.contains("could not be expanded")),
        "the failure is filed as a warning: {:?}",
        warnings(&driver)
    );
}
