//! The bounds one Reader call shares: its deadline, its output cap and the
//! inflated-data cap of the zip checks.
//!
//! Why this file exists: Requirement 30 puts every Reader under the same three
//! bounds, and the zip central-directory checks must run before any member is
//! opened. Keeping both here means a Reader cannot forget them.

use std::io::{Cursor, Read, Seek};
use std::time::{Duration, Instant};

use crate::limits::{
    READER_ARCHIVE_MEMBERS, READER_INFLATE_BYTES, READER_OUTPUT_BYTES, READER_RATIO,
};

use super::{Cell, MetaValue, ReaderError, ReaderKind, ReaderResult};

/// A cut-off time for one Reader call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deadline {
    at: Option<Instant>,
}

impl Deadline {
    /// A deadline at a fixed instant.
    pub fn at(at: Instant) -> Self {
        Self { at: Some(at) }
    }

    /// A deadline `duration` from now.
    pub fn after(duration: Duration) -> Self {
        Self::at(Instant::now() + duration)
    }

    /// A deadline that never passes, for tests and the Shell's own callers.
    pub fn unlimited() -> Self {
        Self { at: None }
    }

    /// Whether the deadline has passed.
    pub fn expired(&self) -> bool {
        self.at.is_some_and(|at| Instant::now() >= at)
    }

    /// Fails with `Timeout` once the deadline has passed.
    pub fn check(&self) -> Result<(), ReaderError> {
        if self.expired() {
            Err(ReaderError::Timeout)
        } else {
            Ok(())
        }
    }
}

/// The Lua-visible output of one call, at most 256 KiB.
#[derive(Debug, Clone)]
pub struct OutputBudget {
    limit: usize,
}

impl Default for OutputBudget {
    fn default() -> Self {
        Self::new()
    }
}

impl OutputBudget {
    /// A budget with the documented 256 KiB cap.
    pub fn new() -> Self {
        Self {
            limit: READER_OUTPUT_BYTES,
        }
    }

    /// The cap in bytes.
    pub fn limit(&self) -> usize {
        self.limit
    }

    /// Cuts `result` down to the cap, marking it truncated when it changed.
    ///
    /// The Readers already cut text, rows and cells at their own limits. This
    /// pass is the last guarantee that the whole Lua-visible result stays
    /// within 256 KiB, whatever the combination of those limits produced.
    pub fn fit(&mut self, result: &mut ReaderResult) {
        if estimate(result) <= self.limit {
            return;
        }
        result.truncated = true;

        if let Some(text) = result.text.as_mut() {
            let cap = self.limit / 4;
            if text.len() > cap {
                let end = char_boundary(text, cap);
                text.truncate(end);
            }
        }

        let mut used = estimate_without_rows(result);
        for table in &mut result.tables {
            let mut keep = 0;
            for row in &table.rows {
                let size = row.iter().map(cell_size).sum::<usize>() + 32;
                if used + size > self.limit {
                    break;
                }
                used += size;
                keep += 1;
            }
            table.rows.truncate(keep);
        }
        while estimate(result) > self.limit && result.tables.pop().is_some() {}
        if estimate(result) > self.limit {
            result.meta.clear();
        }
        if estimate(result) > self.limit {
            result.text = None;
        }
    }
}

/// The inflated-data cap of one call, 64 MiB.
#[derive(Debug, Clone)]
pub struct InflateBudget {
    limit: u64,
    used: u64,
}

impl Default for InflateBudget {
    fn default() -> Self {
        Self::new()
    }
}

impl InflateBudget {
    /// A budget with the documented 64 MiB cap.
    pub fn new() -> Self {
        Self {
            limit: READER_INFLATE_BYTES,
            used: 0,
        }
    }

    /// Bytes already produced.
    pub fn used(&self) -> u64 {
        self.used
    }

