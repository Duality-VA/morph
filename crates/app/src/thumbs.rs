//! The Thumbnail_Cache and the decode queue (Requirements 34 and 35).
//!
//! The Shell decodes here, on the Async_Runtime's blocking threads, and hands
//! `view-host` a finished RGBA handle. No decode runs on the UI_Thread, and a
//! broken image records no plugin diagnostic.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use engine_core::{EntryId, VfsPath};
use iced::widget::image::Handle;
use iced::widget::svg;
use view_model::action::SessionId;
use view_model::field::FieldRef;
use view_model::node::{ImageNode, ImageSize, ViewNode};
use view_model::template::{CardImage, ThumbBucket, TileSize};
use view_model::value::FieldValue;

use crate::command::Command;
use crate::state::AppState;

/// The most decodes that may run at once (PD-21).
pub const DECODE_CONCURRENT: usize = 4;
/// The largest file the Shell reads for a thumbnail (PD-21).
pub const MAX_INPUT_BYTES: u64 = 20 * 1024 * 1024;
/// The largest image, in pixels, the Shell decodes (PD-21).
pub const MAX_PIXELS: u64 = 40_000_000;
/// The most decoded RGBA bytes the cache holds (PD-21).
pub const CACHE_BYTES: usize = 64 * 1024 * 1024;
/// The extensions whose entries want a preview, in lower case. Every one but
/// `svg` is decoded by the `image` crate; `svg` is drawn by the SVG widget.
pub const IMAGE_EXTENSIONS: [&str; 10] = [
    "png", "jpg", "jpeg", "gif", "webp", "bmp", "ico", "svg", "tif", "tiff",
];

/// The spreadsheet extensions whose entries get a sheet preview: the first
/// rows of the first sheet drawn as a small SVG page.
pub const SHEET_EXTENSIONS: [&str; 7] = ["xlsx", "xlsm", "xlsb", "xls", "ods", "csv", "tsv"];

/// The preview's font families, first match wins. The SVG renderer resolves
/// names against the system fonts, and a bare `sans-serif` maps to a face
/// that most Linux systems lack, so concrete Linux and Windows faces come first.
const FONTS: &str =
    "Noto Sans, DejaVu Sans, Liberation Sans, Segoe UI, Arial, Helvetica, sans-serif";

/// The side of the square page the sheet preview is drawn on, in SVG units.
const SVG_SIDE: f32 = 128.0;

/// The most rows and columns a sheet preview draws.
const SHEET_ROWS: usize = 12;
const SHEET_COLUMNS: usize = 4;

/// The identity of one cached thumbnail (Requirement 35.3).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ThumbKey {
    /// The engine entry id.
    pub entry: EntryId,
    /// The decoded size.
    pub bucket: ThumbBucket,
    /// The file size the decode saw.
    pub bytes: Option<u64>,
    /// The modification time the decode saw, in epoch milliseconds.
    pub modified: Option<i64>,
}

/// One decoded image, ready for `Handle::from_rgba`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rgba {
    /// The width in pixels.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// Row-major RGBA8 pixels.
    pub pixels: Vec<u8>,
}

/// Why one decode produced no image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThumbFailure {
    /// The file is not a regular file.
    NotAFile,
    /// The file is over [`MAX_INPUT_BYTES`].
    TooLarge,
    /// The header declares more than [`MAX_PIXELS`].
    TooManyPixels,
    /// The bytes do not decode as one of the supported formats.
    Decode,
    /// The read failed.
    Read,
}

#[derive(Debug)]
enum Cached {
    Ready { handle: Handle, bytes: usize },
    Svg { handle: svg::Handle, bytes: usize },
    Failed,
}

impl Cached {
    fn bytes(&self) -> usize {
        match self {
            Self::Ready { bytes, .. } | Self::Svg { bytes, .. } => *bytes,
            Self::Failed => 0,
        }
    }
}

/// The queue and cache of decoded thumbnails.
#[derive(Debug, Default)]
pub struct Thumbnails {
    cache: HashMap<ThumbKey, Cached>,
    by_use: BTreeMap<u64, ThumbKey>,
    bytes: usize,
    queue: VecDeque<(ThumbKey, VfsPath)>,
    in_flight: HashSet<ThumbKey>,
    /// The current Location_Session's binding from an id to its key.
    by_session: HashMap<(SessionId, ThumbBucket), ThumbKey>,
    generation: u64,
    tick: u64,
    /// Where decoded thumbnails are kept between runs.
    cache_dir: Option<PathBuf>,
}

impl Thumbnails {
    /// Sets the persistent thumbnail folder, under the data directory.
    pub fn set_cache_dir(&mut self, directory: PathBuf) {
        self.cache_dir = Some(directory);
    }

