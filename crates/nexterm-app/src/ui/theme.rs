//! sRGB roles. Window chrome and terminal cell colors are independent.
pub const BG: u32 = 0x10141b;
pub const PANEL: u32 = 0x161c25;
pub const RAISED: u32 = 0x202937;
pub const RULE: u32 = 0x2b3544;
pub const TEXT: u32 = 0xe5ecf5;
pub const SUBTLE: u32 = 0xa3b2c7;
pub const MUTED: u32 = 0x8495ad;
pub const ACCENT: u32 = 0x72e2c3;
pub const INK: u32 = 0x102723;
pub const RED: u32 = 0xff9298;
pub const AMBER: u32 = 0xffc77f;

pub const FOCUS: u32 = ACCENT;

pub const PRIMARY_HOVER: u32 = 0x9af3db;
pub const SECONDARY_HOVER: u32 = 0x303d4f;
pub const ROW_HOVER: u32 = 0x19212d;
pub const SELECTED: u32 = 0x203b3c;
pub const SELECTED_RULE: u32 = 0x36615d;
pub const CLOSE_HOVER: u32 = 0x414d5d;
pub const TAB_STRIP: u32 = 0x10161e;
pub const PROFILE_SELECTED: u32 = 0x203839;
pub const FILE_HIGHLIGHT: u32 = 0x1c3335;
pub const FOLDER: u32 = 0x8ebaf8;
pub const ERROR_BG: u32 = 0x33242e;
pub const JOB_BG: u32 = 0x202e3d;
pub const UPLOAD: u32 = 0x91bdf9;
pub const ACTION_HOVER: u32 = 0x334155;
pub const COLUMN_BG: u32 = 0x1b2430;
pub const TEXT_SELECTION: u32 = 0x295455;
pub const SCROLLBAR: u32 = 0x435062;

pub const EXIT_SCRIM: u32 = 0x0b111bd9;
pub const CLOSE_SCRIM: u32 = 0x070a10a8;
pub const PASTE_SCRIM: u32 = 0x080b1080;

pub const TERMINAL_SELECTION: u32 = 0x68add96e;
pub const TERMINAL_CURSOR: u32 = 0x72e2c38a;

#[cfg(test)]
mod tests {
    use super::*;

    fn luminance(rgb: u32) -> f64 {
        let linear = |channel: u32| {
            let c = (channel & 255) as f64 / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * linear(rgb >> 16) + 0.7152 * linear(rgb >> 8) + 0.0722 * linear(rgb)
    }

    fn check(fg: u32, bg: u32, threshold: f64) {
        let a = luminance(fg) + 0.05;
        let b = luminance(bg) + 0.05;
        let ratio = a.max(b) / a.min(b);
        assert!(ratio >= threshold, "#{fg:06x} on #{bg:06x}: {ratio:.2}");
    }

    #[test]
    fn chrome_text_and_input_focus_remain_visible() {
        for bg in [BG, PANEL, RAISED] {
            for fg in [TEXT, SUBTLE, MUTED, ACCENT, RED, AMBER] {
                check(fg, bg, 4.5);
            }
            check(FOCUS, bg, 3.);
        }
        check(INK, ACCENT, 4.5);
        check(INK, PRIMARY_HOVER, 4.5);
    }
}