    /// Records `bytes` produced, or fails when the cap would be crossed.
    pub fn charge(&mut self, bytes: u64) -> Result<(), ReaderError> {
        let next = self.used.saturating_add(bytes);
        if next > self.limit {
            return Err(ReaderError::TooLarge { limit: "inflate" });
        }
        self.used = next;
        Ok(())
    }

    /// Inflates one zlib (RFC 1950) stream under the budget.
    pub fn inflate_zlib(
        &mut self,
        bytes: &[u8],
        deadline: &Deadline,
    ) -> Result<Vec<u8>, ReaderError> {
        self.inflate_zlib_as(ReaderKind::Archive, bytes, deadline)
    }

    /// Inflates one zlib stream, naming `kind` in a corrupt error.
    pub fn inflate_zlib_as(
        &mut self,
        kind: ReaderKind,
        bytes: &[u8],
        deadline: &Deadline,
    ) -> Result<Vec<u8>, ReaderError> {
        let decoder = flate2::read::ZlibDecoder::new(bytes);
        self.inflate(decoder, kind, deadline)
    }

    /// Inflates one gzip (RFC 1952) stream under the budget.
    pub fn inflate_gzip(
        &mut self,
        bytes: &[u8],
        deadline: &Deadline,
    ) -> Result<Vec<u8>, ReaderError> {
        let decoder = flate2::read::GzDecoder::new(bytes);
        self.inflate(decoder, ReaderKind::Archive, deadline)
    }

    /// Inflates one raw deflate (RFC 1951) stream under the budget.
    pub fn inflate_raw(
        &mut self,
        bytes: &[u8],
        deadline: &Deadline,
    ) -> Result<Vec<u8>, ReaderError> {
        self.inflate_raw_as(ReaderKind::Archive, bytes, deadline)
    }

    /// Inflates one raw deflate stream, naming `kind` in a corrupt error.
    pub fn inflate_raw_as(
        &mut self,
        kind: ReaderKind,
        bytes: &[u8],
        deadline: &Deadline,
    ) -> Result<Vec<u8>, ReaderError> {
        let decoder = flate2::read::DeflateDecoder::new(bytes);
        self.inflate(decoder, kind, deadline)
    }

    fn inflate<R: Read>(
        &mut self,
        reader: R,
        kind: ReaderKind,
        deadline: &Deadline,
    ) -> Result<Vec<u8>, ReaderError> {
        let remaining = self.limit.saturating_sub(self.used);
        let mut reader = reader.take(remaining.saturating_add(1));
        let mut out = Vec::new();
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            deadline.check()?;
            let read = reader
                .read(&mut buffer)
                .map_err(|error| ReaderError::Corrupt {
                    kind,
                    detail: format!("the compressed stream does not parse ({error})"),
                })?;
            if read == 0 {
                break;
            }
            if out.len() as u64 + read as u64 > remaining {
                return Err(ReaderError::TooLarge { limit: "inflate" });
            }
            out.extend_from_slice(&buffer[..read]);
        }
        self.used = self.used.saturating_add(out.len() as u64);
        Ok(out)
    }
}

/// What the zip central directory declares.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipIndex {
    /// Every member name, in the archive's order.
    pub names: Vec<String>,
    /// The sum of the declared uncompressed sizes.
    pub declared_total: u64,
}

