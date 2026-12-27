//! Keep closing entities alive until their workers have acknowledged shutdown.
//! Only the affected tab can cancel a running ticket. Enter never approves.
use super::{Pane, Workspace, queue::Key};
use crate::{profiles::Navigation, tab::TabId, ui::*};
use gpui::{prelude::*, *};

pub(crate) struct Confirmation {
    target: Option<Vec<TabId>>,
    warned: Vec<Key>,
    pub(super) focus: DecisionFocus,
    desktop_quit: Option<std::rc::Rc<std::cell::Cell<bool>>>,
}

impl Workspace {
    // A warning for one file cannot authorize losing another tab's report.
    fn close_risks(&self, target: Option<&[TabId]>, cx: &App) -> Vec<Key> {
        self.tabs
            .iter()
            .filter_map(|tab| {
                let t = tab.read(cx);
                if target.is_some_and(|ids| !ids.contains(&t.id)) || !t.files.needs_decision() {
                    return None;
                }
                Some(Key {
                    tab: t.id,
                    generation: t.generation,
                    job: t.files.report.as_ref()?.id,
                })
            })
            .collect()
    }

    pub(crate) fn desktop_quit(
        &mut self,
        once: std::rc::Rc<std::cell::Cell<bool>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.profiles.pending.is_some() || self.profiles.busy || self.blocked() {
            return;
        }
        if !self.tabs.is_empty() && !(self.in_profiles() && self.profiles.modified(cx)) {
            self.close_panes(None, Some(once), w, cx);
        } else if self.window_close(w, cx) {
            w.remove_window()
        }
    }

