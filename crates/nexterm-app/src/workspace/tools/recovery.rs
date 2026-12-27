//! Recovery only reconstructs offline panes. Checking uncertain files
//! and clearing their warning is an independent, explicit decision.
use super::*;
use anyhow::Context as _;
use nexterm_session::recovery::{self, History, Preview};
use std::{path::PathBuf, sync::Arc};

pub(in crate::workspace) struct Editor {
    history: History,
    preview: Arc<Preview>,
    reports: bool,
    path: Entity<Field>,
    done: bool,
}

impl Workspace {
    pub(crate) fn open_recovery(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let e = Editor {
            history: recovery::history(),
            preview: Arc::new(recovery::preview()),
            reports: false,
            path: Field::new(cx, 1, "选择诊断报告的保存位置", "", false),
            done: false,
        };
        self.open_tool(Tool::Recovery(Box::new(e)), None, w, cx)
    }
    fn diagnostic(&mut self, reports: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        let Some(Tool::Recovery(e)) = &mut self.tool else {
            return;
        };
        e.reports = reports;
        if reports {
            e.preview = Arc::new(recovery::preview());
            e.path.read(cx).clone_focus().focus(w, cx);
        } else {
            self.tool_focus.focus(w, cx);
        }
        self.tool_error = None;
        cx.notify();
    }

