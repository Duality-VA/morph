//! The Notification_Stack and operation result notifications.

use std::time::{Duration, Instant};

use engine_core::error::EngineError;
use view_model::format::group_digits;
use view_model::tokens::Tone;

use crate::frame::state::{OperationLabel, PathStyle};
use crate::wording;

/// One failed or skipped path with its reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetailLine {
    /// The entry's display path.
    pub path: String,
    /// The short reason.
    pub reason: String,
}

/// The data of one notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationSpec {
    /// The main text.
    pub text: String,
    /// The tone.
    pub tone: Tone,
    /// The detail lines, if any.
    pub details: Vec<DetailLine>,
    /// When the notification was raised.
    pub raised_at: Instant,
}

/// A control on a notification: a label and the request it raises.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationAction {
    /// The control's label.
    pub label: String,
    /// What pressing it asks the application to do.
    pub request: crate::frame::message::HostRequest,
}

/// A notification identifier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NotificationId(u64);

/// One notification in the stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    /// The notification's id.
    pub id: NotificationId,
    /// Its data.
    pub spec: NotificationSpec,
    /// Whether its details are expanded.
    pub expanded: bool,
    /// Its control, when it has one.
    pub action: Option<NotificationAction>,
}

/// The bounded column of notifications, oldest first.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NotificationStack {
    items: Vec<Notification>,
    next: u64,
}

impl NotificationStack {
    /// The most notifications held at once.
    pub const LIMIT: usize = 5;
    /// How long a notification without details stays.
    pub const AUTO_CLOSE: Duration = Duration::from_secs(5);

    /// Adds a notification, evicting first when full.
    pub fn push(&mut self, spec: NotificationSpec) -> NotificationId {
        self.push_with(spec, None)
    }

    /// Adds a notification with an optional control.
    pub fn push_with(
        &mut self,
        spec: NotificationSpec,
        action: Option<NotificationAction>,
    ) -> NotificationId {
        if self.items.len() >= Self::LIMIT {
            let victim = self
                .items
                .iter()
                .position(|item| item.spec.details.is_empty())
                .unwrap_or(0);
            self.items.remove(victim);
        }

        let id = NotificationId(self.next);
        self.next = self.next.wrapping_add(1);
        self.items.push(Notification {
            id,
            spec,
            expanded: false,
            action,
        });
        id
    }

    /// The control of a notification, when it has one.
    pub fn action_of(&self, id: NotificationId) -> Option<&NotificationAction> {
        self.items
            .iter()
            .find(|item| item.id == id)
            .and_then(|item| item.action.as_ref())
    }

    /// Removes a notification.
    pub fn dismiss(&mut self, id: NotificationId) {
        self.items.retain(|item| item.id != id);
    }

    /// Toggles a notification's details.
    pub fn toggle(&mut self, id: NotificationId) {
        if let Some(item) = self.items.iter_mut().find(|item| item.id == id) {
            item.expanded = !item.expanded;
        }
    }

    /// Removes every timed notification that reached the auto-close age.
    pub fn expire(&mut self, now: Instant) {
        self.items.retain(|item| {
            !item.spec.details.is_empty()
                || now.saturating_duration_since(item.spec.raised_at) < Self::AUTO_CLOSE
        });
    }

    /// Whether any notification will expire on a tick.
    pub fn has_timed(&self) -> bool {
        self.items.iter().any(|item| item.spec.details.is_empty())
    }

    /// The notifications, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = &Notification> {
        self.items.iter()
    }

    /// Whether the stack is empty.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

/// One failed or skipped item for a result notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedItem {
    /// The entry's display path.
    pub path: String,
    /// Why it failed or was skipped.
    pub error: EngineError,
}

/// Builds the notification for a finished operation.
pub fn result_notification(
    kind: OperationLabel,
    completed: u64,
    failed: &[FailedItem],
    skipped: &[FailedItem],
    cancelled: bool,
    raised_at: Instant,
    style: PathStyle,
) -> NotificationSpec {
    let done = count_text(completed);
    let mut text = match kind {
        OperationLabel::Copy => format!("Copied {done}"),
        OperationLabel::Move => format!("Moved {done}"),
        OperationLabel::Trash => format!("Moved {done} to Trash"),
        OperationLabel::DeletePermanently => format!("Deleted {done}"),
    };

    if !failed.is_empty() {
        text.push_str(&format!(", {} failed", group_digits(failed.len() as u64)));
    }
    if !skipped.is_empty() {
        text.push_str(&format!(", {} skipped", group_digits(skipped.len() as u64)));
    }
    if cancelled {
        text.push_str(", cancelled");
    }

    let tone = if failed.is_empty() && skipped.is_empty() && !cancelled {
        Tone::Success
    } else if completed == 0 && !failed.is_empty() {
        Tone::Danger
    } else {
        Tone::Warning
    };

    let mut details = Vec::with_capacity(failed.len() + skipped.len());
    for item in failed {
        details.push(DetailLine {
            path: item.path.clone(),
            reason: wording::short_reason(&item.error, style),
        });
    }
    for item in skipped {
        details.push(DetailLine {
            path: item.path.clone(),
            reason: wording::short_reason(&item.error, style),
        });
    }

    NotificationSpec {
        text,
        tone,
        details,
        raised_at,
    }
}

