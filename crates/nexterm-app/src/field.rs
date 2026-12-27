//! Text fields and multi-line drafts. GPUI input-method ranges are UTF-16. Internally
//! positions are UTF-8 byte boundaries. Secrets are shaped only as bullets.
mod multi;
use std::ops::Range;

use gpui::{prelude::*, *};
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroizing;

use crate::ui::*;

pub struct Field {
    focus: FocusHandle,
    value: Zeroizing<String>,
    hint: &'static str,
    cleared: Option<&'static str>,
    secret: bool,
    leading: Option<&'static str>,
    cursor: usize,
    anchor: usize,
    marked: Option<Range<usize>>,
    layout: Option<(Point<Pixels>, ShapedLine)>,
    sheet: Option<Box<multi::Sheet>>,
}

/// User edits only. Cursor movements, focus and programmatic loads are not edits.
pub struct Edited;
impl EventEmitter<Edited> for Field {}

fn to_byte(s: &str, utf16: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in s.char_indices() {
        units += ch.len_utf16();
        if units > utf16 {
            return byte;
        }
    }
    s.len()
}

impl Field {
    pub fn new(
        cx: &mut App,
        index: isize,
        hint: &'static str,
        value: &str,
        secret: bool,
    ) -> Entity<Self> {
        cx.new(|cx| Self {
            focus: cx.focus_handle().tab_index(index).tab_stop(true),
            value: Zeroizing::new(value.to_string()),
            hint,
            cleared: None,
            secret,
            leading: None,
            cursor: value.len(),
            anchor: value.len(),
            marked: None,
            layout: None,
            sheet: None,
        })
    }

    pub fn search(cx: &mut App, hint: &'static str) -> Entity<Self> {
        let field = Self::new(cx, 0, hint, "", false);
        field.update(cx, |f, _| f.leading = Some("search"));
        field
    }

    pub fn clone_focus(&self) -> FocusHandle {
        self.focus.clone()
    }
    pub fn composing(&self) -> bool {
        self.marked.is_some()
    }

    pub fn text(&self) -> &str {
        &self.value
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.anchor = 0;
        self.cursor = self.value.len();
        cx.notify();
    }

    pub fn set(&mut self, value: &str, cx: &mut Context<Self>) {
        self.cleared = None;
        self.value = Zeroizing::new(value.to_owned());
        if let Some(sheet) = &mut self.sheet {
            **sheet = multi::Sheet::default();
            sheet.changed(value);
        }
        self.cursor = value.len();
        self.anchor = self.cursor;
        self.marked = None;
        self.layout = None;
        cx.notify();
    }

    /// Explain a clear only while this field remains empty. The message
    /// never contains the credential, its length or its target.
    pub fn clear_secret(&mut self, reason: Option<&'static str>, cx: &mut Context<Self>) {
        debug_assert!(self.secret);
        if !self.take(cx).is_empty() {
            self.cleared = reason;
        }
    }

