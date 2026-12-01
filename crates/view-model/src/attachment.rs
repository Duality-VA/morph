//! Which selected files go to the model as attachments, and why the rest do not.
//!
//! Every selected file is a candidate. A file's kind comes from its extension:
//! pictures, PDFs, audio and video go as files when the model's catalog says it
//! reads them, text and anything unrecognised goes inline as text (every
//! provider takes text), and types no provider reads are reported as not
//! supported. The panel shows the verdict beside every selected item and the
//! Shell sends exactly the items marked [`Verdict::Send`], so both read one
//! function and cannot disagree about what leaves the computer.

/// The image formats a provider commonly accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ImageType {
    /// `image/png`.
    Png,
    /// `image/jpeg`.
    Jpeg,
    /// `image/gif`.
    Gif,
    /// `image/webp`.
    Webp,
}

impl ImageType {
    /// The media type a provider names this format by.
    #[must_use]
    pub fn mime(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }
}

/// The audio formats a provider commonly accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AudioType {
    /// WAV.
    Wav,
    /// MP3.
    Mp3,
    /// AIFF.
    Aiff,
    /// AAC.
    Aac,
    /// Ogg.
    Ogg,
    /// FLAC.
    Flac,
    /// M4A.
    M4a,
}

/// The video formats a provider commonly accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum VideoType {
    /// AVI.
    Avi,
    /// MP4.
    Mp4,
    /// MPEG.
    Mpeg,
    /// QuickTime.
    Mov,
    /// WebM.
    Webm,
}

/// What a file is, as far as sending it to a model is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AttachmentKind {
    /// A picture.
    Image(ImageType),
    /// A PDF document.
    Pdf,
    /// A sound.
    Audio(AudioType),
    /// A video.
    Video(VideoType),
    /// Text, or a file with an extension nobody recognises. Sent inline as
    /// text, after the Shell checks that its bytes are text.
    Text,
    /// A type no provider reads: archives, office documents, programs and
    /// picture formats the providers do not take.
    Other,
}

/// Extensions of files that are not text and that no provider reads.
const UNREADABLE: &[&str] = &[
    "zip", "tar", "gz", "tgz", "bz2", "xz", "7z", "rar", "zst", "iso", "dmg", "img", "doc", "docx",
    "xls", "xlsx", "ppt", "pptx", "odt", "ods", "odp", "pages", "numbers", "key", "epub", "exe",
    "dll", "so", "dylib", "bin", "o", "a", "lib", "class", "jar", "msi", "deb", "rpm", "apk",
    "psd", "ai", "bmp", "tif", "tiff", "ico", "heic", "heif", "raw", "cr2", "nef", "db", "sqlite",
    "sqlite3", "wasm", "pyc", "ttf", "otf", "woff", "woff2",
];

impl AttachmentKind {
    /// The kind a file name's extension says it is.
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        let Some((stem, extension)) = name.rsplit_once('.') else {
            return Self::Text;
        };
        if stem.is_empty() {
            return Self::Text;
        }
        match extension.to_ascii_lowercase().as_str() {
            "png" => Self::Image(ImageType::Png),
            "jpg" | "jpeg" => Self::Image(ImageType::Jpeg),
            "gif" => Self::Image(ImageType::Gif),
            "webp" => Self::Image(ImageType::Webp),
            "pdf" => Self::Pdf,
            "wav" => Self::Audio(AudioType::Wav),
            "mp3" => Self::Audio(AudioType::Mp3),
            "aif" | "aiff" => Self::Audio(AudioType::Aiff),
            "aac" => Self::Audio(AudioType::Aac),
            "ogg" | "oga" | "opus" => Self::Audio(AudioType::Ogg),
            "flac" => Self::Audio(AudioType::Flac),
            "m4a" => Self::Audio(AudioType::M4a),
            "avi" => Self::Video(VideoType::Avi),
            "mp4" | "m4v" => Self::Video(VideoType::Mp4),
            "mpeg" | "mpg" => Self::Video(VideoType::Mpeg),
            "mov" => Self::Video(VideoType::Mov),
            "webm" => Self::Video(VideoType::Webm),
            other if UNREADABLE.contains(&other) => Self::Other,
            _ => Self::Text,
        }
    }

    /// The kind in the plural, for sentences such as "does not read images".
    #[must_use]
    pub fn plural(self) -> &'static str {
        match self {
            Self::Image(_) => "images",
            Self::Pdf => "PDFs",
            Self::Audio(_) => "audio",
            Self::Video(_) => "video",
            Self::Text => "text files",
            Self::Other => "files of this type",
        }
    }

    /// Whether the model's catalog decides if this kind can be sent.
    #[must_use]
    pub fn needs_catalog(self) -> bool {
        matches!(
            self,
            Self::Image(_) | Self::Pdf | Self::Audio(_) | Self::Video(_)
        )
    }

    /// The largest file of this kind that is sent.
    ///
    /// Text is cut far lower than media: it goes into the prompt and costs
    /// tokens, where a picture costs a fixed amount.
    #[must_use]
    pub fn max_bytes(self) -> u64 {
        match self {
            Self::Text => MAX_TEXT_ATTACHMENT_BYTES,
            _ => MAX_ATTACHMENT_BYTES,
        }
    }
}

