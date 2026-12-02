//! Names for the numeric user and group ids that `stat` reports.
//!
//! The names come from `/etc/passwd` and `/etc/group`, read once per process.
//! An id with no line there, as on a machine that resolves users through LDAP
//! or another directory service, is shown as its number, which is still
//! correct and is what `ls -n` prints.

use std::collections::HashMap;
use std::sync::OnceLock;

/// The id-to-name maps of one process.
struct Names {
    users: HashMap<u32, String>,
    groups: HashMap<u32, String>,
}

fn names() -> &'static Names {
    static NAMES: OnceLock<Names> = OnceLock::new();
    NAMES.get_or_init(|| Names {
        users: read_ids("/etc/passwd"),
        groups: read_ids("/etc/group"),
    })
}

/// Reads a `name:password:id:...` file. A missing or unreadable file gives an
/// empty map. When an id repeats, the first line wins, as it does for `getpwuid`.
fn read_ids(path: &str) -> HashMap<u32, String> {
    std::fs::read_to_string(path)
        .map(|text| parse_ids(&text))
        .unwrap_or_default()
}

/// Parses the text of a passwd-style file into id → name.
pub(crate) fn parse_ids(text: &str) -> HashMap<u32, String> {
    let mut ids = HashMap::new();
    for line in text.lines() {
        if line.starts_with('#') {
            continue;
        }
        let mut fields = line.split(':');
        let (Some(name), Some(_), Some(id)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        if let (false, Ok(id)) = (name.is_empty(), id.parse::<u32>()) {
            ids.entry(id).or_insert_with(|| name.to_owned());
        }
    }
    ids
}

/// The name of user `uid`, or the number when no name is known.
pub(crate) fn user_name(uid: u32) -> String {
    names()
        .users
        .get(&uid)
        .cloned()
        .unwrap_or_else(|| uid.to_string())
}

/// The name of group `gid`, or the number when no name is known.
pub(crate) fn group_name(gid: u32) -> String {
    names()
        .groups
        .get(&gid)
        .cloned()
        .unwrap_or_else(|| gid.to_string())
}