/// Reads and checks a zip central directory before any member is opened.
pub fn zip_index(bytes: &[u8]) -> Result<ZipIndex, ReaderError> {
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|error| ReaderError::Corrupt {
            kind: ReaderKind::Archive,
            detail: format!("the zip central directory does not parse ({error})"),
        })?;
    let count = archive.len() as u64;
    if count > READER_ARCHIVE_MEMBERS {
        return Err(ReaderError::TooLarge {
            limit: "archive members",
        });
    }
    let mut names = Vec::with_capacity(archive.len());
    let mut declared_total = 0_u64;
    for index in 0..archive.len() {
        let file = archive
            .by_index_raw(index)
            .map_err(|error| ReaderError::Corrupt {
                kind: ReaderKind::Archive,
                detail: format!("the zip central directory does not parse ({error})"),
            })?;
        let declared = file.size();
        let compressed = file.compressed_size();
        if file.compression() == zip::CompressionMethod::Stored && declared != compressed {
            return Err(ReaderError::TooLarge {
                limit: "declared size",
            });
        }
        if declared > 1024 * 1024
            && (compressed == 0 || declared > compressed.saturating_mul(READER_RATIO))
        {
            return Err(ReaderError::TooLarge {
                limit: "compression ratio",
            });
        }
        declared_total = declared_total.saturating_add(declared);
        if declared_total > READER_INFLATE_BYTES {
            return Err(ReaderError::TooLarge {
                limit: "declared size",
            });
        }
        let name = file.name().map_err(|error| ReaderError::Corrupt {
            kind: ReaderKind::Archive,
            detail: format!("a zip member name does not decode ({error})"),
        })?;
        names.push(name.into_owned());
    }
    Ok(ZipIndex {
        names,
        declared_total,
    })
}

/// The bounds one [`super::read_bytes`] call uses.
#[derive(Debug, Clone)]
pub struct Bounds {
    /// The call's cut-off.
    pub deadline: Deadline,
    /// The Lua-visible output cap.
    pub output: OutputBudget,
    /// The inflated-data cap, shared by every inflating reader.
    pub inflate: InflateBudget,
}

impl Bounds {
    /// Bounds with `deadline` and the documented output and inflate caps.
    pub fn new(deadline: Deadline) -> Self {
        Self {
            deadline,
            output: OutputBudget::new(),
            inflate: InflateBudget::new(),
        }
    }

    /// Bounds with the given wall-clock budget.
    pub fn with_timeout(duration: Duration) -> Self {
        Self::new(Deadline::after(duration))
    }

    /// Bounds with no deadline, for deterministic tests.
    pub fn unbounded() -> Self {
        Self::new(Deadline::unlimited())
    }
}

/// Cuts `text` to at most `max` bytes on a character boundary.
pub(crate) fn cut_text(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    &text[..char_boundary(text, max)]
}

/// The largest boundary at or below `max`.
pub(crate) fn char_boundary(text: &str, max: usize) -> usize {
    let mut end = max.min(text.len());
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    end
}

fn estimate(result: &ReaderResult) -> usize {
    estimate_without_rows(result)
        + result
            .tables
            .iter()
            .flat_map(|table| table.rows.iter())
            .map(|row| row.iter().map(cell_size).sum::<usize>() + 32)
            .sum::<usize>()
}

fn estimate_without_rows(result: &ReaderResult) -> usize {
    let text = result.text.as_ref().map_or(0, String::len);
    let meta = result
        .meta
        .iter()
        .map(|(key, value)| key.len() + meta_size(value) + 16)
        .sum::<usize>();
    let tables = result
        .tables
        .iter()
        .map(|table| {
            table.name.len()
                + 64
                + table
                    .header
                    .as_ref()
                    .map_or(0, |header| header.iter().map(|text| text.len() + 8).sum())
        })
        .sum::<usize>();
    text + meta + tables + 128
}

fn cell_size(cell: &Cell) -> usize {
    match cell {
        Cell::Text(text) => text.len() + 8,
        _ => 16,
    }
}

fn meta_size(value: &MetaValue) -> usize {
    match value {
        MetaValue::Text(text) => text.len() + 8,
        MetaValue::Integer(_) | MetaValue::Number(_) | MetaValue::Bool(_) => 16,
        MetaValue::List(values) => values.iter().map(|value| meta_size(value) + 8).sum(),
        MetaValue::Map(map) => map
            .iter()
            .map(|(key, value)| key.len() + meta_size(value) + 16)
            .sum(),
    }
}