/// What the active model accepts as input besides text.
///
/// The default reads no files, so a model whose abilities are unknown never
/// receives a file it may reject. Text is not listed: every model reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InputSupport {
    /// The image formats the model reads.
    pub images: Vec<ImageType>,
    /// Whether the model reads PDF documents.
    pub pdf: bool,
    /// Whether the model listens to audio.
    pub audio: bool,
    /// Whether the model watches video.
    pub video: bool,
}

impl InputSupport {
    /// Whether the model reads `kind`.
    #[must_use]
    pub fn accepts(&self, kind: AttachmentKind) -> bool {
        match kind {
            AttachmentKind::Image(image) => self.images.contains(&image),
            AttachmentKind::Pdf => self.pdf,
            AttachmentKind::Audio(_) => self.audio,
            AttachmentKind::Video(_) => self.video,
            AttachmentKind::Text => true,
            AttachmentKind::Other => false,
        }
    }

    /// Reads a provider's list of input modalities.
    ///
    /// Catalogs spell them either generally (`image`, `pdf`) or by media type
    /// (`image/png`, `application/pdf`). A general `image` means the four
    /// formats Morph sends; a specific one means only that format. Audio and
    /// video are all or nothing. Text and unknown entries add nothing.
    #[must_use]
    pub fn from_modalities<'a>(modalities: impl IntoIterator<Item = &'a str>) -> Self {
        let mut support = Self::default();
        for modality in modalities {
            let image = match modality.trim().to_ascii_lowercase().as_str() {
                "image" => {
                    for image in [
                        ImageType::Png,
                        ImageType::Jpeg,
                        ImageType::Gif,
                        ImageType::Webp,
                    ] {
                        support.add_image(image);
                    }
                    continue;
                }
                "pdf" | "application/pdf" => {
                    support.pdf = true;
                    continue;
                }
                "audio" => {
                    support.audio = true;
                    continue;
                }
                "video" => {
                    support.video = true;
                    continue;
                }
                other if other.starts_with("audio/") => {
                    support.audio = true;
                    continue;
                }
                other if other.starts_with("video/") => {
                    support.video = true;
                    continue;
                }
                "image/png" => ImageType::Png,
                "image/jpeg" | "image/jpg" => ImageType::Jpeg,
                "image/gif" => ImageType::Gif,
                "image/webp" => ImageType::Webp,
                _ => continue,
            };
            support.add_image(image);
        }
        support
    }

    fn add_image(&mut self, image: ImageType) {
        if !self.images.contains(&image) {
            self.images.push(image);
        }
    }

    /// Whether the model reads any non-text file at all.
    #[must_use]
    pub fn any(&self) -> bool {
        self.pdf || self.audio || self.video || !self.images.is_empty()
    }
}

/// The largest single media attachment in bytes.
pub const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;
/// The largest single text attachment in bytes.
pub const MAX_TEXT_ATTACHMENT_BYTES: u64 = 256 * 1024;
/// The most bytes of attachments one message carries.
pub const MAX_ATTACHMENT_TOTAL: u64 = 20 * 1024 * 1024;
/// The most bytes of text attachments one message carries.
pub const MAX_TEXT_TOTAL: u64 = 512 * 1024;
/// The most attachments one message carries.
pub const MAX_ATTACHMENTS: usize = 8;

