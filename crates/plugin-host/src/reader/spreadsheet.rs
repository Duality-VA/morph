//! The spreadsheet reader: xlsx, xlsb, xls and ods through calamine.

use std::collections::BTreeMap;
use std::io::Cursor;

use calamine::{Data, Reader};

use crate::limits::{
    FIELD_TEXT_BYTES, READER_CELLS_PER_ROW, READER_MAX_ROWS, READER_SHEETS_LISTED,
    READER_SHEETS_RETURNED,
};

use super::bounds::{Bounds, cut_text, read_zip_member, zip_index};
use super::sniff::Detected;
use super::{
    Cell, MetaValue, ReadOpts, ReaderError, ReaderKind, ReaderResult, ReaderTable, SheetSel,
};

/// Reads a spreadsheet by the detected format.
pub(crate) fn read(
    detected: Detected,
    bytes: &[u8],
    opts: &ReadOpts,
    bounds: &mut Bounds,
) -> Result<ReaderResult, ReaderError> {
    if matches!(detected, Detected::Xlsx | Detected::Xlsb | Detected::Ods) {
        pre_inflate(bytes, bounds)?;
    }
    let cursor = Cursor::new(bytes);
    match detected {
        Detected::Xlsx => finish(
            calamine::Xlsx::new(cursor).map_err(open_error)?,
            opts,
            bounds,
        ),
        Detected::Xlsb => finish(
            calamine::Xlsb::new(cursor).map_err(open_error)?,
            opts,
            bounds,
        ),
        Detected::Xls => finish(
            calamine::Xls::new(cursor).map_err(open_error)?,
            opts,
            bounds,
        ),
        Detected::Ods => finish(
            calamine::Ods::new(cursor).map_err(open_error)?,
            opts,
            bounds,
        ),
        _ => Err(ReaderError::Unsupported {
            what: "spreadsheet reader",
        }),
    }
}

fn open_error<E: std::fmt::Debug>(_error: E) -> ReaderError {
    ReaderError::Corrupt {
        kind: ReaderKind::Spreadsheet,
        detail: "the spreadsheet does not parse".to_owned(),
    }
}

/// Inflates every zip member once, so a lying declared size cannot exceed the
/// 64 MiB cap before calamine inflates it again.
fn pre_inflate(bytes: &[u8], bounds: &mut Bounds) -> Result<(), ReaderError> {
    let index = zip_index(bytes)?;
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|error| ReaderError::Corrupt {
            kind: ReaderKind::Spreadsheet,
            detail: format!("the spreadsheet container does not parse ({error})"),
        })?;
    for name in &index.names {
        if name.ends_with('/') {
            continue;
        }
        bounds.deadline.check()?;
        let _ = read_zip_member(
            &mut archive,
            name,
            &mut bounds.inflate,
            &bounds.deadline,
            ReaderKind::Spreadsheet,
        )?;
    }
    Ok(())
}

fn finish<'a, W>(
    mut workbook: W,
    opts: &ReadOpts,
    bounds: &mut Bounds,
) -> Result<ReaderResult, ReaderError>
where
    W: Reader<Cursor<&'a [u8]>>,
{
    let names = workbook.sheet_names();
    let mut result = ReaderResult::new(ReaderKind::Spreadsheet);
    let mut listed = Vec::new();
    for name in names.iter().take(READER_SHEETS_LISTED) {
        bounds.deadline.check()?;
        let mut map = BTreeMap::new();
        map.insert("name".to_owned(), MetaValue::Text(name.clone()));
        match workbook.worksheet_range(name) {
            Ok(range) => {
                let (rows, columns) = range.get_size();
                map.insert("rows".to_owned(), MetaValue::Integer(rows as i64));
                map.insert("columns".to_owned(), MetaValue::Integer(columns as i64));
            }
            Err(_) => result.truncated = true,
        }
        listed.push(MetaValue::Map(map));
    }
    if names.len() > READER_SHEETS_LISTED {
        result.truncated = true;
    }
    result
        .meta
        .insert("sheets".to_owned(), MetaValue::List(listed));

    let wanted: Vec<SheetSel> = if opts.sheets.is_empty() {
        vec![SheetSel::Index(1)]
    } else {
        opts.sheets
            .iter()
            .take(READER_SHEETS_RETURNED)
            .cloned()
            .collect()
    };
    let mut cell_errors = 0_u64;
    for selection in wanted {
        bounds.deadline.check()?;
        let name = match &selection {
            SheetSel::Name(name) => {
                if names.iter().any(|sheet| sheet == name) {
                    Some(name.clone())
                } else {
                    None
                }
            }
            SheetSel::Index(index) => names.get(index.saturating_sub(1) as usize).cloned(),
        };
        let Some(name) = name else {
            continue;
        };
        let range = match workbook.worksheet_range(&name) {
            Ok(range) => range,
            Err(_) => {
                result.truncated = true;
                continue;
            }
        };
        let table = table_from(&name, &range, opts, &mut cell_errors, &mut result.truncated);
        result.tables.push(table);
    }
    if cell_errors > 0 {
        result.meta.insert(
            "cell_errors".to_owned(),
            MetaValue::Integer(cell_errors as i64),
        );
    }
    Ok(result)
}

