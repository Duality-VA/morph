//! `WindowsDirCursor`: streaming enumeration over `std::fs::ReadDir`.
//!
//! The cursor is the only place an OS handle may live; dropping it releases the
//! handle. `LocalFs` owns the cursor and drops it when a listing is abandoned.

use std::fs::ReadDir;

use engine_fs_local::spi::{DirCursor, PlatformEntry, PlatformError, PlatformResult};

/// A live directory enumeration.
///
/// Enumeration is lazy: `ReadDir` pulls one entry per call, so a folder with
/// 300,000 entries costs one batch at a time rather than one allocation.
#[derive(Debug)]
pub(crate) struct WindowsDirCursor {
    // Consumed by `next_batch` once that step lands.
    #[allow(dead_code, reason = "read by next_batch in the following step")]
    entries: ReadDir,
}

impl WindowsDirCursor {
    /// Wraps an open directory handle.
    pub(crate) fn new(entries: ReadDir) -> Self {
        Self { entries }
    }
}

impl DirCursor for WindowsDirCursor {
    fn next_batch(&mut self, _max: usize) -> PlatformResult<Vec<PlatformEntry>> {
        Err(PlatformError::Unsupported {
            operation: "engine-platform-windows: next_batch is not implemented yet".to_owned(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<WindowsDirCursor>();
    }
}