/// What happens to one selected item when the message is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The file travels with the message.
    Send(AttachmentKind),
    /// A folder, or an entry that is not a plain file: the model reads it by path.
    ByPath,
    /// The model cannot read this kind of file.
    Unsupported(AttachmentKind),
    /// The file is over the size limit for its kind.
    TooLarge(AttachmentKind),
    /// The message already carries as many attachments or bytes as it may.
    OverLimit(AttachmentKind),
}

impl Verdict {
    /// Whether the file is sent.
    #[must_use]
    pub fn is_sent(self) -> bool {
        matches!(self, Self::Send(_))
    }

    /// Why a file is not sent, in a few words; `None` when it is.
    #[must_use]
    pub fn reason(self) -> Option<String> {
        match self {
            Self::Send(_) => None,
            Self::ByPath => Some("read by path".to_owned()),
            Self::Unsupported(AttachmentKind::Other) => {
                Some("not supported: no model reads this type".to_owned())
            }
            Self::Unsupported(kind) => Some(format!(
                "not supported: this model does not read {}",
                kind.plural()
            )),
            Self::TooLarge(kind) => Some(format!(
                "too large to attach (over {})",
                human_limit(kind.max_bytes())
            )),
            Self::OverLimit(_) => Some("limit of attachments reached".to_owned()),
        }
    }
}

/// `262144` as `256 KiB`, `10485760` as `10 MiB`.
fn human_limit(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{} MiB", bytes / (1024 * 1024))
    } else {
        format!("{} KiB", bytes / 1024)
    }
}

/// One selected item as the rules see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Candidate {
    /// What the item is when it is a file, or `None` for a folder.
    pub kind: Option<AttachmentKind>,
    /// The file's size when known. An unknown size is never sent.
    pub size: Option<u64>,
}

