//! Reader fixture and bounds tests (Requirements 28 to 31, 43.4).

use std::io::Write;
use std::path::{Path, PathBuf};

use plugin_host::{
    Bounds, Cell, MetaValue, ReadOpts, ReaderError, ReaderKind, detect_kind, read_bytes,
};

fn fixture(folder: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/demo")
        .join(folder)
        .join(name)
}

fn read(name: &str, folder: &str) -> plugin_host::ReaderResult {
    let path = fixture(folder, name);
    let bytes = std::fs::read(&path).expect("the fixture");
    let ext = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    read_bytes(&bytes, ext, &ReadOpts::default(), &mut Bounds::unbounded())
        .unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn meta_text(result: &plugin_host::ReaderResult, key: &str) -> Option<String> {
    match result.meta.get(key) {
        Some(MetaValue::Text(text)) => Some(text.clone()),
        _ => None,
    }
}

fn meta_int(result: &plugin_host::ReaderResult, key: &str) -> Option<i64> {
    match result.meta.get(key) {
        Some(MetaValue::Integer(value)) => Some(*value),
        _ => None,
    }
}

#[test]
fn every_bill_reads_as_a_spreadsheet_with_a_header_or_labels() {
    let mut names: Vec<String> = std::fs::read_dir(fixture("bills", ""))
        .expect("bills")
        .filter_map(|entry| entry.ok())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.ends_with(".xlsx"))
        .collect();
    names.sort();
    assert_eq!(names.len(), 8);
    for name in names {
        let result = read(&name, "bills");
        assert_eq!(result.kind, ReaderKind::Spreadsheet, "{name}");
        assert_eq!(result.tables.len(), 1, "{name}");
        assert!(result.tables[0].columns >= 2, "{name}");
        let sheets = result.meta.get("sheets").expect("sheets");
        assert!(matches!(sheets, MetaValue::List(rows) if rows.len() == 1));
    }
}

#[test]
fn the_pdf_reports_pages_and_metadata() {
    let result = read("report.pdf", "office");
    assert_eq!(result.kind, ReaderKind::Pdf);
    assert_eq!(meta_int(&result, "pages"), Some(3));
    assert_eq!(
        meta_text(&result, "title").as_deref(),
        Some("Quarterly Report")
    );
    assert_eq!(
        meta_text(&result, "author").as_deref(),
        Some("Ada Lovelace")
    );
    assert!(
        result
            .text
            .as_deref()
            .is_some_and(|text| text.contains("Quarterly report")),
        "{:?}",
        result.text
    );
}

#[test]
fn the_docx_reports_paragraphs_and_core_properties() {
    let result = read("memo.docx", "office");
    assert_eq!(result.kind, ReaderKind::Docx);
    assert!(
        result
            .text
            .as_deref()
            .is_some_and(|text| text.contains("Monthly memo")),
        "{:?}",
        result.text
    );
    assert_eq!(meta_text(&result, "title").as_deref(), Some("Finance Memo"));
    assert_eq!(
        meta_text(&result, "author").as_deref(),
        Some("Grace Hopper")
    );
    assert_eq!(
        meta_text(&result, "created").as_deref(),
        Some("2026-11-19T14:05:00")
    );
}

#[test]
fn the_images_report_dimensions_exif_and_orientation() {
    let photo = read("photo.jpg", "office");
    assert_eq!(photo.kind, ReaderKind::Image);
    assert_eq!(meta_int(&photo, "width"), Some(640));
    assert_eq!(meta_int(&photo, "height"), Some(480));
    assert_eq!(meta_text(&photo, "format").as_deref(), Some("jpeg"));
    assert_eq!(
        meta_text(&photo, "taken").as_deref(),
        Some("2026-11-20T10:00:00")
    );
    assert_eq!(
        meta_text(&photo, "camera").as_deref(),
        Some("MorphCam X2 Pro")
    );
    assert_eq!(meta_int(&photo, "orientation"), Some(1));

    let rotated = read("rotated.jpg", "office");
    assert_eq!(meta_int(&rotated, "orientation"), Some(6));
}

#[test]
fn the_delimited_file_reads_with_its_delimiter() {
    let result = read("data.csv", "office");
    assert_eq!(result.kind, ReaderKind::Spreadsheet);
    assert_eq!(meta_text(&result, "delimiter").as_deref(), Some(";"));
    assert_eq!(
        result.tables[0].header.as_deref(),
        Some(["item".to_owned(), "quantity".to_owned(), "price".to_owned()].as_slice())
    );
    assert_eq!(result.tables[0].rows[1][1], Cell::Integer(12));
    assert_eq!(result.tables[0].rows[1][2], Cell::Number(4.5));
}