    pub fn set_hint(&mut self, hint: &'static str, cx: &mut Context<Self>) {
        self.hint = hint;
        cx.notify();
    }
    pub fn placeholder(&self) -> &'static str {
        i18n::t(self.cleared.unwrap_or(self.hint))
    }

    pub fn take(&mut self, cx: &mut Context<Self>) -> Zeroizing<String> {
        self.cleared = None;
        self.marked = None;
        self.cursor = 0;
        self.anchor = 0;
        self.layout = None;
        cx.notify();
        if let Some(sheet) = &mut self.sheet {
            **sheet = multi::Sheet::default();
            sheet.changed("");
        }
        std::mem::take(&mut self.value)
    }

    fn selection(&self) -> Range<usize> {
        self.anchor.min(self.cursor)..self.anchor.max(self.cursor)
    }

    fn units(&self, offset: usize) -> usize {
        self.value[..offset].encode_utf16().count()
    }
    fn utf16(&self, range: Range<usize>) -> Range<usize> {
        self.units(range.start)..self.units(range.end)
    }
    fn bytes(&self, range: Range<usize>) -> Range<usize> {
        let start = to_byte(&self.value, range.start);
        start..to_byte(&self.value, range.end).max(start)
    }

    fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        cx: &mut Context<Self>,
    ) -> Range<usize> {
        let dest = range
            .map(|r| self.bytes(r))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection());
        let clean = if let Some(sheet) = &mut self.sheet {
            if self.value.len() - dest.len() + text.len() > nexterm_session::manager::MAX_TEXT
                || text
                    .chars()
                    .any(|c| c.is_control() && !matches!(c, '\t' | '\r' | '\n'))
            {
                sheet.error = Some(i18n::t(
                    "未插入。内容超过 512 KiB 或含无效控制符，请缩小选区。",
                ));
                cx.emit(Edited);
                return self.cursor..self.cursor;
            }
            Zeroizing::new(text.to_owned())
        } else {
            Zeroizing::new(
                text.chars()
                    .filter(|c| !c.is_control())
                    .take(4096)
                    .collect::<String>(),
            )
        };
        let mut next = Zeroizing::new(String::with_capacity(self.value.len() + clean.len()));
        next.push_str(&self.value[..dest.start]);
        next.push_str(&clean);
        next.push_str(&self.value[dest.end..]);
        if let Some(sheet) = &mut self.sheet {
            if next != self.value {
                sheet.remember(&self.value, self.cursor, self.anchor);
            }
            sheet.changed(&next);
        }
        if next != self.value {
            self.cleared = None;
            cx.emit(Edited);
        }
        self.value = next;
        self.cursor = dest.start + clean.len();
        self.anchor = self.cursor;
        self.marked = None;
        self.layout = None;
        dest.start..self.cursor
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.marked.is_some() {
            if e.keystroke.key == "enter" {
                cx.stop_propagation();
            }
            return;
        }
        if e.prefer_character_input {
            return;
        }
        let key = &e.keystroke;
        let cmd = if cfg!(target_os = "macos") {
            key.modifiers.platform
        } else {
            key.modifiers.control
        };
        let name = key.key.as_str();
        let prev = self.value[..self.cursor]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(i, _)| i);
        let next = self.value[self.cursor..]
            .graphemes(true)
            .next()
            .map_or(self.cursor, |s| self.cursor + s.len());
        if let Some(sheet) = &mut self.sheet {
            sheet.follow = true;
        }
        if self.multi_key(key, cmd, cx) {
            window.prevent_default();
            cx.stop_propagation();
            window.notify_text_input_changed(&self.focus);
            cx.notify();
            return;
        }
        match name {
            "a" if cmd => self.select_all(cx),
            "v" if cmd => {
                if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                    self.replace(None, &text, cx);
                }
            }
            "x" | "c" if cmd => {
                if !self.secret && !self.selection().is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        self.value[self.selection()].to_owned(),
                    ));
                    if name == "x" {
                        self.replace(None, "", cx);
                    }
                }
            }
            "backspace" | "delete" => {
                if self.cursor == self.anchor {
                    self.anchor = if name == "backspace" { prev } else { next };
                }
                self.replace(None, "", cx);
            }
            "home" | "end" | "left" | "right" => {
                self.cursor = match name {
                    "home" => 0,
                    "end" => self.value.len(),
                    "left" if !key.modifiers.shift && self.cursor != self.anchor => {
                        self.selection().start
                    }
                    "right" if !key.modifiers.shift && self.cursor != self.anchor => {
                        self.selection().end
                    }
                    "left" => prev,
                    _ => next,
                };
                if !key.modifiers.shift {
                    self.anchor = self.cursor;
                }
            }
            "tab" => {
                if key.modifiers.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
            }
            _ => return,
        }
        window.prevent_default();
        cx.stop_propagation();
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn display_pos(&self, offset: usize) -> usize {
        if self.secret {
            self.value[..offset].chars().count() * '•'.len_utf8()
        } else {
            offset
        }
    }

    fn hit(&self, point: Point<Pixels>) -> usize {
        if let Some(sheet) = &self.sheet {
            return sheet.hit(point).unwrap_or(self.cursor);
        }
        if let Some((origin, line)) = &self.layout {
            let i = line.closest_index_for_x(point.x - origin.x);
            if self.secret {
                return self
                    .value
                    .char_indices()
                    .nth(i / '•'.len_utf8())
                    .map_or(self.value.len(), |(j, _)| j);
            }
            return i.min(self.value.len());
        }
        self.value.len()
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self.focus.is_focused(window);
        if focused {
            window.handle_input(
                &self.focus,
                ElementInputHandler::new(bounds, cx.entity()),
                cx,
            );
        }
        if self.sheet.is_some() {
            self.paint_sheet(bounds, window, cx);
            return;
        }
        let empty = self.value.is_empty();
        let content = if empty {
            self.placeholder().to_owned()
        } else if self.secret {
            "•".repeat(self.value.chars().count())
        } else {
            self.value.to_string()
        };
        let shaped = line(
            window,
            &content,
            window.text_style().font(),
            metrics::FIELD,
            if empty { MUTED } else { TEXT },
            None,
        );
        let caret = shaped.x_for_index(self.display_pos(self.cursor));
        let offset = (caret - bounds.size.width + px(3.)).max(px(0.));
        let origin = point(bounds.left() - offset, bounds.top());
        if focused {
            let anchor = shaped.x_for_index(self.display_pos(self.anchor));
            let x1 = origin.x + anchor.min(caret);
            let x2 = origin.x + anchor.max(caret);
            let top = bounds.center().y - px(10.);
            if x1 != x2 {
                window.paint_quad(fill(
                    Bounds::new(point(x1, top), size(x2 - x1, px(20.))),
                    rgb(TEXT_SELECTION),
                ));
            }
            window.paint_quad(fill(
                Bounds::new(point(origin.x + caret, top), size(px(1.5), px(20.))),
                rgb(ACCENT),
            ));
        }
        let _ = shaped.paint(
            origin,
            bounds.size.height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
        self.layout = Some((origin, shaped));
    }
}

