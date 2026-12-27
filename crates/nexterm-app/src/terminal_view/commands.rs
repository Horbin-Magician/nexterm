use std::time::Duration;

use gpui::{prelude::*, *};
use nexterm_session::{Input, Key, Mode, ViewAction, clean_paste};
use tokio::sync::oneshot;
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
}

impl Tab {
    pub(super) fn terminal_notice(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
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
            self.terminal_notice("请先选择要复制的文本", cx);
            return;
        };
        self.terminal_notice("已复制选区", cx);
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
            self.terminal_notice("粘贴内容超过 1 MiB，请改用 SFTP", cx);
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
        self.terminal_notice("终端模式已变化，已取消粘贴", cx);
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
        let breaks = paste.text.matches('\n').count();
        let warning = if paste.text.ends_with('\n') {
            "内容末尾有换行，可能立即执行命令。"
        } else {
            "换行可能执行多条命令，请先核对内容。"
        };
        col()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .bg(rgba(PASTE_SCRIM))
            .occlude()
            .cursor_default()
            .child(
                col()
                    .w(px(374.))
                    .max_w(relative(0.95))
                    .p(px(20.))
                    .gap(px(13.))
                    .border_1()
                    .border_color(rgb(RULE))
                    .rounded(px(12.))
                    .bg(rgb(PANEL))
                    .child(
                        row().gap(px(9.)).child(icon("copy", ACCENT, 18.)).child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(format!("粘贴含 {breaks} 个换行的文本？")),
                        ),
                    )
                    .child(div().text_color(rgb(SUBTLE)).child(warning))
                    .child(
                        div()
                            .text_size(px(metrics::META))
                            .text_color(rgb(SUBTLE))
                            .child(shortcut::PASTE_CONFIRM),
                    )
                    .child(
                        row()
                            .justify_end()
                            .gap(px(8.))
                            .child(
                                button("cancel-paste", "close", "取消", false).on_click(
                                    cx.listener(|ui, _, _, cx| ui.confirm_paste(false, cx)),
                                ),
                            )
                            .child(
                                button("allow-paste", "check", "确认粘贴", true).on_click(
                                    cx.listener(|ui, _, _, cx| ui.confirm_paste(true, cx)),
                                ),
                            ),
                    ),
            )
    }

    pub(super) fn zoom_by(&mut self, delta: i32, cx: &mut Context<Self>) {
        self.surface.zoom = if delta == 0 {
            0
        } else {
            (self.surface.zoom + delta).clamp(-5, 17)
        };
        self.terminal_notice(format!("字号 {:.0} px", self.surface.font_size()), cx);
    }

    pub(crate) fn terminal_activity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            session.set_visible(visible);
        }
        let active = visible
            && self.phase == Phase::Live
            && window.is_window_active()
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
        if self.surface.menu.is_some() {
            self.menu_key(name, shortcut, cx);
        } else if self.surface.pending_paste.is_some() && self.page == Page::Terminal {
            if name == "escape" || (command && name == "enter") {
                self.confirm_paste(name == "enter", cx);
            }
            // A stray Enter must not authorize a multiline paste.
        } else if self.file_editor_key(event, window, cx)
            || self.tab_key(event, window, cx)
            || self.surface.ime.active()
        {
            return;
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
