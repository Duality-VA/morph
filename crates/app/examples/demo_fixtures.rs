//! Generates the deterministic bill and office fixture folders.
//!
//! Run with `cargo run -p morph --example demo_fixtures`. Every value is
//! invented; the generated files are committed so the tests need no generator.

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, Stream, dictionary};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tests/fixtures/demo");
    write_bills(&root.join("bills"))?;
    write_office(&root.join("office"))?;
    Ok(())
}

fn write_bills(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(root)?;
    for &(name, vendor, invoice, amount, currency, issue, due, paid, layout) in BILLS {
        let mut workbook = rust_xlsxwriter::Workbook::new();
        let sheet = workbook.add_worksheet();
        sheet.set_name("Invoice")?;
        if layout == Layout::Labels {
            let rows: [(&str, &str); 7] = [
                ("Vendor", vendor),
                ("Invoice no", invoice),
                ("Amount due", amount),
                ("Currency", currency),
                ("Issue date", issue),
                ("Due date", due),
                ("Paid", paid),
            ];
            for (row, (label, value)) in rows.iter().enumerate() {
                sheet.write_string(row as u32, 0, *label)?;
                sheet.write_string(row as u32, 1, *value)?;
            }
        } else {
            sheet.write_string(0, 0, "Supplier")?;
            sheet.write_string(0, 1, "Reference")?;
            sheet.write_string(0, 2, "Total")?;
            sheet.write_string(0, 3, "Payment due")?;
            sheet.write_string(1, 0, vendor)?;
            sheet.write_string(1, 1, invoice)?;
            sheet.write_string(1, 2, amount)?;
            sheet.write_string(1, 3, due)?;
            sheet.write_string(3, 0, "Currency")?;
            sheet.write_string(3, 1, currency)?;
            sheet.write_string(4, 0, "Issued")?;
            sheet.write_string(4, 1, issue)?;
            sheet.write_string(5, 0, "Settled")?;
            sheet.write_string(5, 1, paid)?;
        }
        workbook.save(root.join(format!("{name}.xlsx")))?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Layout {
    Labels,
    Table,
}

#[allow(clippy::type_complexity)]
const BILLS: &[(&str, &str, &str, &str, &str, &str, &str, &str, Layout)] = &[
    (
        "bill-01-northwind",
        "Northwind Paper Co.",
        "NP-2026-0117",
        "1250.50",
        "EUR",
        "2026-11-01",
        "2026-11-20",
        "no",
        Layout::Labels,
    ),
    (
        "bill-02-contoso",
        "Contoso Ink",
        "CI-8841",
        "89.90",
        "EUR",
        "2026-11-05",
        "2026-12-19",
        "yes",
        Layout::Labels,
    ),
    (
        "bill-03-fabrikam",
        "Fabrikam Office",
        "FO-102",
        "430.00",
        "USD",
        "2026-10-29",
        "2026-11-28",
        "no",
        Layout::Labels,
    ),
    (
        "bill-04-lucerne",
        "Lucerne Print",
        "LP-77",
        "212.40",
        "CHF",
        "2026-11-12",
        "2026-12-12",
        "yes",
        Layout::Labels,
    ),
    (
        "bill-05-aurora",
        "Aurora Supplies",
        "AS-2026-33",
        "640.00",
        "EUR",
        "2026-11-18",
        "2026-12-03",
        "no",
        Layout::Labels,
    ),
    (
        "bill-06-bluepeak",
        "Bluepeak Ltd",
        "BP-5091",
        "1099.99",
        "GBP",
        "2026-11-02",
        "2026-11-30",
        "no",
        Layout::Table,
    ),
    (
        "bill-07-maple",
        "Maple & Co",
        "MC-842",
        "75.25",
        "EUR",
        "2026-11-20",
        "2026-12-20",
        "yes",
        Layout::Table,
    ),
    (
        "bill-08-solstice",
        "Solstice Systems",
        "SS-2026-9",
        "3150.00",
        "USD",
        "2026-11-21",
        "2026-12-01",
        "no",
        Layout::Table,
    ),
];

fn write_office(root: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(root)?;
    write_pdf(&root.join("report.pdf"))?;
    write_docx(&root.join("memo.docx"))?;
    fs::write(
        root.join("photo.jpg"),
        jpeg(640, 480, 1, "MorphCam", "X2 Pro", "2026:11:20 10:00:00"),
    )?;
    fs::write(
        root.join("rotated.jpg"),
        jpeg(320, 200, 6, "FieldPhone", "Pocket 7", "2026:10:02 08:15:30"),
    )?;
    fs::write(
        root.join("data.csv"),
        "item;quantity;price\nPaper;12;4.50\nInk;3;19.90\n",
    )?;
    fs::write(root.join("random.xyz"), pseudo_random(1024))?;
    write_zip(&root.join("bundle.zip"))?;
    fs::write(
        root.join("README.md"),
        "# Demo office fixtures\n\nAll names, amounts and dates in this folder are invented for the tests.\n",
    )?;
    Ok(())
}

fn write_pdf(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let mut document = Document::with_version("1.5");
    let pages_id = document.new_object_id();
    let font_id = document.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Courier",
    });
    let resources_id = document.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });
    let mut kids = Vec::new();
    for page in 1..=3 {
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 18.into()]),
                Operation::new("Td", vec![72.into(), 700.into()]),
                Operation::new(
                    "Tj",
                    vec![Object::string_literal(format!(
                        "Quarterly report, page {page}"
                    ))],
                ),
                Operation::new("ET", vec![]),
            ],
        };
        let content_id = document.add_object(Stream::new(
            dictionary! {},
            content.encode().expect("the content encodes"),
        ));
        let page_id = document.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "Contents" => content_id,
        });
        kids.push(page_id.into());
    }
    document.objects.insert(
        pages_id,
        Object::Dictionary(dictionary! {
            "Type" => "Pages",
            "Kids" => kids,
            "Count" => 3,
            "Resources" => resources_id,
            "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        }),
    );
    let catalog_id = document.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    let info_id = document.add_object(dictionary! {
        "Title" => Object::string_literal("Quarterly Report"),
        "Author" => Object::string_literal("Ada Lovelace"),
        "CreationDate" => Object::string_literal("D:20261120093000Z"),
    });
    document.trailer.set("Root", catalog_id);
    document.trailer.set("Info", info_id);
    document.save(path)?;
    Ok(())
}

fn write_docx(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let file = fs::File::create(path)?;
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    let document = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">"#,
        r#"<w:body><w:p><w:r><w:t>Monthly memo</w:t></w:r></w:p>"#,
        r#"<w:p><w:r><w:t>The office order ships on 20 November.</w:t></w:r></w:p>"#,
        r#"</w:body></w:document>"#
    );
    let core = concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<cp:coreProperties xmlns:cp="cp" xmlns:dc="dc" xmlns:dcterms="dcterms">"#,
        r#"<dc:title>Finance Memo</dc:title><dc:creator>Grace Hopper</dc:creator>"#,
        r#"<dcterms:created>2026-11-19T14:05:00Z</dcterms:created>"#,
        r#"</cp:coreProperties>"#
    );
    for (name, text) in [
        ("[Content_Types].xml", "<Types/>"),
        ("word/document.xml", document),
        ("docProps/core.xml", core),
    ] {
        writer.start_file(name, options)?;
        writer.write_all(text.as_bytes())?;
    }
    writer.finish()?;
    Ok(())
}

