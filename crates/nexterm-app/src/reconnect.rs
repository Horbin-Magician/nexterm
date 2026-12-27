use gpui::{prelude::*, *};
use nexterm_session::profile::Method;
use zeroize::Zeroizing;

use crate::{
    tab::{Page, Phase, Tab},
    ui::*,
};

impl Tab {
    pub(super) fn clear_retry(&mut self, cx: &mut Context<Self>) {
        self.retry_error = None;
        self.retry_focus = Default::default();
        self.retry_secret.update(cx, |field, cx| {
            field.take(cx);
        });
    }

    pub(super) fn reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked()
            || self.page == Page::Reconnect
            || !matches!(self.phase, Phase::Live | Phase::Closed)
        {
            return;
        }
        if self.target.profile.host.is_empty() {
            self.terminal_notice(i18n::t("配置缺失，请在工作空间中选择会话"), cx);
            return;
        }
        self.files.leave_tools();
        self.remember_editor(window, cx);
        self.clear_retry(cx);
        // An open shell is never disconnected by a shortcut alone.
        if self.target.ask_secret || self.session.is_some() {
            self.page = Page::Reconnect;
            self.surface.reset_input();
            self.terminal_activity(window, cx);
            self.restore_focus(window, cx);
            cx.notify();
        } else {
            self.files.dismiss_editor();
            self.start_login(Zeroizing::default(), true, window, cx);
        }
    }

    pub(super) fn confirm_reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() || self.page != Page::Reconnect {
            return;
        }
        if self.local.is_some() {
            self.show_terminal(window, cx);
            self.replace_session(Zeroizing::default(), window, cx);
            return;
        }
        let has_credential = self.has_credential();
        let target = &mut self.target;
        let secret = self.retry_secret.update(cx, |field, cx| field.take(cx));
        if target.ask_secret && secret.is_empty() {
            self.retry_error = Some(
                if target.profile.auth == Method::Key {
                    i18n::t("请重新输入私钥口令")
                } else {
                    i18n::t("请重新输入密码")
                }
                .to_string(),
            );
            self.retry_focus = Default::default();
            self.restore_focus(window, cx);
            cx.notify();
            return;
        }
        target.ask_secret =
            (!secret.is_empty() || target.profile.auth == Method::Password) && !has_credential;
        // A cancelled prompt returns to the original field and draft.
        // Only a confirmed session replacement invalidates that editor.
        self.files.dismiss_editor();
        self.show_terminal(window, cx);
        self.replace_session(secret, window, cx);
    }

    pub(super) fn answer_retry(&mut self, approve: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.foreground && self.page == Page::Reconnect {
            if approve {
                self.confirm_reconnect(w, cx);
            } else {
                self.show_terminal(w, cx);
            }
        }
    }

    pub(super) fn retry_view(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let target = &self.target;
        let profile = &target.profile;
        let active = self.session.is_some();
        let message = if self.local.is_some() {
            i18n::t("将结束当前本地进程并重新启动，未保存的内容可能丢失。").into()
        } else if self.files.committing() {
            i18n::fmt!(
                "将等待当前文件提交，取消 {} 项排队任务，再重新连接。",
                "Wait for the current file commit, cancel {} queued tasks and reconnect.",
                self.files.waiting_count()
            )
        } else if self.files.busy() {
            i18n::fmt!(
                "将取消此标签中传输和排队的 {} 项任务，再重新连接。已提交的文件会保留。",
                "Cancel {} transfers and queued tasks in this tab, then reconnect. Committed files stay intact.",
                self.files.outstanding()
            )
        } else if active {
            i18n::t("确认后会断开当前终端，建立新的 SSH 连接。").to_owned()
        } else {
            i18n::t("新连接会重新核验主机密钥，之前的命令不会重发。").to_owned()
        };
        let label = match profile.auth {
            Method::Agent | Method::Interactive => "",
            Method::Password => i18n::t("密码"),
            Method::Key if target.ask_secret => i18n::t("私钥口令"),
            Method::Key => i18n::t("私钥口令（可选）"),
        };
        let [cancel_focus, confirm_focus] = &self.retry_actions;
        let details = self
            .retry_focus
            .body("retry-details")
            .when_some(self.retry_error.clone(), |s, error| {
                s.child(form::error(error))
            })
            .child(endpoint::target(self.id, profile))
            .child(
                div()
                    .text_color(rgb(if self.files.busy() { AMBER } else { SUBTLE }))
                    .child(message),
            )
            .when(self.files.needs_decision(), |s| {
                s.child(div().text_color(rgb(AMBER)).child(i18n::t(
                    "重连后仍需核对文件任务，未确认的传输不会自动重试。",
                )))
            });
        let action = if self.files.committing() {
            i18n::t("等待提交并重连")
        } else if self.files.busy() {
            i18n::t("取消传输并重连")
        } else if active {
            i18n::t("断开并重连")
        } else {
            i18n::t("重连")
        };
        let confirm = Button::new("confirm-retry", action)
            .glyph("refresh")
            .focused(confirm_focus.is_focused(w));
        let confirm = if self.files.busy() {
            confirm.danger()
        } else {
            confirm.primary(!active)
        };
        col().size_full().items_center().justify_center().child(
            decision::panel("retry-title", 456., "refresh", ACCENT, i18n::t("重新连接"))
                .child(details)
                .when(self.local.is_none() && profile.auth.accepts_secret(), |s| {
                    s.child(form::labeled(label, &self.retry_secret, false, w, cx).flex_shrink_0())
                })
                .when_else(
                    cancel_focus.is_focused(w) || confirm_focus.is_focused(w),
                    |s| s.child(decision::help()),
                    |s| {
                        s.child(
                            div()
                                .flex_shrink_0()
                                .text_size(px(metrics::META))
                                .text_color(rgb(MUTED))
                                .child(i18n::t("Enter 确认重连    Tab 切换操作    Esc 取消")),
                        )
                    },
                )
                .child(
                    // Track the wrappers. GPUI otherwise synthesizes a click
                    // for Enter on a focused button before our release guard.
                    decision::actions()
                        .child(
                            div().track_focus(cancel_focus).child(
                                Button::new("cancel-retry", i18n::t("取消"))
                                    .focused(cancel_focus.is_focused(w))
                                    .on_click(
                                        cx.listener(|ui, _, w, cx| ui.answer_retry(false, w, cx)),
                                    ),
                            ),
                        )
                        .child(
                            div().track_focus(confirm_focus).child(confirm.on_click(
                                cx.listener(|ui, _, w, cx| ui.answer_retry(true, w, cx)),
                            )),
                        ),
                ),
        )
    }

    /// Keep shortcuts local to the editor except for the explicit reconnect
    /// chord. In particular Ctrl+R and Ctrl+S still reach a foreground PTY.
    pub(super) fn tab_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let k = &event.keystroke;
        let m = k.modifiers;
        let name = k.key.as_str();
        let command = if cfg!(target_os = "macos") {
            m.platform
        } else {
            m.control
        };
        if self.blocked() {
            return true;
        }
        if command
            && m.shift
            && !m.alt
            && name == "r"
            && !event.prefer_character_input
            && self.phase != Phase::Connecting
        {
            self.reconnect(window, cx);
        } else if self.page == Page::Reconnect {
            if event.prefer_character_input || self.retry_secret.read(cx).composing() {
                return true;
            }
            if self.retry_secret.read(cx).clone_focus().is_focused(window) {
                match name {
                    "escape" => self.show_terminal(window, cx),
                    "enter" if !event.is_held => self.confirm_reconnect(window, cx),
                    "pageup" | "pagedown" => {
                        self.retry_focus.down(event);
                        cx.notify();
                    }
                    _ => return true,
                }
            } else if name == "tab" && !command && !m.alt {
                self.retry_focus.disarm();
                if m.shift {
                    window.focus_prev(cx);
                } else {
                    window.focus_next(cx);
                }
                cx.notify();
            } else {
                self.retry_focus
                    .select(self.retry_actions[1].is_focused(window));
                if let Some(approve) = self.retry_focus.down(event) {
                    self.answer_retry(approve, window, cx);
                }
                cx.notify();
            }
        } else if self.phase == Phase::Connecting {
            if self.challenge.is_some() {
                self.challenge_key(event, window, cx);
                return true;
            }
            if let Some(key) = &mut self.pending_host {
                if let Some(approve) = key.focus.down(event) {
                    self.decide_host_key(approve, cx);
                }
                cx.notify();
            } else if name == "escape" {
                self.disconnect(window, cx);
            } else {
                return true;
            }
        } else {
            return false;
        }
        cx.stop_propagation();
        window.prevent_default();
        true
    }
}
