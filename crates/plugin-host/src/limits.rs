//! Every limit the API_Reference states, in one place.
//!
//! The reference's `<!-- limit: key -->value` markers and this module are kept
//! equal by a test in `crates/app/tests/`. Behaviour is unchanged: the enforcing
//! modules read these constants instead of their own literals.

/// `fs.list` entries when the caller names no limit.
pub const FS_LIST_DEFAULT_LIMIT: i64 = 500;
/// `fs.list` entries one page may hold.
pub const FS_LIST_MAX_LIMIT: i64 = 1_000;
/// Folders `fs.count` may count in one call.
pub const FS_COUNT_MAX: i64 = 10_000;
/// `fs.find` results when the caller names no limit.
pub const FS_FIND_DEFAULT_LIMIT: i64 = 50;
/// `fs.find` results one call may return.
pub const FS_FIND_MAX_LIMIT: i64 = 200;
/// `fs.find` levels below the folder it may search.
pub const FS_FIND_MAX_DEPTH: i64 = 3;
/// The most `fs.find` folders a walk visits.
pub const FS_FIND_MAX_FOLDERS: usize = 2_000;
/// Bytes one `fs.find` pattern may hold.
pub const FS_FIND_PATTERN_BYTES: usize = 128;
/// Cell rules one column or card field may hold.
pub const VIEW_RULES_PER_COLUMN: usize = 8;
/// Values one `one_of` condition may hold.
pub const VIEW_ONE_OF_VALUES: usize = 16;
/// Card fields one cards template may show.
pub const VIEW_CARD_FIELDS: usize = 6;
/// Summary items one template may show.
pub const VIEW_SUMMARY_ITEMS: usize = 6;
/// Groups a `group_by` build may create.
pub const VIEW_GROUPS_MAX: usize = 200;
/// Bytes `fs.read` returns in one call.
pub const FS_READ_MAX_BYTES: i64 = 1024 * 1024;
/// Milliseconds one `fs.*` call may take.
pub const FS_CALL_TIMEOUT_MS: u64 = 2_000;
/// Bytes one `scrape.run` call may read in total.
pub const SCRAPE_READ_BUDGET_BYTES: u64 = 4 * 1024 * 1024;
/// Bytes one `text` field value may hold.
pub const FIELD_TEXT_BYTES: usize = 1_024;
/// Items one `list` field value may hold.
pub const FIELD_LIST_ITEMS: usize = 32;
/// Fields one view may declare.
pub const VIEW_MAX_FIELDS: usize = 16;
/// Nodes one view definition may hold.
pub const DEFINITION_MAX_NODES: usize = 5_000;
/// Levels one view definition may nest.
pub const DEFINITION_MAX_DEPTH: usize = 32;
/// Bytes one definition text may hold.
pub const DEFINITION_TEXT_BYTES: usize = 4 * 1024;
/// Bytes one action payload may hold.
pub const ACTION_PAYLOAD_BYTES: usize = 4 * 1024;
/// Bytes of Lua memory one plugin may use.
pub const LUA_MEMORY_BYTES: usize = 64 * 1024 * 1024;
/// Entries one location may scrape.
pub const SCRAPE_MAX_ENTRIES: u32 = 5_000;
/// Visible entries one `render` may receive.
pub const DATA_MAX_ENTRIES: usize = 100_000;
/// Milliseconds one `scrape.run` call may take.
pub const SCRAPE_ENTRY_MS: u64 = 20;
/// Milliseconds one `matches` call may take.
pub const MATCHES_MS: u64 = 10;
/// Milliseconds one `init`, `render` or `update` call may take.
pub const RENDER_MS: u64 = 50;

/// Bytes one Reader may read from a file.
pub const READER_INPUT_BYTES: u64 = 20 * 1024 * 1024;
/// Bytes one Reader may hand back to Lua in total.
pub const READER_OUTPUT_BYTES: usize = 256 * 1024;
/// Bytes one Reader may inflate in a call.
pub const READER_INFLATE_BYTES: u64 = 64 * 1024 * 1024;
/// Members one archive may declare.
pub const READER_ARCHIVE_MEMBERS: u64 = 10_000;
/// Compression ratio allowed for a declared member above 1 MiB.
pub const READER_RATIO: u64 = 100;
/// Archive member names listed in a result.
pub const READER_ARCHIVE_NAMES: usize = 50;
/// Sheets one spreadsheet result lists.
pub const READER_SHEETS_LISTED: usize = 64;
/// Sheets one `doc.read` call returns.
pub const READER_SHEETS_RETURNED: usize = 8;
/// Rows one returned sheet may hold.
pub const READER_MAX_ROWS: u32 = 1_000;
/// Bytes one `max_text` option may ask for.
pub const READER_MAX_TEXT_BYTES: u32 = 64 * 1024;
/// Pages one `pages` option may ask for.
pub const READER_MAX_PAGES: u8 = 20;
/// Cells one returned row may hold.
pub const READER_CELLS_PER_ROW: usize = 256;
/// Nesting depth allowed in a PDF object graph.
pub const READER_PDF_DEPTH: usize = 64;
/// Nesting depth allowed in a docx XML document.
pub const READER_XML_DEPTH: usize = 256;
/// Top-level keys one JSON result lists.
pub const READER_META_KEYS: usize = 32;
/// Bytes the `peek_file` text form may hold.
pub const READER_TEXT_FORM_BYTES: usize = 4 * 1024;
/// Reader threads one pool starts.
pub const READER_THREADS: usize = 2;
/// Jobs the reader pool queue holds.
pub const READER_QUEUE: usize = 16;
/// Stack size of one reader thread.
pub const READER_STACK_BYTES: usize = 16 * 1024 * 1024;
/// Reader threads that may be abandoned at once.
pub const READER_MAX_ABANDONED: usize = 4;

/// `doc.read` calls one `scrape.run` call may make.
pub const DOC_READS_PER_ENTRY: u32 = 2;
/// Bytes one `hash.*` call may read.
pub const HASH_MAX_INPUT: u64 = 4 * 1024 * 1024;
/// Bytes all `hash.*` calls in one phase call may read in total.
pub const HASH_CALL_TOTAL: u64 = 16 * 1024 * 1024;
/// Bytes one `zlib.inflate` input may hold.
pub const ZLIB_MAX_INPUT: u64 = 64 * 1024 * 1024;
/// Bytes one `zlib.inflate` call may produce when the caller names no limit.
pub const ZLIB_DEFAULT_OUT: u64 = 1024 * 1024;
/// The largest `max_out` option.
pub const ZLIB_MAX_OUT: u64 = 16 * 1024 * 1024;
/// The default `max_ratio` option.
pub const ZLIB_DEFAULT_RATIO: u64 = 200;
/// The largest `max_ratio` option.
pub const ZLIB_MAX_RATIO: u64 = 1_032;
/// Bytes produced before the ratio check starts.
pub const ZLIB_RATIO_GRACE: u64 = 64 * 1024;
