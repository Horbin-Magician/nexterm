//! VT state and keyboard encoding, independent of the transport and window system.

mod codec;
mod frame;
mod search;

pub use codec::{Codec, Encoding};
pub use search::{CellPoint, Match, Pattern, SearchResult, Snapshot};
pub const MAX_HISTORY: usize = 100_000;
pub const DEFAULT_HISTORY: usize = 5_000;

mod input;
mod viewport;

pub use alacritty_terminal::vte::ansi::CursorShape;
pub use frame::{BACKGROUND, Frame, Run, Style};
pub use input::{Button, Key, Mode, Mouse, MouseAction, MouseEncoding, Tracking, clean_paste};
pub use viewport::{Hit, Scrollback, ViewAction};

use std::{sync::mpsc, time::Instant};

use alacritty_terminal::{
    event::{Event, EventListener, WindowSize},
    grid::{Dimensions, Grid, Row, Scroll},
    term::{Config, Osc52, Term, cell::Cell},
    vte::ansi::{Processor, Rgb},
};

/// Alacritty requires at least two columns for a wide glyph.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Size {
    cols: u16,
    rows: u16,
}

impl Size {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            cols: cols.clamp(2, 1024),
            rows: rows.clamp(1, 512),
        }
    }
    pub fn cols(self) -> u16 {
        self.cols
    }
    pub fn rows(self) -> u16 {
        self.rows
    }
}

impl Default for Size {
    fn default() -> Self {
        Self::new(80, 24)
    }
}

impl Dimensions for Size {
    fn columns(&self) -> usize {
        self.cols as usize
    }
    fn screen_lines(&self) -> usize {
        self.rows as usize
    }
    fn total_lines(&self) -> usize {
        self.screen_lines()
    }
}

struct Listener(mpsc::Sender<Event>);

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        if matches!(
            event,
            Event::PtyWrite(_) | Event::TextAreaSizeRequest(_) | Event::ColorRequest(..)
        ) {
            let _ = self.0.send(event);
        }
    }
}

pub struct Terminal {
    term: Term<Listener>,
    parser: Processor,
    events: mpsc::Receiver<Event>,
    size: Size,
    revision: u64,
}

impl Terminal {
    fn config(limit: usize) -> Config {
        let mut config = Config {
            osc52: Osc52::Disabled,
            scrolling_history: limit.min(MAX_HISTORY),
            ..Config::default()
        };
        // Separate key=value output and common Chinese punctuation on double-click.
        config
            .semantic_escape_chars
            .push_str("=，。；：！？、《》【】（）「」“”‘’");
        config
    }

    pub fn new(size: Size) -> Self {
        Self::with_history(size, DEFAULT_HISTORY)
    }

    pub fn set_history(&mut self, limit: usize) {
        let evicting = limit < self.term.history_size();
        if evicting {
            self.term.selection = None;
        }
        self.term.set_options(Self::config(limit));
        if evicting {
            self.term.grid_mut().truncate();
        }
        self.revision += 1;
    }

    pub fn with_history(size: Size, limit: usize) -> Self {
        let (tx, events) = mpsc::channel();
        let config = Self::config(limit);
        let limit = config.scrolling_history;
        let mut term = Term::new(config, &size, Listener(tx));

        // Alacritty grows in blocks of 1,000 rows. For short interactive
        // sessions use a smaller starting block, capped for very wide panes.
        // Shrink a fresh, empty primary grid to the real viewport before the
        // parser sees it. The spare rows aren't scrollback or PTY rows.
        let bytes_per_row = size.columns() * size_of::<Cell>() + size_of::<Row<Cell>>();
        let spare = limit.min(128).min(512 * 1024 / bytes_per_row);
        if spare != 0 {
            let mut grid = Grid::new(size.screen_lines() + spare, size.columns(), limit);
            grid.resize(false, size.screen_lines(), size.columns());
            *term.grid_mut() = grid;
        }
        Self {
            revision: 0,
            term,
            parser: Processor::default(),
            events,
            size,
        }
    }

    /// Feed bytes without UTF-8 conversion. Return device replies for the same PTY.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.revision = self.revision.wrapping_add(bytes.len() as u64);
        self.parser.advance(&mut self.term, bytes);
        self.replies()
    }

    pub fn sync_deadline(&self) -> Option<Instant> {
        self.parser.sync_timeout().sync_timeout()
    }

    pub fn finish_sync(&mut self) -> Vec<u8> {
        if self.sync_deadline().is_some() {
            self.revision += 1;
        }
        self.parser.stop_sync(&mut self.term);
        self.replies()
    }

    fn replies(&self) -> Vec<u8> {
        let mut bytes = Vec::new();
        for event in self.events.try_iter() {
            let reply = match event {
                Event::PtyWrite(text) => text,
                Event::TextAreaSizeRequest(format) => format(WindowSize {
                    num_lines: self.size.rows,
                    num_cols: self.size.cols,
                    cell_height: 0,
                    cell_width: 0,
                }),
                Event::ColorRequest(index, format) => {
                    let [_, r, g, b] =
                        frame::resolve_index(index, self.term.colors()).to_be_bytes();
                    format(Rgb { r, g, b })
                }
                _ => continue,
            };
            bytes.extend_from_slice(reply.as_bytes());
        }
        bytes
    }

    pub fn resize(&mut self, size: Size) {
        if size != self.size {
            self.revision += 1;
            self.term.resize(size);
            self.size = size;
        }
    }

    pub fn scroll(&mut self, lines: i32) {
        let limit = self.term.history_size() as i32;
        self.term
            .scroll_display(Scroll::Delta(lines.clamp(-limit, limit)));
    }

    /// Return true only when the visible grid moved.
    pub fn bottom(&mut self) -> bool {
        if self.term.grid().display_offset() == 0 {
            return false;
        }
        self.term.scroll_display(Scroll::Bottom);
        true
    }

    pub fn mode(&self) -> Mode {
        Mode::from(*self.term.mode())
    }

    pub fn frame(&self) -> Frame {
        Frame::from_grid(
            self.term.renderable_content(),
            self.size,
            self.term.history_size(),
            self.revision,
        )
    }
}
