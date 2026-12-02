//! Data transfer objects that cross the engine boundary.
//!
//! These types are plain data: no handles and no platform types. Every
//! identifier is opaque and provider-scoped; display strings are lossy and
//! exist for presentation only.

use std::fmt;

use crate::path::VfsPath;

macro_rules! opaque_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(String);

        impl $name {
            /// Wraps a provider-supplied identifier.
            pub fn new(value: impl Into<String>) -> Self {
                Self(value.into())
            }

            /// Returns the identifier as a string slice.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

opaque_id!(
    /// Identifies a provider implementation.
    ProviderId
);
opaque_id!(
    /// Identifies an entry within the scope of one provider.
    EntryId
);
opaque_id!(
    /// Identifies a filesystem root.
    RootId
);

impl EntryId {
    /// Derives an identity from a canonical path.
    ///
    /// The provider is responsible for canonicalising the **parent directory**
    /// before calling this, so that the same entry reached through a symlinked
    /// directory or a differently spelled path yields one identity.
    ///
    /// The **final component is not resolved**. It must be the entry's own
    /// name, which is what ties a symbolic link's identity to the link rather
    /// than to its target. A filesystem root has no final component, so its
    /// already-canonical path is passed unchanged.
    ///
    /// The key is `<provider>-<native path>`, both lossless hex. The separator is
    /// `-` rather than `:` because `:` is illegal in NTFS filenames, so an id can
    /// be used as a cache-file name on Windows. Hex digits exclude `-`, so the
    /// first `-` always delimits the provider.
    ///
    /// The key is unique across providers — two providers can legitimately report
    /// the same native path — and safe to store or send over a plugin boundary.
    /// Non-UTF-8 names survive because the bytes are encoded, not rendered.
    pub fn from_canonical_path(path: &VfsPath) -> Self {
        Self(identity_key(
            path.provider().as_str().as_bytes(),
            path.as_path().as_os_str().as_encoded_bytes(),
        ))
    }
}

/// Builds `<provider>-<native path>`, both hex.
///
/// Split out so the byte-level guarantee can be tested on every platform, not
/// only where non-UTF-8 filenames exist.
fn identity_key(provider: &[u8], native: &[u8]) -> String {
    format!("{}-{}", hex_key(provider), hex_key(native))
}

/// Hex-encodes arbitrary bytes. Used for identity keys, never for display.
///
/// This is the single place the identity encoding is defined. If the scheme
/// ever changes, change it here and version the key prefix so stored ids can be
/// told apart.
fn hex_key(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

/// A point in time, expressed as Unix epoch milliseconds in UTC.
///
/// The field is public so callers can pattern-match and build fixtures; prefer
/// [`Timestamp::from_millis`] in production code so the unit is explicit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(pub i64);

impl Timestamp {
    /// Wraps Unix epoch milliseconds.
    pub fn from_millis(millis: i64) -> Self {
        Self(millis)
    }

    /// Returns Unix epoch milliseconds.
    pub fn as_millis(self) -> i64 {
        self.0
    }
}

/// The capacity of the volume that holds a path.
///
/// Providers guarantee `free_bytes <= total_bytes`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    /// The size of the volume in bytes.
    pub total_bytes: u64,
    /// The bytes this user can still write, which a quota can hold below the
    /// volume's raw free space.
    pub free_bytes: u64,
}

/// A place a user can start browsing from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    /// Stable identifier for this root within its provider.
    pub id: RootId,
    /// Human-readable label, lossy by design.
    pub display_name: String,
    /// Handle to the root directory itself.
    pub path: VfsPath,
    /// Why this root is being offered.
    pub kind: RootKind,
}

/// The reason a root appears in the root list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum RootKind {
    /// The user's home directory.
    Home,
    /// The filesystem root itself.
    Filesystem,
    /// A mounted volume or drive letter.
    Drive,
    /// Removable media.
    Removable,
    /// A network share.
    Network,
}

/// One directory entry.
///
/// The engine reports what the platform reports. It does not resolve symlinks,
/// does not decode contents, and does not sort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// Opaque identity, scoped to the provider.
    pub id: EntryId,
    /// Handle to this entry.
    pub path: VfsPath,
    /// Lossy display name, valid for presentation only.
    pub display_name: String,
    /// What kind of entry this is.
    pub kind: EntryKind,
    /// Size in bytes, absent when the platform does not report it.
    pub size: Option<u64>,
    /// Last modification time, when available.
    pub modified_at: Option<Timestamp>,
    /// Creation time, absent on filesystems that do not record it.
    pub created_at: Option<Timestamp>,
    /// Last access time, when available.
    pub accessed_at: Option<Timestamp>,
    /// Whether the entry is read-only.
    pub readonly: bool,
    /// Whether the entry is hidden by platform convention.
    pub hidden: bool,
    /// Display hint for a symlink target; never a navigation handle.
    pub symlink_target: Option<String>,
    /// Platform metadata beyond the common fields: permission bits, owner,
    /// group and the Windows system and archive attributes.
    pub details: EntryDetails,
}

