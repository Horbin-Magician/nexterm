//! sRGB roles. Window chrome and terminal cell colors are independent.
pub const BG: u32 = 0x10141b;
pub const PANEL: u32 = 0x161c25;
pub const RAISED: u32 = 0x202937;
pub const HOVER: u32 = 0x243143;
pub const SELECTED: u32 = 0x213448;
pub const RULE: u32 = 0x303947;
pub const CONTROL_LINE: u32 = 0x72849c;
pub const TEXT: u32 = 0xe7ebf2;
pub const SUBTLE: u32 = 0xb1bdcd;
pub const MUTED: u32 = 0x93a3b8;
pub const ACCENT: u32 = 0x72e2c3;
pub const INK: u32 = 0x102723;
pub const FOCUS: u32 = 0x87baff;
pub const INFO: u32 = FOCUS;
pub const SUCCESS: u32 = 0x79d69a;
pub const RED: u32 = 0xff939c;
pub const AMBER: u32 = 0xf0bf75;
pub const PRIMARY_HOVER: u32 = 0x9af3db;
pub const PRIMARY_PRESSED: u32 = 0x58cfae;
pub const ERROR_BG: u32 = 0x33242e;
pub const TEXT_SELECTION: u32 = 0x295455;

pub const EXIT_SCRIM: u32 = 0x0b111bd9;
pub const CLOSE_SCRIM: u32 = 0x070a10a3;
pub const PASTE_SCRIM: u32 = 0x070a1080;

// PTY overlays intentionally preserve their original alpha and colors.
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
        for bg in [BG, PANEL, RAISED, HOVER, SELECTED] {
            for fg in [TEXT, SUBTLE, MUTED, ACCENT, RED, AMBER, SUCCESS, INFO] {
                check(fg, bg, 4.5);
            }
            check(FOCUS, bg, 3.);
            check(CONTROL_LINE, bg, 3.);
        }
        check(INK, ACCENT, 4.5);
        check(INK, PRIMARY_HOVER, 4.5);
        check(INK, PRIMARY_PRESSED, 4.5);
        check(RED, ERROR_BG, 4.5);
    }
}
