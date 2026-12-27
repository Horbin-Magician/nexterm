use std::time::Duration;

use gpui::{prelude::*, *};
use nexterm_session::{Input, Key, Mode, ViewAction, clean_paste};
use tokio::sync::oneshot;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::Zeroizing;

use crate::{
    tab::{Page, Phase, Tab},
    ui::*,
};

const MAX_PASTE: usize = 1024 * 1024;

pub(super) struct QueuedPaste {
    text: Zeroizing<String>,
    generation: u64,
    mode: Mode,
    breaks: usize,
    preview_end: Option<usize>,
    focus: PasteFocus,
    scroll: ScrollHandle,
}

#[derive(Clone, Copy, PartialEq)]
enum PasteFocus {
    Cancel,
    Preview,
    Confirm,
}

// Store only a byte offset into the already sanitized zeroizing buffer.
// The command sent to the PTY never goes through the display transformation.
fn preview_end(text: &str) -> usize {
    let mut breaks = 0;
    for (n, (index, grapheme)) in text.grapheme_indices(true).enumerate() {
        if grapheme == "\n" {
            breaks += 1;
        }
        // Also bound the pathological case of a single huge combining cluster.
        if n == 512 || breaks == 6 || index + grapheme.len() > 8192 {
            return index;
        }
    }
    text.len()
}

impl QueuedPaste {
    #[cfg(feature = "ui-smoke")]
    pub(super) fn preview_visible(&self) -> bool {
        self.preview_end.is_some()
    }

    fn toggle_preview(&mut self) {
        self.preview_end = if self.preview_end.is_some() {
            None
        } else {
            Some(preview_end(&self.text))
        };
    }
    fn cycle(&mut self, reverse: bool) {
        use PasteFocus::*;
        self.focus = match (self.focus, reverse) {
            (Cancel, false) | (Confirm, true) => Preview,
            (Preview, false) | (Cancel, true) => Confirm,
            _ => Cancel,
        };
    }
}

