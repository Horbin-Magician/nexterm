//! A search owns text and a sparse byte-to-cell index, never the live grid.
//! Grid rows are relative to the first live row, so scrolling alone cannot
//! invalidate a result. Reflow, eviction and new output change its revision.
use std::ops::Range;

use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line},
    term::cell::{Flags, LineLength},
};
use regex::{Regex, RegexBuilder};

use crate::{Frame, Scrollback, Terminal};

const MAX_MATCHES: usize = 250_000;
const MAX_TEXT: usize = 64 * 1024 * 1024;
const MAX_CLUSTERS: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellPoint {
    pub line: i32,
    pub column: u16,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub first: CellPoint,
    pub last: CellPoint,
    bytes: Range<u32>,
}

impl Match {
    /// Inclusive cell anchors, returned as a half-open paint range.
    pub fn columns(&self, line: i32, width: usize) -> Option<Range<usize>> {
        if line < self.first.line || line > self.last.line {
            return None;
        }
        let left = if line == self.first.line {
            self.first.column as usize
        } else {
            0
        };
        let right = if line == self.last.line {
            self.last.column as usize + 1
        } else {
            width
        };
        (left < right).then_some(left..right.min(width))
    }

    pub fn contains(&self, point: CellPoint) -> bool {
        (self.first..=self.last).contains(&point)
    }
}

pub struct Pattern(Regex);

impl Pattern {
    pub fn new(query: &str, case_sensitive: bool, regex: bool) -> Result<Self, &'static str> {
        if query.len() > 4096 {
            return Err(i18n::t("搜索内容过长"));
        }
        let escaped;
        let pattern = if regex {
            query
        } else {
            escaped = regex::escape(query);
            &escaped
        };
        RegexBuilder::new(pattern)
            .case_insensitive(!case_sensitive)
            .size_limit(1 << 20)
            .dfa_size_limit(1 << 20)
            .build()
            .map(Self)
            .map_err(|_| i18n::t("正则表达式语法错误或过于复杂"))
    }
}

#[derive(Debug, Default)]
pub struct SearchResult {
    pub matches: Vec<Match>,
    pub truncated: bool,
}

impl SearchResult {
    pub fn advance(&self, current: usize, reverse: bool) -> Option<usize> {
        let count = self.matches.len();
        if count == 0 {
            return None;
        }
        Some((current % count + if reverse { count - 1 } else { 1 }) % count)
    }

    /// Skip matches above the viewport even on a six-figure result set.
    pub fn visible(&self, first: i32, rows: usize) -> impl Iterator<Item = (usize, &Match)> {
        let start = self.matches.partition_point(|m| m.last.line < first);
        self.matches
            .iter()
            .enumerate()
            .skip(start)
            .take_while(move |(_, m)| m.first.line < first + rows as i32)
    }
}

/// Only non-ASCII, wide and combining cells need an index entry. ASCII
/// stretches before/between them map one byte to one column.
struct Cluster {
    start: u32,
    end: u32,
    col: u16,
    width: u16,
}

#[derive(Default)]
pub struct Snapshot {
    pub revision: u64,
    first: i32,
    starts: Vec<u32>,
    clusters: Vec<Cluster>,
    text: String,
}

impl Snapshot {
    fn cell(&mut self, column: usize, width: usize, ch: char, marks: &[char]) {
        let start = self.text.len();
        self.text.push(ch);
        self.text.extend(marks);
        if self.text.len() != start + 1 || width != 1 {
            self.clusters.push(Cluster {
                start: start as u32,
                end: self.text.len() as u32,
                col: column as u16,
                width: width as u16,
            });
        }
    }

    fn position(&self, byte: u32, end: bool) -> (CellPoint, u32) {
        let row = self.starts.partition_point(|&b| b <= byte) - 1;
        let start = self.starts[row];
        let line = self.first + row as i32;
        let point = |column| CellPoint { line, column };
        let count = self.clusters.partition_point(|c| c.start <= byte);
        if count > 0 {
            let cell = &self.clusters[count - 1];
            if byte < cell.end {
                return if end {
                    (point(cell.col + cell.width - 1), cell.end)
                } else {
                    (point(cell.col), cell.start)
                };
            }
            if cell.start >= start {
                return (
                    point(cell.col + cell.width + (byte - cell.end) as u16),
                    byte + u32::from(end),
                );
            }
        }
        (point((byte - start) as u16), byte + u32::from(end))
    }