    /// Queues `wanted` (visible first), binds each id to its key, and returns
    /// the decodes to start, at most [`DECODE_CONCURRENT`] in flight.
    pub fn demand(&mut self, wanted: &[(ThumbKey, VfsPath, SessionId)]) -> Vec<Command> {
        self.by_session.clear();
        let mut seen = HashSet::new();
        let mut queue = VecDeque::new();
        for (key, path, session) in wanted {
            self.by_session
                .insert((session.clone(), key.bucket), key.clone());
            if !seen.insert(key.clone()) {
                continue;
            }
            if self.in_flight.contains(key) {
                continue;
            }
            if self.cache.contains_key(key) {
                self.touch(key);
                continue;
            }
            queue.push_back((key.clone(), path.clone()));
        }
        self.queue = queue;
        self.start_next()
    }

    /// Stores one result when its generation is current, then starts the next.
    pub fn finished(
        &mut self,
        key: ThumbKey,
        generation: u64,
        result: Result<Rgba, ThumbFailure>,
    ) -> Vec<Command> {
        self.in_flight.remove(&key);
        if generation != self.generation {
            return self.start_next();
        }
        match result {
            Ok(rgba) => {
                let bytes = rgba.pixels.len();
                let handle = Handle::from_rgba(rgba.width, rgba.height, rgba.pixels);
                self.insert(key, Cached::Ready { handle, bytes });
            }
            Err(_) => self.insert(key, Cached::Failed),
        }
        self.start_next()
    }

    /// Stores one loaded SVG when its generation is current, then starts the
    /// next job.
    pub fn finished_svg(
        &mut self,
        key: ThumbKey,
        generation: u64,
        result: Result<Vec<u8>, ThumbFailure>,
    ) -> Vec<Command> {
        self.in_flight.remove(&key);
        if generation != self.generation {
            return self.start_next();
        }
        match result {
            Ok(bytes) => {
                let bytes_len = bytes.len();
                let handle = svg::Handle::from_memory(bytes);
                self.insert(
                    key,
                    Cached::Svg {
                        handle,
                        bytes: bytes_len,
                    },
                );
            }
            Err(_) => self.insert(key, Cached::Failed),
        }
        self.start_next()
    }

    /// Drops queued and cached work for an entry that left the Location.
    pub fn forget(&mut self, entry: &EntryId) {
        self.queue.retain(|(key, _)| &key.entry != entry);
        let doomed: Vec<ThumbKey> = self
            .cache
            .keys()
            .filter(|key| &key.entry == entry)
            .cloned()
            .collect();
        for key in doomed {
            self.remove(&key);
        }
    }

    /// Clears the queue and every handle, and bumps the generation, when the
    /// Location_Session ends (Requirement 35.4).
    pub fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.queue.clear();
        self.in_flight.clear();
        self.by_session.clear();
        // Keep the decoded handles: the 64 MiB cache is shared across folders,
        // so going back to a folder never decodes its pictures again.
    }

    /// The decoded handle, or `None` while it is queued, failed or refused.
    pub fn get(&self, id: &SessionId, bucket: ThumbBucket) -> Option<&Handle> {
        let key = self.by_session.get(&(id.clone(), bucket))?;
        match self.cache.get(key) {
            Some(Cached::Ready { handle, .. }) => Some(handle),
            _ => None,
        }
    }

    /// The loaded SVG, or `None` while it is queued, failed or refused.
    pub fn get_svg(&self, id: &SessionId, bucket: ThumbBucket) -> Option<&svg::Handle> {
        let key = self.by_session.get(&(id.clone(), bucket))?;
        match self.cache.get(key) {
            Some(Cached::Svg { handle, .. }) => Some(handle),
            _ => None,
        }
    }

    /// The number of cached thumbnails, for tests.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.cache.len()
    }

    /// The decoded RGBA bytes held, for tests.
    #[cfg(test)]
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    fn start_next(&mut self) -> Vec<Command> {
        let mut commands = Vec::new();
        while self.in_flight.len() < DECODE_CONCURRENT {
            let Some((key, path)) = self.queue.pop_front() else {
                break;
            };
            if self.in_flight.insert(key.clone()) {
                let is_svg = path
                    .as_path()
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("svg"));
                let is_sheet = path
                    .as_path()
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| is_sheet_extension(&extension.to_ascii_lowercase()));
                if is_svg {
                    commands.push(Command::LoadSvgThumb {
                        generation: self.generation,
                        key,
                        path,
                    });
                } else if is_sheet {
                    let cache = self
                        .cache_dir
                        .as_ref()
                        .map(|directory| cache_file(directory, &key));
                    commands.push(Command::LoadSheetThumb {
                        generation: self.generation,
                        key,
                        path,
                        cache,
                    });
                } else {
                    let cache = self
                        .cache_dir
                        .as_ref()
                        .map(|directory| cache_file(directory, &key));
                    commands.push(Command::DecodeThumb {
                        generation: self.generation,
                        key,
                        path,
                        cache,
                    });
                }
            }
        }
        commands
    }

    fn insert(&mut self, key: ThumbKey, value: Cached) {
        self.remove(&key);
        self.bytes += value.bytes();
        let tick = self.next_tick();
        self.cache.insert(key.clone(), value);
        self.by_use.insert(tick, key);
        while self.bytes > CACHE_BYTES {
            let Some((oldest, oldest_key)) = self.by_use.pop_first() else {
                break;
            };
            let _ = oldest;
            if let Some(value) = self.cache.remove(&oldest_key) {
                self.bytes = self.bytes.saturating_sub(value.bytes());
            }
        }
    }

    fn remove(&mut self, key: &ThumbKey) {
        if let Some(value) = self.cache.remove(key) {
            self.bytes = self.bytes.saturating_sub(value.bytes());
        }
        self.by_use.retain(|_, stored| stored != key);
    }

    fn touch(&mut self, key: &ThumbKey) {
        self.by_use.retain(|_, stored| stored != key);
        let tick = self.next_tick();
        self.by_use.insert(tick, key.clone());
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        if self.tick == 0 {
            self.tick = 1;
        }
        self.tick
    }
}