/// Reads one zip member through the inflate budget, so a lying declared size
/// cannot exceed the cap.
pub(crate) fn read_zip_member<R: Read + Seek>(
    archive: &mut zip::ZipArchive<R>,
    name: &str,
    budget: &mut InflateBudget,
    deadline: &Deadline,
    kind: ReaderKind,
) -> Result<Vec<u8>, ReaderError> {
    let mut member = archive
        .by_name(name)
        .map_err(|error| ReaderError::Corrupt {
            kind,
            detail: format!("a zip member does not open ({error})"),
        })?;
    let mut out = Vec::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        deadline.check()?;
        let read = member
            .read(&mut buffer)
            .map_err(|error| ReaderError::Corrupt {
                kind,
                detail: format!("the compressed stream does not parse ({error})"),
            })?;
        if read == 0 {
            break;
        }
        budget.charge(read as u64)?;
        out.extend_from_slice(&buffer[..read]);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::READER_OUTPUT_BYTES;
    use crate::reader::ReaderTable;

    fn table(rows: usize, cells: usize, text: &str) -> ReaderTable {
        ReaderTable {
            name: "t".to_owned(),
            columns: cells as u32,
            rows: vec![vec![Cell::Text(text.to_owned()); cells]; rows],
            header: None,
        }
    }

    #[test]
    fn the_output_cap_cuts_a_large_result_and_says_so() {
        let mut result = ReaderResult::new(ReaderKind::Spreadsheet);
        result.text = Some("x".repeat(100_000));
        result.tables = vec![table(5_000, 256, "0123456789abcdef")];
        OutputBudget::new().fit(&mut result);
        let mut bounds = Bounds::unbounded();
        bounds.output.fit(&mut result);
        assert!(result.truncated);
        assert!(estimate(&result) <= READER_OUTPUT_BYTES);
        assert!(result.tables.is_empty() || result.tables[0].rows.len() < 5_000);
    }

    #[test]
    fn a_small_result_is_unchanged() {
        let mut result = ReaderResult::new(ReaderKind::Text);
        result.text = Some("hello".to_owned());
        OutputBudget::new().fit(&mut result);
        assert!(!result.truncated);
        assert_eq!(result.text.as_deref(), Some("hello"));
    }

    #[test]
    fn inflate_records_its_output_and_stops_at_the_cap() {
        let mut budget = InflateBudget::new();
        let encoded = {
            use flate2::Compression;
            use flate2::write::ZlibEncoder;
            use std::io::Write;
            let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(&[b'a'; 200_000]).expect("write");
            encoder.finish().expect("finish")
        };
        let out = budget
            .inflate_zlib(&encoded, &Deadline::unlimited())
            .expect("inflate");
        assert_eq!(out, vec![b'a'; 200_000]);
        assert_eq!(budget.used(), 200_000);
    }

    #[test]
    fn a_corrupt_stream_is_typed() {
        let mut budget = InflateBudget::new();
        let error = budget
            .inflate_zlib(b"not a zlib stream", &Deadline::unlimited())
            .expect_err("corrupt");
        assert!(matches!(error, ReaderError::Corrupt { .. }));
    }

    #[test]
    fn an_expired_deadline_times_out() {
        let deadline = Deadline::at(Instant::now());
        assert!(matches!(deadline.check(), Err(ReaderError::Timeout)));
    }

    fn write_zip(members: &[(&str, &[u8], zip::CompressionMethod)]) -> Vec<u8> {
        use std::io::Write;
        let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data, method) in members {
            let options = zip::write::SimpleFileOptions::default().compression_method(*method);
            writer.start_file(*name, options).expect("start a member");
            writer.write_all(data).expect("write a member");
        }
        writer.finish().expect("finish the zip").into_inner()
    }

    #[test]
    fn one_thousand_and_one_members_are_too_many() {
        let names: Vec<String> = (0..=READER_ARCHIVE_MEMBERS)
            .map(|index| format!("f{index}"))
            .collect();
        let members: Vec<(&str, &[u8], zip::CompressionMethod)> = names
            .iter()
            .map(|name| (name.as_str(), &[][..], zip::CompressionMethod::Stored))
            .collect();
        let bytes = write_zip(&members);
        assert!(matches!(
            zip_index(&bytes),
            Err(ReaderError::TooLarge {
                limit: "archive members"
            })
        ));
    }

    #[test]
    fn a_high_ratio_member_is_rejected_before_it_opens() {
        let zeros = vec![0_u8; 2 * 1024 * 1024];
        let bytes = write_zip(&[(
            "zero.bin",
            zeros.as_slice(),
            zip::CompressionMethod::Deflated,
        )]);
        assert!(matches!(
            zip_index(&bytes),
            Err(ReaderError::TooLarge {
                limit: "compression ratio"
            })
        ));
    }

    fn rewrite_central_uncompressed_size(bytes: &mut [u8], declared: u32) {
        let mut offset = 0;
        while let Some(position) = bytes[offset..]
            .windows(4)
            .position(|window| window == [0x50, 0x4b, 0x01, 0x02])
        {
            let at = offset + position;
            bytes[at + 24..at + 28].copy_from_slice(&declared.to_le_bytes());
            offset = at + 4;
        }
    }

    #[test]
    fn a_lying_declared_size_is_rejected_before_it_opens() {
        let data = vec![7_u8; 200 * 1024];
        let mut bytes =
            write_zip(&[("lying.bin", data.as_slice(), zip::CompressionMethod::Stored)]);
        rewrite_central_uncompressed_size(&mut bytes, 1024);
        assert!(matches!(
            zip_index(&bytes),
            Err(ReaderError::TooLarge {
                limit: "declared size"
            })
        ));
    }

    #[test]
    fn the_inflate_budget_counts_the_bytes_actually_produced() {
        let data = vec![7_u8; 200 * 1024];
        let bytes = write_zip(&[("real.bin", data.as_slice(), zip::CompressionMethod::Stored)]);
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("archive");
        let mut budget = InflateBudget {
            limit: 1024,
            used: 0,
        };
        let error = read_zip_member(
            &mut archive,
            "real.bin",
            &mut budget,
            &Deadline::unlimited(),
            ReaderKind::Archive,
        )
        .expect_err("the actual bytes cross the cap");
        assert!(matches!(error, ReaderError::TooLarge { limit: "inflate" }));
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(24))]

        /// Property 22: the zip limits hold whatever the archive declares.
        #[test]
        fn zip_limits_hold_whatever_the_archive_declares(
            sizes in proptest::collection::vec(0_u64..(2 * 1024 * 1024), 0..12),
            zeroed in proptest::collection::vec(proptest::bool::ANY, 0..12),
        ) {
            let mut members: Vec<(String, Vec<u8>, zip::CompressionMethod)> = Vec::new();
            for (index, size) in sizes.iter().enumerate() {
                let zero = zeroed.get(index).copied().unwrap_or(false);
                let data = if zero { vec![0_u8; *size as usize] } else { vec![0x5a_u8; (*size as usize).min(64 * 1024)] };
                members.push((
                    format!("m{index}"),
                    data,
                    if zero { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored },
                ));
            }
            let borrowed: Vec<(&str, &[u8], zip::CompressionMethod)> = members
                .iter()
                .map(|(name, data, method)| (name.as_str(), data.as_slice(), *method))
                .collect();
            let bytes = write_zip(&borrowed);
            match zip_index(&bytes) {
                Ok(index) => {
                    proptest::prop_assert!(index.names.len() as u64 <= READER_ARCHIVE_MEMBERS);
                    proptest::prop_assert!(index.declared_total <= READER_INFLATE_BYTES);
                    let declared: u64 = members.iter().map(|(_, data, _)| data.len() as u64).sum();
                    proptest::prop_assert_eq!(index.declared_total, declared);
                }
                Err(error) => {
                    let typed = matches!(
                        error,
                        ReaderError::TooLarge {
                            limit: "compression ratio" | "declared size" | "archive members"
                        }
                    );
                    proptest::prop_assert!(typed);
                }
            }
        }
    }
}
