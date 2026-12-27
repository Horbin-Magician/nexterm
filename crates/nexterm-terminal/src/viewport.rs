//! Selection anchors belong to the grid so scrolling and incoming output
//! cannot silently change a drag into a selection of unrelated viewport rows.
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point, Side},
    selection::{Selection, SelectionType},
    term::cell::{Flags, LineLength},
};

use crate::{Frame, Size, Terminal};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub col: usize,
    pub row: usize,
    pub right: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewAction {
    Scroll(i32),
    PageUp,
    PageDown,
    Top,
    Bottom,
    Offset(usize),
    SelectAll,
    Start(Hit, usize),
    Block(Hit),
    History(usize),
    Reveal { revision: u64, line: i32 },
    Extend(Hit),
    Clear,
}

impl Terminal {
    fn anchor(&self, hit: Hit) -> (Point, Side) {
        let y = hit.row.min(self.term.screen_lines() - 1) as i32;
        let line = Line(y - self.term.grid().display_offset() as i32);
        let col = Column(hit.col.min(self.term.columns() - 1));
        let side = if hit.right { Side::Right } else { Side::Left };
        (Point::new(line, col), side)
    }

    /// Local operations never emit bytes, even when a remote mouse mode is enabled.
    pub fn view(&mut self, action: ViewAction) -> bool {
        let before = self.term.grid().display_offset();
        match action {
            ViewAction::Scroll(n) => self.scroll(n),
            ViewAction::PageUp => self.term.scroll_display(Scroll::PageUp),
            ViewAction::PageDown => self.term.scroll_display(Scroll::PageDown),
            ViewAction::Top => self.term.scroll_display(Scroll::Top),
            ViewAction::Bottom => self.term.scroll_display(Scroll::Bottom),
            ViewAction::Offset(n) => {
                let after = n.min(self.term.history_size());
                self.scroll(after as i32 - before as i32);
            }
            ViewAction::History(limit) => {
                self.set_history(limit);
                return true;
            }
            ViewAction::Reveal { revision, line } => {
                if revision != self.revision || self.mode().alternate {
                    return false;
                }
                // In the current screen the only possible offset is zero for
                // its bottom row. Place older matches near the middle.
                let middle = (self.term.screen_lines() / 2) as i32;
                let after = middle
                    .saturating_sub(line)
                    .clamp(0, self.term.history_size() as i32);
                self.scroll(after - before as i32);
            }
            ViewAction::Block(hit) => {
                let (point, side) = self.anchor(hit);
                self.term.selection = Some(Selection::new(SelectionType::Block, point, side));
                return true;
            }
            ViewAction::SelectAll => {
                let first = self.term.topmost_line();
                let last = self.term.bottommost_line();
                // Ignore unused rows below the prompt. In the alternate
                // buffer the normal shell's history is deliberately absent.
                let Some(end) = (first.0..=last.0)
                    .rev()
                    .map(Line)
                    .find(|&line| self.term.grid()[line].line_length().0 > 0)
                else {
                    return self.term.selection.take().is_some();
                };
                let mut selection = Selection::new(
                    SelectionType::Simple,
                    Point::new(first, Column(0)),
                    Side::Left,
                );
                selection.update(Point::new(end, self.term.last_column()), Side::Right);
                self.term.selection = Some(selection);
                return true;
            }
            ViewAction::Start(hit, clicks) => {
                let kind = match clicks {
                    2 => SelectionType::Semantic,
                    3.. => SelectionType::Lines,
                    _ => SelectionType::Simple,
                };
                let (point, side) = self.anchor(hit);
                self.term.selection = Some(Selection::new(kind, point, side));
                return true;
            }
            ViewAction::Extend(hit) => {
                let (point, side) = self.anchor(hit);
                if let Some(selection) = self.term.selection.as_mut() {
                    selection.update(point, side);
                    return true;
                }
            }
            ViewAction::Clear => return self.term.selection.take().is_some(),
        }
        self.term.grid().display_offset() != before
    }

    /// Copy visible content: keep combining marks, join soft wraps and omit
    /// concealed text. A blank spacer at the edge of a wrapped CJK cell is
    /// neither a space nor a line break.
    pub fn selected_text(&self) -> Option<String> {
        let range = self.term.selection.as_ref()?.to_range(&self.term)?;
        let grid = self.term.grid();
        let mut text = String::new();
        for n in range.start.line.0..=range.end.line.0 {
            let line = Line(n);
            let row = &grid[line];
            let mut start = if range.is_block || line == range.start.line {
                range.start.column.0
            } else {
                0
            };
            let end = if range.is_block || line == range.end.line {
                range.end.column.0 + 1
            } else {
                grid.columns()
            };
            if row[Column(start)].flags.contains(Flags::WIDE_CHAR_SPACER) {
                start = start.saturating_sub(1);
            }
            let wrapped = row[grid.last_column()].flags.contains(Flags::WRAPLINE);
            let mut tab = false;
            let end = if range.is_block {
                end
            } else {
                end.min(row.line_length().0)
            };
            for x in start..end {
                let cell = &row[Column(x)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                if cell.flags.contains(Flags::HIDDEN) {
                    text.push(' ');
                    continue;
                }
                if !range.is_block && tab && x % 8 != 0 && cell.c == ' ' {
                    continue;
                }
                tab = cell.c == '\t';
                text.push(if range.is_block && tab { ' ' } else { cell.c });
                if let Some(marks) = cell.zerowidth() {
                    text.extend(marks);
                }
            }
            if line != range.end.line && (range.is_block || !wrapped) {
                text.push('\n');
            }
        }
        (!text.is_empty()).then_some(text)
    }

    pub fn into_scrollback(mut self) -> Scrollback {
        self.finish_sync();
        // The live grid allocates rows in batches of 1,000. Once the PTY
        // exits it no longer needs spare rows for incoming output. Keep
        // every retained line and the current selection in place.
        self.term.grid_mut().truncate();
        Scrollback(self)
    }
}

/// Ownership moves to the window when the PTY stops. The closed view keeps the
/// original history without a second copy or a background task.
pub struct Scrollback(pub(super) Terminal);

impl Scrollback {
    pub fn view(&mut self, action: ViewAction) -> bool {
        self.0.view(action)
    }

    pub fn resize(&mut self, size: Size) {
        self.0.resize(size);
    }

    pub fn frame(&self) -> Frame {
        self.0.frame()
    }

    pub fn selected_text(&self) -> Option<String> {
        self.0.selected_text()
    }
}
