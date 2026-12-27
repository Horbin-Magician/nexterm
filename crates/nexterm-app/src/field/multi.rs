//! A bounded multi-line view over the same UTF-8/UTF-16 selection model.
//! Shape only visible rows and cap the cost of a single unbroken line.
use super::*;
use std::collections::VecDeque;
const HEIGHT: f32 = 22.;
const UNDO_BYTES: usize = 4 * 1024 * 1024;
type Snapshot = (Zeroizing<String>, usize, usize);
struct Row {
    range: Range<usize>,
    origin: Point<Pixels>,
    line: ShapedLine,
}
#[derive(Default)]
pub(super) struct Sheet {
    first: usize,
    height: usize,
    scroll: f32,
    offset: Pixels,
    ranges: Vec<Range<usize>>,
    rows: Vec<Row>,
    undo: VecDeque<Snapshot>,
    redo: Vec<Snapshot>,
    pub follow: bool,
    pub error: Option<&'static str>,
}

fn ranges(value: &str) -> Vec<Range<usize>> {
    let mut start = 0;
    let mut rows = Vec::new();
    for (i, c) in value.char_indices() {
        if c == '\n' {
            let end = if i > start && value.as_bytes()[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            rows.push(start..end);
            start = i + 1;
        } else if i - start >= 4096 && c != '\r' {
            rows.push(start..i);
            start = i;
        }
    }
    rows.push(start..value.len());
    rows
}

impl Sheet {
    fn row_index(&self, i: usize) -> usize {
        self.ranges
            .partition_point(|r| r.start <= i)
            .saturating_sub(1)
    }
    pub fn changed(&mut self, s: &str) {
        self.follow = true;
        self.error = None;
        self.rows.clear();
        self.ranges = ranges(s);
    }
    pub fn remember(&mut self, value: &Zeroizing<String>, cursor: usize, anchor: usize) {
        self.redo.clear();
        self.undo.push_back((value.clone(), cursor, anchor));
        let mut size: usize = self.undo.iter().map(|v| v.0.len()).sum();
        while self.undo.len() > 80 || size > UNDO_BYTES {
            size -= self.undo.pop_front().unwrap().0.len();
        }
    }
    pub fn hit(&self, p: Point<Pixels>) -> Option<usize> {
        let top = self.rows.first()?.origin.y;
        let row = self
            .rows
            .get(((p.y - top) / px(HEIGHT)).floor().max(0.) as usize)
            .or_else(|| self.rows.last())?;
        Some(
            row.range.start
                + row
                    .line
                    .closest_index_for_x(p.x - row.origin.x)
                    .min(row.range.len()),
        )
    }
    pub fn bounds(&self, range: Range<usize>) -> Option<Bounds<Pixels>> {
        let r = self
            .rows
            .iter()
            .find(|row| row.range.contains(&range.start) || row.range.end == range.start)?;
        let x = r.line.x_for_index(range.start - r.range.start);
        let right = r
            .line
            .x_for_index(range.end.min(r.range.end) - r.range.start);
        Some(Bounds::new(
            point(r.origin.x + x, r.origin.y),
            size((right - x).max(px(1.)), px(HEIGHT)),
        ))
    }
}
impl Field {
    pub(crate) fn multiline(cx: &mut App, index: isize, initial: &str) -> Entity<Self> {
        let f = Self::new(cx, index, "", initial, false);
        f.update(cx, |field, _| {
            let mut sheet = Sheet::default();
            sheet.changed(initial);
            field.sheet = Some(Box::new(sheet));
            field.cursor = 0;
            field.anchor = 0;
        });
        f
    }
    pub(crate) fn edit_error(&self) -> Option<&'static str> {
        self.sheet.as_ref()?.error
    }

    pub(super) fn multi_key(&mut self, key: &Keystroke, cmd: bool, cx: &mut Context<Self>) -> bool {
        let Some(sheet) = &mut self.sheet else {
            return false;
        };
        let name = key.key.as_str();
        let i = sheet.row_index(self.cursor);
        let here = sheet.ranges[i].clone();
        let shift = key.modifiers.shift;
        match name {
            "z" | "y" if cmd => {
                let redo = name == "y" || shift;
                let previous = if redo {
                    sheet.redo.pop()
                } else {
                    sheet.undo.pop_back()
                };
                if let Some((mut value, cursor, anchor)) = previous {
                    std::mem::swap(&mut self.value, &mut value);
                    let current = (value, self.cursor, self.anchor);
                    if redo {
                        sheet.undo.push_back(current)
                    } else {
                        sheet.redo.push(current)
                    }
                    self.cursor = cursor;
                    self.anchor = anchor;
                    sheet.changed(&self.value);
                    cx.emit(Edited);
                }
            }
            "enter" if !cmd => {
                let sep = if self.value.contains("\r\n") {
                    "\r\n"
                } else {
                    "\n"
                };
                self.replace(None, sep, cx);
            }
            "home" | "end" | "up" | "down" | "pageup" | "pagedown" => {
                self.cursor = match name {
                    "home" if cmd => 0,
                    "end" if cmd => self.value.len(),
                    "home" => here.start,
                    "end" => here.end,
                    _ => {
                        let amount = if name.starts_with("page") {
                            sheet.height.max(1)
                        } else {
                            1
                        };
                        let idx = if name.ends_with("up") {
                            i.saturating_sub(amount)
                        } else {
                            (i + amount).min(sheet.ranges.len() - 1)
                        };
                        let col = self.value[here.start..self.cursor.min(here.end)]
                            .graphemes(true)
                            .count();
                        let dest = &sheet.ranges[idx];
                        self.value[dest.clone()]
                            .grapheme_indices(true)
                            .nth(col)
                            .map_or(dest.end, |(n, _)| dest.start + n)
                    }
                };
                if !shift {
                    self.anchor = self.cursor;
                }
            }
            _ => return false,
        }
        true
    }
    pub(super) fn scroll_sheet(
        &mut self,
        event: &ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(sheet) = &mut self.sheet {
            sheet.follow = false;
            sheet.scroll -= event.delta.pixel_delta(px(HEIGHT * 3.)).y / px(HEIGHT);
            sheet.first = sheet
                .first
                .saturating_add_signed(sheet.scroll.trunc() as isize)
                .min(sheet.ranges.len().saturating_sub(sheet.height));
            sheet.scroll = sheet.scroll.fract();
            cx.notify();
            cx.stop_propagation();
        }
    }
    pub(super) fn paint_sheet(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = self.focus.is_focused(window);
        let selection = self.selection();
        let sheet = self.sheet.as_mut().unwrap();
        sheet.rows.clear();
        sheet.height = ((bounds.size.height / px(HEIGHT)) as usize).max(1);
        let active = sheet.row_index(self.cursor);
        if sheet.follow {
            sheet.first = sheet
                .first
                .min(active)
                .max((active + 1).saturating_sub(sheet.height));
        }
        sheet.first = sheet
            .first
            .min(sheet.ranges.len().saturating_sub(sheet.height));
        let font = font(MONO);
        for (j, range) in sheet
            .ranges
            .iter()
            .skip(sheet.first)
            .take(sheet.height)
            .enumerate()
        {
            let content = &self.value[range.clone()];
            let shaped = line(window, content, font.clone(), 14., TEXT, None);
            if j + sheet.first == active && sheet.follow {
                let caret = shaped.x_for_index((self.cursor - range.start).min(range.len()));
                sheet.offset = sheet
                    .offset
                    .min(caret)
                    .max(caret - bounds.size.width + px(8.));
            }
            sheet.rows.push(Row {
                origin: point(bounds.left(), bounds.top() + px(HEIGHT * j as f32)),
                line: shaped,
                range: range.clone(),
            });
        }
        for (j, row) in sheet.rows.iter_mut().enumerate() {
            row.origin.x -= sheet.offset;
            let x = |i: usize| {
                row.origin.x
                    + row
                        .line
                        .x_for_index(i.saturating_sub(row.range.start).min(row.range.len()))
            };
            if focus
                && selection.start != selection.end
                && selection.start <= row.range.end
                && selection.end > row.range.start
            {
                let left = x(selection.start);
                window.paint_quad(fill(
                    Bounds::new(
                        point(left, row.origin.y),
                        size((x(selection.end) - left).max(px(3.)), px(HEIGHT)),
                    ),
                    rgb(TEXT_SELECTION),
                ));
            }
            if focus && active == sheet.first + j {
                window.paint_quad(fill(
                    Bounds::new(
                        point(x(self.cursor), row.origin.y + px(1.)),
                        size(px(1.5), px(HEIGHT - 2.)),
                    ),
                    rgb(ACCENT),
                ));
            }
            let _ = row
                .line
                .paint(row.origin, px(HEIGHT), TextAlign::Left, None, window, cx);
        }
        if sheet.height < sheet.ranges.len() {
            let scale = bounds.size.height / sheet.ranges.len() as f32;
            window.paint_quad(fill(
                Bounds::new(
                    point(
                        bounds.right() - px(3.),
                        bounds.top() + scale * sheet.first as f32,
                    ),
                    size(px(3.), (scale * sheet.height as f32).max(px(4.))),
                ),
                rgb(MUTED),
            ));
        }
        sheet.follow = false;
    }
}

#[::core::prelude::v1::test]
fn empty_crlf_and_long_utf8_rows() {
    assert_eq!(ranges("甲\r\n\n乙\n"), [0..3, 5..5, 6..9, 10..10]);
    let v = "文".repeat(5000);
    assert_eq!(ranges(&v).into_iter().map(|r| &v[r]).collect::<String>(), v);
}
