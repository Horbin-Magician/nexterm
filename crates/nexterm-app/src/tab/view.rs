use super::{Page, Phase, Tab, TabEvent};
use crate::{
    files::{Detail, Stage, Status, Tool},
    ui::*,
};
use gpui::{prelude::*, *};
use nexterm_session::{Tracking, ViewAction};

impl Tab {
    fn tab_key_up(&mut self, e: &KeyUpEvent, w: &mut Window, cx: &mut Context<Self>) {
        if !self.foreground || self.blocked() {
            return;
        }
        if self.page == Page::Reconnect {
            if let Some(approve) = self.retry_focus.up(e)
                && self.retry_actions[usize::from(approve)].is_focused(w)
            {
                self.answer_retry(approve, w, cx);
                w.prevent_default();
                cx.stop_propagation();
            }
        } else if self.detail_up(e, w, cx) || self.tool_up(e, w, cx) {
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
        let live = self.phase == Phase::Live;
        let closed = self.phase == Phase::Closed;
        let profile = &self.target.profile;
        let status: SharedString = if closed && self.frame.is_some() {
            i18n::fmt!(
                "{} · 只读末屏",
                "{} · Last screen (read-only)",
                self.status()
            )
            .into()
        } else {
            self.status().into()
        };
        let color = if live {
            SUCCESS
        } else if self.connection_issue().is_some() {
            RED
        } else if self.pending_host.is_some() {
            AMBER
        } else {
            SUBTLE
        };
        row()
            .h(px(metrics::CONNECTION))
            .map(smoke_target!(Region("connection")))
            .flex_shrink_0()
            .px(px(10.))
            .gap(px(6.))
            .bg(rgb(PANEL))
            .border_b_1()
            .border_color(rgb(RULE))
            .when(self.production, |s| s.child(production_label()))
            .when(self.split, |s| {
                s.child(
                    div()
                        .text_size(px(metrics::META))
                        .text_color(rgb(ACCENT))
                        .child(format!("#{}", self.id.0)),
                )
            })
            .when_else(
                self.local.is_some(),
                |s| {
                    s.child(icon("terminal", SUBTLE, 14.)).child(
                        div().min_w_0().truncate().child(i18n::fmt!(
                            "本机  ·  {}",
                            "Local  ·  {}",
                            profile.name
                        )),
                    )
                },
                |s| {
                    s.child(
                        row()
                            .id("connection-target")
                            .min_w_0()
                            .gap(px(8.))
                            .h(px(28.))
                            .px(px(4.))
                            .map(smoke_target!(Button("connection-target")))
                            .rounded(px(4.))
                            .hover(|s| s.bg(rgb(HOVER)))
                            .cursor_pointer()
                            .tooltip(hint(i18n::fmt!(
                                "#{} · {} · 查看连接详情",
                                "#{} · {} · Connection details",
                                self.id.0,
                                endpoint::full(profile)
                            )))
                            .font_weight(FontWeight::MEDIUM)
                            .child(icon("server", SUBTLE, 14.))
                            .child(endpoint::inline(profile, false))
                            .when(self.files.tool_focused(Tool::Endpoint), |s| {
                                s.child(decision::ring(metrics::COMPACT_RADIUS, false))
                            })
                            .on_click(self.tool_click(Tool::Endpoint, cx)),
                    )
                },
            )
            .when(!self.split || !live, |s| {
                s.child(
                    row()
                        .gap(px(6.))
                        .flex_shrink_0()
                        .text_size(px(metrics::META))
                        .text_color(rgb(color))
                        .child(status::dot(color))
                        .child(status),
                )
            })
            .child(div().flex_1())
            .when(self.frame.is_some() && (live || closed), |s| {
                s.child(
                    Button::icon("terminal-find", "search")
                        .selected(self.find_open())
                        .on_click(cx.listener(|t, _, w, cx| t.open_find(w, cx)))
                        .tooltip(hint(i18n::t(shortcut::FIND))),
                )
            })
            .when(self.has_files_toggle(), |s| {
                let hidden = self.files.hidden;
                s.child(
                    Button::new("toggle-files", i18n::t("文件"))
                        .glyph("panel")
                        .compact()
                        .ghost()
                        .selected(!hidden)
                        .focused(self.files.tool_focused(Tool::Toggle))
                        .on_click(self.tool_click(Tool::Toggle, cx))
                        .tooltip(hint(if hidden {
                            i18n::t("显示文件面板")
                        } else {
                            i18n::t("收起文件面板")
                        }))
                        .when_some(self.files.badge(), |s, label| {
                            s.child(
                                div()
                                    .text_size(px(metrics::META))
                                    .text_color(rgb(if self.files.attention() {
                                        AMBER
                                    } else {
                                        INFO
                                    }))
                                    .child(label),
                            )
                        }),
                )
            })
            .when(live || closed, |s| {
                s.child(
                    Button::new("reconnect", i18n::t("重连"))
                        .glyph("refresh")
                        .compact()
                        .ghost()
                        .primary(closed)
                        .focused(self.files.tool_focused(Tool::Reconnect))
                        .on_click(self.tool_click(Tool::Reconnect, cx))
                        // Don't let the enclosing terminal steal the editor's
                        // focus before the prompt records where to return.
                        .on_mouse_down(MouseButton::Left, |_, w, _| w.prevent_default()),
                )
            })
            .when(!closed, |s| {
                s.child(status::divider()).child(
                    Button::new(
                        "disconnect",
                        if self.phase == Phase::Connecting {
                            i18n::t("取消")
                        } else {
                            i18n::t("断开")
                        },
                    )
                    .glyph("disconnect")
                    .focused(self.files.tool_focused(Tool::Disconnect))
                    .compact()
                    .ghost()
                    .on_click(self.tool_click(Tool::Disconnect, cx)),
                )
            })
    }

    fn status_details(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let detail = if let Some(r) = self
            .files
            .rows()
            .find(|r| r.attention() || r.stage == Stage::Done(Status::Failed))
        {
            Detail::Transfer(r.id)
        } else if self.files.error.is_some() && self.message.is_none() {
            self.files.directory_detail(true)
        } else {
            Detail::Connection
        };
        self.open_detail(detail, window, cx);
    }

    // A background first login can end before a terminal frame exists.
    // Leave any real scrollback completely visible on subsequent failures.
    pub(crate) fn no_session(&self, cx: &Context<Self>) -> Div {
        col()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .cursor_default()
            .child(
                col()
                    .w_full()
                    .max_w(px(480.))
                    .px(px(24.))
                    .gap(px(12.))
                    .child(
                        row()
                            .gap(px(8.))
                            .text_size(px(metrics::TITLE))
                            .child(icon("disconnect", SUBTLE, 18.))
                            .child(i18n::t("未建立终端会话")),
                    )
                    .child(
                        div()
                            .text_color(rgb(SUBTLE))
                            .truncate()
                            .child(endpoint::full(&self.target.profile)),
                    )
                    .child(
                        Button::new("connection-info", i18n::t("查看连接详情"))
                            .glyph("info")
                            .on_click(self.tool_click(Tool::Endpoint, cx))
                            .self_start(),
                    )
                    .child(
                        div()
                            .text_size(px(metrics::META))
                            .text_color(rgb(MUTED))
                            .child(format!(
                                "{}    {}",
                                i18n::t(shortcut::RECONNECT),
                                i18n::t(shortcut::CLOSE_TAB)
                            )),
                    ),
            )
    }

    fn initial_file_width(&self, retry: bool, window: &Window) -> Pixels {
        if self.initial_files_hidden(retry, window) {
            px(0.)
        } else {
            self.file_panel_width(window)
        }
    }

    pub(super) fn initial_pty_size(&self, retry: bool, window: &Window) -> super::GridSize {
        // Local shells and trusted key logins can open the PTY before the
        // first connecting frame. A single pane fills the window below the
        // tab strip. Split bounds are only available during layout.
        if let Some(size) = self.surface.size {
            return size;
        }
        if !self.split {
            let mut area = window.viewport_size();
            area.width -= self.initial_file_width(retry, window)
                + px(metrics::TERM_LEFT + metrics::TERM_RIGHT);
            area.height -= px(metrics::TABS
                + metrics::CONNECTION
                + metrics::FOOTER
                + 2. * metrics::TERM_VERTICAL);
            if area.width > px(0.) && area.height > px(0.) {
                return self
                    .terminal_geometry(Bounds::new(Point::default(), area), window)
                    .size;
            }
        }
        super::GridSize::new(90, 26)
    }

    fn connecting_pane(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let view = self.connecting_view(cx);
        let Some(attempt) = self.attempt.as_ref() else {
            return view;
        };

        // Measure the live viewport during authentication. SSH reads the latest
        // size before requesting the PTY. Unpainted panes keep their fallback.
        let side = self.initial_file_width(attempt.retry, window);
        let tab = cx.entity();
        view.relative().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let tab = tab.read(cx);
                    if let Some(session) = &tab.session {
                        session.resize(tab.terminal_geometry(bounds, window).size);
                    }
                },
            )
            .absolute()
            .top(px(metrics::TERM_VERTICAL))
            .bottom(px(metrics::FOOTER + metrics::TERM_VERTICAL))
            .left(px(metrics::TERM_LEFT))
            .right(side + px(metrics::TERM_RIGHT)),
        )
    }

    fn footer(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let frame = self.frame.as_ref();
        let dims = frame
            .map(|f| format!("{} × {}", f.size.cols(), f.size.rows()))
            .unwrap_or_default();
        let review = frame.filter(|f| f.offset > 0);
        let mouse =
            self.phase == Phase::Live && frame.is_some_and(|f| f.mode.mouse != Tracking::Off);
        let alt = frame.is_some_and(|f| f.mode.alternate);
        let compact = self.split || window.viewport_size().width < px(metrics::NARROW);
        let keys = self.files.tool_hint();
        let note = self.files.attention_label();
        let (message, color) = if let Some(risk) = note {
            (risk, AMBER)
        } else if let Some(error) = self.message.as_deref() {
            (error, AMBER)
        } else if let Some(error) = self.files.error.as_deref() {
            (error, RED)
        } else if self.phase == Phase::Finishing && self.files.transferring() {
            (i18n::t("终端已退出，正在完成文件传输"), AMBER)
        } else if mouse {
            (i18n::t("远端鼠标已开启    Shift + 拖动选字"), SUBTLE)
        } else {
            (self.surface.notice.as_deref().unwrap_or_default(), SUBTLE)
        };
        row()
            .h(px(metrics::FOOTER))
            .flex_shrink_0()
            .map(smoke_target!(Region("status")))
            .border_t_1()
            .border_color(rgb(RULE))
            .bg(rgb(PANEL))
            .px(px(12.))
            .gap(px(12.))
            .text_color(rgb(SUBTLE))
            .text_size(px(metrics::META))
            .line_height(px(18.))
            .child(
                row()
                    .id("shell-mode")
                    .flex_shrink_0()
                    .gap(px(6.))
                    .tooltip(hint(if compact {
                        shortcut::TERMINAL_COMPACT
                    } else {
                        i18n::t(shortcut::TERMINAL)
                    }))
                    .child(icon("terminal", ACCENT, 14.))
                    .child(if self.phase == Phase::Closed && frame.is_none() {
                        i18n::t("未连接")
                    } else if self.phase == Phase::Closed {
                        i18n::t("只读末屏")
                    } else if alt {
                        i18n::t("备用屏")
                    } else {
                        i18n::t("普通屏")
                    }),
            )
            .when(
                !compact
                    && self.phase == Phase::Live
                    && self.local.is_none()
                    && keys.is_none()
                    && review.is_none(),
                |s| {
                    let metric = self.monitor.as_ref().map(|m| {
                        let data = m.updates.borrow();
                        if data.error.is_some() {
                            return i18n::t("采集异常").to_owned();
                        }
                        let Some(sample) = &data.sample else {
                            return i18n::t("采集中…").to_owned();
                        };
                        if sample.stale(m.interval) {
                            return i18n::t("指标过期").to_owned();
                        }
                        sample
                            .cpu
                            .map_or_else(|| "CPU —".into(), |v| format!("CPU {v:.0}%"))
                    });
                    s.child(
                        row()
                            .id("operations-footer")
                            .gap_1()
                            .cursor_pointer()
                            .text_color(rgb(if metric.is_some() { ACCENT } else { SUBTLE }))
                            .child(icon("activity", ACCENT, 14.))
                            .child(metric.unwrap_or_else(|| i18n::t("运维").to_owned()))
                            .tooltip(hint(i18n::fmt!(
                                "运维中心  {}",
                                "Operations  {}",
                                crate::workspace::bindings::label("operations", cx)
                            )))
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(TabEvent::Operations))),
                    )
                },
            )
            .when_some(review.filter(|_| keys.is_none()), |s, frame| {
                s.child(
                    row()
                        .id("review-bottom")
                        .gap(px(5.))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .text_color(rgb(ACCENT))
                        .child(i18n::fmt!(
                            "回看 {} / {} 行",
                            "History {} / {} lines",
                            frame.offset,
                            frame.history
                        ))
                        .child(icon("down", ACCENT, 14.))
                        .child(i18n::t("回到底部"))
                        .on_click(cx.listener(|ui, _, w, cx| {
                            ui.view_action(ViewAction::Bottom, cx);
                            ui.focus.focus(w, cx);
                        })),
                )
            })
            .child(
                row()
                    .min_w_0()
                    .flex_1()
                    .gap(px(10.))
                    .when(
                        !message.is_empty() && (keys.is_none() || color == AMBER || color == RED),
                        |s| {
                            s.child(
                                row()
                                    .id("status-details")
                                    .min_w_0()
                                    .gap(px(4.))
                                    .cursor_pointer()
                                    .tooltip(hint(message))
                                    .text_color(rgb(color))
                                    .when(color == AMBER || color == RED, |s| {
                                        s.child(icon("alert", color, 14.))
                                    })
                                    .child(div().min_w_0().truncate().child(message.to_owned()))
                                    .on_click(cx.listener(|ui, _, w, cx| ui.status_details(w, cx))),
                            )
                        },
                    )
                    .when_some(
                        self.surface
                            .notice
                            .as_ref()
                            .filter(|n| n.as_str() != message),
                        |s, notice| {
                            s.child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(rgb(SUBTLE))
                                    .child(notice.clone()),
                            )
                        },
                    ),
            )
            .when_some(
                self.signal.as_ref().filter(|_| !compact && keys.is_none()),
                |s, state| {
                    let (msg, color) = if state.running {
                        (i18n::t("命令执行中").to_owned(), INFO)
                    } else if let Some(done) = &state.last {
                        (
                            i18n::fmt!(
                                "退出 {} · {:.2} s",
                                "Exit {} · {:.2} s",
                                done.exit,
                                done.elapsed.as_secs_f64()
                            ),
                            if done.exit == 0 { ACCENT } else { AMBER },
                        )
                    } else {
                        (i18n::t("命令状态未知").to_owned(), MUTED)
                    };
                    s.child(div().text_color(rgb(color)).child(msg))
                },
            )
            .when_some(self.output_log.as_ref(), |s, log| {
                let status = log.status.borrow();
                let (label, color) = if status.error.is_some() {
                    (i18n::t("日志中断"), RED)
                } else if !log.active() {
                    return s;
                } else if log.paused() {
                    (i18n::t("日志暂停"), SUBTLE)
                } else {
                    (i18n::t("记录中"), AMBER)
                };
                s.child(div().text_color(rgb(color)).child(label))
            })
            .when(!compact && keys.is_none(), |s| {
                s.child(self.surface.encoding.name())
            })
            .when_some(keys, |s, keys| {
                s.child(div().text_color(rgb(FOCUS)).flex_shrink_0().child(keys))
            })
            .child(div().flex_shrink_0().font_family(MONO).child(dims))
    }
}

impl Render for Tab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.reconcile_tools();
        self.sync_find(cx);
        let root = col()
            .size_full()
            .when(self.files.navigating() && !self.files.in_dialog(), |s| {
                s.capture_any_mouse_down(cx.listener(|t, _, w, cx| t.exit_tools(w, cx)))
            })
            .track_focus(&self.focus)
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(metrics::BODY))
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::tab_key_up));
        match self.page {
            Page::Reconnect => return root.child(self.retry_view(window, cx)),
            Page::Terminal => {}
        }
        let root = match self.phase {
            Phase::Connecting => root
                .child(self.header(cx))
                .child(self.connecting_pane(window, cx)),
            Phase::Live | Phase::Finishing | Phase::Closed => root
                .child(self.header(cx))
                .when(self.find_open(), |s| s.child(self.find_bar(cx)))
                .child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .child(self.terminal_view(window, cx))
                        .when(!self.files.hidden, |s| s.child(self.files_view(window, cx))),
                )
                .child(self.footer(window, cx)),
        };
        root.when(self.files.in_dialog(), |s| s.child(self.detail_dialog(cx)))
    }
}