impl Render for Field {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let field = cx.entity();
        div()
            .track_focus(&self.focus)
            .map(scroll::anchor)
            .map(smoke_target!(Field {
                index: self.focus.tab_index,
                focused: self.focus.is_focused(window)
            }))
            .relative()
            .when(self.sheet.is_none(), |s| {
                s.h(px(metrics::INPUT_HEIGHT)).flex_shrink_0()
            })
            .when(self.sheet.is_some(), |s| {
                s.h_full()
                    .min_h(px(72.))
                    .py_1()
                    .on_scroll(cx.listener(Self::scroll_sheet))
                    .on_mouse_move(cx.listener(|f, event: &MouseMoveEvent, w, cx| {
                        if event.pressed_button == Some(MouseButton::Left) && f.focus.is_focused(w)
                        {
                            f.cursor = f.hit(event.position);
                            w.notify_text_input_changed(&f.focus);
                            cx.notify();
                        }
                    }))
            })
            .w_full()
            .px(px(10.))
            .border_1()
            .border_color(rgb(CONTROL_LINE))
            .when(self.focus.is_focused(window), |s| {
                s.child(decision::ring(metrics::CONTROL_RADIUS, false).inset(px(-1.)))
            })
            .rounded(px(metrics::CONTROL_RADIUS))
            .bg(rgb(BG))
            .cursor(CursorStyle::IBeam)
            .on_key_down(cx.listener(Self::key_down))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|field, e: &MouseDownEvent, window, cx| {
                    field.focus.focus(window, cx);
                    field.cursor = field.hit(e.position);
                    field.anchor = field.cursor;
                    if e.click_count > 1 {
                        field.anchor = 0;
                        field.cursor = field.value.len();
                    }
                    cx.notify();
                }),
            )
            .flex()
            .items_center()
            .gap(px(8.))
            .when_some(self.leading, |s, glyph| {
                s.child(icon(glyph, SUBTLE, metrics::SMALL_ICON))
            })
            .child(
                div().flex_1().min_w_0().h_full().overflow_hidden().child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            field.update(cx, |field, cx| field.paint(bounds, window, cx));
                        },
                    )
                    .size_full(),
                ),
            )
    }
}

impl EntityInputHandler for Field {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.bytes(range);
        *actual = Some(self.utf16(range.clone()));
        if self.secret {
            return Some("•".repeat(self.value[range].encode_utf16().count()));
        }
        Some(self.value[range].into())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.utf16(self.selection()),
            reversed: self.cursor < self.anchor,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.clone().map(|r| self.utf16(r))
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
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
        // A platform input handler may outlive the frame that installed it.
        // Never let a late IME commit change a hidden form or a cleared secret.
        if !self.focus.is_focused(window) {
            return;
        }
        self.replace(range, text, cx);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.focus.is_focused(window) {
            return;
        }
        let inserted = self.replace(range, text, cx);
        if !inserted.is_empty() {
            if let Some(r) = selection {
                let s = &self.value[inserted.clone()];
                self.anchor = inserted.start + to_byte(s, r.start);
                self.cursor = inserted.start + to_byte(s, r.end);
            }
            self.marked = Some(inserted);
        }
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
        if let Some(sheet) = &self.sheet {
            return sheet.bounds(self.bytes(range)).or(Some(bounds));
        }
        let Some((origin, layout)) = &self.layout else {
            return Some(bounds);
        };
        let r = self.bytes(range);
        let start = origin.x + layout.x_for_index(self.display_pos(r.start));
        let end = origin.x + layout.x_for_index(self.display_pos(r.end));
        Some(Bounds::new(
            point(start, origin.y),
            size((end - start).max(px(1.)), bounds.size.height),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(self.units(self.hit(p)))
    }
}