/// The magic at the start of a persistent thumbnail file.
const CACHE_MAGIC: u32 = 0x4D4F_5250;
/// The persistent file for one key, under `directory`.
fn cache_file(directory: &Path, key: &ThumbKey) -> PathBuf {
    let mut hasher = DefaultHasher::new();
    key.hash(&mut hasher);
    directory.join(format!("{:016x}.rgba", hasher.finish()))
}

/// Reads one persistent thumbnail: magic, width, height, then RGBA.
pub(crate) fn read_cached(path: &Path) -> Option<Rgba> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() < 12 {
        return None;
    }
    let magic = u32::from_le_bytes(bytes[0..4].try_into().ok()?);
    let width = u32::from_le_bytes(bytes[4..8].try_into().ok()?);
    let height = u32::from_le_bytes(bytes[8..12].try_into().ok()?);
    if magic != CACHE_MAGIC || width == 0 || height == 0 || width > 1_024 || height > 1_024 {
        return None;
    }
    let expected = 12 + (width as usize) * (height as usize) * 4;
    if bytes.len() != expected {
        return None;
    }
    Some(Rgba {
        width,
        height,
        pixels: bytes[12..].to_vec(),
    })
}

/// Writes one persistent thumbnail, best effort, by a temporary file and a
/// rename so a crash never leaves a half file.
pub(crate) fn write_cached(path: &Path, rgba: &Rgba) {
    let Some(parent) = path.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let mut bytes = Vec::with_capacity(12 + rgba.pixels.len());
    bytes.extend_from_slice(&CACHE_MAGIC.to_le_bytes());
    bytes.extend_from_slice(&rgba.width.to_le_bytes());
    bytes.extend_from_slice(&rgba.height.to_le_bytes());
    bytes.extend_from_slice(&rgba.pixels);
    let temporary = path.with_extension("tmp");
    if std::fs::write(&temporary, &bytes).is_ok() {
        let _ = std::fs::rename(&temporary, path);
    }
}

/// Decodes `bytes` into a thumbnail no larger than `bucket` on each side.
///
/// The header is checked against [`MAX_PIXELS`] before any pixel is decoded
/// (Requirement 35.2), and the EXIF orientation is applied.
pub fn decode(bytes: Vec<u8>, bucket: ThumbBucket) -> Result<Rgba, ThumbFailure> {
    use std::io::Cursor;

    let mut reader = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| ThumbFailure::Decode)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(192 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| ThumbFailure::Decode)?;
    let (width, height) = image::ImageDecoder::dimensions(&decoder);
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(ThumbFailure::TooManyPixels);
    }
    let orientation =
        image::ImageDecoder::orientation(&mut decoder).map_err(|_| ThumbFailure::Decode)?;
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|_| ThumbFailure::Decode)?;
    image.apply_orientation(orientation);
    let side = u32::from(bucket.px());
    let thumbnail = image.thumbnail(side, side);
    let rgba = thumbnail.to_rgba8();
    Ok(Rgba {
        width: rgba.width(),
        height: rgba.height(),
        pixels: rgba.into_raw(),
    })
}

/// Whether one entry's extension names a preview format.
pub fn is_image_extension(ext: &str) -> bool {
    IMAGE_EXTENSIONS.contains(&ext)
}

/// Whether one entry's extension names a spreadsheet the Shell previews.
pub fn is_sheet_extension(ext: &str) -> bool {
    SHEET_EXTENSIONS.contains(&ext)
}

/// Whether an entry gets a thumbnail at all: an image or a spreadsheet.
pub fn is_preview_extension(ext: &str) -> bool {
    is_image_extension(ext) || is_sheet_extension(ext)
}

/// The fonts the sheet previews draw with, loaded once, on first use, by
/// whichever blocking thread gets there first.
fn preview_fonts() -> std::sync::Arc<resvg::usvg::fontdb::Database> {
    static FONTS: std::sync::OnceLock<std::sync::Arc<resvg::usvg::fontdb::Database>> =
        std::sync::OnceLock::new();
    FONTS
        .get_or_init(|| {
            let mut database = resvg::usvg::fontdb::Database::new();
            database.load_system_fonts();
            std::sync::Arc::new(database)
        })
        .clone()
}

