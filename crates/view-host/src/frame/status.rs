//! Status-bar text as pure functions.

use view_model::format::{count, group_digits, size};

use crate::frame::state::{
    FolderSize, ListingSummary, OperationLabel, OperationStatus, ScrapeStatus, SelectionSummary,
    WatchState,
};

/// The left-hand status text: item count and selection details.
pub fn left_text(listing: &ListingSummary, selection: &SelectionSummary) -> String {
    let mut text = count(listing.item_count, "item");

    if selection.count > 0 {
        text.push_str(" · ");
        text.push_str(&group_digits(selection.count));
        text.push_str(" selected");

        if selection.files > 0 {
            text.push_str(" · ");
            text.push_str(&size(selection.file_bytes));
        }
        if selection.folders > 0 {
            text.push_str(" · ");
            text.push_str(&count(selection.folders, "folder"));
        }
    }

    text
}

/// The status note of a link being opened: `Opening <uri>`, cut to 120
/// characters with an ellipsis (Requirement 37.5).
pub fn uri_text(uri: &str) -> String {
    const LIMIT: usize = 120;
    let text = format!("Opening {uri}");
    if text.chars().count() <= LIMIT {
        return text;
    }
    let mut cut: String = text.chars().take(LIMIT - 1).collect();
    cut.push('\u{2026}');
    cut
}

/// The status note of an entry opened with an application:
/// `Opening <entry name> in <display>` (Requirement 49.4).
pub fn open_with_text(entry_name: &str, display: &str) -> String {
    format!("Opening {entry_name} in {display}")
}

const DOT: &str = " \u{2022} ";

/// How many items the folder shows; while a filter is on, how many of the
/// folder's visible-by-rule entries match it.
pub fn listing_text(listing: &ListingSummary, filtering: bool) -> String {
    if filtering {
        let candidates = listing.total.saturating_sub(listing.hidden);
        format!(
            "{} of {} match",
            group_digits(listing.item_count),
            group_digits(candidates)
        )
    } else {
        count(listing.item_count, "item")
    }
}

/// The selection: how many items and their total size.
///
/// Files are summed at once. Folders are measured in the background, so
/// while that runs the size reads "calculating", a walk cut short reads
/// "at least …", and the figure is the files plus everything inside the
/// folders.
pub fn selection_text(
    selection: &SelectionSummary,
    folder_size: Option<&FolderSize>,
) -> Option<String> {
    if selection.count == 0 {
        return None;
    }
    let mut text = format!("{} selected", count(selection.count, "item"));
    let size_text = if selection.folders == 0 {
        (selection.files > 0).then(|| size(selection.file_bytes))
    } else {
        match folder_size {
            None => None,
            Some(FolderSize::Measuring(bytes)) => Some(if *bytes == 0 && selection.files == 0 {
                "calculating\u{2026}".to_owned()
            } else {
                format!("{}\u{2026}", size(selection.file_bytes + bytes))
            }),
            Some(FolderSize::Done(bytes)) => Some(size(selection.file_bytes + bytes)),
            Some(FolderSize::AtLeast(bytes)) => {
                Some(format!("at least {}", size(selection.file_bytes + bytes)))
            }
        }
    };
    if let Some(size_text) = size_text {
        text.push_str(DOT);
        text.push_str(&size_text);
    }
    Some(text)
}
/// The running-operation text.
pub fn operation_text(operation: &OperationStatus, queued: u32) -> String {
    let verb = match operation.kind {
        OperationLabel::Copy => "Copying",
        OperationLabel::Move => "Moving",
        OperationLabel::Trash => "Moving to Trash",
        OperationLabel::DeletePermanently => "Deleting",
    };

    let mut text = format!("{verb} {}", count(operation.items_total, "item"));
    if let Some(percentage) = operation_percentage(operation) {
        text.push_str(&format!(" {percentage} %"));
    }
    if queued > 0 {
        text.push_str(&format!(" · +{queued} queued"));
    }

    text
}

/// The operation's percentage, from bytes when known and items otherwise.
pub(crate) fn operation_percentage(operation: &OperationStatus) -> Option<u32> {
    let percentage = if operation.bytes_total > 0 {
        u128::from(operation.bytes_done) * 100 / u128::from(operation.bytes_total)
    } else if operation.items_total > 0 {
        u128::from(operation.items_done) * 100 / u128::from(operation.items_total)
    } else {
        return None;
    };

    Some(percentage.min(100) as u32)
}

/// The scrape text, absent once the scrape is done.
pub fn scrape_text(scrape: &ScrapeStatus) -> Option<String> {
    (scrape.done < scrape.total).then(|| {
        format!(
            "Reading {} {} / {}",
            scrape.view_title, scrape.done, scrape.total
        )
    })
}

/// The plugin-issue count, absent at zero.
pub fn issues_text(issues: u32) -> Option<String> {
    (issues > 0).then(|| count(u64::from(issues), "issue"))
}