fn count_text(count: u64) -> String {
    view_model::format::count(count, "item")
}

#[cfg(test)]
mod tests {
    use super::*;
    use engine_core::error::IoKind;

    fn spec(text: &str, details: bool, raised_at: Instant) -> NotificationSpec {
        NotificationSpec {
            text: text.to_owned(),
            tone: Tone::Success,
            details: if details {
                vec![DetailLine {
                    path: "a".to_owned(),
                    reason: "b".to_owned(),
                }]
            } else {
                Vec::new()
            },
            raised_at,
        }
    }

    fn failure(path: &str) -> FailedItem {
        FailedItem {
            path: path.to_owned(),
            error: EngineError::io(IoKind::DiskFull, "secret message"),
        }
    }

    #[test]
    fn expiry_keeps_details_and_four_point_nine_seconds() {
        let now = Instant::now();
        let mut stack = NotificationStack::default();
        stack.push(spec("timed", false, now));
        stack.push(spec("sticky", true, now));

        stack.expire(now + Duration::from_millis(4_900));
        assert_eq!(stack.iter().count(), 2);

        stack.expire(now + Duration::from_secs(5));
        let remaining: Vec<_> = stack.iter().map(|item| item.spec.text.as_str()).collect();
        assert_eq!(remaining, vec!["sticky"]);
    }

    #[test]
    fn eviction_removes_the_oldest_timed_first() {
        let now = Instant::now();
        let mut stack = NotificationStack::default();
        stack.push(spec("sticky", true, now));
        for index in 0..4 {
            stack.push(spec(&format!("timed{index}"), false, now));
        }
        // Full; the next push evicts the oldest timed item, not the sticky one.
        stack.push(spec("new", false, now));

        let texts: Vec<_> = stack.iter().map(|item| item.spec.text.as_str()).collect();
        assert_eq!(texts, vec!["sticky", "timed1", "timed2", "timed3", "new"]);
        assert_eq!(stack.iter().count(), NotificationStack::LIMIT);
    }

    #[test]
    fn when_everything_is_sticky_the_oldest_goes() {
        let now = Instant::now();
        let mut stack = NotificationStack::default();
        for index in 0..5 {
            stack.push(spec(&format!("sticky{index}"), true, now));
        }
        stack.push(spec("new", true, now));
        let texts: Vec<_> = stack.iter().map(|item| item.spec.text.as_str()).collect();
        assert_eq!(
            texts,
            vec!["sticky1", "sticky2", "sticky3", "sticky4", "new"]
        );
    }

    #[test]
    fn dismiss_and_toggle_details() {
        let now = Instant::now();
        let mut stack = NotificationStack::default();
        let id = stack.push(spec("sticky", true, now));
        stack.toggle(id);
        assert!(stack.iter().next().expect("one item").expanded);
        stack.toggle(id);
        assert!(!stack.iter().next().expect("one item").expanded);
        stack.dismiss(id);
        assert!(stack.is_empty());
    }

    #[test]
    fn one_result_text_per_kind() {
        let now = Instant::now();
        for (kind, expected) in [
            (OperationLabel::Copy, "Copied 2 items"),
            (OperationLabel::Move, "Moved 2 items"),
            (OperationLabel::Trash, "Moved 2 items to Trash"),
            (OperationLabel::DeletePermanently, "Deleted 2 items"),
        ] {
            let result = result_notification(kind, 2, &[], &[], false, now, PathStyle::Unix);
            assert_eq!(result.text, expected);
            assert_eq!(result.tone, Tone::Success);
            assert!(result.details.is_empty());
        }
    }

