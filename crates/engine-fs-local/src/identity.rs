//! `EntryId` derivation.
//!
//! For a file or a directory the id is derived from the resolved path, so the
//! on-disk spelling — case included — decides it, and two spellings of one entry
//! share one id. `list` derives it from the canonical folder plus the enumerated
//! name; `stat` derives it from the canonical full path. Both end up hashing the
//! same string, which is what keeps their ids in agreement.
//!
//! For a link the final component is never resolved, so a link's id comes from
//! its own name and never from its target. The platform reports that name in
//! [`PlatformMeta::on_disk_name`](crate::spi::PlatformMeta) when it can read it
//! without following the link; a platform that cannot makes no claim, and the
//! caller's spelling is used instead.

use std::ffi::OsStr;
use std::path::Path;

// `EntryId`, `ProviderId`, `VfsPath`, `EngineError`, and `Result` come
// from engine-core.
use engine_core::{EngineError, EntryId, ProviderId, Result, VfsPath};

/// Derives the id of the entry called `name` inside `canonical_parent`.
///
/// `canonical_parent` must already have every symlink resolved. `name` is the
/// entry's own native name and is not resolved, even when the entry is a
/// symlink.
pub(crate) fn entry_id(
    provider: &ProviderId,
    canonical_parent: &Path,
    name: &OsStr,
) -> Result<EntryId> {
    entry_id_for_path(provider, &canonical_parent.join(name))
}

/// Derives the id of an entry that has no parent, such as a filesystem root.
///
/// `canonical_path` must already have every symlink resolved.
pub(crate) fn entry_id_for_path(provider: &ProviderId, canonical_path: &Path) -> Result<EntryId> {
    let path = VfsPath::new(provider.clone(), canonical_path)
        .map_err(|err| internal_from_path_error(&err))?;
    // `EntryId::from_canonical_path` requires a canonical *parent* and an
    // unresolved final component, which is exactly what the callers here pass:
    // `entry_id` resolves the parent and appends the entry's own name, and
    // `entry_id_for_path` receives an already-canonical root. That is what keeps
    // a symlink's id tied to the link rather than to its target.
    Ok(EntryId::from_canonical_path(&path))
}

/// A canonical path that `VfsPath` rejects means the platform broke its
/// contract (it returned a relative or escaping path), not that the caller
/// sent bad input.
fn internal_from_path_error(err: &EngineError) -> EngineError {
    EngineError::Internal {
        message: format!("platform returned a non-canonical path: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider() -> ProviderId {
        ProviderId::new("local")
    }

    #[test]
    fn id_is_stable_for_the_same_parent_and_name() {
        let parent = std::env::temp_dir();
        let a = entry_id(&provider(), &parent, OsStr::new("x")).unwrap();
        let b = entry_id(&provider(), &parent, OsStr::new("x")).unwrap();
        assert_eq!(a, b);
    }

    #[test]
    fn id_differs_by_name() {
        let parent = std::env::temp_dir();
        let a = entry_id(&provider(), &parent, OsStr::new("a")).unwrap();
        let b = entry_id(&provider(), &parent, OsStr::new("b")).unwrap();
        assert_ne!(a, b);
    }

    #[test]
    fn relative_parent_is_internal() {
        let err = entry_id(&provider(), Path::new("rel"), OsStr::new("x")).unwrap_err();
        assert!(matches!(err, EngineError::Internal { .. }), "{err:?}");
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_name_gets_an_id() {
        use std::os::unix::ffi::OsStrExt;
        let parent = std::env::temp_dir();
        let id = entry_id(&provider(), &parent, OsStr::from_bytes(b"bad\xffname")).unwrap();
        assert!(id.as_str().ends_with("626164ff6e616d65"));
    }

    /// Requirement 11.4: a symlink's id derives from the link's own name, not
    /// from its target.
    #[cfg(unix)]
    #[test]
    fn symlink_id_differs_from_target_id() {
        let dir = std::env::temp_dir().join(format!("efl-identity-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let guard = RemoveOnDrop(dir.clone());

        std::fs::write(dir.join("target"), b"x").unwrap();
        std::os::unix::fs::symlink("target", dir.join("link")).unwrap();

        let canonical_parent = std::fs::canonicalize(&dir).unwrap();
        // The link really does resolve to the target, so the ids below differ
        // only because the final component is not resolved.
        assert_eq!(
            std::fs::canonicalize(dir.join("link")).unwrap(),
            canonical_parent.join("target")
        );

        let target_id = entry_id(&provider(), &canonical_parent, OsStr::new("target")).unwrap();
        let link_id = entry_id(&provider(), &canonical_parent, OsStr::new("link")).unwrap();
        assert_ne!(link_id, target_id);

        drop(guard);
    }

    #[cfg(unix)]
    struct RemoveOnDrop(std::path::PathBuf);

    #[cfg(unix)]
    impl Drop for RemoveOnDrop {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
}