/// The watch indicator and optional tooltip.
pub fn watch_indicator(watch: &WatchState) -> Option<(String, Option<String>)> {
    match watch {
        WatchState::Inactive => None,
        WatchState::Live => Some(("Live".to_owned(), None)),
        WatchState::NotLive { reason } => Some((
            "Not live".to_owned(),
            Some(format!(
                "Changes to this folder are not shown until you refresh (F5): {reason}"
            )),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn left_text_without_a_selection() {
        let listing = ListingSummary {
            item_count: 42,
            ..Default::default()
        };
        let selection = SelectionSummary::default();

        assert_eq!(left_text(&listing, &selection), "42 items");
    }

    #[test]
    fn left_text_with_files_and_folders() {
        let listing = ListingSummary {
            item_count: 42,
            ..Default::default()
        };
        let selection = SelectionSummary {
            count: 3,
            files: 2,
            folders: 1,
            file_bytes: 12_400_000,
        };

        assert_eq!(
            left_text(&listing, &selection),
            "42 items · 3 selected · 12.4 MB · 1 folder"
        );
    }

    #[test]
    fn left_text_with_files_only_or_folders_only() {
        let listing = ListingSummary {
            item_count: 1,
            ..Default::default()
        };
        let files = SelectionSummary {
            count: 1,
            files: 1,
            folders: 0,
            file_bytes: 0,
        };
        let folders = SelectionSummary {
            count: 2,
            files: 0,
            folders: 2,
            file_bytes: 0,
        };

        assert_eq!(left_text(&listing, &files), "1 item · 1 selected · 0 B");
        assert_eq!(
            left_text(&listing, &folders),
            "1 item · 2 selected · 2 folders"
        );
    }

    #[test]
    fn operation_text_uses_bytes_before_items() {
        let operation = OperationStatus {
            kind: OperationLabel::Copy,
            items_total: 3,
            items_done: 1,
            bytes_total: 100,
            bytes_done: 45,
        };

        assert_eq!(operation_text(&operation, 0), "Copying 3 items 45 %");
    }

    #[test]
    fn operation_text_falls_back_to_items_and_queues() {
        let operation = OperationStatus {
            kind: OperationLabel::Move,
            items_total: 2,
            items_done: 2,
            bytes_total: 0,
            bytes_done: 0,
        };

        assert_eq!(
            operation_text(&operation, 1),
            "Moving 2 items 100 % · +1 queued"
        );
    }

    #[test]
    fn operation_text_has_every_verb_and_omits_missing_totals() {
        let empty = |kind| OperationStatus {
            kind,
            items_total: 0,
            items_done: 0,
            bytes_total: 0,
            bytes_done: 0,
        };

        assert_eq!(
            operation_text(&empty(OperationLabel::Trash), 0),
            "Moving to Trash 0 items"
        );
        assert_eq!(
            operation_text(&empty(OperationLabel::DeletePermanently), 0),
            "Deleting 0 items"
        );

        let started = OperationStatus {
            kind: OperationLabel::Trash,
            items_total: 3,
            items_done: 0,
            bytes_total: 0,
            bytes_done: 0,
        };
        assert_eq!(operation_text(&started, 0), "Moving to Trash 3 items 0 %");
    }

    #[test]
    fn scrape_issues_and_watch_text() {
        let scrape = ScrapeStatus {
            view_title: "Notes".to_owned(),
            done: 120,
            total: 400,
        };
        assert_eq!(
            scrape_text(&scrape).as_deref(),
            Some("Reading Notes 120 / 400")
        );
        assert_eq!(
            scrape_text(&ScrapeStatus {
                done: 400,
                ..scrape
            }),
            None
        );

        assert_eq!(issues_text(0), None);
        assert_eq!(issues_text(1).as_deref(), Some("1 issue"));
        assert_eq!(issues_text(2).as_deref(), Some("2 issues"));

        assert_eq!(watch_indicator(&WatchState::Inactive), None);
        assert_eq!(
            watch_indicator(&WatchState::Live),
            Some(("Live".to_owned(), None))
        );
        assert_eq!(
            watch_indicator(&WatchState::NotLive {
                reason: "permission denied".to_owned()
            }),
            Some((
                "Not live".to_owned(),
                Some(
                    "Changes to this folder are not shown until you refresh (F5): permission denied"
                        .to_owned()
                )
            ))
        );
    }

    use proptest::prelude::*;

    // Feature: app-shell, Property 10: Operation percentage
    proptest! {
        #![proptest_config(ProptestConfig::with_cases(100))]

        #[test]
        fn the_percentage_matches_the_documented_formula(
            items_done in 0u64..1_000,
            items_total in 0u64..1_000,
            bytes_done in 0u64..1_000_000,
            bytes_total in 0u64..1_000_000,
        ) {
            let items_done = items_done.min(items_total);
            let bytes_done = bytes_done.min(bytes_total);
            let operation = OperationStatus {
                kind: OperationLabel::Copy,
                items_total,
                items_done,
                bytes_total,
                bytes_done,
            };

            let expected = if bytes_total > 0 {
                Some((u128::from(bytes_done) * 100 / u128::from(bytes_total)) as u32)
            } else if items_total > 0 {
                Some((u128::from(items_done) * 100 / u128::from(items_total)) as u32)
            } else {
                None
            };

            prop_assert_eq!(operation_percentage(&operation), expected);
            prop_assert!(expected.is_none_or(|percentage| percentage <= 100));

            let text = operation_text(&operation, 0);
            match expected {
                Some(percentage) => {
                    prop_assert!(text.contains(&format!("{percentage} %")), "{}", text);
                }
                None => prop_assert!(!text.contains(" %"), "{}", text),
            }
        }
    }
}
