//! Display-setting helpers.

use crate::frame::state::SidebarWidth;

/// Follows the pointer while dragging the divider.
///
/// The sidebar starts at x = 0, so the pointer's x is the width. The result is
/// rounded and clamped to the sidebar range. A non-finite x keeps `current`.
pub fn sidebar_width_for_cursor(x: f32, current: SidebarWidth) -> SidebarWidth {
    if !x.is_finite() {
        return current;
    }

    let rounded = x
        .round()
        .clamp(f32::from(SidebarWidth::MIN), f32::from(SidebarWidth::MAX));

    SidebarWidth::clamped(rounded as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cursor_positions_are_rounded_and_clamped() {
        let current = SidebarWidth::default();

        assert_eq!(sidebar_width_for_cursor(100.0, current).px(), 160);
        assert_eq!(sidebar_width_for_cursor(220.0, current).px(), 220);
        assert_eq!(sidebar_width_for_cursor(220.6, current).px(), 221);
        assert_eq!(sidebar_width_for_cursor(500.0, current).px(), 360);
        assert_eq!(sidebar_width_for_cursor(-10.0, current).px(), 160);
    }

    #[test]
    fn non_finite_positions_keep_the_current_width() {
        let current = SidebarWidth::clamped(240);

        assert_eq!(sidebar_width_for_cursor(f32::NAN, current), current);
        assert_eq!(sidebar_width_for_cursor(f32::INFINITY, current), current);
        assert_eq!(
            sidebar_width_for_cursor(f32::NEG_INFINITY, current),
            current
        );
    }
}
