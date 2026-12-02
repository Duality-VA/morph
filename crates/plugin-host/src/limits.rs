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
