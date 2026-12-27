//! The text service sees only the in-progress composition. The remote PTY
//! owns all committed text and echo; it is never exposed as an editable buffer.
use std::ops::Range;

use gpui::{prelude::*, *};
use nexterm_session::{Input, ViewAction};

use super::Geometry;
use crate::{
    tab::{Page, Phase, Tab},
    ui::*,
};

#[derive(Default)]
pub(super) struct Composition {
    text: String,
    selection: Range<usize>,
    layout: Option<(Point<Pixels>, ShapedLine)>,
    caret: Option<Bounds<Pixels>>,
}

/// Map a UTF-16 position to a UTF-8 boundary, rounding split surrogates
/// down. Some IMEs use an end-of-document sentinel instead of an index.
fn byte_at(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > offset {
            return byte;
        }
    }
    text.len()
}

fn bytes(text: &str, range: Range<usize>) -> Range<usize> {
    let start = byte_at(text, range.start);
    start..byte_at(text, range.end).max(start)
}

fn units(text: &str, range: Range<usize>) -> Range<usize> {
    let count = |end| text[..end].encode_utf16().count();
    count(range.start)..count(range.end)
}

impl Composition {
    pub(super) fn active(&self) -> bool {
        !self.text.is_empty()
    }

    pub(super) fn clear(&mut self) {
        self.text.clear();
        self.selection = 0..0;
        self.layout = None;
    }

    fn update(
        &mut self,
        target: Option<Range<usize>>,
        input: &str,
        selection: Option<Range<usize>>,
    ) {
        let range = target
            .map(|r| bytes(&self.text, r))
            .unwrap_or(0..self.text.len());
        let input: String = input.chars().filter(|c| !c.is_control()).collect();
        let start = self.text[..range.start].encode_utf16().count();
        let len = input.encode_utf16().count();
        let relative = units(&input, bytes(&input, selection.unwrap_or(len..len)));
        self.text.replace_range(range, &input);
        self.selection = start + relative.start..start + relative.end;
        self.layout = None;
    }

    fn commit(&mut self, range: Option<Range<usize>>, text: &str) -> String {
        // Empty replacement from IMM means cancel. Never send the spelling
        // of the cancelled candidate or an extra carriage return.
        let result = if text.is_empty() {
            String::new()
        } else if let Some(range) = range
            && self.active()
        {
            let mut committed = self.text.clone();
            committed.replace_range(bytes(&self.text, range), text);
            committed
        } else {
            text.to_owned()
        };
        self.clear();
        result
    }

    pub(super) fn set_caret(&mut self, bounds: Option<Bounds<Pixels>>) {
        self.caret = bounds;
        self.layout = None;
    }

    pub(super) fn caret(&self) -> Option<Bounds<Pixels>> {
        self.caret
    }

    pub(super) fn paint(
        &mut self,
        grid: Geometry,
        point: Point<Pixels>,
        font_size: f32,
        face: &Font,
        window: &mut Window,
        cx: &mut App,
    ) {
        let shaped = line(window, &self.text, face.clone(), font_size, ACCENT, None);
        let selected = bytes(&self.text, self.selection.clone());
        let x1 = shaped.x_for_index(selected.start);
        let x2 = shaped.x_for_index(selected.end);
        let area = grid.bounds;
        let padding = px(3.);
        // Keep the candidate caret visible even on the last column. Scroll
        // very long preedits horizontally instead of changing the PTY grid.
        let width = (shaped.width + padding * 2.).min(area.size.width);
        let left = point.x.min(area.right() - width).max(area.left());
        let shift = (x2 + padding * 2. - width).max(px(0.));
        let origin = gpui::point(left + padding - shift, point.y);
        let rect = Bounds::new(gpui::point(left, point.y), size(width, grid.height));
        window.with_content_mask(Some(ContentMask { bounds: rect }), |window| {
            window.paint_quad(fill(rect, rgb(RAISED)));
            if x1 < x2 {
                window.paint_quad(fill(
                    Bounds::new(
                        gpui::point(origin.x + x1, point.y),
                        size(x2 - x1, grid.height),
                    ),
                    rgb(TEXT_SELECTION),
                ));
            }
            let _ = shaped.paint(origin, grid.height, TextAlign::Left, None, window, cx);
            window.paint_quad(fill(
                Bounds::new(
                    gpui::point(left, rect.bottom() - px(1.5)),
                    size(width, px(1.5)),
                ),
                rgb(ACCENT),
            ));
            window.paint_quad(fill(
                Bounds::new(
                    gpui::point(origin.x + x2, point.y),
                    size(px(1.5), grid.height - px(2.)),
                ),
                rgb(ACCENT),
            ));
        });
        self.layout = Some((origin, shaped));
        self.caret = Some(Bounds::new(
            gpui::point(origin.x + x2, point.y),
            size(px(1.), grid.height),
        ));
    }
}

