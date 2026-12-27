use crate::{Mode, Size};
use alacritty_terminal::{
    term::{RenderableContent, cell::Flags, color::Colors},
    vte::ansi::{Color, CursorShape, Rgb},
};
use std::ops::Range;

pub const BACKGROUND: u32 = 0x10141b;
const FOREGROUND: u32 = 0xd5dce8;
const ANSI: [u32; 16] = [
    0x242c39, 0xf57c85, 0x74d4a7, 0xeac483, 0x7caaf9, 0xc39bf4, 0x74d8de, 0xd5dce8, 0x8290a7,
    0xff9ca5, 0x9be9bd, 0xf8d995, 0xa4c6ff, 0xddbbff, 0xa1ecf0, 0xf6f9ff,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Style {
    pub default_foreground: bool,
    pub default_background: bool,
    pub foreground: u32,
    pub background: u32,
    pub bold: bool,
    pub italic: bool,
    pub strike: bool,
    pub underline: bool,
}

/// Contiguous ASCII with one style, or one Unicode cell with its combining marks.
/// Explicit column coordinates avoid drift when fallback fonts have different metrics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub column: usize,
    pub width: usize,
    pub text: String,
    pub style: Style,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Grid version. Local scrolling and selection leave it untouched.
    pub revision: u64,
    /// Text columns on a soft-wrapped line, including trailing spaces but
    /// excluding any padding before a wide character. None for a hard break.
    pub wrap_columns: Vec<Option<u16>>,
    pub size: Size,
    pub rows: Vec<Vec<Run>>,
    pub cursor: Option<(usize, usize)>,
    /// The live PTY insertion position remains meaningful when the application
    /// suppresses cursor drawing or the user is looking back through history.
    pub input_position: (usize, usize),
    pub cursor_shape: CursorShape,
    pub cursor_width: usize,
    pub mode: Mode,
    pub highlights: Vec<Option<Range<usize>>>,
    pub offset: usize,
    pub history: usize,
}

