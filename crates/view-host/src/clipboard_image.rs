//! Reading an image from the system clipboard.
//!
//! Text paste stays in the composer's editor. This module is only for the
//! Ctrl+V path that turns a copied screenshot into an attachment.

/// One image read from the clipboard, as 8-bit RGBA pixels.
pub(crate) struct ClipboardImage {
    /// The image width in pixels.
    pub width: u32,
    /// The image height in pixels.
    pub height: u32,
    /// `width * height * 4` RGBA bytes, top row first.
    pub rgba: Vec<u8>,
}

/// The most pixels one paste accepts, so a malformed clipboard cannot make a
/// multi-gigabyte allocation.
const MAX_PIXELS: u64 = 40_000_000;

/// Reads an image from the clipboard.
///
/// Returns `None` when the clipboard holds text, an unsupported format, or no
/// image at all; the caller then falls through to the editor's text paste.
pub(crate) fn read() -> Option<ClipboardImage> {
    let mut clipboard = arboard::Clipboard::new().ok()?;
    let image = clipboard.get_image().ok()?;
    let width = u32::try_from(image.width).ok()?;
    let height = u32::try_from(image.height).ok()?;
    let pixels = u64::from(width).checked_mul(u64::from(height))?;
    if pixels == 0 || pixels > MAX_PIXELS {
        return None;
    }
    let expected = usize::try_from(pixels.checked_mul(4)?).ok()?;
    if image.bytes.len() != expected {
        return None;
    }
    Some(ClipboardImage {
        width,
        height,
        rgba: image.bytes.into_owned(),
    })
}
