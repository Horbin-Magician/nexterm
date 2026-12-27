//! Local details belong to one tab. Re-read the row on every action instead
//! of caching an operation, file path or transfer ticket in the dialog.
use super::{Explorer, JobId, Status};
use crate::{
    tab::{Page, Tab},
    ui::*,
};
use gpui::{prelude::*, *};

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Detail {
    Connection,
    Directory(Option<u64>),
    FailedDirectory(u64),
    Entry(u64, usize),
    Transfer(JobId),
    Abandon(JobId),
}

pub(super) struct Dialog {
    generation: u64,
    kind: Detail,
    focus: DecisionFocus,
}

impl Explorer {
    pub(crate) fn directory_detail(&self, error: bool) -> Detail {
        if error && self.history.failed.is_some() {
            Detail::FailedDirectory(self.history.latest_request)
        } else {
            Detail::Directory(self.directory.as_ref().map(|dir| dir.id))
        }
    }

    fn directory_path(&self, kind: Detail) -> Option<&str> {
        match kind {
            Detail::FailedDirectory(id) if id == self.history.latest_request => self
                .history
                .failed
                .as_ref()
                .map(|route| route.path.as_str()),
            Detail::Directory(Some(id)) => self
                .directory
                .as_ref()
                .filter(|d| d.id == id)
                .map(|d| d.path.as_str()),
            _ => None,
        }
    }

    fn entry_path(&self, id: u64, index: usize) -> Option<String> {
        let dir = self.directory.as_ref().filter(|d| d.id == id)?;
        nexterm_session::remote_child(&dir.path, &dir.entries.get(index)?.name).ok()
    }
    pub(crate) fn in_dialog(&self) -> bool {
        self.dialog.is_some()
    }

    pub(crate) fn close_details(&mut self) {
        self.dialog = None;
    }

    pub(crate) fn blur_details(&mut self) {
        if let Some(d) = &mut self.dialog {
            d.focus = DecisionFocus::default();
        }
    }

    fn unresolved(&self, id: JobId) -> bool {
        self.report
            .as_ref()
            .is_some_and(|r| r.id == id && matches!(r.status, Status::Review | Status::Paused))
            && self.observed_target().is_none()
    }
}

impl Tab {
    pub(crate) fn open_detail(&mut self, kind: Detail, w: &mut Window, cx: &mut Context<Self>) {
        if !self.foreground || self.blocked() || self.page != Page::Terminal {
            return;
        }
        self.surface.reset_input();
        self.files.dialog = Some(Dialog {
            generation: self.generation,
            kind,
            focus: DecisionFocus::default(),
        });
        self.focus.focus(w, cx);
        cx.notify();
    }

    pub(super) fn resolve_report(
        &mut self,
        id: JobId,
        generation: u64,
        observation: Option<bool>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.generation != generation
            || !self.foreground
            || !self.browse_available()
            || self.files.observed_target() != observation
            || self
                .files
                .report
                .as_ref()
                .is_none_or(|r| r.id != id || !r.needs_decision())
        {
            return;
        }
        if self.files.unresolved(id) {
            self.open_detail(Detail::Abandon(id), w, cx);
        } else {
            self.dismiss_report();
            cx.notify();
        }
    }

    fn answer_detail(&mut self, approve: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.files.dialog.take() else {
            return;
        };
        if !self.foreground || self.generation != d.generation || self.blocked() {
            return;
        }
        let mut copied = None;
        if approve {
            match d.kind {
                Detail::Connection => copied = Some(endpoint::full(&self.target.profile)),
                Detail::Abandon(id) if self.files.unresolved(id) && self.browse_available() => {
                    self.dismiss_report()
                }
                Detail::Transfer(id) => {
                    copied = self.files.rows().find(|r| r.id == id).map(|r| r.paths())
                }
                Detail::Entry(id, index) => copied = self.files.entry_path(id, index),
                Detail::Directory(_) | Detail::FailedDirectory(_) => {
                    copied = self.files.directory_path(d.kind).map(str::to_owned);
                }
                _ => {}
            }
        }
        if let Some(paths) = copied {
            self.copy_local(
                paths,
                if d.kind == Detail::Connection {
                    i18n::t("已复制连接地址")
                } else {
                    i18n::t("已复制路径")
                },
                cx,
            );
        }
        if !self.files.navigating()
            && !self.files.hidden
            && let Some(field) = self.files.editor_focus(cx)
        {
            field.focus(w, cx);
        } else {
            self.focus.focus(w, cx);
        }
        cx.notify();
    }

    pub(crate) fn detail_down(
        &mut self,
        e: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(d) = &mut self.files.dialog else {
            return false;
        };
        if let Some(approve) = d.focus.down(e) {
            self.answer_detail(approve, w, cx);
        } else {
            cx.notify();
        }
        true
    }