fn write_zip(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let file = fs::File::create(path)?;
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for (name, text) in [("notes/a.txt", "alpha\n"), ("notes/b.txt", "beta\n")] {
        writer.start_file(name, options)?;
        writer.write_all(text.as_bytes())?;
    }
    writer.finish()?;
    Ok(())
}

fn pseudo_random(length: usize) -> Vec<u8> {
    let mut state = 0x5EED_u64;
    (0..length)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 33) as u8
        })
        .collect()
}

fn jpeg(
    width: u32,
    height: u32,
    orientation: u16,
    make: &str,
    model: &str,
    taken: &str,
) -> Vec<u8> {
    let tiff = exif_tiff(orientation, make, model, taken);
    let mut out = vec![0xFF, 0xD8];
    out.extend_from_slice(&[0xFF, 0xE1]);
    let payload = 2 + 6 + tiff.len();
    out.extend_from_slice(&(payload as u16).to_be_bytes());
    out.extend_from_slice(b"Exif\0\0");
    out.extend_from_slice(&tiff);
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
    out.extend_from_slice(&(height as u16).to_be_bytes());
    out.extend_from_slice(&(width as u16).to_be_bytes());
    out.extend_from_slice(&[0x03, 1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0]);
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

fn exif_tiff(orientation: u16, make: &str, model: &str, taken: &str) -> Vec<u8> {
    let make_bytes = format!("{make}\0");
    let model_bytes = format!("{model}\0");
    let taken_bytes = format!("{taken}\0");
    let ifd0_end = 8 + 2 + 4 * 12 + 4;
    let exif_end = ifd0_end + 2 + 12 + 4;
    let make_offset = exif_end;
    let model_offset = make_offset + make_bytes.len();
    let taken_offset = model_offset + model_bytes.len();

    let mut out = Vec::new();
    out.extend_from_slice(b"II*\0");
    out.extend_from_slice(&8_u32.to_le_bytes());
    out.extend_from_slice(&4_u16.to_le_bytes());
    entry(
        &mut out,
        0x010F,
        2,
        make_bytes.len() as u32,
        make_offset as u32,
    );
    entry(
        &mut out,
        0x0110,
        2,
        model_bytes.len() as u32,
        model_offset as u32,
    );
    entry_inline(&mut out, 0x0112, 3, 1, [orientation as u8, 0, 0, 0]);
    entry(&mut out, 0x8769, 4, 1, ifd0_end as u32);
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(&1_u16.to_le_bytes());
    entry(
        &mut out,
        0x9003,
        2,
        taken_bytes.len() as u32,
        taken_offset as u32,
    );
    out.extend_from_slice(&0_u32.to_le_bytes());
    out.extend_from_slice(make_bytes.as_bytes());
    out.extend_from_slice(model_bytes.as_bytes());
    out.extend_from_slice(taken_bytes.as_bytes());
    out
}

fn entry(out: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: u32) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&value.to_le_bytes());
}

fn entry_inline(out: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: [u8; 4]) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&value);
}