/// Decides every candidate in order, so the first ones fill the limits.
///
/// The sent items never exceed [`MAX_ATTACHMENTS`] files,
/// [`MAX_ATTACHMENT_TOTAL`] bytes, or [`MAX_TEXT_TOTAL`] bytes of text, and none
/// exceeds the largest size of its kind.
#[must_use]
pub fn plan(candidates: &[Candidate], support: &InputSupport) -> Vec<Verdict> {
    let mut count = 0usize;
    let mut total = 0u64;
    let mut text_total = 0u64;
    candidates
        .iter()
        .map(|candidate| {
            let Some(kind) = candidate.kind else {
                return Verdict::ByPath;
            };
            if !support.accepts(kind) {
                return Verdict::Unsupported(kind);
            }
            let Some(size) = candidate.size else {
                return Verdict::TooLarge(kind);
            };
            if size > kind.max_bytes() {
                return Verdict::TooLarge(kind);
            }
            let is_text = kind == AttachmentKind::Text;
            if count >= MAX_ATTACHMENTS
                || total.saturating_add(size) > MAX_ATTACHMENT_TOTAL
                || (is_text && text_total.saturating_add(size) > MAX_TEXT_TOTAL)
            {
                return Verdict::OverLimit(kind);
            }
            count += 1;
            total += size;
            if is_text {
                text_total += size;
            }
            Verdict::Send(kind)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn everything() -> InputSupport {
        InputSupport {
            images: vec![
                ImageType::Png,
                ImageType::Jpeg,
                ImageType::Gif,
                ImageType::Webp,
            ],
            pdf: true,
            audio: true,
            video: true,
        }
    }

    fn file(name: &str, size: u64) -> Candidate {
        Candidate {
            kind: Some(AttachmentKind::from_name(name)),
            size: Some(size),
        }
    }

    #[test]
    fn the_extension_decides_the_kind_and_ignores_case() {
        assert_eq!(
            AttachmentKind::from_name("Photo.JPG"),
            AttachmentKind::Image(ImageType::Jpeg)
        );
        assert_eq!(AttachmentKind::from_name("a.pdf"), AttachmentKind::Pdf);
        assert_eq!(
            AttachmentKind::from_name("song.MP3"),
            AttachmentKind::Audio(AudioType::Mp3)
        );
        assert_eq!(
            AttachmentKind::from_name("clip.mov"),
            AttachmentKind::Video(VideoType::Mov)
        );
        assert_eq!(AttachmentKind::from_name("a.zip"), AttachmentKind::Other);
        assert_eq!(AttachmentKind::from_name("main.rs"), AttachmentKind::Text);
    }

    #[test]
    fn a_file_nobody_recognises_is_tried_as_text() {
        for name in ["Makefile", ".bashrc", "notes.xyz", "data.toml", "x.log"] {
            assert_eq!(
                AttachmentKind::from_name(name),
                AttachmentKind::Text,
                "{name}"
            );
        }
    }

    #[test]
    fn text_goes_to_every_model_and_unreadable_types_to_none() {
        let verdicts = plan(
            &[file("a.rs", 10), file("b.zip", 10)],
            &InputSupport::default(),
        );
        assert_eq!(verdicts[0], Verdict::Send(AttachmentKind::Text));
        assert_eq!(verdicts[1], Verdict::Unsupported(AttachmentKind::Other));
        assert_eq!(
            verdicts[1].reason().as_deref(),
            Some("not supported: no model reads this type")
        );
    }

    #[test]
    fn a_model_that_reads_no_images_is_told_so_per_file() {
        let verdicts = plan(&[file("a.png", 10)], &InputSupport::default());
        assert_eq!(
            verdicts,
            vec![Verdict::Unsupported(AttachmentKind::Image(ImageType::Png))]
        );
        assert_eq!(
            verdicts[0].reason().as_deref(),
            Some("not supported: this model does not read images")
        );
    }

    #[test]
    fn modalities_are_read_in_both_spellings() {
        let specific = InputSupport::from_modalities([
            "text",
            "image/jpeg",
            "image/png",
            "audio/mp3",
            "application/pdf",
        ]);
        assert_eq!(specific.images, vec![ImageType::Jpeg, ImageType::Png]);
        assert!(specific.pdf);
        assert!(specific.audio);
        assert!(!specific.video);
        let general = InputSupport::from_modalities(["text", "image", "video"]);
        assert_eq!(general.images.len(), 4);
        assert!(general.video && !general.pdf);
        assert!(!InputSupport::from_modalities(["text"]).any());
    }

    #[test]
    fn folders_are_read_by_path() {
        let candidates = [Candidate {
            kind: None,
            size: None,
        }];
        assert_eq!(plan(&candidates, &everything()), vec![Verdict::ByPath]);
    }

    #[test]
    fn an_unknown_size_is_never_sent() {
        let candidates = [Candidate {
            kind: Some(AttachmentKind::Pdf),
            size: None,
        }];
        assert!(!plan(&candidates, &everything())[0].is_sent());
    }

    #[test]
    fn text_has_a_smaller_limit_than_media() {
        let verdicts = plan(
            &[
                file("big.txt", MAX_TEXT_ATTACHMENT_BYTES + 1),
                file("big.pdf", MAX_TEXT_ATTACHMENT_BYTES + 1),
            ],
            &everything(),
        );
        assert_eq!(verdicts[0], Verdict::TooLarge(AttachmentKind::Text));
        assert!(verdicts[1].is_sent());
    }

    proptest! {
        #[test]
        fn what_is_sent_never_exceeds_the_limits(
            files in prop::collection::vec(
                (prop::sample::select(vec!["a.txt", "b.pdf", "c.png", "d.zip", "e.mp4", "f"]),
                 prop::option::of(0u64..30_000_000)),
                0..16,
            ),
        ) {
            let candidates: Vec<Candidate> = files
                .iter()
                .map(|(name, size)| Candidate {
                    kind: Some(AttachmentKind::from_name(name)),
                    size: *size,
                })
                .collect();
            let verdicts = plan(&candidates, &everything());
            let mut count = 0usize;
            let mut total = 0u64;
            let mut text = 0u64;
            for (verdict, candidate) in verdicts.iter().zip(&candidates) {
                if let Verdict::Send(kind) = verdict {
                    let size = candidate.size.unwrap_or(0);
                    prop_assert!(size <= kind.max_bytes());
                    count += 1;
                    total += size;
                    if *kind == AttachmentKind::Text {
                        text += size;
                    }
                }
            }
            prop_assert!(count <= MAX_ATTACHMENTS);
            prop_assert!(total <= MAX_ATTACHMENT_TOTAL);
            prop_assert!(text <= MAX_TEXT_TOTAL);
        }
    }
}
