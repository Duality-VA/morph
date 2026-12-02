//! Property 21: Readers are total, bounded and deterministic.

use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use plugin_host::limits::{
    READER_CELLS_PER_ROW, READER_MAX_TEXT_BYTES, READER_OUTPUT_BYTES, READER_SHEETS_RETURNED,
};
use plugin_host::{
    Bounds, Cell, Deadline, MetaValue, ReadOpts, ReaderKind, ReaderResult, detect_kind, read_bytes,
    text_form,
};
use proptest::prelude::*;

const EXTS: &[&str] = &[
    "xlsx", "xls", "xlsb", "ods", "csv", "tsv", "pdf", "docx", "jpg", "jpeg", "png", "gif", "webp",
    "bmp", "tiff", "zip", "tar", "gz", "7z", "txt", "md", "json", "xyz", "bin", "",
];

fn fixtures() -> &'static Vec<(String, Vec<u8>)> {
    static FIXTURES: OnceLock<Vec<(String, Vec<u8>)>> = OnceLock::new();
    FIXTURES.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/demo");
        let mut files = Vec::new();
        for folder in ["bills", "office"] {
            let Ok(entries) = std::fs::read_dir(root.join(folder)) else {
                continue;
            };
            for entry in entries.flatten() {
                if entry.file_type().is_ok_and(|kind| kind.is_file()) {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    if let Ok(bytes) = std::fs::read(entry.path()) {
                        files.push((name, bytes));
                    }
                }
            }
        }
        files.sort_by(|left, right| left.0.cmp(&right.0));
        files
    })
}

fn size_of(result: &ReaderResult) -> usize {
    fn cell(cell: &Cell) -> usize {
        match cell {
            Cell::Text(text) => text.len() + 8,
            _ => 16,
        }
    }
    fn meta(value: &MetaValue) -> usize {
        match value {
            MetaValue::Text(text) => text.len() + 8,
            MetaValue::Integer(_) | MetaValue::Number(_) | MetaValue::Bool(_) => 16,
            MetaValue::List(values) => values.iter().map(|value| meta(value) + 8).sum(),
            MetaValue::Map(map) => map
                .iter()
                .map(|(key, value)| key.len() + meta(value) + 16)
                .sum(),
        }
    }
    let text = result.text.as_ref().map_or(0, String::len);
    let meta = result
        .meta
        .iter()
        .map(|(key, value)| key.len() + meta(value) + 16)
        .sum::<usize>();
    let tables = result
        .tables
        .iter()
        .map(|table| {
            table.name.len()
                + table
                    .rows
                    .iter()
                    .map(|row| row.iter().map(cell).sum::<usize>() + 32)
                    .sum::<usize>()
                + 64
        })
        .sum::<usize>();
    text + meta + tables
}

fn check(bytes: &[u8], ext: &str, opts: &ReadOpts) {
    let deadline = Deadline::after(Duration::from_secs(1));
    let started = Instant::now();
    let mut bounds = Bounds::new(deadline);
    let outcome = read_bytes(bytes, ext, opts, &mut bounds);
    assert!(
        started.elapsed() < Duration::from_millis(1_500),
        "a reader took {:?} for {ext}",
        started.elapsed()
    );
    let kind = detect_kind(bytes, ext);
    assert_eq!(kind, detect_kind(bytes, ext), "unstable detection");
    if let Ok(result) = &outcome {
        assert!(
            size_of(result) <= READER_OUTPUT_BYTES,
            "output over the cap"
        );
        if let Some(text) = &result.text {
            assert!(text.len() <= READER_MAX_TEXT_BYTES as usize);
        }
        assert!(result.tables.len() <= READER_SHEETS_RETURNED);
        for table in &result.tables {
            assert!(table.rows.len() <= opts.max_rows as usize);
            for row in &table.rows {
                assert!(row.len() <= READER_CELLS_PER_ROW);
            }
        }
        if kind != ReaderKind::Unknown {
            assert!(
                matches!(result.kind, ReaderKind::Text) || result.kind == kind,
                "kind changed during the read"
            );
        }
    }
    assert!(text_form(&outcome).len() <= 4096);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn readers_are_total_bounded_and_deterministic(
        bytes in prop::collection::vec(any::<u8>(), 0..=64 * 1024),
        ext in prop::sample::select(EXTS),
    ) {
        check(&bytes, ext, &ReadOpts::default());
    }

    #[test]
    fn valid_signatures_followed_by_random_bytes_are_total(
        seed in prop::collection::vec(any::<u8>(), 0..=32 * 1024),
        signature in 0_u8..7,
        ext in prop::sample::select(EXTS),
    ) {
        let mut bytes = match signature {
            0 => b"\x89PNG\r\n\x1a\n".to_vec(),
            1 => b"%PDF-1.7\n".to_vec(),
            2 => b"PK\x03\x04".to_vec(),
            3 => b"\xD0\xCF\x11\xE0\xA1\xB1\x1A\xE1".to_vec(),
            4 => b"\x1F\x8B".to_vec(),
            5 => b"II*\0".to_vec(),
            _ => b"{\"a\":".to_vec(),
        };
        bytes.extend_from_slice(&seed);
        check(&bytes, ext, &ReadOpts::default());
    }

    #[test]
    fn truncated_and_flipped_fixtures_are_total(
        index in 0_usize..64,
        cut in 0_usize..1000,
        flip in 0_usize..1000,
    ) {
        let fixtures = fixtures();
        if fixtures.is_empty() {
            return Ok(());
        }
        let (name, bytes) = &fixtures[index % fixtures.len()];
        let end = bytes.len() * cut.min(1000) / 1000;
        let mut changed = bytes[..end].to_vec();
        if !changed.is_empty() {
            let at = flip % changed.len();
            changed[at] ^= 0x01;
        }
        let ext = Path::new(name).extension().and_then(|ext| ext.to_str()).unwrap_or("");
        check(&changed, ext, &ReadOpts::default());
    }
}
