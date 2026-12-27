//! Logical pixels, before GPUI's per-window scale factor.
#[cfg(target_os = "windows")]
pub const MONO: &str = "Consolas";
#[cfg(not(target_os = "windows"))]
pub const MONO: &str = "Menlo";

pub const BODY: f32 = 13.;
pub const META: f32 = 12.;
pub const FIELD: f32 = 14.;
pub const INPUT_HEIGHT: f32 = 36.;
pub const PAGE_TITLE: f32 = 18.;
pub const PROFILE_ROW: f32 = 52.;
pub const GROUP_ROW: f32 = 28.;
pub const FORM_WIDTH: f32 = 520.;
pub const FORM_INSET: f32 = 28.;

pub fn sidebar_width(width: f32) -> f32 {
    if width < NARROW { 232. } else { 264. }
}
pub const TITLE: f32 = 15.;
pub const ICON: f32 = 16.;
pub const SMALL_ICON: f32 = 14.;
pub const CONTROL: f32 = 32.;
pub const COMPACT: f32 = 28.;
pub const CONTROL_RADIUS: f32 = 6.;
pub const COMPACT_RADIUS: f32 = 4.;
pub const ICON_RADIUS: f32 = 4.;
pub const HINT_WIDTH: f32 = 430.;
pub const GAP: f32 = 6.;
pub const INSET: f32 = 12.;

pub const TABS: f32 = 40.;
pub const CONNECTION: f32 = 36.;
pub const FOOTER: f32 = 24.;
pub const TAB_MIN: f32 = 138.;
pub const TAB_MAX: f32 = 208.;
pub const TAB_CLOSE: f32 = 24.;
pub const TERM_LEFT: f32 = 12.;
pub const TERM_RIGHT: f32 = 16.;
pub const TERM_VERTICAL: f32 = 10.;
pub const FILE_ROW: f32 = 32.;
pub const QUEUE_ROW: f32 = 64.;
pub const QUEUE_HEADER: f32 = 48.;
pub const QUEUE_FILTERS: f32 = 40.;
pub const QUEUE_COLUMNS: f32 = 32.;
pub const NARROW: f32 = 960.;

/// A one-time preference for new tabs, never a resize policy.
pub fn prefer_terminal_only(view_width: f32, cell: f32) -> bool {
    view_width - files_width(view_width) - TERM_LEFT - TERM_RIGHT < 80. * cell
}

pub fn files_width(view_width: f32) -> f32 {
    if view_width < 1024. { 280. } else { 304. }
}

#[cfg(test)]
mod tests {
    use super::{files_width, prefer_terminal_only};

    #[test]
    fn preserve_exactly_eighty_columns_at_the_panel_breakpoint() {
        assert_eq!(files_width(1023.), 280.);
        assert_eq!(files_width(1024.), 304.);
        assert!(prefer_terminal_only(760., 8.25));
        assert!(!prefer_terminal_only(1120., 8.25));
        for width in [960., 1023., 1024., 1120.] {
            let exact = (width - files_width(width) - 28.) / 80.;
            assert!(!prefer_terminal_only(width, exact));
            assert!(prefer_terminal_only(width, exact + 0.01));
        }
    }
}