impl Frame {
    pub(crate) fn from_grid(
        content: RenderableContent<'_>,
        size: Size,
        history: usize,
        revision: u64,
    ) -> Self {
        let mut wrap_columns = vec![None; size.rows as usize];
        let mut rows: Vec<Vec<Run>> = vec![Vec::new(); size.rows as usize];
        let mut highlights: Vec<Option<Range<usize>>> = vec![None; size.rows as usize];
        let offset = content.display_offset;
        let input_position = (
            content.cursor.point.column.0,
            content.cursor.point.line.0.max(0) as usize,
        );
        let cursor_row = content.cursor.point.line.0 + offset as i32;
        let cursor = (content.cursor.shape != CursorShape::Hidden
            && (0..size.rows as i32).contains(&cursor_row))
        .then_some((content.cursor.point.column.0, cursor_row as usize));
        let mut cursor_width = 1;

        for item in content.display_iter {
            let flags = item.flags;
            let y = (item.point.line.0 + offset as i32) as usize;
            if flags.contains(Flags::WRAPLINE) {
                wrap_columns[y] =
                    Some(size.cols - u16::from(flags.contains(Flags::LEADING_WIDE_CHAR_SPACER)));
            }
            let column = item.point.column.0;
            let width = if flags.contains(Flags::WIDE_CHAR) {
                2
            } else {
                1
            };
            if cursor == Some((column, y)) {
                cursor_width = width;
            }
            if let Some(selection) = content.selection
                && selection.contains_cell(&item, content.cursor.point, CursorShape::Hidden)
            {
                let end = (column + width).min(size.cols as usize);
                let range = highlights[y].get_or_insert(column..end);
                range.end = range.end.max(end);
            }
            if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                continue;
            }
            let row = &mut rows[y];
            let mut fg = resolve(item.fg, content.colors);
            let mut bg = resolve(item.bg, content.colors);
            if flags.contains(Flags::INVERSE) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if flags.contains(Flags::DIM) {
                fg = dim(fg);
            }
            let style = Style {
                default_foreground: matches!(
                    item.fg,
                    Color::Named(alacritty_terminal::vte::ansi::NamedColor::Foreground)
                ) && !flags.intersects(Flags::INVERSE | Flags::DIM)
                    && content.colors[256].is_none(),
                default_background: matches!(
                    item.bg,
                    Color::Named(alacritty_terminal::vte::ansi::NamedColor::Background)
                ) && !flags.contains(Flags::INVERSE)
                    && content.colors[257].is_none(),
                foreground: fg,
                background: bg,
                bold: flags.contains(Flags::BOLD),
                italic: flags.contains(Flags::ITALIC),
                strike: flags.contains(Flags::STRIKEOUT),
                underline: flags.intersects(Flags::ALL_UNDERLINES),
            };
            let hidden = flags.contains(Flags::HIDDEN);
            let ch = if hidden || item.c == '\t' {
                ' '
            } else {
                item.c
            };
            let marks = if hidden { None } else { item.zerowidth() };
            if ch == ' '
                && marks.is_none()
                && style.default_background
                && !style.underline
                && !style.strike
            {
                continue;
            }
            if width == 1
                && ch.is_ascii()
                && marks.is_none()
                && let Some(last) = row.last_mut()
                && last.style == style
                && last.width == last.text.len()
                && last.text.as_bytes()[0].is_ascii()
                && last.column + last.width == column
            {
                last.text.push(ch);
                last.width += width;
            } else {
                let mut text = ch.to_string();
                if let Some(marks) = marks {
                    text.extend(marks);
                }
                row.push(Run {
                    column,
                    width,
                    text,
                    style,
                });
            }
        }
        Self {
            size,
            revision,
            wrap_columns,
            rows,
            cursor,
            input_position,
            cursor_shape: content.cursor.shape,
            cursor_width,
            mode: Mode::from(content.mode),
            highlights,
            offset,
            history,
        }
    }

    pub fn line(&self, index: usize) -> String {
        self.line_part(index, 0..self.size.cols as usize)
    }

    /// Columns are terminal cells rather than byte offsets. Selecting either
    /// half of a wide glyph copies the entire glyph and its combining marks.
    pub fn line_part(&self, index: usize, columns: std::ops::Range<usize>) -> String {
        let mut out = String::new();
        let mut col = columns.start;
        if let Some(runs) = self.rows.get(index) {
            for run in runs {
                let start = run.column.max(columns.start);
                let end = (run.column + run.width).min(columns.end);
                if end <= start {
                    continue;
                }
                out.extend(std::iter::repeat_n(' ', start.saturating_sub(col)));
                if run.text.is_ascii() && run.text.len() == run.width {
                    out.push_str(&run.text[start - run.column..end - run.column]);
                } else {
                    out.push_str(&run.text);
                }
                col = end;
            }
        }
        out
    }

    pub fn text(&self) -> String {
        (0..self.rows.len())
            .map(|i| self.line(i))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn dim(rgb: u32) -> u32 {
    ((rgb & 0xfefefe) >> 1) + ((rgb & 0xfcfcfc) >> 2)
}

fn pack(Rgb { r, g, b }: Rgb) -> u32 {
    u32::from_be_bytes([0, r, g, b])
}

fn resolve(color: Color, palette: &Colors) -> u32 {
    match color {
        Color::Spec(rgb) => pack(rgb),
        Color::Indexed(n) => resolve_index(n as usize, palette),
        Color::Named(n) => resolve_index(n as usize, palette),
    }
}

pub(crate) fn resolve_index(n: usize, palette: &Colors) -> u32 {
    if n < alacritty_terminal::term::color::COUNT
        && let Some(rgb) = palette[n]
    {
        return pack(rgb);
    }
    match n {
        0..=15 => ANSI[n],
        16..=231 => {
            let p = n - 16;
            let level = |i: usize| [0, 95, 135, 175, 215, 255][i % 6];
            u32::from_be_bytes([0, level(p / 36), level(p / 6), level(p)])
        }
        232..=255 => (8 + 10 * (n as u32 - 232)) * 0x010101,
        257 => BACKGROUND,
        258 => 0x72dcca,
        259..=266 => dim(ANSI[n - 259]),
        267 => ANSI[15],
        268 => dim(FOREGROUND),
        _ => FOREGROUND,
    }
}