/// Metadata an entry may carry beyond the fields every platform has.
///
/// Every part is optional. A part is `None` when the platform does not have the
/// concept (Windows has no permission bits, Linux has no archive attribute) or
/// when the engine could not read it. `None` never means "false" or "nobody":
/// consumers show nothing for it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryDetails {
    /// Unix permission bits: the low twelve bits of `st_mode`. Bits 0o777 are
    /// read, write and execute for the owner, the group and everyone else;
    /// 0o4000 is set-user-id, 0o2000 set-group-id and 0o1000 the sticky bit.
    /// `None` on Windows.
    pub mode: Option<u32>,
    /// The owner's name, or the numeric id as text when no name resolves.
    /// `None` where the engine does not read the owner (Windows).
    pub owner: Option<String>,
    /// The owning group's name, or the numeric id as text when no name
    /// resolves. `None` where the platform has no group (Windows).
    pub group: Option<String>,
    /// Whether the entry has the Windows `SYSTEM` attribute. `None` elsewhere.
    pub system: Option<bool>,
    /// Whether the entry has the Windows `ARCHIVE` attribute. `None` elsewhere.
    pub archive: Option<bool>,
}

impl EntryDetails {
    /// The permission bits as `ls -l` prints them, for example `rwxr-xr-x`.
    ///
    /// A set-user-id or set-group-id bit replaces the owner or group execute
    /// letter with `s` (`S` when execute is off), and the sticky bit replaces
    /// the last letter with `t` (`T` when execute is off). `None` when the
    /// platform has no permission bits.
    #[must_use]
    pub fn mode_symbolic(&self) -> Option<String> {
        let mode = self.mode?;
        let letter = |bit: u32, character: char| if mode & bit != 0 { character } else { '-' };
        let execute = |bit: u32, special: u32, on: char, off: char| match (
            mode & bit != 0,
            mode & special != 0,
        ) {
            (true, true) => on,
            (false, true) => off,
            (true, false) => 'x',
            (false, false) => '-',
        };
        Some(
            [
                letter(0o400, 'r'),
                letter(0o200, 'w'),
                execute(0o100, 0o4000, 's', 'S'),
                letter(0o040, 'r'),
                letter(0o020, 'w'),
                execute(0o010, 0o2000, 's', 'S'),
                letter(0o004, 'r'),
                letter(0o002, 'w'),
                execute(0o001, 0o1000, 't', 'T'),
            ]
            .into_iter()
            .collect(),
        )
    }

    /// The permission bits in octal with a leading zero, for example `0755`,
    /// or `None` when the platform has no permission bits.
    #[must_use]
    pub fn mode_octal(&self) -> Option<String> {
        self.mode.map(|mode| format!("{:04o}", mode & 0o7777))
    }
}

/// The kind of thing an entry is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum EntryKind {
    /// A regular file.
    File,
    /// A directory.
    Directory,
    /// A symbolic link or reparse point, reported without being followed.
    Symlink,
    /// Something the platform reports that is neither file nor directory.
    Other,
}

/// One page of a directory listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryPage {
    /// The directory these entries belong to.
    pub path: VfsPath,
    /// Entries in whatever order the platform produced them.
    pub entries: Vec<Entry>,
    /// Opaque cursor for the next page, absent on the last page.
    pub next_cursor: Option<String>,
}

/// The result of a bounded file read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileReadResult {
    /// Raw bytes, never decoded.
    pub bytes: Vec<u8>,
    /// Whether the read reached the end of the file.
    pub eof: bool,
}

/// A change observed in a watched location.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ChangeEvent {
    /// An entry appeared.
    Created {
        /// The new entry.
        entry: Entry,
    },
    /// An entry changed.
    Modified {
        /// The entry after the change.
        entry: Entry,
    },
    /// An entry disappeared.
    Removed {
        /// Identity of the entry that is gone.
        id: EntryId,
        /// Where it used to be.
        path: VfsPath,
    },
    /// An entry moved.
    Renamed {
        /// Identity before the move.
        old_id: EntryId,
        /// Location before the move.
        old_path: VfsPath,
        /// The entry after the move.
        new_entry: Entry,
    },
    /// The watcher could not report precise changes; re-read the directory.
    RescanRequired {
        /// Directory that must be re-read.
        path: VfsPath,
    },
}