#[test]
fn the_unknown_file_reports_size_and_extension() {
    let result = read("random.xyz", "office");
    assert_eq!(result.kind, ReaderKind::Unknown);
    assert_eq!(meta_int(&result, "size"), Some(1024));
    assert_eq!(meta_text(&result, "ext").as_deref(), Some("xyz"));
    assert!(result.text.is_none());
    assert!(result.tables.is_empty());
}

#[test]
fn the_zip_lists_its_members_without_content() {
    let result = read("bundle.zip", "office");
    assert_eq!(result.kind, ReaderKind::Archive);
    assert_eq!(meta_text(&result, "format").as_deref(), Some("zip"));
    assert_eq!(meta_int(&result, "entries"), Some(2));
    assert!(result.text.expect("names").contains("notes/a.txt"));
}

#[test]
fn a_misnamed_file_is_read_by_its_content() {
    let xlsx = std::fs::read(fixture("bills", "bill-01-northwind.xlsx")).expect("xlsx");
    assert_eq!(detect_kind(&xlsx, "xls"), ReaderKind::Spreadsheet);
    let result = read_bytes(&xlsx, "xls", &ReadOpts::default(), &mut Bounds::unbounded())
        .expect("the xlsx content wins");
    assert_eq!(result.kind, ReaderKind::Spreadsheet);

    let json = b"{\"title\":\"Notes\",\"year\":2026}";
    assert_eq!(detect_kind(json, "txt"), ReaderKind::Json);
    let csv = std::fs::read(fixture("office", "data.csv")).expect("csv");
    assert_eq!(detect_kind(&csv, "csv"), ReaderKind::Spreadsheet);
}

#[test]
fn an_input_over_the_size_bound_is_too_large() {
    let bytes = vec![0_u8; plugin_host::limits::READER_INPUT_BYTES as usize + 1];
    let error = read_bytes(
        &bytes,
        "txt",
        &ReadOpts::default(),
        &mut Bounds::unbounded(),
    )
    .expect_err("too large");
    assert!(matches!(error, ReaderError::TooLarge { limit: "input" }));
}

fn zip_bytes(members: &[(&str, &[u8], zip::CompressionMethod)]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data, method) in members {
        let options = zip::write::SimpleFileOptions::default().compression_method(*method);
        writer.start_file(*name, options).expect("member");
        writer.write_all(data).expect("write");
    }
    writer.finish().expect("finish").into_inner()
}

#[test]
fn a_zip_bomb_and_too_many_members_are_rejected() {
    let zeros = vec![0_u8; 2 * 1024 * 1024];
    let bomb = zip_bytes(&[(
        "zero.bin",
        zeros.as_slice(),
        zip::CompressionMethod::Deflated,
    )]);
    assert!(matches!(
        read_bytes(&bomb, "zip", &ReadOpts::default(), &mut Bounds::unbounded()),
        Err(ReaderError::TooLarge {
            limit: "compression ratio"
        })
    ));

    let names: Vec<String> = (0..=10_000).map(|index| format!("f{index}")).collect();
    let members: Vec<(&str, &[u8], zip::CompressionMethod)> = names
        .iter()
        .map(|name| (name.as_str(), &[][..], zip::CompressionMethod::Stored))
        .collect();
    let many = zip_bytes(&members);
    assert!(matches!(
        read_bytes(&many, "zip", &ReadOpts::default(), &mut Bounds::unbounded()),
        Err(ReaderError::TooLarge {
            limit: "archive members"
        })
    ));
}

#[test]
fn a_deeply_nested_pdf_is_corrupt() {
    let mut bytes = b"%PDF-1.7\n".to_vec();
    for _ in 0..=70 {
        bytes.extend_from_slice(b"<<");
    }
    let error = read_bytes(
        &bytes,
        "pdf",
        &ReadOpts::default(),
        &mut Bounds::unbounded(),
    )
    .expect_err("deep");
    assert!(matches!(error, ReaderError::Corrupt { .. }));
}

#[test]
fn a_renamed_xlsx_is_read_by_its_zip_signature() {
    let bytes = std::fs::read(fixture("bills", "bill-02-contoso.xlsx")).expect("xlsx");
    let result = read_bytes(
        &bytes,
        "bin",
        &ReadOpts::default(),
        &mut Bounds::unbounded(),
    )
    .expect("xlsx");
    assert_eq!(result.kind, ReaderKind::Spreadsheet);
}
