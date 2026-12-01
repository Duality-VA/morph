//! The Engine side of the Shell's assistant tools: inline-code link
//! resolution. The read tools live in `read_tools` and are re-exported here.
//!
//! A link is only marked resolved when a fresh `stat` finds it inside the scope
//! (Requirements 15.2, 15.8-15.12).

use std::sync::Arc;

use ai_host::tools::read;
use engine_core::{Vfs, VfsPath};

pub use super::read_tools::read_tool;

/// The inline code spans that resolve to an entry inside `scope`.
pub async fn resolve_links(vfs: &Arc<dyn Vfs>, scope: &VfsPath, texts: &[String]) -> Vec<String> {
    let mut resolved = Vec::new();
    for text in texts {
        let Ok(path) = read::resolve(scope, Some(text)) else {
            continue;
        };
        if !path.is_within(scope) {
            continue;
        }
        if vfs.stat(&path).await.is_ok() {
            resolved.push(text.clone());
        }
    }
    resolved
}
