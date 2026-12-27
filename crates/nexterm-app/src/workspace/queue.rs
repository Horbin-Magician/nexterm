//! The global view is indexed by tab identity, connection generation and
//! job ID. Labels, file paths and list positions never route an action.
use super::Workspace;
use crate::{
    files::{self, JobId, Row, Stage, Status, hint},
    tab::{Page, Phase, TabId},
    ui::*,
};
use gpui::{prelude::*, *};
use nexterm_session::Operation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Key {
    pub tab: TabId,
    pub generation: u64,
    pub job: JobId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Cancel,
    Retry,
    Visit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Filter {
    All,
    Active,
    Waiting,
    Attention,
    Finished,
}

fn category(r: &Row<'_>) -> Filter {
    if r.attention() || r.stage == Stage::Done(Status::Failed) {
        Filter::Attention
    } else if r.stage == Stage::Waiting {
        Filter::Waiting
    } else if r.finished() {
        Filter::Finished
    } else {
        Filter::Active
    }
}

fn status(r: &Row<'_>) -> (&'static str, u32) {
    if r.cleanup {
        return ("待核对", AMBER);
    }
    match r.stage {
        Stage::Running => ("传输中", ACCENT),
        Stage::Cancelling => ("正在取消", AMBER),
        Stage::Committing => ("正在提交", ACCENT),
        Stage::Waiting => ("等待中", SUBTLE),
        Stage::Done(s) => match s {
            Status::Success => ("已完成", ACCENT),
            Status::Conflict => ("同名冲突", AMBER),
            Status::Review => ("提交待核对", AMBER),
            Status::Failed => ("传输失败", RED),
            Status::Cancelled => ("已取消", SUBTLE),
            Status::Skipped => ("已跳过", SUBTLE),
        },
    }
}

impl Workspace {
    pub(crate) fn queue_action(
        &mut self,
        key: Key,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked() {
            return;
        }
        let Some(tab) = self.tab(key.tab, cx).cloned() else {
            return;
        };
        let t = tab.read(cx);
        if t.generation != key.generation
            || t.blocked()
            || !t.files.rows().any(|row| row.id == key.job)
        {
            return;
        }
        match action {
            Action::Visit => {
                self.select_tab(key.tab, w, cx);
                tab.update(cx, |t, cx| {
                    if t.page == Page::Reconnect {
                        t.show_terminal(w, cx);
                    }
                    t.files.hidden = false;
                    cx.notify();
                });
            }
            _ => tab.update(cx, |t, cx| {
                match action {
                    Action::Cancel => {
                        t.files.cancel_job(key.job);
                    }
                    Action::Retry => {
                        t.retry_job(key.job);
                    }
                    Action::Visit => unreachable!(),
                }
                cx.notify();
            }),
        }
        cx.notify();
    }

    fn queue_row(&self, key: Key, compact: bool, cx: &Context<Self>) -> Stateful<Div> {
        let item = row()
            .id(("queue-row", key.job.0))
            .w_full()
            .h(px(76.))
            .px(px(16.))
            .gap(px(if compact { 10. } else { 18. }))
            .border_b_1()
            .border_color(rgb(RULE))
            .hover(|s| s.bg(rgb(0x19212d)));
        let Some(t) = self.tab(key.tab, cx).map(|tab| tab.read(cx)) else {
            return item;
        };
        if t.generation != key.generation {
            return item;
        }
        let Some(r) = t.files.rows().find(|r| r.id == key.job) else {
            return item;
        };
        let profile = &t.target.profile;
        let (label, color) = status(&r);
        let (symbol, direction, source) = match r.operation {
            Operation::Upload { local, .. } => ("upload", "上传", local.display().to_string()),
            Operation::Download { remote, .. } => ("download", "下载", remote.clone()),
            Operation::List(_) => return item,
        };
        let target = files::destination(r.operation);
        let remote_label = match r.operation {
            Operation::Download { remote, .. } => format!("下载自  {remote}"),
            _ => format!("上传至  {target}"),
        };
        let details = format!("{direction}    {source}  →  {target}");
        let amount = if let Some(total) = r.total {
            format!("{} / {}", files::readable(r.bytes), files::readable(total))
        } else if r.stage == Stage::Done(Status::Success) {
            files::readable(r.bytes)
        } else {
            r.detail.to_string()
        };
        let action = match r.stage {
            Stage::Waiting | Stage::Running => Some((Action::Cancel, "取消", "close")),
            _ if r.retryable() && t.can_queue_retry() => Some((Action::Retry, "重试", "refresh")),
            _ if r.attention() || (r.retryable() && t.phase == Phase::Closed) => Some((
                Action::Visit,
                if t.phase == Phase::Closed {
                    "查看"
                } else {
                    "处理"
                },
                "arrow",
            )),
            _ => None,
        };
        let file = row()
            .gap(px(10.))
            .flex_1()
            .min_w_0()
            .child(
                row()
                    .size(px(32.))
                    .rounded(px(8.))
                    .flex_shrink_0()
                    .bg(rgb(0x202e3d))
                    .justify_center()
                    .child(icon(
                        symbol,
                        if symbol == "upload" { 0x91bdf9 } else { ACCENT },
                        17.,
                    )),
            )
            .child(
                col()
                    .gap(px(4.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(files::name(r.operation).to_owned()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(rgb(SUBTLE))
                            .child(remote_label),
                    ),
            );
        let owner = col()
            .id(("queue-owner", key.job.0))
            .map(smoke_target!(QueueOwner(key)))
            .gap(px(4.))
            .w(px(if compact { 145. } else { 200. }))
            .min_w_0()
            .cursor_pointer()
            .tooltip(hint(format!(
                "进入 #{}   {}   ·   {}",
                t.id.0,
                profile.name,
                profile.address()
            )))
            .child(
                row()
                    .gap(px(6.))
                    .child(
                        div()
                            .text_color(rgb(ACCENT))
                            .text_size(px(12.))
                            .child(format!("#{}", t.id.0)),
                    )
                    .child(div().truncate().flex_1().child(profile.name.clone()))
                    .child(icon("chevron", MUTED, 13.)),
            )
            .child(
                div()
                    .truncate()
                    .text_color(rgb(SUBTLE))
                    .text_size(px(12.))
                    .child(profile.address()),
            )
            .on_click(cx.listener(move |ui, _, w, cx| ui.queue_action(key, Action::Visit, w, cx)));
        let progress = col()
            .w(px(if compact { 172. } else { 236. }))
            .min_w_0()
            .gap(px(4.))
            .child(
                row()
                    .gap(px(8.))
                    .justify_between()
                    .child(div().text_color(rgb(color)).child(label))
                    .when_some(r.percent, |s, n| {
                        s.child(
                            div()
                                .text_size(px(12.))
                                .text_color(rgb(color))
                                .child(format!("{n}%")),
                        )
                    }),
            )
            .when_some(r.percent.filter(|_| !r.finished()), |s, n| {
                s.child(
                    div().w_full().h(px(4.)).rounded_full().bg(rgb(RULE)).child(
                        div()
                            .w(relative(n as f32 / 100.))
                            .h_full()
                            .bg(rgb(color))
                            .rounded_full(),
                    ),
                )
            })
            .child(
                div()
                    .truncate()
                    .text_color(rgb(SUBTLE))
                    .text_size(px(11.))
                    .child(amount),
            );
        let button = row().w(px(72.)).justify_end().when_some(
            action.filter(|_| !t.blocked()),
            |s, (act, text, glyph)| {
                s.child(
                    row()
                        .id(("queue-action", key.job.0))
                        .map(smoke_target!(QueueAction(key, act)))
                        .gap(px(5.))
                        .h(px(30.))
                        .px(px(10.))
                        .rounded(px(6.))
                        .bg(rgb(RAISED))
                        .hover(|s| s.bg(rgb(0x334155)))
                        .cursor_pointer()
                        .child(icon(glyph, TEXT, 14.))
                        .child(text)
                        .on_click(
                            cx.listener(move |ui, _, w, cx| ui.queue_action(key, act, w, cx)),
                        ),
                )
            },
        );
        item.tooltip(hint(if r.detail.is_empty() {
            details
        } else {
            format!("{details}   ·   {}", r.detail)
        }))
        .child(file)
        .child(owner)
        .child(progress)
        .child(button)
    }

    pub(super) fn queue_view(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let compact = w.viewport_size().width < px(950.);
        let mut rows = Vec::new();
        let (mut active, mut waiting, mut decisions, mut finished, mut clear) = (0, 0, 0, 0, 0);
        for tab in &self.tabs {
            let t = tab.read(cx);
            for r in t.files.rows() {
                let group = category(&r);
                if r.finished() {
                    clear += 1;
                }
                let rank = match group {
                    Filter::Attention => {
                        decisions += 1;
                        0
                    }
                    Filter::Active => {
                        active += 1;
                        1
                    }
                    Filter::Waiting => {
                        waiting += 1;
                        2
                    }
                    _ => {
                        finished += 1;
                        3
                    }
                };
                if self.filter == Filter::All || self.filter == group {
                    rows.push((
                        rank,
                        Key {
                            tab: t.id,
                            generation: t.generation,
                            job: r.id,
                        },
                    ));
                }
            }
        }
        rows.sort_unstable_by_key(|(rank, k)| {
            (
                *rank,
                if *rank == 3 {
                    u64::MAX - k.job.0
                } else {
                    k.job.0
                },
            )
        });
        let total = active + waiting + decisions + finished;
        let title = row()
            .h(px(48.))
            .gap(px(11.))
            .flex_shrink_0()
            .child(icon("queue", ACCENT, 21.))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("传输队列"),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(12.))
                    .text_color(rgb(SUBTLE))
                    .child(format!("{} 个标签", self.tabs.len())),
            )
            .when(clear > 0, |s| {
                s.child(
                    button("clear-history", "trash", "清除记录", false)
                        .h(px(31.))
                        .tooltip(hint(
                            "清除成功、失败、取消和跳过的记录，保留待核对和同名冲突",
                        ))
                        .on_click(cx.listener(|ui, _, _, cx| {
                            if ui.blocked() {
                                return;
                            }
                            for tab in &ui.tabs {
                                tab.update(cx, |t, cx| {
                                    t.files.clear_finished();
                                    cx.notify();
                                });
                            }
                            cx.notify();
                        })),
                )
            })
            .child(
                button("close-queue", "back", "返回", false)
                    .h(px(31.))
                    .on_click(cx.listener(|ui, _, w, cx| ui.toggle_queue(w, cx))),
            );
        let mut filter = row().h(px(45.)).flex_shrink_0().gap(px(6.));
        for (kind, name, n) in [
            (Filter::All, "全部", total),
            (Filter::Active, "传输中", active),
            (Filter::Waiting, "等待中", waiting),
            (Filter::Attention, "待处理", decisions),
            (Filter::Finished, "已结束", finished),
        ] {
            filter = filter.child(
                row()
                    .id(name)
                    .when(kind == Filter::Attention, smoke_target!(AttentionFilter))
                    .px(px(12.))
                    .gap(px(8.))
                    .rounded(px(6.))
                    .h(px(30.))
                    .cursor_pointer()
                    .text_color(rgb(SUBTLE))
                    .when_else(
                        self.filter == kind,
                        |s| s.bg(rgb(0x203b3c)).text_color(rgb(ACCENT)),
                        |s| s.hover(|s| s.bg(rgb(RAISED))),
                    )
                    .child(name)
                    .child(div().text_size(px(12.)).child(n.to_string()))
                    .on_click(cx.listener(move |ui, _, _, cx| {
                        ui.filter = kind;
                        ui.queue_scroll.scroll_to_item(0, ScrollStrategy::Top);
                        cx.notify();
                    })),
            );
        }
        let heading = row()
            .px(px(16.))
            .gap(px(if compact { 10. } else { 18. }))
            .h(px(38.))
            .flex_shrink_0()
            .text_color(rgb(SUBTLE))
            .text_size(px(12.))
            .bg(rgb(0x1b2430))
            .child(div().flex_1().child("文件与远程路径"))
            .child(
                div()
                    .w(px(if compact { 145. } else { 200. }))
                    .child("所属标签与主机"),
            )
            .child(
                div()
                    .w(px(if compact { 172. } else { 236. }))
                    .child("状态与进度"),
            )
            .child(row().justify_end().w(px(72.)).child("操作"));
        let body = col()
            .flex_1()
            .min_h_0()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(RULE))
            .rounded(px(9.))
            .overflow_hidden()
            .child(heading);
        let body = if rows.is_empty() {
            body.child(
                col()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .gap(px(12.))
                    .text_color(rgb(SUBTLE))
                    .child(icon("queue", MUTED, 26.))
                    .child(if total == 0 {
                        "还没有文件传输"
                    } else {
                        "没有符合条件的任务"
                    }),
            )
        } else {
            body.child(
                uniform_list(
                    "queue-list",
                    rows.len(),
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|i| this.queue_row(rows[i].1, compact, cx))
                            .collect()
                    }),
                )
                .track_scroll(&self.queue_scroll)
                .flex_1()
                .min_h_0(),
            )
        };
        col()
            .size_full()
            .px(px(if compact { 18. } else { 30. }))
            .py(px(18.))
            .gap(px(9.))
            .child(title)
            .child(filter)
            .child(body)
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .child("点击主机返回所属标签    ·    同一标签内依次传输    ·    Esc 返回"),
            )
    }
}
