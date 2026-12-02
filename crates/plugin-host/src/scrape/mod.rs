//! Scrapers: declaration validation, planning, cache and the worker-side runner.

pub(crate) mod cache;
pub(crate) mod fields;
pub(crate) mod job;
pub(crate) mod spec;

pub(crate) use job::ScrapeJob;

use std::collections::BTreeMap;

use view_model::field::FieldName;
use view_model::value::FieldValue;

use crate::instance::ViewInstanceId;
use crate::projection::EntryRecord;
use crate::session::SessionId;

/// Why a Scrape_Job stopped (Addition C-22).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScrapeStop {
    /// Twenty consecutive `run` failures.
    Failures,
    /// The 5,000th `run` call.
    Limit,
}

/// The progress reported to the Caller and written to `data.scrape`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrapeProgress {
    /// Wanted entries whose fields are settled.
    pub done: u32,
    /// Wanted entries found so far.
    pub total: u32,
    /// Why scraping stopped, if it did.
    pub stopped: Option<ScrapeStop>,
}

/// One validated scraped value. Keeps integers apart from floats so a cache hit
/// writes the same Lua number type it was read with (design S11).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ScrapedValue {
    /// A text value.
    Text(String),
    /// A Lua integer.
    Integer(i64),
    /// A `time` value: Unix epoch milliseconds.
    Time(i64),
    /// A Lua float.
    Number(f64),
    /// A boolean.
    Bool(bool),
    /// A sequence of strings.
    List(Vec<String>),
    /// A Session_Id of an entry at or below the scraped entry.
    File(SessionId),
}

impl ScrapedValue {
    /// The owned value the Caller sees.
    pub(crate) fn to_field_value(&self) -> FieldValue {
        match self {
            Self::Text(value) => FieldValue::Text(value.clone()),
            Self::Integer(value) => FieldValue::Number(*value as f64),
            Self::Time(value) => FieldValue::Time(*value),
            Self::Number(value) => FieldValue::Number(*value),
            Self::Bool(value) => FieldValue::Bool(*value),
            Self::List(value) => FieldValue::List(value.clone()),
            Self::File(value) => FieldValue::File(value.clone().into()),
        }
    }
}

/// One entry's validated fields.
pub(crate) type ScrapedFields = BTreeMap<FieldName, ScrapedValue>;

/// One candidate in a Scrape_Batch.
#[derive(Clone, Debug)]
pub(crate) struct ScrapeItem {
    pub(crate) id: SessionId,
    pub(crate) record: EntryRecord,
    pub(crate) wants: Option<bool>,
    pub(crate) cached: Option<ScrapedFields>,
}

/// What one batch item did.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ScrapeOutcome {
    /// `wants` said no.
    NotWanted,
    /// Fields were settled by `run` or the cache.
    Settled(ScrapedFields),
    /// The `run` call failed.
    Failed,
}

/// One item's result.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ScrapeResult {
    pub(crate) id: SessionId,
    pub(crate) record: EntryRecord,
    pub(crate) outcome: ScrapeOutcome,
    pub(crate) wants: Option<bool>,
    /// Whether the entry still has an Entry_Table in Data.
    pub(crate) in_data: bool,
    /// Whether the fields came from the Scrape_Cache instead of a `run` call
    /// (R21.3: a hit neither adds to nor resets the failure count).
    pub(crate) cached: bool,
}

/// The worker's answer to one Scrape_Batch.
#[derive(Clone, Debug, PartialEq)]
pub struct ScrapeReport {
    pub(crate) instance: ViewInstanceId,
    pub(crate) results: Vec<ScrapeResult>,
    pub(crate) stopped: Option<ScrapeStop>,
    /// Consecutive failures after the batch.
    pub(crate) consecutive_failures: u8,
    /// `run` calls made by this batch.
    pub(crate) runs: u32,
}

impl ScrapeReport {
    /// The instance the report belongs to.
    pub fn instance(&self) -> ViewInstanceId {
        self.instance
    }

    /// The stop reason, if this batch stopped the job.
    pub fn stopped(&self) -> Option<ScrapeStop> {
        self.stopped
    }
}