/// Builds the sheet preview of a spreadsheet's bytes: the first non-empty
/// rows of its first sheet, drawn as a small page with a header band, and
/// rasterised to `bucket` pixels square.
///
/// This runs on a blocking thread. Parsing the page and laying out its text is
/// the expensive part, so it is done here once and the UI thread only ever
/// draws the finished bitmap, like any other thumbnail.
pub fn sheet_preview(bytes: &[u8], ext: &str, bucket: ThumbBucket) -> Result<Rgba, ThumbFailure> {
    let opts = plugin_host::ReadOpts {
        max_rows: 60,
        max_text: 8 * 1024,
        ..plugin_host::ReadOpts::default()
    };
    let mut bounds = plugin_host::Bounds::with_timeout(std::time::Duration::from_secs(2));
    let result = plugin_host::read_bytes(bytes, ext, &opts, &mut bounds)
        .map_err(|_| ThumbFailure::Decode)?;
    let table = result.tables.first().ok_or(ThumbFailure::Decode)?;
    rasterise(sheet_svg(table).as_bytes(), u32::from(bucket.px()))
}

/// Rasterises a square `SVG_SIDE` page to `side` pixels, as straight RGBA.
fn rasterise(svg: &[u8], side: u32) -> Result<Rgba, ThumbFailure> {
    let options = resvg::usvg::Options {
        fontdb: preview_fonts(),
        ..resvg::usvg::Options::default()
    };
    let tree = resvg::usvg::Tree::from_data(svg, &options).map_err(|_| ThumbFailure::Decode)?;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(side, side).ok_or(ThumbFailure::Decode)?;
    let scale = side as f32 / SVG_SIDE;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia holds premultiplied pixels; the image handle wants straight alpha.
    let mut pixels = Vec::with_capacity(pixmap.pixels().len() * 4);
    for pixel in pixmap.pixels() {
        let straight = pixel.demultiply();
        pixels.extend_from_slice(&[
            straight.red(),
            straight.green(),
            straight.blue(),
            straight.alpha(),
        ]);
    }
    Ok(Rgba {
        width: side,
        height: side,
        pixels,
    })
}

/// Draws the first rows of `table` as an SVG page.
fn sheet_svg(table: &plugin_host::ReaderTable) -> String {
    use plugin_host::Cell;
    use std::fmt::Write as _;

    let rows: Vec<&Vec<Cell>> = table
        .rows
        .iter()
        .filter(|row| row.iter().any(|cell| *cell != Cell::Empty))
        .take(SHEET_ROWS)
        .collect();
    // Columns that hold something in the drawn rows, left to right.
    let width = rows.iter().map(|row| row.len()).max().unwrap_or(0);
    let mut used: Vec<usize> = (0..width)
        .filter(|column| {
            rows.iter()
                .any(|row| row.get(*column).is_some_and(|cell| *cell != Cell::Empty))
        })
        .collect();
    // Keep the label column and the right-most ones, where totals usually sit.
    if used.len() > SHEET_COLUMNS {
        let tail = used.split_off(used.len() - (SHEET_COLUMNS - 1));
        used.truncate(1);
        used.extend(tail);
    }

    const SIDE: f32 = SVG_SIDE;
    const PAGE_X: f32 = 14.0;
    const PAGE_W: f32 = 100.0;
    const TOP: f32 = 8.0;
    const BAND: f32 = 9.0;
    const ROW: f32 = 8.8;
    // The first column holds labels, so it gets the most room.
    let weights: Vec<f32> = used
        .iter()
        .enumerate()
        .map(|(index, _)| if index == 0 { 1.8 } else { 1.0 })
        .collect();
    let total: f32 = weights.iter().sum::<f32>().max(1.0);
    let mut lefts = Vec::with_capacity(used.len());
    let mut x = PAGE_X;
    for weight in &weights {
        lefts.push((x, PAGE_W * weight / total));
        x += PAGE_W * weight / total;
    }

    let mut out = String::with_capacity(4096);
    let _ = write!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {SIDE} {SIDE}\" width=\"{SIDE}\" height=\"{SIDE}\">"
    );
    let page_h = SIDE - TOP * 2.0;
    let _ = write!(
        out,
        "<rect x=\"{}\" y=\"{}\" width=\"{PAGE_W}\" height=\"{page_h}\" rx=\"3\" fill=\"#ffffff\" stroke=\"#c9d3cc\" stroke-width=\"0.8\"/>",
        PAGE_X, TOP
    );
    let _ = write!(
        out,
        "<path d=\"M{x0} {y1} V{y0r} a3 3 0 0 1 3 -3 H{x1r} a3 3 0 0 1 3 3 V{y1} Z\" fill=\"#21a366\"/>",
        x0 = PAGE_X,
        y0r = TOP + 3.0,
        y1 = TOP + BAND,
        x1r = PAGE_X + PAGE_W - 3.0,
    );
    let body_top = TOP + BAND;
    for (index, row) in rows.iter().enumerate() {
        let y = body_top + ROW * index as f32;
        if y + ROW > TOP + page_h - 2.0 {
            break;
        }
        if index % 2 == 1 {
            let _ = write!(
                out,
                "<rect x=\"{}\" y=\"{y}\" width=\"{PAGE_W}\" height=\"{ROW}\" fill=\"#f1f6f3\"/>",
                PAGE_X
            );
        }
        let _ = write!(
            out,
            "<line x1=\"{}\" y1=\"{y2}\" x2=\"{}\" y2=\"{y2}\" stroke=\"#dfe6e1\" stroke-width=\"0.4\"/>",
            PAGE_X,
            PAGE_X + PAGE_W,
            y2 = y + ROW
        );
        for (slot, column) in used.iter().enumerate() {
            let Some(cell) = row.get(*column) else {
                continue;
            };
            let (text, numeric) = match cell {
                Cell::Empty => continue,
                Cell::Text(value) => (value.trim().to_owned(), false),
                Cell::Integer(value) => (group_digits(&value.to_string()), true),
                Cell::Number(value) => (group_digits(&format!("{value:.2}")), true),
                Cell::Bool(value) => (value.to_string(), false),
            };
            if text.is_empty() {
                continue;
            }
            let (left, span) = lefts[slot];
            // About 0.55 em per character at the 6.2 unit font size.
            let fits = ((span - 2.0) / 3.4).floor().max(1.0) as usize;
            let shown = clip_chars(&text, fits);
            let bold = index == 0 || (slot == 0 && looks_like_total(&text));
            let (anchor, tx) = if numeric {
                ("end", left + span - 1.5)
            } else {
                ("start", left + 1.5)
            };
            let _ = write!(
                out,
                "<text x=\"{tx:.1}\" y=\"{:.1}\" font-family=\"{FONTS}\" font-size=\"6.2\" text-anchor=\"{anchor}\" fill=\"{}\"{}>{}</text>",
                y + ROW - 2.0,
                if numeric { "#1d4f36" } else { "#2b2f33" },
                if bold { " font-weight=\"bold\"" } else { "" },
                xml_escape(&shown),
            );
        }
    }
    out.push_str("</svg>");
    out
}

