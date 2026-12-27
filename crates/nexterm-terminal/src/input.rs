use alacritty_terminal::term::TermMode;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mode {
    pub application_cursor: bool,
    pub bracketed_paste: bool,
    pub alternate: bool,
    pub alternate_scroll: bool,
    pub focus_reporting: bool,
    pub mouse: Tracking,
    pub mouse_encoding: MouseEncoding,
    pub newline: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tracking {
    #[default]
    Off,
    Click,
    Drag,
    Motion,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MouseEncoding {
    #[default]
    Normal,
    Utf8,
    Sgr,
}

impl From<TermMode> for Mode {
    fn from(flags: TermMode) -> Self {
        Self {
            application_cursor: flags.contains(TermMode::APP_CURSOR),
            bracketed_paste: flags.contains(TermMode::BRACKETED_PASTE),
            alternate: flags.contains(TermMode::ALT_SCREEN),
            alternate_scroll: flags.contains(TermMode::ALTERNATE_SCROLL),
            focus_reporting: flags.contains(TermMode::FOCUS_IN_OUT),
            newline: flags.contains(TermMode::LINE_FEED_NEW_LINE),
            mouse: if flags.contains(TermMode::MOUSE_MOTION) {
                Tracking::Motion
            } else if flags.contains(TermMode::MOUSE_DRAG) {
                Tracking::Drag
            } else if flags.contains(TermMode::MOUSE_REPORT_CLICK) {
                Tracking::Click
            } else {
                Tracking::Off
            },
            mouse_encoding: if flags.contains(TermMode::SGR_MOUSE) {
                MouseEncoding::Sgr
            } else if flags.contains(TermMode::UTF8_MOUSE) {
                MouseEncoding::Utf8
            } else {
                MouseEncoding::Normal
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Key<'a> {
    pub name: &'a str,
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseAction {
    Press(Button),
    Release(Button),
    Move(Option<Button>),
    Wheel(i32),
}

/// Coordinates are zero-based grid cells. Shift is reserved for local selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouse {
    pub col: usize,
    pub row: usize,
    pub action: MouseAction,
    pub ctrl: bool,
    pub alt: bool,
}

impl Mode {
    /// Printable text goes through the platform input method exactly once.
    pub fn encode(self, key: Key<'_>) -> Option<Vec<u8>> {
        let modifier = 1 + key.shift as u8 + 2 * key.alt as u8 + 4 * key.ctrl as u8;
        let arrow = match key.name {
            "up" => Some("A"),
            "down" => Some("B"),
            "right" => Some("C"),
            "left" => Some("D"),
            "home" => Some("H"),
            "end" => Some("F"),
            "f1" => Some("P"),
            "f2" => Some("Q"),
            "f3" => Some("R"),
            "f4" => Some("S"),
            _ => None,
        };
        if let Some(end) = arrow {
            return Some(
                if modifier > 1 {
                    format!("\x1b[1;{modifier}{end}")
                } else if self.application_cursor || key.name.starts_with('f') {
                    format!("\x1bO{end}")
                } else {
                    format!("\x1b[{end}")
                }
                .into_bytes(),
            );
        }
        let code = match key.name {
            "insert" => Some(2),
            "delete" => Some(3),
            "pageup" => Some(5),
            "pagedown" => Some(6),
            "f5" => Some(15),
            "f6" => Some(17),
            "f7" => Some(18),
            "f8" => Some(19),
            "f9" => Some(20),
            "f10" => Some(21),
            "f11" => Some(23),
            "f12" => Some(24),
            _ => None,
        };
        if let Some(code) = code {
            return Some(
                if modifier == 1 {
                    format!("\x1b[{code}~")
                } else {
                    format!("\x1b[{code};{modifier}~")
                }
                .into_bytes(),
            );
        }
        let byte = match key.name {
            "enter" if self.newline && !key.alt => return Some(b"\r\n".to_vec()),
            "enter" => b'\r',
            "escape" => 27,
            "backspace" if key.ctrl => 8,
            "backspace" => 127,
            "tab" if key.shift => return Some(b"\x1b[Z".to_vec()),
            "tab" => b'\t',
            "space" | "@" | "2" if key.ctrl => 0,
            "3" if key.ctrl => 27,
            "4" if key.ctrl => 28,
            "5" if key.ctrl => 29,
            "6" if key.ctrl => 30,
            "/" | "_" | "-" | "7" if key.ctrl => 31,
            "?" | "8" if key.ctrl => 127,
            "space" if key.alt => b' ',
            name if key.ctrl && name.len() == 1 => match name.as_bytes()[0].to_ascii_uppercase() {
                b'A'..=b'^' => name.as_bytes()[0] & 31,
                _ => return None,
            },
            name if key.alt && name.len() == 1 => {
                let ch = name.as_bytes()[0];
                if key.shift {
                    ch.to_ascii_uppercase()
                } else {
                    ch
                }
            }
            _ => return None,
        };
        Some(if key.alt { vec![27, byte] } else { vec![byte] })
    }

    /// A paste confirmed for a full-screen editor must not silently turn
    /// into shell input if that editor exits while the dialog is open.
    pub fn same_paste_mode(self, other: Self) -> bool {
        self.alternate == other.alternate && self.bracketed_paste == other.bracketed_paste
    }

    pub fn paste(self, text: &str) -> Vec<u8> {
        let text = clean_paste(text);
        if self.bracketed_paste {
            format!("\x1b[200~{text}\x1b[201~").into_bytes()
        } else {
            text.replace('\n', "\r").into_bytes()
        }
    }

    /// Only report input when requested by the foreground application. In
    /// particular, a delayed mouse-up must not become text at a shell prompt.
    pub fn mouse_bytes(self, event: Mouse) -> Vec<u8> {
        use MouseAction::*;
        let times = match event.action {
            Wheel(n) => n.unsigned_abs().min(64) as usize,
            _ => 1,
        };
        if self.mouse == Tracking::Off {
            if let Wheel(lines) = event.action
                && self.alternate
                && self.alternate_scroll
            {
                let key = Key {
                    name: if lines > 0 { "up" } else { "down" },
                    ..Key::default()
                };
                return self.encode(key).unwrap_or_default().repeat(times);
            }
            return Vec::new();
        }
        let release = matches!(event.action, Release(_));
        let code = match event.action {
            Press(b) | Release(b) => b as u8,
            Move(None) if self.mouse == Tracking::Motion => 35,
            Move(Some(b)) if matches!(self.mouse, Tracking::Drag | Tracking::Motion) => {
                32 + b as u8
            }
            Move(_) => return Vec::new(),
            Wheel(n) => {
                if n > 0 {
                    64
                } else {
                    65
                }
            }
        };
        let mods = (event.alt as u8) * 8 + (event.ctrl as u8) * 16;
        let (x, y) = (event.col.saturating_add(1), event.row.saturating_add(1));
        if self.mouse_encoding == MouseEncoding::Sgr {
            let suffix = if release { 'm' } else { 'M' };
            return format!("\x1b[<{};{x};{y}{suffix}", code + mods)
                .into_bytes()
                .repeat(times);
        }
        let code = if release { 3 } else { code };
        let mut report = vec![27, b'[', b'M', 32 + code + mods];
        let utf8 = self.mouse_encoding == MouseEncoding::Utf8;
        for coord in [x, y] {
            if coord > if utf8 { 2015 } else { 223 } {
                return Vec::new();
            }
            if utf8 {
                let ch = char::from_u32(32 + coord as u32).unwrap();
                report.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes());
            } else {
                report.push(32 + coord as u8);
            }
        }
        report.repeat(times)
    }
}

/// A pasted escape, C1 CSI or other control byte cannot close the bracketed
/// paste early or synthesize an editing command. Keep tabs and line breaks.
pub fn clean_paste(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| !c.is_control() || matches!(c, '\n' | '\t'))
        .collect()
}
