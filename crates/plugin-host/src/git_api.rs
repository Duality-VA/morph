//! The Lua `git` namespace, backed only by git's own files.
//!
//! `git.status(folder_id)` reads `.git/HEAD`, refs, packed-refs, logs/HEAD and
//! the index through `fs` and `hash`. No git program runs, so a view can ask
//! for the open project's state in `init` without a shell or a subprocess.

use mlua::{Lua, Table};

const SOURCE: &str = include_str!("git_api.lua");

/// Installs the locked `git` table.
pub(crate) fn install(lua: &Lua) -> mlua::Result<()> {
    let git: Table = lua.load(SOURCE).set_name("git").eval()?;
    lua.globals().set("git", git)
}
