use super::{Page, Phase, Tab};
use crate::ui::*;
use gpui::{prelude::*, *};
use nexterm_session::{Tracking, ViewAction};

impl Tab {
    fn tab_key_up(&mut self, e: &KeyUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.foreground || self.blocked() {
            return;
        }
        if self.detail_up(e, w, cx) {
            w.prevent_default();
            cx.stop_propagation();
        } else if let Some(key) = &mut self.pending_host {
            if let Some(approve) = key.focus.up(e) {
                self.decide_host_key(approve, cx);
            }
            w.prevent_default();
            cx.stop_propagation();
        }
    }

    fn header(&self, cx: &mut Context<Self>) -> Div {
        let label = self.target.profile.address();
        let live = self.phase == Phase::Live;
        let closed = self.phase == Phase::Closed;
        let status = self.status();
        row()
            .h(px(46.))
            .flex_shrink_0()
            .px(px(16.))
            .gap(px(10.))
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(RULE))
            .child(
                row()
                    .flex_1()
                    .min_w_0()
                    .gap(px(8.))
                    .child(icon("server", SUBTLE, 16.))
                    .child(div().truncate().child(label)),
            )
            .child(
                row()
                    .gap(px(6.))
                    .text_color(rgb(if live { ACCENT } else { SUBTLE }))
                    .child(div().size(px(7.)).rounded_full().bg(rgb(if live {
                        ACCENT
                    } else {
                        MUTED
                    })))
                    .child(status),
            )
            .when(live, |s| {
                s.child(
                    button("toggle-files", "panel", "文件", false)
                        .when_some(self.files.badge(), |s, label| {
                            s.child(
                                div()
                                    .text_size(px(11.))
                                    .text_color(rgb(ACCENT))
                                    .child(label),
                            )
                        })
                        .on_click(cx.listener(|ui, _, w, cx| ui.toggle_files(w, cx))),
                )
            })
            .when(live || closed, |s| {
                s.child(
                    button("reconnect", "refresh", "重连", closed)
                        .on_click(cx.listener(|ui, _, w, cx| ui.reconnect(w, cx))),
                )
            })
            .when(!closed, |s| {
                s.child(
                    button(
                        "disconnect",
                        "disconnect",
                        if self.phase == Phase::Connecting {
                            "取消"
                        } else {
                            "断开"
                        },
                        false,
                    )
                    .on_click(cx.listener(|ui, _, w, cx| ui.disconnect(w, cx))),
                )
            })
    }
}

impl Render for Tab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = col()
            .size_full()
            .track_focus(&self.focus)
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(metrics::BODY))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::tab_key_up));
        match self.page {
            Page::Reconnect => return root.child(self.retry_view(cx)),
            Page::Terminal => {}
        }
        match self.phase {
            Phase::Connecting => root.child(self.header(cx)).child(self.connecting_view(cx)),
            Phase::Live | Phase::Finishing | Phase::Closed => {
                let dims = self
                    .frame
                    .as_ref()
                    .map(|f| format!("{} × {}", f.size.cols(), f.size.rows()))
                    .unwrap_or_default();
                let review = self.frame.as_ref().filter(|f| f.offset > 0);
                let mouse = self.phase == Phase::Live
                    && self
                        .frame
                        .as_ref()
                        .is_some_and(|f| f.mode.mouse != Tracking::Off);
                let alt = self.frame.as_ref().is_some_and(|f| f.mode.alternate);
                let footer = row()
                    .h(px(30.))
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(rgb(RULE))
                    .bg(rgb(PANEL))
                    .px(px(16.))
                    .gap(px(15.))
                    .text_color(rgb(SUBTLE))
                    .text_size(px(metrics::META))
                    .child(icon("terminal", ACCENT, 15.))
                    .child(if alt { "备用屏" } else { "xterm-256color" })
                    .when_some(review, |s, frame| {
                        s.child(
                            row()
                                .id("review-bottom")
                                .gap(px(6.))
                                .cursor_pointer()
                                .text_color(rgb(ACCENT))
                                .child(format!("回看 {} / {} 行", frame.offset, frame.history))
                                .child(icon("down", ACCENT, 14.))
                                .child("回到底部")
                                .on_click(cx.listener(|ui, _, w, cx| {
                                    ui.view_action(ViewAction::Bottom, cx);
                                    ui.focus.focus(w, cx);
                                })),
                        )
                    })
                    .child(
                        div().flex_1().truncate().child(
                            self.surface
                                .notice
                                .clone()
                                .or_else(|| self.message.clone())
                                .unwrap_or_else(|| {
                                    if self.phase == Phase::Closed {
                                        "会话已结束".into()
                                    } else if self.phase == Phase::Finishing
                                        && self.files.transferring()
                                    {
                                        "终端已退出，正在完成文件传输".into()
                                    } else if mouse {
                                        "远端鼠标已开启    Shift + 拖动选字".into()
                                    } else if !alt && review.is_none() {
                                        "Shift + PgUp 回看".into()
                                    } else {
                                        String::new()
                                    }
                                }),
                        ),
                    )
                    .child(if window.viewport_size().width < px(960.) {
                        shortcut::TERMINAL_COMPACT
                    } else {
                        shortcut::TERMINAL
                    })
                    .child("UTF-8")
                    .child(dims);
                root.child(self.header(cx))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .child(self.terminal_view(cx))
                            .when(!self.files.hidden, |s| s.child(self.files_view(cx))),
                    )
                    .child(footer)
                    .when(self.files.in_dialog(), |s| s.child(self.detail_dialog(cx)))
            }
        }
    }
}