fn table_from(
    name: &str,
    range: &calamine::Range<Data>,
    opts: &ReadOpts,
    cell_errors: &mut u64,
    truncated: &mut bool,
) -> ReaderTable {
    let max_rows = opts.max_rows.clamp(1, READER_MAX_ROWS) as usize;
    let mut rows = Vec::new();
    let mut columns = 0_usize;
    for (index, row) in range.rows().enumerate() {
        if index >= max_rows {
            *truncated = true;
            break;
        }
        let mut cells = Vec::new();
        for data in row.iter().take(READER_CELLS_PER_ROW) {
            let cell = map_cell(data, cell_errors, truncated);
            cells.push(cell);
        }
        if row.len() > READER_CELLS_PER_ROW {
            *truncated = true;
        }
        columns = columns.max(cells.len());
        rows.push(cells);
    }
    let header = header_of(&rows);
    ReaderTable {
        name: name.to_owned(),
        columns: columns as u32,
        rows,
        header,
    }
}

fn map_cell(data: &Data, cell_errors: &mut u64, truncated: &mut bool) -> Cell {
    match data {
        Data::Int(value) => Cell::Integer(*value),
        Data::Float(value) => Cell::Number(*value),
        Data::String(text) => {
            if text.len() > FIELD_TEXT_BYTES {
                *truncated = true;
            }
            Cell::Text(cut_text(text, FIELD_TEXT_BYTES).to_owned())
        }
        Data::Bool(value) => Cell::Bool(*value),
        Data::DateTime(value) => {
            let (year, month, day, hour, minute, second, _) = value.to_ymd_hms_milli();
            let text = if hour == 0 && minute == 0 && second == 0 {
                format!("{year:04}-{month:02}-{day:02}")
            } else {
                format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
            };
            Cell::Text(text)
        }
        Data::DateTimeIso(text) => {
            if text.len() > FIELD_TEXT_BYTES {
                *truncated = true;
            }
            Cell::Text(cut_text(text, FIELD_TEXT_BYTES).to_owned())
        }
        Data::DurationIso(text) => {
            if text.len() > FIELD_TEXT_BYTES {
                *truncated = true;
            }
            Cell::Text(cut_text(text, FIELD_TEXT_BYTES).to_owned())
        }
        Data::Error(_) => {
            *cell_errors += 1;
            Cell::Empty
        }
        Data::Empty => Cell::Empty,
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

    #[test]
    fn dates_use_the_documented_forms() {
        let mut errors = 0;
        let mut truncated = false;
        let date =
            calamine::ExcelDateTime::new(45_000.0, calamine::ExcelDateTimeType::DateTime, false);
        assert_eq!(
            map_cell(&Data::DateTime(date), &mut errors, &mut truncated),
            Cell::Text("2023-03-15".to_owned())
        );
        let stamp =
            calamine::ExcelDateTime::new(45_000.5, calamine::ExcelDateTimeType::DateTime, false);
        assert_eq!(
            map_cell(&Data::DateTime(stamp), &mut errors, &mut truncated),
            Cell::Text("2023-03-15T12:00:00".to_owned())
        );
    }

    #[test]
    fn errors_become_empty_and_are_counted() {
        let mut errors = 0;
        let mut truncated = false;
        assert_eq!(
            map_cell(
                &Data::Error(calamine::CellErrorType::Div0),
                &mut errors,
                &mut truncated
            ),
            Cell::Empty
        );
        assert_eq!(errors, 1);
    }

    #[test]
    fn a_header_needs_every_cell_to_be_non_empty_text() {
        let header = vec![vec![Cell::Text("a".to_owned()), Cell::Text("b".to_owned())]];
        assert_eq!(
            header_of(&header).as_deref(),
            Some(["a".to_owned(), "b".to_owned()].as_slice())
        );
        let numeric = vec![vec![Cell::Text("a".to_owned()), Cell::Integer(1)]];
        assert!(header_of(&numeric).is_none());
        let empty = vec![vec![Cell::Text(String::new())]];
        assert!(header_of(&empty).is_none());
    }
}
