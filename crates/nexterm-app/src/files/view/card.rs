use gpui::{prelude::*, *};
use nexterm_session::{Collision, Operation};

use crate::{
    files::{
        Detail, JobId, Stage, Status,
        editor::Edit,
        transfer::{Job, Report, destination, name, readable, remote_dir},
    },
    tab::Tab,
    ui::*,
};

fn action(id: &'static str, label: &'static str, primary: bool) -> Stateful<Div> {
    Button::new(id, label).compact().primary(primary).build()
}

fn heading(op: &Operation, title: &'static str, color: u32) -> Div {
    let glyph = if matches!(op, Operation::Upload { .. }) {
        "upload"
    } else {
        "download"
    };
    row()
        .gap(px(7.))
        .h(px(28.))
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
                .text_size(px(metrics::BODY))
                .tooltip(hint(destination(op)))
                .child(name(op).to_owned()),
        )
}

impl Tab {
    fn details_button(&self, id: JobId, cx: &mut Context<Self>) -> Stateful<Div> {
        let generation = self.generation;
        action("file-details", "详情", false)
            .tooltip(hint("查看来源、目标与临时文件路径"))
            .on_click(cx.listener(move |ui, _, w, cx| {
                if ui.generation == generation && ui.files.rows().any(|r| r.id == id) {
                    ui.open_detail(Detail::Transfer(id), w, cx);
                }
            }))
    }

    fn active_card(&self, card: Div, job: &Job, cx: &mut Context<Self>) -> Div {
        let id = job.id;
        let stage = job.stage();
        let cancelling = stage == Stage::Cancelling;
        let state = stage.present(&job.operation, job.total, false);
        let color = state.color;
        let amount = job.total.map_or_else(
            || "正在准备文件…".to_string(),
            |n| format!("{} / {}", readable(job.bytes), readable(n)),
        );
        let path = destination(&job.operation);
        let percent = job.percent();
        card.child(heading(&job.operation, state.title, color))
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
                    .when_some(percent, |s, n| {
                        s.child(div().text_color(rgb(color)).child(format!("{n}%")))
                    }),
            )
            .when_some(percent, |s, percent| {
                s.child(
                    div().w_full().h(px(5.)).rounded_full().bg(rgb(RULE)).child(
                        div()
                            .w(relative(percent as f32 / 100.))
                            .h_full()
                            .rounded_full()
                            .bg(rgb(color)),
                    ),
                )
            })
            .child(
                row()
                    .h(px(29.))
                    .gap(px(8.))
                    .text_color(rgb(SUBTLE))
                    .child(div().flex_1().min_w_0().truncate().child(
                        if stage == Stage::Committing {
                            "正在等待提交确认…".to_string()
                        } else if cancelling {
                            "正在清理临时文件…".to_string()
                        } else {
                            job.speed()
                        },
                    ))
                    .child(self.details_button(id, cx))
                    .when(stage == Stage::Running, |s| {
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
        let state =
            Stage::Done(report.status).present(&report.operation, None, report.cleanup.is_some());
        let close = !report.needs_decision();
        let id = report.id;
        let generation = self.generation;
        let observation = self.files.observed_target();
        let current = move |t: &Tab| {
            t.foreground
                && t.generation == generation
                && t.files.report.as_ref().is_some_and(|r| r.id == id)
        };
        let head = heading(&report.operation, state.title, state.color)
            .child(self.details_button(id, cx))
            .when(close, |s| {
                s.child(
                    small_button("dismiss-report", "close")
                        .tooltip(hint("关闭提示"))
                        .on_click(cx.listener(move |ui, _, _, cx| {
                            if !current(ui) || ui.files.needs_decision() {
                                return;
                            }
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
                    format!(
                        "{}原件保留   ·   {dest}",
                        if upload { "远端" } else { "本地" }
                    )
                }
            }
        };
        let info = if let Some(note) = state.note {
            format!("{note} · {info}")
        } else {
            info
        };
        let mut card = card.child(head).child(
            div()
                .id("result-summary")
                .truncate()
                .text_color(rgb(SUBTLE))
                .tooltip(hint(info.clone()))
                .child(info),
        );
        if report.status == Status::Review || report.cleanup.is_some() {
            let copy = |id, label, value: String, tip: &'static str| {
                row()
                    .gap(px(6.))
                    .flex_shrink_0()
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().text_color(rgb(MUTED)).child(label))
                            .child(div().font_family(MONO).child(value.clone())),
                    )
                    .child(
                        small_button(id, "copy")
                            .tooltip(hint(tip))
                            .on_click(cx.listener(move |ui, _, _, cx| {
                                if current(ui) {
                                    ui.copy_local(value.clone(), "已复制路径", cx);
                                }
                            })),
                    )
            };
            card = card.child(
                col()
                    .id(("review-paths", id.0))
                    .max_h(px(116.))
                    .overflow_y_scroll()
                    .gap(px(6.))
                    .child(copy(
                        "copy-destination",
                        if upload {
                            "远程目标"
                        } else {
                            "本地目标"
                        },
                        dest.clone(),
                        "复制目标路径",
                    ))
                    .when_some(report.cleanup.as_ref(), |s, path| {
                        s.child(copy(
                            "copy-cleanup",
                            if upload {
                                "远程临时文件"
                            } else {
                                "本地临时文件"
                            },
                            path.clone(),
                            "复制临时路径",
                        ))
                    }),
            );
        } else if report.status == Status::Failed {
            card = card.child(
                div()
                    .id("transfer-target")
                    .truncate()
                    .text_color(rgb(MUTED))
                    .tooltip(hint(dest.clone()))
                    .child(format!("目标  {dest}")),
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
            return card.when(report.needs_decision(), |s| {
                s.child(
                    div()
                        .text_color(rgb(AMBER))
                        .child("可在详情中复制路径。请重连后核对，关闭标签会丢失记录。"),
                )
            });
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
                                    if !current(ui) {
                                        return;
                                    }
                                    ui.locate_upload();
                                    cx.notify();
                                },
                            )),
                        )
                    })
                    .when(check || conflict, |s| {
                        s.child(action("skip-file", dismiss, false).on_click(cx.listener(
                            move |ui, _, w, cx| {
                                ui.resolve_report(id, generation, observation, w, cx)
                            },
                        )))
                    })
                    .when(conflict, |s| {
                        s.child(action("rename-file", "另存为", false).on_click(cx.listener(
                            move |ui, _, w, cx| {
                                if current(ui) {
                                    ui.open_editor(Edit::Rename, w, cx)
                                }
                            },
                        )))
                        .child(
                            action("keep-both", "保留两份", true).on_click(cx.listener(
                                move |ui, _, _, cx| {
                                    if !current(ui) {
                                        return;
                                    }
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
                                .on_click(cx.listener(move |ui, _, _, cx| {
                                    if !current(ui) {
                                        return;
                                    }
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
            .px(px(12.))
            .py(px(10.))
            .gap(px(6.))
            .when(self.files.needs_decision(), |s| {
                s.border_l_2().border_color(rgb(AMBER))
            })
            .border_t_1()
            .border_color(rgb(if self.files.needs_decision() {
                AMBER
            } else {
                RULE
            }))
            .line_height(px(18.))
            .text_size(px(metrics::META));
        if let Some(job) = &self.files.active {
            self.active_card(card, job, cx)
        } else if let Some(report) = &self.files.report {
            self.completed_card(card, report, cx)
        } else {
            card
        }
    }
}