    pub(crate) fn detail_up(
        &mut self,
        e: &KeyUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(d) = &mut self.files.dialog else {
            return false;
        };
        if let Some(approve) = d.focus.up(e) {
            self.answer_detail(approve, w, cx);
        }
        true
    }

    pub(crate) fn detail_dialog(&self, cx: &mut Context<Self>) -> Div {
        let Some(d) = &self.files.dialog else {
            return div();
        };
        let mut details = d
            .focus
            .body("file-details")
            .child(endpoint::target(self.id, &self.target.profile));
        let (title, action, enabled) = match d.kind {
            Detail::Connection => {
                details = details
                    .child(div().child(self.status()))
                    .when_some(self.message.clone(), |s, text| {
                        s.child(div().text_color(rgb(AMBER)).child(text))
                    })
                    .when_some(self.files.attention_label(), |s, text| {
                        s.child(div().text_color(rgb(AMBER)).child(text))
                    })
                    .child(
                        div()
                            .text_size(px(metrics::META))
                            .text_color(rgb(SUBTLE))
                            .child(i18n::t(shortcut::TERMINAL)),
                    );
                (i18n::t("连接详情"), i18n::t("复制地址"), true)
            }
            Detail::Directory(_) | Detail::FailedDirectory(_) => {
                let failed = matches!(d.kind, Detail::FailedDirectory(_));
                let path = self.files.directory_path(d.kind);
                if let Some(dir) = &self.files.directory {
                    details = details.child(div().child(i18n::fmt!(
                        "当前目录  {}",
                        "Current folder  {}",
                        dir.path
                    )));
                }
                if let Some(route) = &self.files.history.failed {
                    details = details.child(div().child(i18n::fmt!(
                        "请求目录  {}",
                        "Requested folder  {}",
                        route.path
                    )));
                }
                details = details.when_some(self.files.error.clone(), |s, error| {
                    s.child(div().text_color(rgb(RED)).child(error))
                });
                if failed {
                    (
                        i18n::t("读取目录失败"),
                        i18n::t("复制请求路径"),
                        path.is_some(),
                    )
                } else {
                    (i18n::t("远程目录"), i18n::t("复制当前路径"), path.is_some())
                }
            }
            Detail::Entry(id, index) => {
                let path = self.files.entry_path(id, index);
                let enabled = path.is_some();
                details = details.children(path.map(|path| div().font_family(MONO).child(path)));
                (i18n::t("远程条目"), i18n::t("复制路径"), enabled)
            }
            Detail::Transfer(id) | Detail::Abandon(id) => {
                if let Some(row) = self.files.rows().find(|r| r.id == id) {
                    let state = row
                        .stage
                        .present(row.operation, row.total, row.cleanup.is_some());
                    details = details.child(row.details());
                    if d.kind == Detail::Abandon(id) {
                        (
                            if row.stage == super::Stage::Done(Status::Paused) {
                                i18n::t("放弃续传？")
                            } else {
                                i18n::t("放弃核对记录？")
                            },
                            i18n::t("放弃记录"),
                            self.files.unresolved(id) && self.browse_available(),
                        )
                    } else {
                        (state.title, i18n::t("复制路径"), true)
                    }
                } else {
                    (i18n::t("任务状态已更新"), i18n::t("复制路径"), false)
                }
            }
        };
        let discard = matches!(d.kind, Detail::Abandon(_));
        let primary = if discard {
            Button::new("abandon-report", action).danger()
        } else {
            Button::new("copy-paths", action).glyph("copy")
        };
        let actions = decision::actions()
            .child(
                Button::new("close-details", i18n::t("返回"))
                    .focused(d.focus.selected(false))
                    .on_click(cx.listener(|ui, _, w, cx| ui.answer_detail(false, w, cx))),
            )
            .child(
                primary
                    .focused(d.focus.selected(true))
                    .disabled_when(!enabled, i18n::t("状态已改变，请返回重新查看"))
                    .on_click(cx.listener(|ui, _, w, cx| ui.answer_detail(true, w, cx))),
            );
        decision::overlay(CLOSE_SCRIM).child(
            decision::panel("detail-title", 520., if discard { "alert" } else if d.kind == Detail::Connection { "server" } else { "file" }, if discard { AMBER } else { SUBTLE }, title)
                .when(discard, |s| s.child(div().flex_shrink_0().text_color(rgb(AMBER)).child(
                    if self.files.checkpoint.is_some(){i18n::t("将移除本次续传记录。已确认归属的本地临时文件会被清理，远端临时文件需要手动核对。")}else{i18n::t("尚未确认目标是否已写入。放弃后将移除本条核对记录并继续排队任务，不会删除文件或重试。")})))
                .child(details)
                .when(!enabled, |s| s.child(div().text_color(rgb(AMBER)).child(i18n::t("状态已变化，请返回重新核对。"))))
                .child(decision::help()).child(actions))
    }
}
