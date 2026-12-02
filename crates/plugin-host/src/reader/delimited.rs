//! The delimited-text reader: csv and tsv.

use std::collections::BTreeMap;
use std::path::Path;

use crate::limits::{
    FIELD_TEXT_BYTES, READER_CELLS_PER_ROW, READER_MAX_ROWS, READER_MAX_TEXT_BYTES,
};

use super::bounds::{Bounds, char_boundary, cut_text};
use super::{Cell, MetaValue, ReadOpts, ReaderError, ReaderKind, ReaderResult, ReaderTable};

const CANDIDATES: [u8; 4] = *b",;\t|";

/// Reads csv or tsv bytes.
pub(crate) fn read(
    bytes: &[u8],
    _ext: &str,
    opts: &ReadOpts,
    _bounds: &mut Bounds,
) -> Result<ReaderResult, ReaderError> {
    let max_text = opts.max_text.clamp(1, READER_MAX_TEXT_BYTES) as usize;
    let delimiter = choose_delimiter(bytes);
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .flexible(true)
        .has_headers(false)
        .from_reader(bytes);

    let max_rows = opts.max_rows.clamp(1, READER_MAX_ROWS) as usize;
    let mut rows = Vec::new();
    let mut columns = 0_usize;
    let mut truncated = false;
    for record in reader.records() {
        let record = match record {
            Ok(record) => record,
            Err(_) => return Ok(as_text(bytes, max_text)),
        };
        if rows.len() >= max_rows {
            truncated = true;
            break;
        }
        let mut row = Vec::new();
        for field in record.iter().take(READER_CELLS_PER_ROW) {
            let cell = typed_cell(field);
            if cell_text_len(&cell) > FIELD_TEXT_BYTES {
                truncated = true;
            }
            row.push(cell);
        }
        if record.len() > READER_CELLS_PER_ROW {
            truncated = true;
        }
        columns = columns.max(row.len());
        rows.push(row);
    }

    let header = header_of(&rows);
    let mut result = ReaderResult::new(ReaderKind::Spreadsheet);
    result.truncated = truncated;
    result.meta.insert(
        "delimiter".to_owned(),
        MetaValue::Text((delimiter as char).to_string()),
    );
    result.tables.push(ReaderTable {
        name: table_name(opts.name.as_deref()),
        columns: columns as u32,
        rows,
        header,
    });
    Ok(result)
}

fn table_name(name: Option<&str>) -> String {
    name.and_then(|name| Path::new(name).file_stem())
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.is_empty())
        .unwrap_or("sheet")
        .to_owned()
}

fn as_text(bytes: &[u8], max_text: usize) -> ReaderResult {
    let text = String::from_utf8_lossy(bytes);
    let end = char_boundary(&text, max_text);
    let mut result = ReaderResult::new(ReaderKind::Text);
    result.truncated = end < text.len();
    result.text = Some(text[..end].to_owned());
    result
        .meta
        .insert("delimiter".to_owned(), MetaValue::Text(",".to_owned()));
    result
}

fn choose_delimiter(bytes: &[u8]) -> u8 {
    let head = &bytes[..bytes.len().min(8 * 1024)];
    let head = String::from_utf8_lossy(head);
    let lines: Vec<&str> = head.lines().take(20).collect();
    let mut best: Option<(u8, usize)> = None;
    for candidate in CANDIDATES {
        let counts: Vec<usize> = lines
            .iter()
            .map(|line| line.split(candidate as char).count())
            .collect();
        let mut frequencies: BTreeMap<usize, usize> = BTreeMap::new();
        for count in counts {
            *frequencies.entry(count).or_default() += 1;
        }
        let Some((common, lines_held)) = frequencies
            .into_iter()
            .max_by_key(|(count, lines)| (*lines, *count))
        else {
            continue;
        };
        if common <= 1 {
            continue;
        }
        if best.is_none_or(|(_, held)| lines_held > held) {
            best = Some((candidate, lines_held));
        }
    }
    best.map_or(b',', |(candidate, _)| candidate)
}

fn typed_cell(field: &str) -> Cell {
    let trimmed = field.trim();
    if trimmed.is_empty() {
        return Cell::Empty;
    }
    let text = cut_text(trimmed, FIELD_TEXT_BYTES).to_owned();
    number_of(&text).unwrap_or(Cell::Text(text))
}

fn number_of(text: &str) -> Option<Cell> {
    let body = text.strip_prefix('-').unwrap_or(text);
    if body.is_empty() {
        return None;
    }
    let mut dot = false;
    for byte in body.bytes() {
        if byte == b'.' {
            if dot {
                return None;
            }
            dot = true;
        } else if !byte.is_ascii_digit() {
            return None;
        }
    }
    if !dot && let Ok(value) = text.parse::<i64>() {
        return Some(Cell::Integer(value));
    }
    text.parse::<f64>()
        .ok()
        .filter(|value| value.is_finite())
        .map(Cell::Number)
}

fn cell_text_len(cell: &Cell) -> usize {
    match cell {
        Cell::Text(text) => text.len(),
        _ => 0,
    }
}

fn header_of(rows: &[Vec<Cell>]) -> Option<Vec<String>> {
    let first = rows.first()?;
    if first.is_empty() {
        return None;
    }
    let mut header = Vec::with_capacity(first.len());
    for cell in first {
        match cell {
            Cell::Text(text) if !text.is_empty() => header.push(text.clone()),
            _ => return None,
        }
    }
    Some(header)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_csv(bytes: &[u8]) -> ReaderResult {
        read(bytes, "csv", &ReadOpts::default(), &mut Bounds::unbounded()).expect("csv")
    }

    #[test]
    fn a_semicolon_file_gets_the_right_delimiter_and_a_header() {
        let result = read_csv(b"name;amount\nPaper;12.5\nInk;3\n");
        let table = &result.tables[0];
        assert_eq!(table.name, "sheet");
        assert_eq!(table.columns, 2);
        assert_eq!(
            table.header.as_deref(),
            Some(["name".to_owned(), "amount".to_owned()].as_slice())
        );
        assert_eq!(table.rows[1][1], Cell::Number(12.5));
        assert_eq!(
            result.meta.get("delimiter"),
            Some(&MetaValue::Text(";".to_owned()))
        );
    }

    #[test]
    fn a_numeric_first_row_is_not_a_header() {
        let result = read_csv(b"1,2\n3,4\n");
        assert!(result.tables[0].header.is_none());
        assert_eq!(result.tables[0].rows[0][0], Cell::Integer(1));
    }

    #[test]
    fn a_stem_names_the_table() {
        let opts = ReadOpts {
            name: Some("bills.csv".to_owned()),
            ..ReadOpts::default()
        };
        let result = read(b"a,b\n", "csv", &opts, &mut Bounds::unbounded()).expect("csv");
        assert_eq!(result.tables[0].name, "bills");
    }

    #[test]
    fn locale_numbers_stay_text() {
        let result = read_csv(b"a;b\n1.250,50;x\n");
        assert_eq!(
            result.tables[0].rows[1][0],
            Cell::Text("1.250,50".to_owned())
        );
    }

    #[test]
    fn the_delimiter_choice_prefers_the_most_consistent_candidate() {
        assert_eq!(choose_delimiter(b"a;b;c\n1;2;3\n"), b';');
        assert_eq!(choose_delimiter(b"a\tb\n1\t2\n"), b'\t');
        assert_eq!(choose_delimiter(b"plain text\n"), b',');
    }
}
