//! Path and identity model.
//!
//! [`VfsPath`] is an opaque handle. The native representation stays private so
//! that non-UTF-8 names on Linux survive intact and so that a future virtual
//! provider can present a different internal shape without breaking callers.

use std::fmt;
use std::path::{Component, Path, PathBuf};

use crate::dto::ProviderId;
use crate::error::{EngineError, Result};

/// An opaque, provider-scoped handle to a location inside a provider's
/// namespace.
///
/// Invariants:
///
/// - The stored path is absolute and lexically normalised: no `.`, no `..`, no
///   duplicate separators, no trailing separator.
/// - The path never escapes the provider root.
/// - Equality and ordering are exact and case-sensitive, because the engine
///   does not know the underlying filesystem's case rules.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VfsPath {
    provider: ProviderId,
    inner: PathBuf,
}

impl VfsPath {
    /// Creates a handle from an absolute path.
    ///
    /// Relative input is rejected here: without a base there is nothing to
    /// resolve against, and guessing would make the result depend on the
    /// process working directory.
    pub fn new(provider: ProviderId, path: impl AsRef<Path>) -> Result<Self> {
        Self::resolve(provider, path, None)
    }

    /// Creates a handle, resolving `path` against `base` when it is relative.
    ///
    /// Normalisation is lexical: `.` is dropped, `..` pops the previous
    /// component, duplicate separators collapse, and a `..` that would leave
    /// the root is an error rather than a silent clamp.
    pub fn resolve(
        provider: ProviderId,
        path: impl AsRef<Path>,
        base: Option<&VfsPath>,
    ) -> Result<Self> {
        let input = path.as_ref();

        let joined = if input.is_absolute() {
            input.to_path_buf()
        } else {
            match base {
                Some(base) => base.inner.join(input),
                None => {
                    return Err(EngineError::invalid_path(
                        input.display(),
                        "relative path requires a base",
                    ))
                }
            }
        };

        let mut out = PathBuf::new();
        for component in joined.components() {
            match component {
                Component::Prefix(prefix) => out.push(prefix.as_os_str()),
                Component::RootDir => out.push(Component::RootDir.as_os_str()),
                Component::CurDir => {}
                Component::ParentDir => {
                    if !out.pop() {
                        return Err(EngineError::invalid_path(
                            input.display(),
                            "path escapes the provider root",
                        ));
                    }
                }
                Component::Normal(part) => out.push(part),
            }
        }

        if out.components().next().is_none() {
            return Err(EngineError::invalid_path(input.display(), "path is empty"));
        }

        Ok(Self { provider, inner: out })
    }

    /// The provider this path belongs to.
    pub fn provider(&self) -> &ProviderId {
        &self.provider
    }

    /// The native path, for implementations inside the engine only.
    pub fn as_path(&self) -> &Path {
        &self.inner
    }

    /// A lossy string for logs and presentation. Never parse it back.
    pub fn display(&self) -> String {
        self.inner.display().to_string()
    }

    /// Whether this handle points at a provider root.
    pub fn is_root(&self) -> bool {
        self.inner.parent().is_none()
    }

    /// Appends `name` to this path, normalising the result.
    pub fn join(&self, name: impl AsRef<Path>) -> Result<Self> {
        Self::resolve(self.provider.clone(), name, Some(self))
    }

    /// The containing directory, absent at the root.
    pub fn parent(&self) -> Option<Self> {
        self.inner.parent().map(|parent| Self {
            provider: self.provider.clone(),
            inner: parent.to_path_buf(),
        })
    }

    /// The final component, lossy, for presentation.
    pub fn file_name(&self) -> Option<String> {
        self.inner
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
    }

    /// Whether this path sits at or below `root` in the same provider.
    ///
    /// Providers use this to enforce that requests stay inside the opened
    /// session before touching the filesystem.
    pub fn is_within(&self, root: &VfsPath) -> bool {
        self.provider == root.provider && self.inner.starts_with(&root.inner)
    }
}

impl fmt::Display for VfsPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.display())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider() -> ProviderId {
        ProviderId::new("local")
    }

    fn base() -> VfsPath {
        VfsPath::new(provider(), std::env::temp_dir()).expect("temp dir is absolute")
    }

    fn filesystem_root() -> VfsPath {
        let root = std::env::temp_dir()
            .ancestors()
            .last()
            .expect("a temp dir always has a root ancestor")
            .to_path_buf();
        VfsPath::new(provider(), root).expect("root normalises")
    }

    #[test]
    fn relative_path_resolves_against_base() {
        let base = base();
        let path = VfsPath::resolve(provider(), "sub/file.txt", Some(&base)).unwrap();
        assert!(path.is_within(&base));
        assert_eq!(path.file_name().as_deref(), Some("file.txt"));
        assert_eq!(path.parent().unwrap(), base.join("sub").unwrap());
    }

    #[test]
    fn relative_path_without_base_is_rejected() {
        let err = VfsPath::new(provider(), "sub/file.txt").unwrap_err();
        assert!(matches!(err, EngineError::InvalidPath { .. }));
    }

    #[test]
    fn dot_and_dotdot_are_resolved_lexically() {
        let base = base();
        let path = VfsPath::resolve(provider(), "a/./b/../c.txt", Some(&base)).unwrap();
        assert_eq!(path, base.join("a/c.txt").unwrap());
    }

    #[test]
    fn trailing_separator_is_removed() {
        let base = base();
        let with = VfsPath::resolve(provider(), "sub/", Some(&base)).unwrap();
        let without = VfsPath::resolve(provider(), "sub", Some(&base)).unwrap();
        assert_eq!(with, without);
        assert_eq!(with.file_name().as_deref(), Some("sub"));
    }

    #[test]
    fn duplicate_separators_collapse() {
        let base = base();
        let doubled = VfsPath::resolve(provider(), "sub//file.txt", Some(&base)).unwrap();
        let single = VfsPath::resolve(provider(), "sub/file.txt", Some(&base)).unwrap();
        assert_eq!(doubled, single);
    }

    #[test]
    fn dotdot_cannot_escape_the_root() {
        let root = filesystem_root();
        assert!(root.is_root());
        let err = VfsPath::resolve(provider(), "..", Some(&root)).unwrap_err();
        match err {
            EngineError::InvalidPath { reason, .. } => assert!(reason.contains("escapes")),
            other => panic!("expected InvalidPath, got {other:?}"),
        }
    }

    #[test]
    fn empty_path_is_rejected() {
        assert!(VfsPath::new(provider(), "").is_err());
    }

    #[test]
    fn unicode_names_round_trip() {
        let base = base();
        let path = VfsPath::resolve(provider(), "naïve/日本語.txt", Some(&base)).unwrap();
        assert_eq!(path.file_name().as_deref(), Some("日本語.txt"));
        assert!(path.display().contains("日本語.txt"));
        assert!(path.is_within(&base));
    }

    #[test]
    fn paths_from_other_providers_are_not_within() {
        let base = base();
        let foreign = VfsPath::resolve(ProviderId::new("remote"), "sub", Some(&base)).unwrap();
        assert!(!foreign.is_within(&base));
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_names_survive_normalisation() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let root = filesystem_root();
        let name = OsStr::from_bytes(b"bad\xffname");
        let path = root.join(name).unwrap();

        assert_eq!(
            path.as_path().file_name().unwrap().as_bytes(),
            b"bad\xffname"
        );
        // The display form is lossy on purpose; the native path is not.
        assert!(path.display().contains('\u{FFFD}'));
    }
}
