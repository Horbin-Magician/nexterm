//! Keep closing entities alive until their workers have acknowledged shutdown.
//! Only the affected tab can cancel a running ticket. Enter never approves.
use super::{Pane, Workspace};
use crate::{profiles::Navigation, tab::TabId, ui::*};
use gpui::{prelude::*, *};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Confirmation {
    target: Option<TabId>,
    warned: bool,
}

impl Workspace {
    pub(super) fn window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.blocked() || self.profiles.busy {
            return false;
        }
        if self.in_profiles() && self.profiles.modified(cx) {
            self.navigate(Navigation::Quit, window, cx);
        } else if self.tabs.is_empty() {
            self.save_filter(cx);
            return true;
        } else {
            self.quit(window, cx);
        }
        false
    }

    pub(crate) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() {
            self.save_filter(cx);
            window.remove_window();
            return;
        }
        self.request_close(None, window, cx);
    }

    pub(crate) fn request_close(
        &mut self,
        target: Option<TabId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked() {
            return;
        }
        if let Some(id) = target
            && self.tab(id, cx).is_none()
        {
            return;
        }
        let mut ask = target.is_none()
            && (self.tabs.len() > 1 || (!self.in_profiles() && self.profiles.modified(cx)));
        let mut warned = false;
        for tab in &self.tabs {
            let t = tab.read(cx);
            if target.is_some_and(|id| t.id != id) {
                continue;
            }
            if t.blocked() {
                return;
            }
            ask |= t.files.busy();
            warned |= t.files.needs_decision();
        }
        let request = Confirmation { target, warned };
        if ask || warned {
            self.confirmation = Some(request);
            if self.pane == Pane::Terminal
                && let Some(tab) = self.active(cx)
            {
                tab.update(cx, |t, cx| t.set_foreground(false, window, cx));
            }
            self.root_focus.focus(window, cx);
            cx.notify();
        } else {
            self.finish_close(request, window, cx);
        }
    }

    pub(crate) fn answer_close(
        &mut self,
        approve: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(request) = self.confirmation.take() else {
            return;
        };
        if approve {
            let changed = !request.warned
                && self.tabs.iter().any(|t| {
                    let t = t.read(cx);
                    request.target.is_none_or(|id| t.id == id) && t.files.needs_decision()
                });
            if changed {
                self.confirmation = Some(Confirmation {
                    warned: true,
                    ..request
                });
            } else {
                self.finish_close(request, window, cx);
            }
        }
        self.restore(window, cx);
        cx.notify();
    }

    fn finish_close(&mut self, request: Confirmation, window: &mut Window, cx: &mut Context<Self>) {
        if request.target.is_none() {
            self.quitting = true;
            self.root_focus.focus(window, cx);
        }
        for tab in &self.tabs {
            if request.target.is_none_or(|id| tab.read(cx).id == id) {
                tab.update(cx, |t, cx| {
                    t.remove(request.warned && t.files.needs_decision(), cx)
                });
            }
        }
        cx.notify();
    }

    pub(super) fn close_dialog(&self, request: Confirmation, cx: &mut Context<Self>) -> Div {
        let mut jobs = 0;
        let mut committing = false;
        for tab in &self.tabs {
            let t = tab.read(cx);
            if request.target.is_none_or(|id| t.id == id) {
                jobs += t.files.outstanding();
                committing |= t.files.committing();
            }
        }
        let tab = request
            .target
            .and_then(|id| self.tab(id, cx))
            .map(|tab| tab.read(cx));
        let title = if tab.is_some() {
            "关闭此标签？"
        } else {
            "关闭 Nexterm？"
        };
        let subject = if let Some(t) = tab {
            format!(
                "#{}   {}   ·   {}",
                t.id.0,
                t.target.profile.name,
                t.target.profile.address()
            )
        } else {
            format!("共 {} 个标签，将断开所有连接", self.tabs.len())
        };
        let message = if committing {
            "已进入提交阶段的文件将等待确认。其余任务会取消，已提交的文件会保留。".to_owned()
        } else if jobs > 0 {
            format!("将取消 {jobs} 个传输或排队任务，并等待临时文件清理。已完成的文件会保留。")
        } else {
            "关闭后无法恢复终端回看和传输记录。".to_owned()
        };
        let label = if committing {
            "等待提交并关闭"
        } else if jobs > 0 {
            "取消传输并关闭"
        } else {
            "确认关闭"
        };
        col()
            .absolute()
            .inset_0()
            .items_center()
            .justify_center()
            .occlude()
            .bg(rgba(CLOSE_SCRIM))
            .cursor_default()
            .child(
                col()
                    .w(px(456.))
                    .p(px(24.))
                    .gap(px(14.))
                    .rounded(px(12.))
                    .border_1()
                    .border_color(rgb(RULE))
                    .bg(rgb(PANEL))
                    .child(
                        row().gap(px(9.)).child(icon("alert", AMBER, 20.)).child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(18.))
                                .child(title),
                        ),
                    )
                    .child(
                        div()
                            .truncate()
                            .px(px(12.))
                            .py(px(10.))
                            .rounded(px(6.))
                            .bg(rgb(BG))
                            .child(subject),
                    )
                    .child(div().text_color(rgb(SUBTLE)).child(message))
                    .when(
                        request.target.is_none()
                            && !self.in_profiles()
                            && self.profiles.modified(cx),
                        |s| {
                            s.child(
                                div()
                                    .text_color(rgb(AMBER))
                                    .child("尚未保存的会话设置将丢失。"),
                            )
                        },
                    )
                    .when(request.warned, |s| {
                        s.child(div().text_color(rgb(AMBER)).child(
                            "还有待处理的文件任务。关闭将丢失核对路径或同名选择，建议先返回处理。",
                        ))
                    })
                    .child(
                        row()
                            .justify_end()
                            .gap(px(9.))
                            .child(button("return-from-close", "back", "返回", false).on_click(
                                cx.listener(|ui, _, w, cx| ui.answer_close(false, w, cx)),
                            ))
                            .child(
                                Button::new("approve-close", label)
                                    .glyph("close")
                                    .danger()
                                    .on_click(
                                        cx.listener(|ui, _, w, cx| ui.answer_close(true, w, cx)),
                                    ),
                            ),
                    ),
            )
    }
}