    fn diagnostic_path(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        let Some(Tool::Recovery(e)) = &self.tool else {
            return;
        };
        let field = e.path.clone();
        let home = directories::UserDirs::new()
            .map(|d| d.document_dir().unwrap_or(d.home_dir()).to_owned())
            .unwrap_or_default();
        let save = cx.prompt_for_new_path(&home, Some("Nexterm-diagnostics.txt"));
        cx.spawn_in(w, async move |this, cx| {
            let result = save
                .await
                .context(i18n::t("保存位置不可用"))
                .and_then(|r| r);
            let _ = this.update_in(cx, |d, w, cx| {
                if d.tool_busy
                    || !matches!(&d.tool,Some(Tool::Recovery(e)) if e.path==field && e.reports)
                {
                    return;
                }
                if let Ok(Some(path)) = result {
                    if let Some(s) = path.to_str() {
                        field.update(cx, |f, cx| f.set(s, cx));
                        field.read(cx).clone_focus().focus(w, cx);
                        d.tool_error = None;
                    } else {
                        d.tool_error = Some(i18n::t("请选择 UTF-8 文件路径").into())
                    }
                } else if let Err(err) = result {
                    d.tool_error = Some(err.to_string())
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn save_diagnostic(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        let Some(Tool::Recovery(e)) = &self.tool else {
            return;
        };
        let preview = e.preview.clone();
        let path = PathBuf::from(e.path.read(cx).text());
        self.tool_busy = true;
        self.tool_error = None;
        let job = self
            .runtime
            .spawn_blocking(move || recovery::export(&preview, &path));
        cx.spawn_in(w, async move |this, cx| {
            let result = job.await.context(i18n::t("诊断任务中断")).and_then(|r| r);
            let _ = this.update_in(cx, |d, _, cx| {
                d.tool_busy = false;
                if let Some(Tool::Recovery(e)) = &mut d.tool {
                    e.done = result.is_ok();
                    d.tool_error = result.err().map(|err| err.to_string());
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn accept_review(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        self.tool_busy = true;
        let job = self.runtime.spawn_blocking(recovery::acknowledge);
        cx.spawn_in(w, async move |this, cx| {
            let result = job.await.context(i18n::t("确认任务中断")).and_then(|r| r);
            let _ = this.update_in(cx, |d, _, cx| {
                d.tool_busy = false;
                if let Some(Tool::Recovery(e)) = &mut d.tool {
                    e.history = recovery::history();
                    d.tool_error = result.err().map(|err| err.to_string());
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn offline_layout(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy || self.profiles.busy || self.profiles.load_error.is_some() {
            return;
        }
        let Some(layout) = self.layouts.data.last.clone() else {
            return;
        };
        self.close_tool(w, cx);
        self.restore_layout(layout, w, cx);
        cx.notify();
    }
    fn recovery_status(&self, h: History, cx: &Context<Self>) -> Div {
        let safe = crate::launch::safe_mode();
        let restore = self.layout_error.is_none()
            && self.layouts.data.last.is_some()
            && self.profiles.load_error.is_none();
        let acknowledge = if h.unconfirmed > 0 {
            i18n::t("已手动核对文件，清除提醒")
        } else {
            i18n::t("清除异常退出提醒")
        };
        col().gap_3().flex_shrink_0()
            .when(h.unavailable,|s|s.child(div().text_color(rgb(AMBER)).child(i18n::t("无法写入启动标记。为防止遗漏待核对操作，已暂停文件提交。请检查配置目录权限并重启。"))))
            .when(h.crashes>0,|s|s.child(i18n::fmt!("检测到 {} 次异常退出", "{} unexpected exits",h.crashes)))
            .when(h.unconfirmed>0,|s|s
                .child(div().text_color(rgb(AMBER)).font_weight(FontWeight::SEMIBOLD).child(i18n::t("有文件提交结果尚未确认")))
                .child(i18n::t("请在两端核对目标文件、临时文件与备份的大小、内容和摘要。请勿直接重试、删除或覆盖。清除提醒不会修改文件。")))
            .when(h.interrupted(),|s|s.child(row().child(Button::action("recovery-review",acknowledge).compact().on_click(cx.listener(|d,_,w,cx|d.accept_review(w,cx))))))
            .when(!h.interrupted() && !h.unavailable, |s|s.child(div().text_color(rgb(SUCCESS)).child(i18n::t("没有遗留的异常退出提醒"))))
            .when(safe,|s|s.child(i18n::t("本次安全启动采用默认外观、默认快捷键并暂停通知。清除提醒后重新启动可恢复已保存的偏好。")))
            .child(div().text_color(rgb(SUBTLE)).child(i18n::t("恢复布局仅打开离线窗格。不会登录、执行命令、启动本地 Shell、继续传输或恢复广播。")))
            .when(!restore,|s|s.child(i18n::t("没有可恢复的上次布局。可在“窗口与分屏”中启用布局记忆。")))
            .child(row().gap_2().flex_wrap()
                .child(Button::action("recovery-layout",i18n::t("恢复离线布局")).disabled_when(!restore,i18n::t("没有可用布局")).on_click(cx.listener(|d,_,w,cx|d.offline_layout(w,cx))))
                .child(Button::action("recovery-preview",i18n::t("预览诊断报告")).on_click(cx.listener(|d,_,w,cx|d.diagnostic(true,w,cx)))))
            .child(div().text_color(rgb(SUBTLE)).child(i18n::t("只记录本次运行的最近 128 条事件。报告可保存到本地，不会自动上传。")))
    }

    pub(super) fn recovery_view(&self, e: &Editor, _: &Window, cx: &Context<Self>) -> Div {
        let close = if crate::launch::safe_mode() {
            i18n::t("继续安全启动")
        } else {
            i18n::t("关闭")
        };
        let panel = decision::panel(
            "recovery-title",
            664.,
            "alert",
            if e.history.interrupted() {
                AMBER
            } else {
                ACCENT
            },
            i18n::t("恢复与诊断"),
        )
        .h(px(490.));
        if !e.reports {
            return panel
                .child(
                    self.tool_scroll
                        .body("recovery-body")
                        .flex_1()
                        .child(self.recovery_status(e.history, cx)),
                )
                .child(
                    row().justify_end().child(
                        Button::action("recovery-close", close)
                            .primary(true)
                            .on_click(cx.listener(|d, _, w, cx| d.close_tool(w, cx))),
                    ),
                );
        }
        panel
            .child(i18n::t(
                "以下为完整导出内容，仅含版本、平台、上次运行状态、事件时间和类型。",
            ))
            .child(
                self.tool_scroll
                    .body("diagnostic-preview")
                    .bg(rgb(PANEL))
                    .flex_1()
                    .child(div().flex_shrink_0().child(e.preview.text().to_owned())),
            )
            .child(
                row()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(e.path.clone()))
                    .child(
                        Button::action("report-file", i18n::t("选择位置"))
                            .on_click(cx.listener(|d, _, w, cx| d.diagnostic_path(w, cx))),
                    ),
            )
            .child(
                row()
                    .flex_shrink_0()
                    .gap_2()
                    .when(e.done, |s| {
                        s.child(div().text_color(rgb(SUCCESS)).child(i18n::t("报告已保存")))
                    })
                    .child(div().flex_1())
                    .child(
                        Button::action("report-back", i18n::t("返回"))
                            .on_click(cx.listener(|d, _, w, cx| d.diagnostic(false, w, cx))),
                    )
                    .child(
                        Button::action("report-save", i18n::t("导出报告"))
                            .primary(true)
                            .on_click(cx.listener(|d, _, w, cx| d.save_diagnostic(w, cx))),
                    ),
            )
    }
}