    #[test]
    fn mixed_failed_skipped_and_cancelled_texts() {
        let now = Instant::now();
        let failed = [failure("a"), failure("b")];
        let skipped = [failure("c")];

        let result = result_notification(
            OperationLabel::Copy,
            3,
            &failed,
            &skipped,
            true,
            now,
            PathStyle::Unix,
        );
        assert_eq!(
            result.text,
            "Copied 3 items, 2 failed, 1 skipped, cancelled"
        );
        assert_eq!(result.tone, Tone::Warning);
        assert_eq!(result.details.len(), 3);
        assert_eq!(result.details[0].path, "a");
        assert_eq!(result.details[0].reason, "The disk is full");
        assert!(!result.details[0].reason.contains("secret"));

        let all_failed = result_notification(
            OperationLabel::Trash,
            0,
            &failed,
            &[],
            false,
            now,
            PathStyle::Unix,
        );
        assert_eq!(all_failed.text, "Moved 0 items to Trash, 2 failed");
        assert_eq!(all_failed.tone, Tone::Danger);

        let cancelled = result_notification(
            OperationLabel::Move,
            1,
            &[],
            &[],
            true,
            now,
            PathStyle::Unix,
        );
        assert_eq!(cancelled.text, "Moved 1 item, cancelled");
        assert_eq!(cancelled.tone, Tone::Warning);
    }

    // Feature: view-primitives, Property 9: Notification expiry and limit
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn expiry_and_limit(
            actions in proptest::collection::vec((0usize..3, 0usize..2, 0u64..7_000), 0..40),
        ) {
            let start = Instant::now();
            let mut stack = NotificationStack::default();
            let mut ids = Vec::new();
            let mut clock = 0u64;

            for (kind, details, delta) in actions {
                clock = clock.saturating_add(delta);
                let now = start + Duration::from_millis(clock);
                match kind {
                    0 => {
                        let id = stack.push(spec("n", details == 1, now));
                        ids.push((id, details == 1, now));
                    }
                    1 => {
                        if let Some((id, _, _)) = ids.first().copied() {
                            stack.dismiss(id);
                            ids.retain(|(other, _, _)| *other != id);
                        }
                    }
                    _ => {
                        stack.expire(now);
                        ids.retain(|(_, has_details, raised_at)| {
                            *has_details
                                || now.saturating_duration_since(*raised_at) < NotificationStack::AUTO_CLOSE
                        });
                    }
                }
                proptest::prop_assert!(stack.iter().count() <= NotificationStack::LIMIT);
            }

            // Every remaining item has details or is younger than five seconds.
            let now = start + Duration::from_millis(clock);
            stack.expire(now);
            for item in stack.iter() {
                proptest::prop_assert!(
                    !item.spec.details.is_empty()
                        || now.saturating_duration_since(item.spec.raised_at)
                            < NotificationStack::AUTO_CLOSE
                );
            }
        }
    }

    // Feature: view-primitives, Property 10: Result text and tone
    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(100))]

        #[test]
        fn result_text_and_tone(
            kind in 0usize..4,
            completed in 0u64..20,
            failed in 0usize..4,
            skipped in 0usize..4,
            cancelled in proptest::prelude::any::<bool>(),
        ) {
            let kind = match kind {
                0 => OperationLabel::Copy,
                1 => OperationLabel::Move,
                2 => OperationLabel::Trash,
                _ => OperationLabel::DeletePermanently,
            };
            let failed_items: Vec<_> = (0..failed).map(|i| failure(&format!("f{i}"))).collect();
            let skipped_items: Vec<_> = (0..skipped).map(|i| failure(&format!("s{i}"))).collect();
            let result = result_notification(
                kind,
                completed,
                &failed_items,
                &skipped_items,
                cancelled,
                Instant::now(),
                PathStyle::Unix,
            );

            let verb = match kind {
                OperationLabel::Copy => "Copied ",
                OperationLabel::Move => "Moved ",
                OperationLabel::Trash => "Moved ",
                OperationLabel::DeletePermanently => "Deleted ",
            };
            proptest::prop_assert!(result.text.starts_with(verb));
            proptest::prop_assert_eq!(result.text.contains(" failed"), failed > 0);
            proptest::prop_assert_eq!(result.text.contains(" skipped"), skipped > 0);
            proptest::prop_assert_eq!(result.text.contains(", cancelled"), cancelled);
            proptest::prop_assert_eq!(result.details.len(), failed + skipped);

            let expected_tone = if failed == 0 && skipped == 0 && !cancelled {
                Tone::Success
            } else if completed == 0 && failed > 0 {
                Tone::Danger
            } else {
                Tone::Warning
            };
            proptest::prop_assert_eq!(result.tone, expected_tone);
        }
    }
}