/// Options for a directory listing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListOptions {
    /// Include entries the platform marks hidden.
    pub include_hidden: bool,
    /// Follow symlinks instead of reporting them.
    pub follow_symlinks: bool,
    /// Opaque cursor returned by a previous page.
    ///
    /// Treat it as untrusted input: a provider decoding one must reject
    /// oversized or malformed values rather than allocating on their word.
    pub cursor: Option<String>,
    /// Maximum entries in this page; the provider chooses a default when absent.
    pub limit: Option<u32>,
}

/// Options for a bounded file read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReadOptions {
    /// Byte offset to start from.
    pub offset: u64,
    /// Maximum bytes to return.
    pub max_bytes: u64,
}

/// Options for opening a watch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WatchOptions {
    /// Watch subdirectories as well.
    pub recursive: bool,
    /// Coalesce events within this window, in milliseconds.
    pub debounce_ms: Option<u64>,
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

    #[test]
    fn identity_key_is_lossless_hex() {
        assert_eq!(hex_key(b"bad\xffname"), "626164ff6e616d65");
        assert_eq!(hex_key(b""), "");
        assert_eq!(hex_key(&[0x00, 0x7f, 0x80]), "007f80");
    }

    #[test]
    fn normalised_paths_yield_the_same_identity() {
        let base = base();
        let indirect = base.join("sub/../file.txt").unwrap();
        let direct = base.join("file.txt").unwrap();
        assert_eq!(indirect, direct);
        assert_eq!(
            EntryId::from_canonical_path(&indirect),
            EntryId::from_canonical_path(&direct)
        );
    }

    #[test]
    fn distinct_paths_yield_distinct_identities() {
        let base = base();
        let a = EntryId::from_canonical_path(&base.join("a.txt").unwrap());
        let b = EntryId::from_canonical_path(&base.join("b.txt").unwrap());
        assert_ne!(a, b);
    }

    #[test]
    fn identities_are_namespaced_by_provider() {
        let temp = std::env::temp_dir();
        let local = VfsPath::new(ProviderId::new("local"), &temp).unwrap();
        let remote = VfsPath::new(ProviderId::new("remote"), &temp).unwrap();

        // Same native path, different providers: not the same file.
        assert_eq!(local.as_path(), remote.as_path());
        assert_ne!(
            EntryId::from_canonical_path(&local),
            EntryId::from_canonical_path(&remote)
        );
    }

    #[test]
    fn identity_key_encodes_non_utf8_bytes_losslessly() {
        // Mirrors what the Unix-only test asserts, but runs everywhere.
        assert_eq!(
            identity_key(b"local", b"/bad\xffname"),
            "6c6f63616c-2f626164ff6e616d65"
        );
    }

    #[test]
    fn identity_key_has_the_documented_shape() {
        let base = base();
        let path = base.join("a.txt").unwrap();

        let expected = format!(
            "{}-{}",
            hex_key(provider().as_str().as_bytes()),
            hex_key(path.as_path().as_os_str().as_encoded_bytes())
        );

        assert_eq!(EntryId::from_canonical_path(&path).as_str(), expected);
        // ':' is illegal in NTFS filenames; the key must be usable as one.
        assert!(!expected.contains(':'));
    }

    #[test]
    fn identities_contain_no_path_separators() {
        let base = base();
        let id = EntryId::from_canonical_path(&base.join("sub/file.txt").unwrap());
        assert!(!id.as_str().contains('/'));
        assert!(!id.as_str().contains('\\'));
        assert!(!id.as_str().contains(':'));
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_paths_still_produce_an_identity() {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        let root = VfsPath::new(provider(), "/").unwrap();
        let path = root.join(OsStr::from_bytes(b"bad\xffname")).unwrap();
        let id = EntryId::from_canonical_path(&path);

        // Assert the composed key, not a prefix: the provider namespace leads the
        // key, so any format change must be a deliberate edit here.
        let expected = format!(
            "{}-{}",
            hex_key(provider().as_str().as_bytes()),
            hex_key(b"/bad\xffname")
        );
        assert_eq!(id.as_str(), expected);
    }
}