impl Tab {
    pub(crate) fn terminal_notice(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.surface.notice = Some(message.into());
        cx.notify();
        self.surface.notice_timer = Some(cx.spawn(async move |ui, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(2400))
                .await;
            let _ = ui.update(cx, |ui, cx| {
                ui.surface.notice = None;
                cx.notify();
            });
        }));
    }

    fn put_clipboard(&mut self, value: Option<String>, cx: &mut Context<Self>) {
        let Some(text) = value.filter(|s| !s.is_empty()) else {
            self.terminal_notice(i18n::t("请先选择要复制的文本"), cx);
            return;
        };
        self.copy_local(text, i18n::t("已复制选区"), cx);
    }

    pub(crate) fn copy_local(
        &mut self,
        text: String,
        notice: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.terminal_notice(notice, cx);
        self.write_clipboard(text, cx);
    }

    pub(crate) fn write_clipboard(&mut self, text: String, cx: &mut Context<Self>) {
        #[cfg(feature = "ui-smoke")]
        if self.surface.test_clipboard.is_some() {
            self.surface.test_clipboard = Some(text);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
    }

    pub(crate) fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if let Some(history) = &self.surface.history {
            self.put_clipboard(history.selected_text(), cx);
            return;
        }
        if self.phase != Phase::Live {
            return;
        }
        // FIFO after the last mouse update, including when the latest frame
        // hasn't painted yet. Only the initiating window can accept the reply.
        let (send, recv) = oneshot::channel();
        self.send(Input::Copy(send));
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            if let Ok(text) = recv.await {
                let _ = this.update(cx, |ui, cx| {
                    if ui.foreground && ui.generation == generation && ui.page == Page::Terminal {
                        ui.put_clipboard(text, cx);
                    }
                });
            }
        })
        .detach();
    }

    pub(super) fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        #[cfg(feature = "ui-smoke")]
        if let Some(text) = self.surface.test_clipboard.clone() {
            self.request_paste(&text, cx);
            return;
        }
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            self.request_paste(&text, cx);
        }
    }

    pub(crate) fn request_paste(&mut self, text: &str, cx: &mut Context<Self>) {
        if !self.accepts_text() || self.surface.ime.active() {
            return;
        }
        if text.len() > MAX_PASTE {
            self.terminal_notice(i18n::t("粘贴内容超过 1 MiB，请改用 SFTP"), cx);
            return;
        }
        let clean = clean_paste(text);
        if clean.is_empty() {
            return;
        }
        self.surface.notice = None;
        let mode = self.frame.as_ref().map(|f| f.mode).unwrap_or_default();
        if clean.contains('\n') {
            self.surface.pending_paste = Some(QueuedPaste {
                breaks: clean.matches('\n').count(),
                preview_end: None,
                focus: PasteFocus::Cancel,
                scroll: ScrollHandle::new(),
                text: Zeroizing::new(clean),
                generation: self.generation,
                mode,
            });
            self.surface.end_drag();
            cx.notify();
        } else {
            self.send(Input::Paste {
                text: Zeroizing::new(clean),
                expected: mode,
            });
        }
    }

    pub(crate) fn check_paste_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        if self
            .surface
            .pending_paste
            .as_ref()
            .is_some_and(|p| !p.mode.same_paste_mode(mode))
        {
            self.surface.pending_paste = None;
            self.paste_cancelled(cx);
        }
    }

    pub(crate) fn paste_cancelled(&mut self, cx: &mut Context<Self>) {
        self.terminal_notice(i18n::t("终端模式已变化，已取消粘贴"), cx);
    }

    pub(crate) fn confirm_paste(&mut self, approve: bool, cx: &mut Context<Self>) {
        let Some(paste) = self.surface.pending_paste.take() else {
            return;
        };
        cx.notify();
        if !approve || !self.accepts_text() || paste.generation != self.generation {
            return;
        }
        let mode = self.frame.as_ref().map(|f| f.mode).unwrap_or_default();
        if !paste.mode.same_paste_mode(mode) {
            self.paste_cancelled(cx);
            return;
        }
        self.send(Input::Paste {
            text: paste.text,
            expected: paste.mode,
        });
    }

    pub(super) fn paste_prompt(&self, cx: &mut Context<Self>) -> Div {
        let Some(paste) = &self.surface.pending_paste else {
            return div();
        };
        let warning = if paste.text.ends_with('\n') {
            i18n::t("末尾有换行，可能立即执行命令。")
        } else {
            i18n::t("换行可能执行多条命令，请先核对内容。")
        };
        let endpoint = endpoint::full(&self.target.profile);
        let details = decision::body("paste-details")
            .track_scroll(&paste.scroll)
            .child(
                div()
                    .font_family(MONO)
                    .child(format!("#{}   {endpoint}", self.id.0)),
            )
            .child(div().text_color(rgb(AMBER)).child(i18n::fmt!(
                "含 {} 个换行。{warning}",
                "{} line breaks. {warning}",
                paste.breaks
            )))
            .when_some(paste.preview_end, |s, end| {
                s.child(
                    div()
                        .text_size(px(metrics::META))
                        .text_color(rgb(SUBTLE))
                        .child(if end == paste.text.len() {
                            i18n::t("本地预览")
                        } else {
                            i18n::t("本地预览 · 仅显示开头")
                        }),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .bg(rgb(BG))
                        .p(px(8.))
                        .rounded(px(4.))
                        .font_family(MONO)
                        .child(paste.text[..end].to_owned()),
                )
            });
        let actions = decision::actions()
            .child(
                Button::new("cancel-paste", i18n::t("取消"))
                    .focused(paste.focus == PasteFocus::Cancel)
                    .on_click(cx.listener(|ui, _, _, cx| ui.confirm_paste(false, cx))),
            )
            .child(
                Button::new(
                    "preview-paste",
                    if paste.preview_end.is_some() {
                        i18n::t("收起预览")
                    } else {
                        i18n::t("查看预览")
                    },
                )
                .focused(paste.focus == PasteFocus::Preview)
                .on_click(cx.listener(|ui, _, _, cx| {
                    if let Some(paste) = &mut ui.surface.pending_paste {
                        paste.focus = PasteFocus::Preview;
                        paste.toggle_preview();
                        cx.notify();
                    }
                })),
            )
            .child(
                Button::new("allow-paste", i18n::t("确认粘贴"))
                    .primary(true)
                    .focused(paste.focus == PasteFocus::Confirm)
                    .on_click(cx.listener(|ui, _, _, cx| ui.confirm_paste(true, cx))),
            );
        decision::overlay(PASTE_SCRIM).child(
            decision::panel(
                "paste-title",
                400.,
                "copy",
                AMBER,
                i18n::t("确认粘贴多行文本？"),
            )
            .child(details)
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(px(metrics::META))
                    .text_color(rgb(SUBTLE))
                    .child(i18n::t(shortcut::PASTE_CONFIRM)),
            )
            .child(actions),
        )
    }

    fn paste_key(&mut self, e: &KeyDownEvent, command: bool, cx: &mut Context<Self>) {
        let Some(paste) = &mut self.surface.pending_paste else {
            return;
        };
        let m = e.keystroke.modifiers;
        if e.prefer_character_input || m.alt || self.surface.ime.active() {
            return;
        }
        if decision::scroll(&paste.scroll, &e.keystroke.key) {
            cx.notify();
            return;
        }
        if e.is_held {
            return;
        }
        match e.keystroke.key.as_str() {
            "escape" => self.confirm_paste(false, cx),
            "enter" if command && !m.shift && m.platform != m.control => {
                self.confirm_paste(true, cx)
            }
            "tab" if !m.control && !m.platform => {
                paste.cycle(m.shift);
                cx.notify();
            }
            "space" if m == Modifiers::default() => match paste.focus {
                PasteFocus::Preview => {
                    paste.toggle_preview();
                    cx.notify();
                }
                PasteFocus::Cancel => self.confirm_paste(false, cx),
                PasteFocus::Confirm => {}
            },
            _ => {}
        }
    }

    pub(super) fn zoom_by(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.surface.zoom = if delta == 0 {
            0
        } else {
            (self.surface.zoom + delta).clamp(-5, 17)
        };
        self.terminal_notice(
            i18n::fmt!(
                "字号 {:.0} px",
                "Font size {:.0} px",
                self.surface.font_size()
            ),
            cx,
        );
    }

    pub(crate) fn terminal_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !window.is_window_active() {
            self.files.blur_details();
            self.files.disarm();
            self.retry_focus.disarm();
        }
        if !window.is_window_active()
            && let Some(paste) = &mut self.surface.pending_paste
        {
            paste.preview_end = None;
            paste.focus = PasteFocus::Cancel;
            cx.notify();
        }
        if !window.is_window_active()
            && let Some(key) = &mut self.pending_host
        {
            key.focus = DecisionFocus::default();
        }
        if !window.is_window_active() && self.surface.menu.take().is_some() {
            cx.notify();
        }
        let visible = self.foreground && self.page == Page::Terminal;
        if let Some(session) = &self.session {
            session.set_visible(visible || self.sibling_visible);
        }
        let active = visible
            && self.phase == Phase::Live
            && window.is_window_active()
            && !self.find_open()
            && !self.files.navigating()
            && self.focus.is_focused(window);
        if self.surface.focused != active {
            self.surface.focused = active;
            if !active {
                self.surface.ime.clear();
                self.surface.end_drag();
            }
            if let Some(session) = &self.session
                && self.phase == Phase::Live
            {
                let _ = session.send(Input::Focus(active));
            }
            cx.notify();
        }
    }

    pub fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.foreground {
            return;
        }
        let stroke = &event.keystroke;
        let name = stroke.key.as_str();
        let m = stroke.modifiers;
        let command = if cfg!(target_os = "macos") {
            m.platform
        } else {
            m.control
        };
        let shortcut = command && !m.alt && (cfg!(target_os = "macos") || m.shift);
        if self.detail_down(event, window, cx) {
            // Local decisions consume input before PTY shortcuts and text.
        } else if self.surface.menu.is_some() {
            self.menu_key(name, shortcut, window, cx);
        } else if self.surface.pending_paste.is_some() && self.page == Page::Terminal {
            self.paste_key(event, command, cx);
        } else if self.find_key(event, window, cx)
            || self.surface.ime.active()
            || self.file_editor_key(event, window, cx)
            || self.tab_key(event, window, cx)
            || self.tool_down(event, window, cx)
        {
            return;
        } else if shortcut && name == "f" {
            self.open_find(window, cx);
        } else if shortcut && name == "a" {
            self.view_action(ViewAction::SelectAll, cx);
        } else if name == "menu"
            && let Some(g) = self.surface.grid
        {
            let (x, y) = self
                .frame
                .as_ref()
                .and_then(|f| f.cursor)
                .unwrap_or_default();
            self.open_menu(g.point(x, y + 1), cx);
        } else if (shortcut && name == "c") || (m.control && name == "insert") {
            self.copy_selection(cx);
        } else if command && !m.alt && matches!(name, "=" | "+" | "-" | "0") {
            // GPUI may fold Shift+Equals into "+" on Windows keyboards.
            self.zoom_by(
                match name {
                    "0" => 0,
                    "-" => -1,
                    _ => 1,
                },
                cx,
            );
        } else if m.shift
            && !m.alt
            && matches!(name, "pageup" | "pagedown" | "home" | "end")
            && self.frame.as_ref().is_some_and(|f| !f.mode.alternate)
        {
            let action = match name {
                "pageup" => ViewAction::PageUp,
                "pagedown" => ViewAction::PageDown,
                "home" => ViewAction::Top,
                _ => ViewAction::Bottom,
            };
            self.view_action(action, cx);
        } else if !self.accepts_text() || event.prefer_character_input {
            return;
        } else if (shortcut && name == "v") || (m.shift && name == "insert") {
            self.paste_clipboard(cx);
        } else if !m.platform
            && Mode::default()
                .encode(Key {
                    name,
                    ctrl: m.control,
                    alt: m.alt,
                    shift: m.shift,
                })
                .is_some()
        {
            self.send(Input::Key {
                name: name.into(),
                ctrl: m.control,
                alt: m.alt,
                shift: m.shift,
            });
        } else {
            // Text, dead keys and IME commits go through EntityInputHandler only.
            return;
        }
        window.prevent_default();
        cx.stop_propagation();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn paste_preview_respects_lines_clusters_and_the_full_payload() {
        let body = "甲\n乙\n丙\n丁\n戊\n己\n庚";
        let end = super::preview_end(body);
        assert_eq!(&body[..end], "甲\n乙\n丙\n丁\n戊\n己");
        let cluster = "👩🏽‍💻";
        let text = cluster.repeat(513);
        assert_eq!(super::preview_end(&text), cluster.len() * 512);
        assert_eq!(text.len(), cluster.len() * 513);
        let combining = "a".to_owned() + &"\u{301}".repeat(6000);
        assert_eq!(super::preview_end(&combining), 0);
        assert_eq!(super::preview_end("𠮷é"), "𠮷é".len());
    }
}
