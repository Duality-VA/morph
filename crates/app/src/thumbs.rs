//! The Thumbnail_Cache and the decode queue (Requirements 34 and 35).
//!
//! The Shell decodes here, on the Async_Runtime's blocking threads, and hands
//! `view-host` a finished RGBA handle. No decode runs on the UI_Thread, and a
//! broken image records no plugin diagnostic.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use engine_core::{EntryId, VfsPath};
use iced::widget::image::Handle;
use view_model::action::SessionId;
use view_model::field::FieldRef;
use view_model::node::{ImageNode, ImageSize, ViewNode};
use view_model::template::{CardImage, ThumbBucket, TileSize};
use view_model::value::FieldValue;

use crate::command::Command;
use crate::state::AppState;

/// The most decodes that may run at once (PD-21).
pub const DECODE_CONCURRENT: usize = 2;
/// The largest file the Shell reads for a thumbnail (PD-21).
pub const MAX_INPUT_BYTES: u64 = 20 * 1024 * 1024;
/// The largest image, in pixels, the Shell decodes (PD-21).
pub const MAX_PIXELS: u64 = 40_000_000;
/// The most decoded RGBA bytes the cache holds (PD-21).
pub const CACHE_BYTES: usize = 64 * 1024 * 1024;
/// The six extensions whose entries want a thumbnail, in lower case.
pub const IMAGE_EXTENSIONS: [&str; 6] = ["png", "jpg", "jpeg", "gif", "webp", "bmp"];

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
    /// The bytes do not decode as one of the six formats.
    Decode,
    /// The read failed.
    Read,
}

#[derive(Debug)]
enum Cached {
    Ready { handle: Handle, bytes: usize },
    Failed,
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
}

impl Thumbnails {
    /// Queues `wanted` (visible first), binds each id to its key, and returns
    /// the decodes to start, at most [`DECODE_CONCURRENT`] in flight.
    pub fn demand(&mut self, wanted: &[(ThumbKey, VfsPath)]) -> Vec<Command> {
        self.by_session.clear();
        let mut seen = HashSet::new();
        let mut queue = VecDeque::new();
        for (key, path) in wanted {
            self.by_session.insert(
                (SessionId::new(key.entry.as_str()), key.bucket),
                key.clone(),
            );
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
        self.cache.clear();
        self.by_use.clear();
        self.bytes = 0;
    }

    /// The decoded handle, or `None` while it is queued, failed or refused.
    pub fn get(&self, id: &SessionId, bucket: ThumbBucket) -> Option<&Handle> {
        let key = self.by_session.get(&(id.clone(), bucket))?;
        match self.cache.get(key) {
            Some(Cached::Ready { handle, .. }) => Some(handle),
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
                commands.push(Command::DecodeThumb {
                    generation: self.generation,
                    key,
                    path,
                });
            }
        }
        commands
    }

    fn insert(&mut self, key: ThumbKey, value: Cached) {
        self.remove(&key);
        let bytes = match &value {
            Cached::Ready { bytes, .. } => *bytes,
            Cached::Failed => 0,
        };
        self.bytes += bytes;
        let tick = self.next_tick();
        self.cache.insert(key.clone(), value);
        self.by_use.insert(tick, key);
        while self.bytes > CACHE_BYTES {
            let Some((oldest, oldest_key)) = self.by_use.pop_first() else {
                break;
            };
            let _ = oldest;
            if let Some(Cached::Ready { bytes, .. }) = self.cache.remove(&oldest_key) {
                self.bytes = self.bytes.saturating_sub(bytes);
            }
        }
    }

    fn remove(&mut self, key: &ThumbKey) {
        if let Some(Cached::Ready { bytes, .. }) = self.cache.remove(key) {
            self.bytes = self.bytes.saturating_sub(bytes);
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

/// Whether one entry's extension names one of the six decoders.
pub fn is_image_extension(ext: &str) -> bool {
    IMAGE_EXTENSIONS.contains(&ext)
}

/// The displayed size of a card's image slot.
fn card_image_px(tile: TileSize) -> u16 {
    match tile {
        TileSize::Sm => 64,
        TileSize::Md => 96,
        TileSize::Lg => 128,
    }
}

/// Builds the wanted list from the active template and Definition, visible
/// entries first.
///
/// A `ui.image` id the session does not know records one diagnostic per view
/// instance and render id (Requirement 36.3).
pub fn wanted(state: &mut AppState) -> Vec<(ThumbKey, VfsPath)> {
    let Some(runtime) = state.plugin.as_ref() else {
        return Vec::new();
    };
    let mut wanted: Vec<(ThumbKey, VfsPath)> = Vec::new();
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
        if seen.insert((key.clone(), resolved.path.clone())) {
            wanted.push((key, resolved.path));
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
                    if is_image_extension(&entry.ext) {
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
                                if is_image_extension(&entry.ext) {
                                    push(&entry.id, bucket);
                                }
                            }
                        }
                        Some(CardImage::Field(FieldRef::Scraped(name))) => {
                            for entry in ordered(state) {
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
        let wanted: Vec<(ThumbKey, VfsPath)> = (0..4)
            .map(|index| {
                (
                    key(index, ThumbBucket::Px64),
                    VfsPath::new(
                        engine_core::ProviderId::new("test"),
                        std::env::temp_dir().join(format!("thumb-{index}")),
                    )
                    .expect("absolute"),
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
