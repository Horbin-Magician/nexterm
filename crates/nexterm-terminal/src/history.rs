//! Limit the spare rows used by short interactive shells. Alacritty adds
//! blocks of 1,000 rows, even when the viewport first scrolls by just one.

use std::mem;

use alacritty_terminal::{
    grid::{Dimensions, Grid, Row, Scroll},
    index::Line,
    term::{Term, TermMode, cell::Cell},
};

use crate::Listener;

const BLOCK: usize = 1_000;
// Stop copying the viewport once even a temporary grid would exceed this.
const MAX_TEMPORARY_BYTES: usize = 4 * 1024 * 1024;

pub(super) struct InitialHistory {
    rows: usize,
    pub limit: usize,
}

fn row_bytes(grid: &Grid<Cell>) -> usize {
    grid.columns() * size_of::<Cell>() + size_of::<Row<Cell>>()
}

// Shrink an empty primary grid before the parser sees it. The newly
// invisible rows are spare storage, neither scrollback nor PTY rows.
fn empty_grid(grid: &Grid<Cell>, spare: usize, limit: usize) -> Grid<Cell> {
    let mut new = Grid::new(grid.screen_lines() + spare, grid.columns(), limit);
    new.resize(false, grid.screen_lines(), grid.columns());
    new
}

impl InitialHistory {
    pub fn new(grid: &mut Grid<Cell>, limit: usize) -> Option<Self> {
        let rows = limit.min(128).min(512 * 1024 / row_bytes(grid));
        if rows == 0 {
            return None;
        }
        *grid = empty_grid(grid, rows, limit);
        (rows < limit).then_some(Self { rows, limit })
    }

    /// Double the initial reserve as slow interactive output fills it. A
    /// large burst can already have allocated the next block. In that case
    /// keep the native ring buffer, as for all long-running streams.
    /// Return whether another expansion is possible.
    pub fn after_output(&mut self, term: &mut Term<Listener>) -> bool {
        if term.mode().contains(TermMode::ALT_SCREEN) {
            return true;
        }
        let grid = term.grid_mut();
        let used = grid.history_size();
        if used < self.rows * 7 / 8 {
            return true;
        }
        let next = (self.rows * 2).min(self.limit).min(BLOCK);
        if used > self.rows || (grid.screen_lines() + next) * row_bytes(grid) > MAX_TEMPORARY_BYTES
        {
            return false;
        }

        // Make the same logical rows addressable before transferring them
        // intact. Selection, alternate screen and parser stay with the Term.
        let mut new = empty_grid(grid, next, self.limit);
        let height = grid.screen_lines();
        let region = Line(0)..Line(height as i32);
        for start in (0..used).step_by(height) {
            new.scroll_up(&region, (used - start).min(height));
        }
        for row in -(used as i32)..height as i32 {
            mem::swap(&mut new[Line(row)], &mut grid[Line(row)]);
        }
        mem::swap(&mut new.cursor, &mut grid.cursor);
        mem::swap(&mut new.saved_cursor, &mut grid.saved_cursor);
        new.scroll_display(Scroll::Delta(grid.display_offset() as i32));
        *grid = new;
        self.rows = next;
        next < self.limit.min(BLOCK)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DEFAULT_HISTORY, Size, Terminal, ViewAction};

    #[test]
    fn growth_preserves_every_row_and_both_cursors_while_scrolled_back() {
        let size = Size::new(32, 6);
        let mut reference = Terminal::with_history(size, 0);
        let mut subject = Terminal::new(size);
        for t in [&mut reference, &mut subject] {
            t.set_history(DEFAULT_HISTORY);
            t.feed(b"\x1b[31m\x1b[2;4H\x1b7\x1b[6;1H");
        }
        let mut capacities = Vec::new();
        for n in 1..=1100 {
            let line = format!("{n:04} 中e\u{301}\x1b[34;1m!\r\n\x1b[6n");
            if matches!(n, 112 | 224 | 448) {
                for t in [&mut reference, &mut subject] {
                    t.scroll(17);
                    t.view(ViewAction::SelectAll);
                }
            }
            assert_eq!(
                reference.feed(line.as_bytes()),
                subject.feed(line.as_bytes())
            );
            let cap = subject.initial_history.as_ref().map(|h| h.rows);
            if capacities.last() != Some(&cap) || n == 1100 {
                capacities.push(cap);
                assert_eq!(subject.frame(), reference.frame());
                assert_eq!(subject.selected_text(), reference.selected_text());
                let mut a = subject.term.grid().clone();
                let mut b = reference.term.grid().clone();
                assert_eq!(a.cursor, b.cursor);
                assert_eq!(a.saved_cursor, b.saved_cursor);
                a.truncate();
                b.truncate();
                assert!(a == b, "changed logical row at history size {n}");
                for t in [&mut reference, &mut subject] {
                    t.view(ViewAction::Clear);
                    t.bottom();
                }
            }
        }
        assert_eq!(capacities, [Some(128), Some(256), Some(512), None, None]);
        for step in [b"\x1b8x\x1b[6n".as_slice(), b"\x1b[?1049hA", b"\x1b[?1049l"] {
            assert_eq!(subject.feed(step), reference.feed(step));
            assert_eq!(subject.frame(), reference.frame());
        }
    }

    #[test]
    fn bursts_reflow_and_configuration_changes_release_the_reserve_tracker() {
        let mut term = Terminal::new(Size::default());
        term.feed(b"\x1b[?1049h");
        term.feed(&b"\r\n".repeat(512));
        assert_eq!(term.initial_history.as_ref().unwrap().rows, 128);
        term.feed(b"\x1b[?1049l");
        term.feed(&b"\r\n".repeat(512));
        assert!(term.initial_history.is_none());
        assert_eq!(term.term.history_size(), 489);

        let mut term = Terminal::new(Size::default());
        term.resize(Size::new(120, 25));
        assert!(term.initial_history.is_none());

        let mut term = Terminal::new(Size::default());
        term.set_history(140);
        assert!(term.initial_history.is_none());
        term.feed(&b"\r\n".repeat(512));
        assert_eq!(term.term.history_size(), 140);
    }
}
