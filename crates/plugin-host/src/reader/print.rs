//! The bounded text form `peek_file` returns (Requirement 29.11).

use crate::limits::READER_TEXT_FORM_BYTES;

use super::bounds::cut_text;
use super::{MetaValue, ReaderError, ReaderKind, ReaderResult};

/// The plain text form of one Reader outcome, at most 4 KiB.
pub fn text_form(result: &Result<ReaderResult, ReaderError>) -> String {
    let rendered = match result {
        Err(error) => error_line(error),
        Ok(result) => result_lines(result),
    };
    cut_text(&rendered, READER_TEXT_FORM_BYTES).to_owned()
}

fn error_line(error: &ReaderError) -> String {
    match error {
        ReaderError::TooLarge { limit } => format!("error: TooLarge ({limit})"),
        ReaderError::Timeout => "error: Timeout".to_owned(),
        ReaderError::Unsupported { what } => format!("error: Unsupported ({what})"),
        ReaderError::Corrupt { detail, .. } => format!("error: Corrupt ({detail})"),
        ReaderError::Internal { kind } => format!("error: Internal (the {kind:?} reader failed)"),
    }
}

fn result_lines(result: &ReaderResult) -> String {
    let mut lines = vec![format!("kind: {}", kind_name(result.kind))];
    if !result.meta.is_empty() {
        let values: Vec<String> = result
            .meta
            .iter()
            .map(|(key, value)| format!("{key} = {}", meta_text(value)))
            .collect();
        lines.push(format!("meta: {}", values.join(", ")));
    }
    for table in result.tables.iter().take(4) {
        let header = if table.header.is_some() {
            "header"
        } else {
            "no header"
        };
        lines.push(format!(
            "table {} ({} rows, columns {}, {}):",
            table.name,
            table.rows.len(),
            table.columns,
            header
        ));
        if let Some(header) = &table.header {
            lines.push(row_line("header", header.iter().map(String::as_str)));
        }
        for (index, row) in table.rows.iter().take(5).enumerate() {
            let cells: Vec<String> = row.iter().map(super::Cell::display).collect();
            lines.push(row_line(
                &format!("{}", index + 1),
                cells.iter().map(String::as_str),
            ));
        }
    }
    match &result.text {
        Some(text) if !text.is_empty() => {
            lines.push(format!("text: {}", cut_text(text, 1024)));
        }
        _ => lines.push("text: (none)".to_owned()),
    }
    lines.push(format!(
        "truncated: {}",
        if result.truncated { "yes" } else { "no" }
    ));
    lines.join("\n")
}

fn row_line<'a>(label: &str, cells: impl Iterator<Item = &'a str>) -> String {
    let mut line = format!("  {label} |");
    for cell in cells.take(16) {
        line.push(' ');
        line.push_str(&cell.replace('\n', " "));
        line.push_str(" |");
    }
    line
}

fn kind_name(kind: ReaderKind) -> &'static str {
    match kind {
        ReaderKind::Spreadsheet => "spreadsheet",
        ReaderKind::Pdf => "pdf",
        ReaderKind::Docx => "docx",
        ReaderKind::Image => "image",
        ReaderKind::Text => "text",
        ReaderKind::Json => "json",
        ReaderKind::Archive => "archive",
        ReaderKind::Unknown => "unknown",
    }
}

fn meta_text(value: &MetaValue) -> String {
    match value {
        MetaValue::Text(text) => text.clone(),
        MetaValue::Integer(value) => value.to_string(),
        MetaValue::Number(value) => value.to_string(),
        MetaValue::Bool(value) => value.to_string(),
        MetaValue::List(values) => {
            let items: Vec<String> = values.iter().take(16).map(meta_text).collect();
            format!("[{}]", items.join(", "))
        }
        MetaValue::Map(map) => {
            if let (
                Some(MetaValue::Text(name)),
                Some(MetaValue::Integer(rows)),
                Some(MetaValue::Integer(columns)),
            ) = (map.get("name"), map.get("rows"), map.get("columns"))
            {
                return format!("{name} ({rows} rows × {columns} cols)");
            }
            let items: Vec<String> = map
                .iter()
                .map(|(key, value)| format!("{key}: {}", meta_text(value)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[test]
    fn an_error_is_plain() {
        let text = text_form(&Err(ReaderError::Corrupt {
            kind: ReaderKind::Spreadsheet,
            detail: "the spreadsheet does not parse".to_owned(),
        }));
        assert_eq!(text, "error: Corrupt (the spreadsheet does not parse)");
    }

    #[test]
    fn a_table_shows_its_first_rows_and_header() {
        let mut meta = BTreeMap::new();
        meta.insert(
            "sheets".to_owned(),
            MetaValue::List(vec![MetaValue::Map(BTreeMap::from([
                ("name".to_owned(), MetaValue::Text("Invoice".to_owned())),
                ("rows".to_owned(), MetaValue::Integer(24)),
                ("columns".to_owned(), MetaValue::Integer(4)),
            ]))]),
        );
        let result = ReaderResult {
            kind: ReaderKind::Spreadsheet,
            meta,
            text: None,
            tables: vec![super::super::ReaderTable {
                name: "Invoice".to_owned(),
                columns: 2,
                rows: vec![vec![
                    super::super::Cell::Text("Vendor".to_owned()),
                    super::super::Cell::Text("Northwind".to_owned()),
                ]],
                header: Some(vec!["Vendor".to_owned(), "Company".to_owned()]),
            }],
            truncated: false,
        };
        let text = text_form(&Ok(result));
        assert!(text.contains("kind: spreadsheet"), "{text}");
        assert!(text.contains("Invoice (24 rows × 4 cols)"), "{text}");
        assert!(text.contains("header | Vendor | Company |"), "{text}");
        assert!(text.contains("1 | Vendor | Northwind |"), "{text}");
        assert!(text.contains("truncated: no"), "{text}");
    }

    #[test]
    fn the_form_is_bounded_to_four_kib() {
        let result = ReaderResult {
            kind: ReaderKind::Text,
            meta: BTreeMap::new(),
            text: Some("x".repeat(20_000)),
            tables: Vec::new(),
            truncated: false,
        };
        assert!(text_form(&Ok(result)).len() <= READER_TEXT_FORM_BYTES);
    }
}