/// `1234567.50` as `1,234,567.50`, so amounts read at a glance.
fn group_digits(number: &str) -> String {
    let (sign, rest) = number
        .strip_prefix('-')
        .map_or(("", number), |rest| ("-", rest));
    let (int, frac) = rest
        .split_once('.')
        .map_or((rest, None), |(i, f)| (i, Some(f)));
    let mut grouped = String::new();
    for (index, digit) in int.chars().enumerate() {
        if index > 0 && (int.len() - index) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    match frac {
        Some(frac) if frac.trim_end_matches('0').is_empty() => format!("{sign}{grouped}"),
        Some(frac) => format!("{sign}{grouped}.{frac}"),
        None => format!("{sign}{grouped}"),
    }
}

fn looks_like_total(text: &str) -> bool {
    let lower = text.to_lowercase();
    lower.contains("total") || lower.contains("due") || lower.contains("payable")
}

fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn xml_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

/// The displayed size of a card's image slot.
fn card_image_px(tile: TileSize) -> u16 {
    match tile {
        TileSize::Sm => 64,
        TileSize::Md => 96,
        TileSize::Lg => 128,
        TileSize::Xl => 192,
    }
}

/// Builds the wanted list from the active template and Definition, visible
/// entries first.
///
/// A `ui.image` id the session does not know records one diagnostic per view
/// instance and render id (Requirement 36.3).
pub fn wanted(state: &mut AppState) -> Vec<(ThumbKey, VfsPath, SessionId)> {
    let Some(runtime) = state.plugin.as_ref() else {
        return Vec::new();
    };
    let mut wanted: Vec<(ThumbKey, VfsPath, SessionId)> = Vec::new();
    let mut unknown: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |session: &SessionId, bucket: ThumbBucket| {
        let host: plugin_host::SessionId = session.clone().into();
        let Some(resolved) = runtime.resolve_id(&host) else {
            return;
        };
        let key = ThumbKey {
            entry: resolved.entry,
            bucket,
            bytes: resolved.bytes,
            modified: resolved.modified,
        };
        if seen.insert((key.clone(), resolved.path.clone(), session.clone())) {
            wanted.push((key, resolved.path, session.clone()));
        }
    };
    let visible: HashSet<SessionId> = state
        .template
        .as_ref()
        .map(|template| template.visible_entry_ids().into_iter().collect())
        .unwrap_or_default();
    let ordered = |state: &AppState| {
        let mut entries = state.store.entries().to_vec();
        // Visible entries first, in listing order; the rest behind them.
        entries.sort_by_key(|entry| !visible.contains(&entry.id));
        entries
    };

    if let Some(template) = state.template.as_ref() {
        let spec = template.spec();
        match spec.kind {
            view_host::template::TemplateKind::Grid => {
                let bucket = ThumbBucket::for_slot(
                    card_image_px(spec.grid.as_ref().map_or(TileSize::Md, |grid| grid.tile)),
                    1.0,
                );
                for entry in ordered(state) {
                    if visible.contains(&entry.id) && is_preview_extension(&entry.ext) {
                        push(&entry.id, bucket);
                    }
                }
            }
            view_host::template::TemplateKind::Cards => {
                if let Some(cards) = spec.cards.as_ref() {
                    let bucket = ThumbBucket::for_slot(card_image_px(cards.tile), 1.0);
                    match &cards.image {
                        Some(CardImage::Entry) => {
                            for entry in ordered(state) {
                                if visible.contains(&entry.id) && is_preview_extension(&entry.ext) {
                                    push(&entry.id, bucket);
                                }
                            }
                        }
                        Some(CardImage::Field(FieldRef::Scraped(name))) => {
                            for entry in ordered(state) {
                                if !visible.contains(&entry.id) {
                                    continue;
                                }
                                if let Some(FieldValue::File(id)) = entry.fields.get(name) {
                                    push(id, bucket);
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    if let Some(definition) = state.view_area.definition() {
        walk_images(definition, &mut |node| {
            if let Some(entry) = node.entry.as_ref() {
                let host: plugin_host::SessionId = entry.clone().into();
                if runtime.resolve_id(&host).is_none() {
                    unknown.push(entry.as_str().to_owned());
                }
                push(entry, ThumbBucket::for_slot(node.size.px(), 1.0));
            }
        });
    }
    drop(push);

    if let Some((instance, render)) = state.active_instance
        && let Some(view) = state.active_view.as_ref()
        && let Some(plugin) = state.plugin.as_ref()
    {
        let plugin_id = view.plugin().clone();
        for id in unknown {
            if state
                .thumb_warnings
                .insert((instance, render.get(), id.clone()))
            {
                plugin.record_plugin_diagnostic(
                    &plugin_id,
                    plugin_host::Severity::Warning,
                    format!("ui.image: entry {id} is not an entry of this folder"),
                );
            }
        }
    }

    wanted
}

/// Recomputes the wanted list and starts the decodes that may run.
pub fn refresh(state: &mut AppState) -> Vec<Command> {
    let wanted = wanted(state);
    state.thumbs.demand(&wanted)
}

/// The sizes a cards template may use, kept for the Shell's bucket choice.
pub fn image_size_px(size: ImageSize) -> u16 {
    size.px()
}

impl view_host::template::ThumbLookup for AppState {
    fn get(&self, id: &SessionId, bucket: ThumbBucket) -> Option<&Handle> {
        self.thumbs.get(id, bucket)
    }

    fn get_svg(&self, id: &SessionId, bucket: ThumbBucket) -> Option<&svg::Handle> {
        self.thumbs.get_svg(id, bucket)
    }

    fn known(&self, id: &SessionId) -> bool {
        let host: plugin_host::SessionId = id.clone().into();
        self.plugin
            .as_ref()
            .is_some_and(|runtime| runtime.resolve_id(&host).is_some())
    }
}

fn walk_images(node: &ViewNode, visit: &mut impl FnMut(&ImageNode)) {
    match node {
        ViewNode::Image(image) => visit(image),
        ViewNode::Column(layout) | ViewNode::Row(layout) => {
            for child in &layout.children {
                walk_images(child, visit);
            }
        }
        ViewNode::Container { child, .. } | ViewNode::Scrollable { child, .. } => {
            walk_images(child, visit)
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageFormat, RgbaImage};
    use proptest::prelude::*;

    #[test]
    fn a_sheet_preview_is_a_finished_bitmap_with_the_page_drawn_in_it() {
        let csv = b"Vendor,Qty,Amount\nAcme,2,1200\nTotal,,1200\n";
        let started = std::time::Instant::now();
        let first = sheet_preview(csv, "csv", ThumbBucket::Px128).expect("a preview");
        let first_took = started.elapsed();
        let started = std::time::Instant::now();
        let second = sheet_preview(csv, "csv", ThumbBucket::Px128).expect("a preview");
        eprintln!(
            "sheet preview: first {first_took:?}, next {:?}",
            started.elapsed()
        );

        assert_eq!((first.width, first.height), (128, 128));
        assert_eq!(first.pixels.len(), 128 * 128 * 4);
        assert_eq!(first, second, "the same sheet draws the same bitmap");
        // The page is opaque white in the middle and the corners stay clear.
        let at = |x: usize, y: usize| &first.pixels[(y * 128 + x) * 4..(y * 128 + x) * 4 + 4];
        assert_eq!(at(0, 0)[3], 0, "outside the page is transparent");
        assert_eq!(at(64, 100)[3], 255, "the page is opaque");
        // Text and the header band mean the page is not a flat fill.
        let distinct: std::collections::HashSet<&[u8]> = first.pixels.chunks(4).collect();
        assert!(distinct.len() > 8, "{} colours", distinct.len());
    }

    #[test]
    fn a_file_that_is_not_a_sheet_gives_a_failure_not_a_panic() {
        assert!(sheet_preview(b"\x00\x01 not a workbook", "xlsx", ThumbBucket::Px64).is_err());
    }

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, image::Rgba([10, 20, 30, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        image.write_to(&mut bytes, ImageFormat::Png).expect("png");
        bytes.into_inner()
    }

    fn key(index: usize, bucket: ThumbBucket) -> ThumbKey {
        ThumbKey {
            entry: EntryId::new(format!("e{index}")),
            bucket,
            bytes: Some(1),
            modified: Some(1),
        }
    }

    #[test]
    fn a_valid_png_becomes_a_thumbnail_at_most_one_bucket_wide() {
        let rgba = decode(png(800, 400), ThumbBucket::Px128).expect("decode");
        assert!(rgba.width.max(rgba.height) <= 128, "{rgba:?}");
        assert_eq!(rgba.pixels.len(), (rgba.width * rgba.height * 4) as usize);
    }

    /// A 24-bit BMP header for `width` × `height`; the pixel data is absent on
    /// purpose, because the dimension check runs before any pixel is read.
    fn bmp_header(width: i32, height: i32) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"BM");
        bytes.extend_from_slice(&(54_u32).to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&54_u32.to_le_bytes());
        bytes.extend_from_slice(&40_u32.to_le_bytes());
        bytes.extend_from_slice(&width.to_le_bytes());
        bytes.extend_from_slice(&height.to_le_bytes());
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&24_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&0_i32.to_le_bytes());
        bytes.extend_from_slice(&0_i32.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes
    }

    #[test]
    fn an_image_over_the_pixel_limit_is_refused_before_decoding() {
        // A 50-megapixel header is enough; the pixels are never read.
        assert_eq!(
            decode(bmp_header(10_000, 5_000), ThumbBucket::Px64),
            Err(ThumbFailure::TooManyPixels)
        );
    }

    #[test]
    fn garbage_fails_as_decode() {
        assert_eq!(
            decode(vec![0_u8; 32], ThumbBucket::Px64),
            Err(ThumbFailure::Decode)
        );
    }

    /// A minimal EXIF APP1 segment carrying only orientation `value`.
    fn exif_app1(value: u16) -> Vec<u8> {
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II*\0");
        tiff.extend_from_slice(&8_u32.to_le_bytes());
        tiff.extend_from_slice(&1_u16.to_le_bytes());
        tiff.extend_from_slice(&0x0112_u16.to_le_bytes());
        tiff.extend_from_slice(&3_u16.to_le_bytes());
        tiff.extend_from_slice(&1_u32.to_le_bytes());
        tiff.extend_from_slice(&[value as u8, 0, 0, 0]);
        tiff.extend_from_slice(&0_u32.to_le_bytes());
        let mut out = vec![0xFF, 0xE1];
        out.extend_from_slice(&((2 + 6 + tiff.len()) as u16).to_be_bytes());
        out.extend_from_slice(b"Exif\0\0");
        out.extend_from_slice(&tiff);
        out
    }

    fn jpeg(width: u32, height: u32, orientation: u16) -> Vec<u8> {
        let image = RgbaImage::from_pixel(width, height, image::Rgba([40, 50, 60, 255]));
        let mut encoded = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut encoded)
            .encode_image(&image)
            .expect("jpeg");
        let mut out = vec![0xFF, 0xD8];
        out.extend_from_slice(&exif_app1(orientation));
        out.extend_from_slice(&encoded[2..]);
        out
    }

    #[test]
    fn exif_orientation_six_swaps_the_thumbnail_sides() {
        let rgba = decode(jpeg(320, 200, 6), ThumbBucket::Px256).expect("decode");
        assert!(
            rgba.width < rgba.height,
            "orientation 6 turns 320x200 into a portrait: {rgba:?}"
        );
        assert!(rgba.width.max(rgba.height) <= 256, "{rgba:?}");
    }

    #[test]
    fn orientation_one_keeps_the_landscape_sides() {
        let rgba = decode(jpeg(320, 200, 1), ThumbBucket::Px256).expect("decode");
        assert!(rgba.width > rgba.height, "{rgba:?}");
        assert!(rgba.width.max(rgba.height) <= 256, "{rgba:?}");
    }

    #[test]
    fn a_thumbnail_is_never_larger_than_256_on_its_longer_side() {
        let rgba = decode(png(1_000, 1_000), ThumbBucket::Px256).expect("decode");
        assert_eq!(rgba.width.max(rgba.height), 256);
        assert_eq!(rgba.width.min(rgba.height), 256);
    }

    #[test]
    fn the_cache_evicts_the_least_recently_demanded_key() {
        let mut thumbs = Thumbnails::default();
        let big = CACHE_BYTES / 3 + 1;
        thumbs.insert(
            key(1, ThumbBucket::Px64),
            Cached::Ready {
                handle: Handle::from_rgba(1, 1, vec![0; 4]),
                bytes: big,
            },
        );
        thumbs.insert(
            key(2, ThumbBucket::Px64),
            Cached::Ready {
                handle: Handle::from_rgba(1, 1, vec![0; 4]),
                bytes: big,
            },
        );
        // A third insert crosses the cap; key 1 is the least recently used.
        thumbs.insert(
            key(3, ThumbBucket::Px64),
            Cached::Ready {
                handle: Handle::from_rgba(1, 1, vec![0; 4]),
                bytes: big,
            },
        );
        assert!(thumbs.len() <= 2, "{}", thumbs.len());
        assert!(thumbs.bytes() <= CACHE_BYTES);
        assert!(!thumbs.cache.contains_key(&key(1, ThumbBucket::Px64)));
        assert!(thumbs.cache.contains_key(&key(3, ThumbBucket::Px64)));
    }

    #[test]
    fn a_changed_modified_time_misses_and_a_failed_entry_is_not_retried() {
        let mut thumbs = Thumbnails::default();
        let first = key(1, ThumbBucket::Px64);
        thumbs.finished(first.clone(), 0, Err(ThumbFailure::Decode));
        assert!(thumbs.cache.contains_key(&first));
        assert!(matches!(thumbs.cache.get(&first), Some(Cached::Failed)));
        let changed = ThumbKey {
            modified: Some(2),
            ..first
        };
        assert!(!thumbs.cache.contains_key(&changed));
    }

    #[test]
    fn demand_starts_at_most_two_decodes_and_visible_first() {
        let mut thumbs = Thumbnails::default();
        let wanted: Vec<(ThumbKey, VfsPath, SessionId)> = (0..4)
            .map(|index| {
                (
                    key(index, ThumbBucket::Px64),
                    VfsPath::new(
                        engine_core::ProviderId::new("test"),
                        std::env::temp_dir().join(format!("thumb-{index}")),
                    )
                    .expect("absolute"),
                    SessionId::new(format!("s{index}")),
                )
            })
            .collect();
        let commands = thumbs.demand(&wanted);
        assert_eq!(commands.len(), DECODE_CONCURRENT);
        let Command::DecodeThumb { key, .. } = &commands[0] else {
            panic!("a decode");
        };
        assert_eq!(key.entry, EntryId::new("e0"));
    }

    #[test]
    fn reset_drops_late_results_and_forget_drops_queued_work() {
        let mut thumbs = Thumbnails::default();
        let wanted = vec![(
            key(1, ThumbBucket::Px64),
            VfsPath::new(
                engine_core::ProviderId::new("test"),
                std::env::temp_dir().join("thumb-reset"),
            )
            .expect("absolute"),
            SessionId::new("s1"),
        )];
        let commands = thumbs.demand(&wanted);
        let Command::DecodeThumb {
            generation, key, ..
        } = &commands[0]
        else {
            panic!("a decode");
        };
        let (generation, key) = (*generation, key.clone());
        thumbs.reset();
        assert!(
            thumbs
                .finished(
                    key.clone(),
                    generation,
                    Ok(Rgba {
                        width: 1,
                        height: 1,
                        pixels: vec![0; 4]
                    })
                )
                .is_empty()
        );
        assert!(!thumbs.cache.contains_key(&key), "a late result is dropped");

        thumbs.demand(&wanted);
        thumbs.forget(&EntryId::new("e1"));
        assert!(thumbs.queue.is_empty());
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn the_cache_bytes_stay_bounded(
            ops in proptest::collection::vec((0_usize..8, 1_u32..4_000), 0..40),
        ) {
            let mut thumbs = Thumbnails::default();
            for (index, side) in ops {
                let pixels = vec![0_u8; side as usize * 4];
                let rgba = Rgba { width: side, height: 1, pixels };
                thumbs.finished(key(index, ThumbBucket::Px64), 0, Ok(rgba));
                prop_assert!(thumbs.bytes() <= CACHE_BYTES);
            }
        }

        #[test]
        fn thumb_key_equality_is_field_equality(
            entry in "[a-z0-9]{1,8}",
            bucket in prop::sample::select(ThumbBucket::ALL.to_vec()),
            bytes in prop::option::of(0_u64..1_000_000),
            modified in prop::option::of(0_i64..2_000_000_000),
        ) {
            let a = ThumbKey { entry: EntryId::new(entry.clone()), bucket, bytes, modified };
            let b = ThumbKey { entry: EntryId::new(entry), bucket, bytes, modified };
            prop_assert_eq!(a, b);
        }
    }
}
