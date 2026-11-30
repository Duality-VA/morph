//! Property 26: privacy records correspond exactly to sent content.
//!
//! Feature: ai-panel, Property 26: Privacy records correspond exactly to sent
//! content
//! **Validates: Requirements 20.2, 20.3**

use ai_host::tool_log::{PrivacyLog, PrivacyRecord};
use proptest::prelude::*;

fn record() -> impl Strategy<Value = PrivacyRecord> {
    (
        any::<i64>(),
        prop::option::of("[a-z/]{0,20}"),
        any::<u64>(),
        "[a-z]{1,10}",
        "[a-z ]{1,20}",
    )
        .prop_map(
            |(at_ms, path, bytes, connection_label, conversation_title)| PrivacyRecord {
                at_ms,
                path,
                bytes,
                connection_label,
                conversation_title,
            },
        )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn one_record_per_send_newest_first_and_saturating(records in prop::collection::vec(record(), 0..20)) {
        let mut log = PrivacyLog::new();
        let mut expected_total = 0u64;
        for record in &records {
            expected_total = expected_total.saturating_add(record.bytes);
            log.record(record.clone());
        }
        prop_assert_eq!(log.total_bytes(), expected_total);
        prop_assert_eq!(log.records().len(), records.len());

        // Newest first.
        for index in 0..records.len() {
            prop_assert_eq!(&log.records()[index], &records[records.len() - 1 - index]);
        }
    }
}
