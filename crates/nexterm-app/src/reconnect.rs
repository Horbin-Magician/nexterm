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
        self.files.dismiss_editor();
        self.clear_retry(cx);
        // An open shell is never disconnected by a shortcut alone.
        if self.target.ask_secret || self.session.is_some() {
            self.page = Page::Reconnect;
            self.surface.reset_input();
            self.terminal_activity(window, cx);
            self.retry_secret.read(cx).clone_focus().focus(window, cx);
            cx.notify();
        } else {
            self.start_login(Zeroizing::default(), true, window, cx);
        }
    }

    pub(super) fn confirm_reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() || self.page != Page::Reconnect {
            return;
        }
        let target = &mut self.target;
        let secret = self.retry_secret.update(cx, |field, cx| field.take(cx));
        if target.ask_secret && secret.is_empty() {
            self.retry_error = Some(
                if target.profile.auth == Method::Key {
                    "请重新输入私钥口令"
                } else {
                    "请重新输入密码"
                }
                .to_string(),
            );
            cx.notify();
            return;
        }
        target.ask_secret = !secret.is_empty() || target.profile.auth == Method::Password;
        self.show_terminal(window, cx);
        self.replace_session(secret, window, cx);
    }

    pub(super) fn retry_view(&self, cx: &mut Context<Self>) -> Div {
        let target = &self.target;
        let profile = &target.profile;
        let active = self.session.is_some();
        let message = if self.files.committing() {
            "将等待当前文件提交并取消排队任务，再重新连接。"
        } else if self.files.busy() {
            "将取消此标签的传输和排队任务，再重新连接。已提交的文件会保留。"
        } else if active {
            "确认后会断开当前终端，建立新的 SSH 连接。"
        } else {
            "新连接会重新核验主机密钥，之前的命令不会重发。"
        };
        let label = match profile.auth {
            Method::Password => "密码",
            Method::Key if target.ask_secret => "私钥口令",
            Method::Key => "私钥口令（可选）",
        };
        col()
            .size_full()
            .items_center()
            .justify_center()
            .gap(px(20.))
            .child(brand())
            .child(
                col()
                    .w(px(456.))
                    .p(px(25.))
                    .gap(px(16.))
                    .rounded(px(14.))
                    .border_1()
                    .border_color(rgb(RULE))
                    .bg(rgb(PANEL))
                    .child(
                        row().gap(px(9.)).child(icon("refresh", ACCENT, 19.)).child(
                            div()
                                .text_size(px(19.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("重新连接"),
                        ),
                    )
                    .child(
                        col()
                            .gap(px(5.))
                            .bg(rgb(BG))
                            .p(px(13.))
                            .rounded(px(7.))
                            .when(profile.name != profile.address(), |s| {
                                s.child(
                                    div()
                                        .truncate()
                                        .text_color(rgb(SUBTLE))
                                        .child(profile.name.clone()),
                                )
                            })
                            .child(div().font_family(MONO).child(profile.address())),
                    )
                    .child(
                        col()
                            .gap(px(6.))
                            .child(div().text_color(rgb(SUBTLE)).child(label))
                            .child(self.retry_secret.clone()),
                    )
                    .child(
                        div()
                            .text_size(px(metrics::META))
                            .text_color(rgb(if self.files.busy() { RED } else { SUBTLE }))
                            .child(message),
                    )
                    .when_some(self.retry_error.clone(), |s, err| {
                        s.child(div().text_color(rgb(RED)).child(err))
                    })
                    .child(
                        row()
                            .justify_end()
                            .gap(px(9.))
                            .child(
                                button("cancel-retry", "close", "取消", false)
                                    .on_click(cx.listener(|ui, _, w, cx| ui.show_terminal(w, cx))),
                            )
                            .child(
                                button(
                                    "confirm-retry",
                                    "refresh",
                                    if self.files.committing() {
                                        "仍要重连"
                                    } else if self.files.busy() {
                                        "取消传输并重连"
                                    } else if active {
                                        "断开并重连"
                                    } else {
                                        "重连"
                                    },
                                    true,
                                )
                                .on_click(cx.listener(|ui, _, w, cx| ui.confirm_reconnect(w, cx))),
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
            match name {
                "escape" => self.show_terminal(window, cx),
                "enter" => self.confirm_reconnect(window, cx),
                _ => return true,
            }
        } else if self.phase == Phase::Connecting {
            if name != "escape" {
                return true;
            }
            self.disconnect(window, cx);
        } else {
            return false;
        }
        cx.stop_propagation();
        window.prevent_default();
        true
    }
}