    pub(super) fn window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.blocked() || self.profiles.busy {
            return false;
        }
        if self.in_profiles() && self.profiles.modified(cx) {
            self.navigate(Navigation::Quit, window, cx);
        } else if self.tabs.is_empty() && !self.ops.busy() {
            self.save_filter(cx);
            return true;
        } else {
            self.quit(window, cx);
        }
        false
    }

    pub(crate) fn quit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.is_empty() && !self.ops.busy() {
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
        self.close_panes(target.map(|id| vec![id]), None, window, cx);
    }

    pub(super) fn close_group(&mut self, id: TabId, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = self.groups.iter().find(|g| g.tree.contains(id)) {
            self.close_panes(Some(group.tree.ids()), None, w, cx);
        }
    }

    fn close_panes(
        &mut self,
        target: Option<Vec<TabId>>,
        desktop_quit: Option<std::rc::Rc<std::cell::Cell<bool>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked()
            || target.as_ref().is_some_and(|ids| {
                ids.is_empty() || ids.iter().any(|id| self.tab(*id, cx).is_none())
            })
        {
            return;
        }
        let mut ask = desktop_quit.is_some()
            || self.ops.risk(target.as_deref())
            || target.as_ref().is_some_and(|ids| ids.len() > 1)
            || target.is_none()
                && (self.tabs.len() > 1 || (!self.in_profiles() && self.profiles.modified(cx)));
        for tab in &self.tabs {
            let t = tab.read(cx);
            if target.as_ref().is_some_and(|ids| !ids.contains(&t.id)) {
                continue;
            }
            if t.blocked() {
                return;
            }
            ask |= t.files.busy();
        }
        let request = Confirmation {
            desktop_quit,
            warned: self.close_risks(target.as_deref(), cx),
            target,
            focus: DecisionFocus::default(),
        };
        if ask || !request.warned.is_empty() {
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
            let current = self.close_risks(request.target.as_deref(), cx);
            if current.iter().any(|key| !request.warned.contains(key)) {
                self.confirmation = Some(Confirmation {
                    warned: current,
                    focus: DecisionFocus::default(),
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
            // A coordinated Quit captures the entire desktop once, before
            // the first approved window drops its panes. Closing a single
            // window should not re-open it on the next launch.
            if request
                .desktop_quit
                .as_ref()
                .is_none_or(|once| !once.replace(true))
            {
                self.remember_layout(window, cx, request.desktop_quit.is_none());
            }
            self.ops.stop();
            self.quitting = true;
            self.root_focus.focus(window, cx);
        }
        for tab in &self.tabs {
            if request
                .target
                .as_ref()
                .is_none_or(|ids| ids.contains(&tab.read(cx).id))
            {
                tab.update(cx, |t, cx| {
                    let acknowledged = request.warned.iter().any(|key| {
                        key.tab == t.id
                            && key.generation == t.generation
                            && t.files.report.as_ref().is_some_and(|r| r.id == key.job)
                    });
                    t.remove(acknowledged && t.files.needs_decision(), cx)
                });
            }
        }
        self.finish_when_idle(window, cx);
        cx.notify();
    }

    pub(super) fn close_dialog(&self, request: &Confirmation, cx: &mut Context<Self>) -> Div {
        let mut jobs = 0;
        let mut committing = false;
        for tab in &self.tabs {
            let t = tab.read(cx);
            if request
                .target
                .as_ref()
                .is_none_or(|ids| ids.contains(&t.id))
            {
                jobs += t.files.outstanding();
                committing |= t.files.committing();
            }
        }
        let title = match request.target.as_deref() {
            Some([_]) => i18n::t("关闭当前窗格？").to_owned(),
            Some(ids) => i18n::fmt!(
                "关闭此标签中的 {} 个窗格？",
                "Close all {} panes in this tab?",
                ids.len()
            ),
            None => i18n::fmt!(
                "关闭本窗口中的全部 {} 个窗格？",
                "Close all {} panes in this window?",
                self.tabs.len()
            ),
        };
        let mut details = request.focus.body("close-details");
        for tab in &self.tabs {
            let t = tab.read(cx);
            if request
                .target
                .as_ref()
                .is_some_and(|ids| !ids.contains(&t.id))
            {
                continue;
            }
            let count = t.files.outstanding();
            let mut target = endpoint::target(t.id, &t.target.profile);
            if count > 0 {
                target = target.child(div().text_color(rgb(SUBTLE)).child(i18n::fmt!(
                    "{count} 个传输或排队任务",
                    "{count} active or queued transfers"
                )));
            }
            if t.files.needs_decision()
                && let Some(r) = &t.files.report
            {
                let state = crate::files::Stage::Done(r.status).present(
                    &r.operation,
                    None,
                    r.cleanup.is_some(),
                );
                target = target
                    .child(div().text_color(rgb(AMBER)).child(format!(
                        "{} · {}",
                        state.title,
                        crate::files::destination(&r.operation)
                    )))
                    .when_some(r.cleanup.as_ref(), |s, path| {
                        s.child(
                            div()
                                .text_color(rgb(AMBER))
                                .child(i18n::fmt!("临时文件  {path}", "Temporary file  {path}")),
                        )
                    });
            }
            details = details.child(target);
        }
        if self.ops.risk(request.target.as_deref()) {
            details=details.child(div().text_color(rgb(AMBER)).child(if request.target.is_none(){
                i18n::t("关闭窗口将停止独立隧道、取消排队任务并请求停止运行项。远程进程可能仍在运行。")
            }else{i18n::t("批量任务仍在使用此连接。关闭后部分任务结果可能未知。")}));
        }
        let message = if committing {
            i18n::t("已进入提交阶段的文件将等待确认。其余任务会取消，已提交的文件会保留。")
                .to_owned()
        } else if jobs > 0 {
            i18n::fmt!(
                "将取消 {jobs} 个传输或排队任务，并等待临时文件清理。已完成的文件会保留。",
                "Cancel {jobs} active or queued transfers and wait for cleanup. Completed files stay intact."
            )
        } else {
            i18n::t("关闭后无法恢复终端回看和传输记录。").to_owned()
        };
        let label = if committing {
            i18n::t("等待提交并关闭")
        } else if jobs > 0 {
            i18n::t("取消传输并关闭")
        } else {
            i18n::t("确认关闭")
        };
        let actions = decision::actions()
            .child(
                Button::new("return-from-close", i18n::t("返回"))
                    .glyph("back")
                    .focused(request.focus.selected(false))
                    .on_click(cx.listener(|ui, _, w, cx| ui.answer_close(false, w, cx))),
            )
            .child(
                Button::new("approve-close", label)
                    .glyph("close")
                    .danger()
                    .focused(request.focus.selected(true))
                    .on_click(cx.listener(|ui, _, w, cx| ui.answer_close(true, w, cx))),
            );
        decision::overlay(CLOSE_SCRIM).child(
            decision::panel("close-title", 456., "alert", AMBER, title)
                .child(div().flex_shrink_0().text_color(rgb(SUBTLE)).child(message))
                .when(
                    request.target.is_none() && !self.in_profiles() && self.profiles.modified(cx),
                    |s| {
                        s.child(
                            div()
                                .flex_shrink_0()
                                .text_color(rgb(AMBER))
                                .child(i18n::t("尚未保存的会话设置将丢失。")),
                        )
                    },
                )
                .when(!request.warned.is_empty(), |s| {
                    s.child(
                        div()
                            .flex_shrink_0()
                            .text_color(rgb(AMBER))
                            .child(i18n::t("关闭将丢失核对路径或同名选择，建议先返回处理。")),
                    )
                })
                .child(details)
                .child(decision::help())
                .child(actions),
        )
    }
}