    pub fn matched_text(&self, m: &Match) -> Option<&str> {
        self.text.get(m.bytes.start as usize..m.bytes.end as usize)
    }

    /// A bounded preview for an immutable result while the grid is changing.
    /// Take only nearby Unicode scalars even for very long wrapped lines.
    pub fn excerpt(&self, m: &Match) -> Option<String> {
        let before = self
            .text
            .get(..m.bytes.start as usize)?
            .chars()
            .rev()
            .take(24)
            .take_while(|&ch| ch != '\n')
            .collect::<Vec<_>>();
        let after = self
            .text
            .get(m.bytes.start as usize..)?
            .chars()
            .take(80)
            .take_while(|&ch| ch != '\n');
        Some(before.into_iter().rev().chain(after).collect())
    }

    /// A hard newline ends a search subject. Soft wraps contribute no byte,
    /// even if a blank spacer precedes a double-width character.
    pub fn find(&self, pattern: &Pattern, cancelled: impl Fn() -> bool) -> Option<SearchResult> {
        let mut result = SearchResult::default();
        let mut base = 0;
        for line in self.text.split('\n') {
            if cancelled() {
                return None;
            }
            for m in pattern.0.find_iter(line) {
                if cancelled() {
                    return None;
                }
                if m.is_empty() {
                    continue;
                }
                if result.matches.len() == MAX_MATCHES {
                    result.truncated = true;
                    return Some(result);
                }
                let (first, from) = self.position((base + m.start()) as u32, false);
                let (last, to) = self.position((base + m.end() - 1) as u32, true);
                result.matches.push(Match {
                    first,
                    last,
                    bytes: from..to,
                });
            }
            base += line.len() + 1;
        }
        Some(result)
    }

    pub fn visible(frame: &Frame) -> Self {
        let mut index = Self {
            revision: frame.revision,
            first: -(frame.offset as i32),
            ..Self::default()
        };
        for (y, row) in frame.rows.iter().enumerate() {
            index.starts.push(index.text.len() as u32);
            let mut x = 0;
            for run in row {
                index
                    .text
                    .extend(std::iter::repeat_n(' ', run.column.saturating_sub(x)));
                if run.text.is_ascii() && run.width == run.text.len() {
                    index.text.push_str(&run.text);
                } else {
                    let start = index.text.len() as u32;
                    index.text.push_str(&run.text);
                    index.clusters.push(Cluster {
                        start,
                        end: index.text.len() as u32,
                        col: run.column as u16,
                        width: run.width as u16,
                    });
                }
                x = run.column + run.width;
            }
            if let Some(columns) = frame.wrap_columns[y] {
                index.text.extend(std::iter::repeat_n(
                    ' ',
                    usize::from(columns).saturating_sub(x),
                ));
            } else {
                index.text.push('\n');
            }
        }
        index
    }
}

impl Terminal {
    pub fn snapshot(&self, cancelled: impl Fn() -> bool) -> Result<Snapshot, &'static str> {
        if self.mode().alternate {
            return Err(i18n::t("退出全屏程序后可查找普通屏历史"));
        }
        let grid = self.term.grid();
        let first = grid.topmost_line().0;
        let mut index = Snapshot {
            revision: self.revision,
            first,
            ..Snapshot::default()
        };
        for n in first..=grid.bottommost_line().0 {
            if cancelled() {
                return Err(i18n::t("已取消搜索"));
            }
            let row = &grid[Line(n)];
            index.starts.push(index.text.len() as u32);
            for x in 0..row.line_length().0 {
                let cell = &row[Column(x)];
                if cell
                    .flags
                    .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                {
                    continue;
                }
                let width = if cell.flags.contains(Flags::WIDE_CHAR) {
                    2
                } else {
                    1
                };
                if cell.flags.contains(Flags::HIDDEN) || cell.c == '\t' {
                    index.text.extend(std::iter::repeat_n(' ', width));
                } else {
                    index.cell(x, width, cell.c, cell.zerowidth().unwrap_or_default());
                }
            }
            if !row[grid.last_column()].flags.contains(Flags::WRAPLINE) {
                index.text.push('\n');
            }
            if index.text.len() > MAX_TEXT || index.clusters.len() > MAX_CLUSTERS {
                return Err(i18n::t("终端内容过大，请调低历史上限后重试"));
            }
        }
        Ok(index)
    }
}

impl Scrollback {
    pub fn snapshot(&self, cancelled: impl Fn() -> bool) -> Result<Snapshot, &'static str> {
        self.0.snapshot(cancelled)
    }
}
