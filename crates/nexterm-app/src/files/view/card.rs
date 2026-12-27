use gpui::{prelude::*, *};
use nexterm_session::Operation;

use crate::{
    files::{
        Stage, Status, Tool,
        editor::Edit,
        transfer::{Job, Report, destination, name, readable, remote_dir},
    },
    tab::Tab,
    ui::*,
};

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
    fn transfer_action(
        &self,
        tool: Tool,
        id: &'static str,
        label: &'static str,
        primary: bool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        Button::new(id, label)
            .compact()
            .primary(primary)
            .focused(self.files.tool_focused(tool))
            .on_click(self.tool_click(tool, cx))
    }

    fn details_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        self.transfer_action(Tool::Inspect, "file-details", i18n::t("详情"), false, cx)
            .tooltip(hint(i18n::t("查看来源、目标与临时文件路径")))
    }

    fn active_card(&self, card: Div, job: &Job, cx: &mut Context<Self>) -> Div {
        let stage = job.stage();
        let cancelling = stage == Stage::Cancelling;
        let state = stage.present(&job.operation, job.total, false);
        let color = state.color;
        let amount = job.total.map_or_else(
            || i18n::t("正在准备文件…").to_string(),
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
                    .child(i18n::fmt!("目标  {path}", "To  {path}")),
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
                            i18n::t("正在等待提交确认…").to_string()
                        } else if cancelling {
                            i18n::t("正在清理临时文件…").to_string()
                        } else {
                            job.speed()
                        },
                    ))
                    .child(self.details_button(cx))
                    .when(self.tool_enabled(Tool::Pause), |s| {
                        s.child(self.transfer_action(
                            Tool::Pause,
                            "pause-file",
                            i18n::t("暂停"),
                            false,
                            cx,
                        ))
                    })
                    .when(self.tool_enabled(Tool::Cancel), |s| {
                        s.child(self.transfer_action(
                            Tool::Cancel,
                            "cancel-file",
                            i18n::t("取消"),
                            false,
                            cx,
                        ))
                    }),
            )
    }

    fn completed_card(&self, card: Div, report: &Report, cx: &mut Context<Self>) -> Div {
        let upload = matches!(report.operation, Operation::Upload { .. });
        let state =
            Stage::Done(report.status).present(&report.operation, None, report.cleanup.is_some());
        let id = report.id;
        let head = heading(&report.operation, state.title, state.color)
            .child(self.details_button(cx))
            .when(self.tool_enabled(Tool::Dismiss), |s| {
                s.child(
                    Button::icon("dismiss-report", "close")
                        .focused(self.files.tool_focused(Tool::Dismiss))
                        .on_click(self.tool_click(Tool::Dismiss, cx))
                        .tooltip(hint(i18n::t("关闭提示"))),
                )
            });
        let dest = destination(&report.operation);
        let info = match report.status {
            Status::Success => format!("100%   ·   {}   ·   {dest}", readable(report.bytes)),
            Status::Cancelled => i18n::fmt!(
                "已传 {}   ·   重试会从头开始",
                "{} transferred   ·   Retry starts over",
                readable(report.bytes)
            ),
            Status::Skipped => i18n::t("保留了原文件").to_string(),
            Status::Review => match self.files.observed_target() {
                Some(true) => i18n::t("已找到同名目标，请核对内容").to_string(),
                Some(false) => i18n::t("未找到同名目标，核对后可重试").to_string(),
                None => i18n::t("未收到提交确认，请检查目标和临时文件").to_string(),
            },
            Status::Paused => i18n::fmt!(
                "已确认 {}  ·  {}",
                "Confirmed {}  ·  {}",
                readable(report.bytes),
                report.message
            ),
            Status::Failed => report.message.clone(),
            Status::Conflict => {
                if report.message.starts_with(i18n::t("副本编号")) {
                    report.message.clone()
                } else {
                    i18n::fmt!(
                        "{}原件保留   ·   {dest}",
                        "{}Original preserved   ·   {dest}",
                        if upload {
                            i18n::t("远端")
                        } else {
                            i18n::t("本地")
                        }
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
            let copy = |tool, id, label, value: String, tip: &'static str| {
                row()
                    .items_start()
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
                        Button::icon(id, "copy")
                            .focused(self.files.tool_focused(tool))
                            .on_click(self.tool_click(tool, cx))
                            .tooltip(hint(tip)),
                    )
            };
            card = card.child(
                col()
                    .id(("review-paths", id.0))
                    .track_scroll(&self.files.review_scroll)
                    .max_h(px(116.))
                    .overflow_y_scroll()
                    .gap(px(6.))
                    .child(copy(
                        Tool::CopyDestination,
                        "copy-destination",
                        if upload {
                            i18n::t("远程目标")
                        } else {
                            i18n::t("本地目标")
                        },
                        dest.clone(),
                        i18n::t("复制目标路径"),
                    ))
                    .when_some(report.cleanup.as_ref(), |s, path| {
                        s.child(copy(
                            Tool::CopyCleanup,
                            "copy-cleanup",
                            if upload {
                                i18n::t("远程临时文件")
                            } else {
                                i18n::t("本地临时文件")
                            },
                            path.clone(),
                            i18n::t("复制临时路径"),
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
                    .child(i18n::fmt!("目标  {dest}", "To  {dest}")),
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
                            Button::new("cancel-rename", i18n::t("取消"))
                                .compact()
                                .on_click(cx.listener(|ui, _, w, cx| ui.close_editor(w, cx))),
                        )
                        .child(
                            Button::new("submit-rename", i18n::t("确认另存"))
                                .compact()
                                .primary(true)
                                .on_click(cx.listener(|ui, _, w, cx| ui.submit_file_edit(w, cx))),
                        ),
                );
        }
        if self.tool_enabled(Tool::Reveal) {
            return card.child(row().justify_end().child(self.transfer_action(
                Tool::Reveal,
                "reveal-download",
                i18n::t("在文件夹中显示"),
                false,
                cx,
            )));
        }
        if !self.browse_available() {
            return card.when(report.needs_decision(), |s| {
                s.child(div().text_color(rgb(AMBER)).child(i18n::t(
                    "可在详情中复制路径。请重连后核对，关闭标签会丢失记录。",
                )))
            });
        }
        if report.status == Status::Paused {
            return card.child(
                row()
                    .justify_end()
                    .gap(px(7.))
                    .child(self.transfer_action(
                        Tool::Resolve,
                        "abandon-file",
                        i18n::t("放弃续传"),
                        false,
                        cx,
                    ))
                    .child(self.transfer_action(
                        Tool::Resume,
                        "resume-file",
                        i18n::t("校验并续传"),
                        true,
                        cx,
                    )),
            );
        }
        let check = report.status == Status::Review || report.cleanup.is_some();
        let conflict = self.tool_enabled(Tool::Rename);
        let visit = self.tool_enabled(Tool::Locate);
        let dismiss = self.files.resolve_label();
        let retry = self.tool_enabled(Tool::Retry);
        if visit || check || conflict || retry {
            card = card.child(
                row()
                    .gap(px(7.))
                    .justify_end()
                    .when(visit, |s| {
                        s.child(
                            self.transfer_action(
                                Tool::Locate,
                                "locate-file",
                                if check {
                                    i18n::t("刷新核对")
                                } else {
                                    i18n::t("查看目录")
                                },
                                false,
                                cx,
                            )
                            .tooltip(hint(remote_dir(&report.operation))),
                        )
                    })
                    .when(self.tool_enabled(Tool::Resolve), |s| {
                        s.child(self.transfer_action(
                            Tool::Resolve,
                            "skip-file",
                            dismiss,
                            false,
                            cx,
                        ))
                    })
                    .when(conflict, |s| {
                        s.child(self.transfer_action(
                            Tool::Rename,
                            "rename-file",
                            i18n::t("另存为"),
                            false,
                            cx,
                        ))
                        .child(self.transfer_action(
                            Tool::KeepBoth,
                            "keep-both",
                            i18n::t("保留两份"),
                            true,
                            cx,
                        ))
                    })
                    .when(retry, |s| {
                        s.child(
                            self.transfer_action(
                                Tool::Retry,
                                "retry-file",
                                i18n::t("重试"),
                                true,
                                cx,
                            )
                            .tooltip(hint(i18n::t("从头重新传输"))),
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