impl EntityInputHandler for Tab {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = &self.surface.ime.text;
        let range = bytes(text, range);
        *actual = Some(units(text, range.clone()));
        Some(text[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.surface.ime.selection.clone(),
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let ime = &self.surface.ime;
        ime.active().then(|| 0..ime.text.encode_utf16().count())
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.surface.ime.clear();
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_text() || !self.focus.is_focused(window) {
            return;
        }
        let committed = self.surface.ime.commit(range, text);
        if committed.chars().any(char::is_control) {
            // Services such as dictation can insert multiline text without
            // generating the paste shortcut. Apply the same confirmation.
            self.request_paste(&committed, cx);
        } else if !committed.is_empty() && self.accepts_text() {
            self.surface.notice = None;
            self.send(Input::Text(committed));
        }
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        target: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_text() || !self.focus.is_focused(window) {
            return;
        }
        if !self.surface.ime.active() && !text.is_empty() {
            self.view_action(ViewAction::Bottom, cx);
            self.view_action(ViewAction::Clear, cx);
        }
        self.surface.ime.update(target, text, selection);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let ime = &self.surface.ime;
        if let Some((origin, shaped)) = &ime.layout {
            let r = bytes(&ime.text, range);
            let x = |byte| {
                (origin.x + shaped.x_for_index(byte))
                    .clamp(bounds.left(), (bounds.right() - px(1.)).max(bounds.left()))
            };
            let left = x(r.start);
            let height = ime.caret.map_or(px(22.), |b| b.size.height);
            return Some(Bounds::new(
                point(left, origin.y),
                size((x(r.end) - left).max(px(1.)), height),
            ));
        }
        Some(
            ime.caret
                .unwrap_or(Bounds::new(bounds.origin, size(px(1.), px(22.)))),
        )
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let ime = &self.surface.ime;
        if let Some((origin, shaped)) = &ime.layout {
            let byte = shaped.closest_index_for_x(point.x - origin.x);
            return Some(ime.text.get(..byte)?.encode_utf16().count());
        }
        Some(ime.selection.end)
    }
}

impl Tab {
    pub(super) fn accepts_text(&self) -> bool {
        // A click on a toolbar control may briefly focus its parent. Keep
        // commits, terminal control keys and paste out of the PTY for the
        // entire lifetime of the search, including those focus transitions.
        self.foreground
            && self.page == Page::Terminal
            && !self.find_open()
            && self.phase == Phase::Live
            && !self.blocked()
            && !self.files.navigating()
            && !self.files.in_dialog()
            && self.surface.pending_paste.is_none()
            && self.surface.menu.is_none()
            && self.surface.history.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::Composition;

    #[test]
    fn update_uses_utf16_relative_caret_and_preserves_surrounding_preedit() {
        let mut ime = Composition::default();
        ime.update(None, "𠮷zhong尾", Some(2..7));
        assert_eq!(ime.selection, 2..7);
        ime.update(Some(2..7), "中", Some(1..1));
        assert_eq!(ime.text, "𠮷中尾");
        assert_eq!(ime.selection, 3..3);
        assert_eq!(ime.commit(Some(3..4), "文"), "𠮷中文");
        assert!(!ime.active());
        assert_eq!(ime.selection, 0..0);
    }

    #[test]
    fn cancelled_or_split_surrogate_input_does_not_leak_or_panic() {
        let mut ime = Composition::default();
        ime.update(None, "😀拼音", Some(1..usize::MAX));
        assert_eq!(ime.selection, 0..4);
        assert_eq!(ime.commit(None, ""), "");
        assert!(!ime.active());
        ime.update(None, "pin", None);
        ime.clear();
        assert_eq!(ime.commit(None, "拼"), "拼");
        assert_eq!(ime.commit(None, "拼"), "拼");
    }
}
