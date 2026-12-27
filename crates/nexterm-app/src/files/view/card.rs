use gpui::{prelude::*, *};
use nexterm_session::{Collision, Operation};

use super::hint;
use crate::{
    files::{
        Status,
        editor::Edit,
        transfer::{Job, Report, destination, name, readable, remote_dir},
    },
    tab::Tab,
    ui::*,
};

fn action(id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
    row()
        .id(id)
        .map(smoke_target!(Button(id)))
        .h(px(29.))
        .px(px(11.))
        .rounded(px(6.))
        .justify_center()
        .text_color(rgb(if primary { INK } else { TEXT }))
        .bg(rgb(if primary { ACCENT } else { RAISED }))
        .cursor_pointer()
        .font_weight(FontWeight::MEDIUM)
        .hover(move |s| s.bg(rgb(if primary { 0x9af3db } else { 0x303d4f })))
        .child(label)
}

fn heading(op: &Operation, title: &'static str, color: u32) -> Div {
    let glyph = if matches!(op, Operation::Upload { .. }) {
        "upload"
    } else {
        "download"
    };
    row()
        .gap(px(7.))
        .h(px(22.))
        .child(icon(glyph, color, 15.))
        .child(
            div()
                .text_color(rgb(color))
                .font_weight(FontWeight::MEDIUM)
                .child(title),
        )
        .child(
            div()
                .id("transfer-name")
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .tooltip(hint(destination(op)))
                .child(name(op).to_owned()),
        )
}

