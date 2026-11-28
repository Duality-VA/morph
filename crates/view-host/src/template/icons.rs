//! The extension-to-icon table and entry icon rule (`view.md` §5.3).

use engine_core::dto::EntryKind;
use view_model::icon::IconName;

/// The base icon and whether the small link overlay is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryIcon {
    /// The base icon.
    pub base: IconName,
    /// Whether to draw the link overlay.
    pub link_overlay: bool,
}

/// The icon for an entry.
///
/// A link uses its own extension, never a resolved target: a row yields that icon with
/// the overlay, otherwise the plain `Link` icon is used (view.md §12 Q12,
/// Requirement 4.6).
pub fn icon_for(kind: EntryKind, ext: &str, expanded: bool) -> EntryIcon {
    match kind {
        EntryKind::Directory if expanded => EntryIcon {
            base: IconName::FolderOpen,
            link_overlay: false,
        },
        EntryKind::Directory => EntryIcon {
            base: IconName::Folder,
            link_overlay: false,
        },
        EntryKind::File => EntryIcon {
            base: icon_for_extension(ext).unwrap_or(IconName::File),
            link_overlay: false,
        },
        EntryKind::Symlink => match icon_for_extension(ext) {
            Some(base) => EntryIcon {
                base,
                link_overlay: true,
            },
            None => EntryIcon {
                base: IconName::Link,
                link_overlay: false,
            },
        },
        _ => EntryIcon {
            base: IconName::File,
            link_overlay: false,
        },
    }
}

/// The icon table row for a lowercased extension, without a dot.
pub fn icon_for_extension(ext: &str) -> Option<IconName> {
    Some(match ext {
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp" | "svg" | "tiff" | "ico" | "heic" => {
            IconName::Image
        }
        "mp4" | "mkv" | "mov" | "avi" | "webm" | "wmv" | "flv" | "m4v" => IconName::Video,
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "opus" => IconName::Audio,
        "zip" | "tar" | "gz" | "bz2" | "xz" | "7z" | "rar" | "zst" => IconName::Archive,
        "rs" | "lua" | "c" | "h" | "cpp" | "py" | "js" | "ts" | "go" | "java" | "rb" | "sh"
        | "toml" | "json" | "yaml" | "yml" => IconName::Code,
        "doc" | "docx" | "odt" | "rtf" => IconName::Document,
        "xls" | "xlsx" | "ods" | "csv" | "tsv" => IconName::Spreadsheet,
        "ppt" | "pptx" | "odp" => IconName::Presentation,
        "pdf" => IconName::Pdf,
        "md" | "markdown" => IconName::Note,
        "txt" | "log" | "text" => IconName::Text,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_table_row_is_reached_and_uses_only_the_icon_set() {
        let rows = [
            ("png", IconName::Image),
            ("mp4", IconName::Video),
            ("mp3", IconName::Audio),
            ("zip", IconName::Archive),
            ("rs", IconName::Code),
            ("doc", IconName::Document),
            ("xls", IconName::Spreadsheet),
            ("ppt", IconName::Presentation),
            ("pdf", IconName::Pdf),
            ("md", IconName::Note),
            ("txt", IconName::Text),
        ];
        let mut seen = Vec::new();
        for (ext, icon) in rows {
            assert_eq!(icon_for_extension(ext), Some(icon));
            seen.push(icon);
        }
        assert_eq!(icon_for_extension("xyz"), None);
        for icon in [
            IconName::Image,
            IconName::Video,
            IconName::Audio,
            IconName::Archive,
            IconName::Code,
            IconName::Document,
            IconName::Spreadsheet,
            IconName::Presentation,
            IconName::Pdf,
            IconName::Note,
            IconName::Text,
        ] {
            assert!(seen.contains(&icon), "{icon:?} is reached by an extension");
        }
    }

    #[test]
    fn entry_kinds_and_link_cases_are_covered() {
        assert_eq!(
            icon_for(EntryKind::Directory, "", true),
            EntryIcon {
                base: IconName::FolderOpen,
                link_overlay: false
            }
        );
        assert_eq!(
            icon_for(EntryKind::Directory, "", false),
            EntryIcon {
                base: IconName::Folder,
                link_overlay: false
            }
        );
        assert_eq!(
            icon_for(EntryKind::File, "pdf", false),
            EntryIcon {
                base: IconName::Pdf,
                link_overlay: false
            }
        );
        assert_eq!(
            icon_for(EntryKind::File, "xyz", false),
            EntryIcon {
                base: IconName::File,
                link_overlay: false
            }
        );
        assert_eq!(
            icon_for(EntryKind::Other, "", false),
            EntryIcon {
                base: IconName::File,
                link_overlay: false
            }
        );
        assert_eq!(
            icon_for(EntryKind::Symlink, "pdf", false),
            EntryIcon {
                base: IconName::Pdf,
                link_overlay: true
            }
        );
        assert_eq!(
            icon_for(EntryKind::Symlink, "", false),
            EntryIcon {
                base: IconName::Link,
                link_overlay: false
            }
        );
        assert_eq!(
            icon_for(EntryKind::Symlink, "xyz", false),
            EntryIcon {
                base: IconName::Link,
                link_overlay: false
            }
        );
    }
}