impl Tab {
    fn active_card(&self, card: Div, job: &Job, cx: &mut Context<Self>) -> Div {
        let upload = matches!(job.operation, Operation::Upload { .. });
        let id = job.id;
        let cancelling = job.ticket.is_cancelled() && !job.committing();
        let label = if job.committing() {
            "正在提交"
        } else if cancelling {
            "正在取消"
        } else if job.total.is_none() {
            "正在检查"
        } else if upload {
            "正在上传"
        } else {
            "正在下载"
        };
        let color = if cancelling { AMBER } else { ACCENT };
        let amount = job.total.map_or_else(
            || "正在准备文件…".to_string(),
            |n| format!("{} / {}", readable(job.bytes), readable(n)),
        );
        let path = destination(&job.operation);
        let percent = job.percent();
        card.child(heading(&job.operation, label, color))
            .child(
                div()
                    .id("active-destination")
                    .truncate()
                    .text_color(rgb(MUTED))
                    .tooltip(hint(path.clone()))
                    .child(format!("目标  {path}")),
            )
            .child(
                row()
                    .justify_between()
                    .text_color(rgb(SUBTLE))
                    .child(amount)
                    .child(div().text_color(rgb(color)).child(format!("{percent}%"))),
            )
            .child(
                div().w_full().h(px(5.)).rounded_full().bg(rgb(RULE)).child(
                    div()
                        .w(relative(percent as f32 / 100.))
                        .h_full()
                        .rounded_full()
                        .bg(rgb(color)),
                ),
            )
            .child(
                row()
                    .h(px(29.))
                    .gap(px(8.))
                    .text_color(rgb(SUBTLE))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(if job.committing() {
                                "正在等待提交确认…".to_string()
                            } else if cancelling {
                                "正在清理临时文件…".to_string()
                            } else {
                                job.speed()
                            }),
                    )
                    .when(!cancelling && !job.committing(), |s| {
                        s.child(action("cancel-file", "取消", false).on_click(cx.listener(
                            move |ui, _, _, cx| {
                                ui.files.cancel_job(id);
                                cx.notify();
                            },
                        )))
                    }),
            )
    }

    fn completed_card(&self, card: Div, report: &Report, cx: &mut Context<Self>) -> Div {
        let upload = matches!(report.operation, Operation::Upload { .. });
        let (label, color) = match report.status {
            Status::Success => (if upload { "已上传" } else { "已下载" }, ACCENT),
            Status::Cancelled => ("已取消", SUBTLE),
            Status::Failed => (
                if upload {
                    "上传失败"
                } else {
                    "下载失败"
                },
                RED,
            ),
            Status::Conflict => (
                if upload {
                    "远程文件已存在"
                } else {
                    "本地文件已存在"
                },
                AMBER,
            ),
            Status::Skipped => ("已跳过", SUBTLE),
            Status::Review => ("请先核对", AMBER),
        };
        let close = !report.needs_decision();
        let head = heading(&report.operation, label, color).when(close, |s| {
            s.child(
                small_button("close")
                    .tooltip(hint("关闭提示"))
                    .on_click(cx.listener(|ui, _, _, cx| {
                        ui.dismiss_report();
                        cx.notify();
                    })),
            )
        });
        let dest = destination(&report.operation);
        let info = match report.status {
            Status::Success => format!("100%   ·   {}   ·   {dest}", readable(report.bytes)),
            Status::Cancelled => format!("已传 {}   ·   重试会从头开始", readable(report.bytes)),
            Status::Skipped => "保留了原文件".to_string(),
            Status::Review => match self.files.observed_target() {
                Some(true) => "已找到同名目标，请核对内容".to_string(),
                Some(false) => "未找到同名目标，核对后可重试".to_string(),
                None => "未收到提交确认，请检查目标和临时文件".to_string(),
            },
            Status::Failed => report.message.clone(),
            Status::Conflict => {
                if report.message.starts_with("副本编号") {
                    report.message.clone()
                } else {
                    format!("原文件将保留   ·   {dest}")
                }
            }
        };
        let mut card = card.child(head).child(
            div()
                .id("result-summary")
                .truncate()
                .text_color(rgb(SUBTLE))
                .tooltip(hint(info.clone()))
                .child(info),
        );
        if matches!(report.status, Status::Review | Status::Failed) {
            card = card.child(
                div()
                    .id("transfer-target")
                    .truncate()
                    .text_color(rgb(MUTED))
                    .tooltip(hint(dest.clone()))
                    .child(format!("目标  {dest}")),
            );
        }
        if let Some(path) = &report.cleanup {
            let path = path.clone();
            card = card.child(
                row()
                    .h(px(27.))
                    .gap(px(5.))
                    .child(
                        div()
                            .id("orphan-path")
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(AMBER))
                            .tooltip(hint(&path))
                            .child(format!("请核对  {path}")),
                    )
                    .child(small_button("copy").tooltip(hint("复制临时路径")).on_click(
                        cx.listener(move |_, _, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(path.clone()));
                        }),
                    )),
            );
        }
        if let Some(editor) = self
            .files
            .editor
            .as_ref()
            .filter(|e| e.kind == Edit::Rename)
        {
            return card
                .child(div().child(editor.field.clone()))
                .when_some(editor.error.clone(), |s, error| {
                    s.child(div().text_color(rgb(RED)).child(error))
                })
                .child(
                    row()
                        .justify_end()
                        .gap(px(7.))
                        .child(
                            action("cancel-rename", "取消", false)
                                .on_click(cx.listener(|ui, _, w, cx| ui.close_editor(w, cx))),
                        )
                        .child(
                            action("submit-rename", "确认另存", true)
                                .on_click(cx.listener(|ui, _, w, cx| ui.submit_file_edit(w, cx))),
                        ),
                );
        }
        if report.status == Status::Success
            && report.cleanup.is_none()
            && let Operation::Download { local, .. } = &report.operation
        {
            let file = local.clone();
            return card.child(
                row().justify_end().child(
                    action("reveal-download", "在文件夹中显示", false)
                        .on_click(cx.listener(move |_, _, _, cx| cx.reveal_path(&file))),
                ),
            );
        }
        if !self.browse_available() {
            return card;
        }
        let check = report.status == Status::Review || report.cleanup.is_some();
        let conflict = report.status == Status::Conflict && !check;
        let dir = remote_dir(&report.operation).to_owned();
        let visit = upload && !conflict && (self.files.path() != dir || check);
        let dismiss = if !check {
            "跳过"
        } else if report.status == Status::Review && self.files.observed_target().is_none() {
            "放弃任务"
        } else {
            "已核对"
        };
        let retry = report.can_retry();
        if visit || check || conflict || retry {
            card = card.child(
                row()
                    .gap(px(7.))
                    .justify_end()
                    .when(visit, |s| {
                        s.child(
                            action(
                                "locate-file",
                                if check {
                                    "刷新核对"
                                } else {
                                    "查看目录"
                                },
                                false,
                            )
                            .tooltip(hint(dir.clone()))
                            .on_click(cx.listener(
                                move |ui, _, _, cx| {
                                    ui.locate_upload();
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .when(check || conflict, |s| {
                        s.child(action("skip-file", dismiss, false).on_click(cx.listener(
                            |ui, _, _, cx| {
                                ui.dismiss_report();
                                cx.notify();
                            },
                        )))
                    })
                    .when(conflict, |s| {
                        s.child(action("rename-file", "另存为", false).on_click(
                            cx.listener(|ui, _, w, cx| ui.open_editor(Edit::Rename, w, cx)),
                        ))
                        .child(
                            action("keep-both", "保留两份", true).on_click(cx.listener(
                                |ui, _, _, cx| {
                                    ui.retry_file(Collision::KeepBoth);
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .when(retry, |s| {
                        s.child(
                            action("retry-file", "重试", true)
                                .tooltip(hint("从头重新传输"))
                                .on_click(cx.listener(|ui, _, _, cx| {
                                    ui.retry_file(Collision::Ask);
                                    cx.notify();
                                })),
                        )
                    }),
            );
        }
        card
    }

    pub(super) fn transfer_card(&self, cx: &mut Context<Self>) -> Div {
        let card = col()
            .flex_shrink_0()
            .px(px(16.))
            .py(px(13.))
            .gap(px(8.))
            .border_t_1()
            .border_color(rgb(RULE))
            .text_size(px(12.));
        if let Some(job) = &self.files.active {
            self.active_card(card, job, cx)
        } else if let Some(report) = &self.files.report {
            self.completed_card(card, report, cx)
        } else {
            card.text_color(rgb(MUTED))
                .child("点击文件下载，点击文件夹进入")
        }
    }
}
