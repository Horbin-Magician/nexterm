use super::*;

impl Workspace {
    pub(super) fn fetch_audit(&mut self, cx: &mut Context<Self>) {
        self.request_audit(None, cx);
    }
    fn request_audit(&mut self, clear: Option<Store<Journal>>, cx: &mut Context<Self>) {
        let Some(dir) = self.directory.clone() else {
            return self.ops_error(i18n::t("找不到配置目录"), cx);
        };
        if self.tool_busy {
            return;
        }
        let Some(editor) = self.ops_mut() else {
            return;
        };
        let token = editor.token;
        if clear.is_some() && !matches!(editor.step, Step::ClearAudit) {
            return;
        }
        editor.journal = None;
        editor.page = 0;
        editor.step = Step::Home;
        self.tool_busy = true;
        self.tool_error = None;
        let handle = self.runtime.spawn_blocking(move || match clear {
            Some(saved) => saved.save(&dir, Journal::default()),
            None => Store::load(&dir),
        });
        cx.spawn(async move |weak, cx| {
            let result = handle
                .await
                .context(i18n::t("读取审计中断"))
                .and_then(|v| v);
            let _ = weak.update(cx, |d, cx| {
                d.tool_busy = false;
                if let Some(e) = d.ops_mut().filter(|e| e.token == token) {
                    match result {
                        Ok(store) => e.journal = Some(store),
                        Err(err) => d.tool_error = Some(err.to_string()),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    pub(super) fn audit_view(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let mut body = col().min_h_0().flex_1().gap_2();
        if matches!(e.step, Step::ClearAudit) {
            return body
                .child(risk(i18n::t(
                    "清空本机全部运维审计？此操作不可撤销，运行中的任务不会停止。",
                )))
                .child(
                    row().child(btn("audit-confirm", i18n::t("确认清空")).danger().on_click(
                        cx.listener(|d, _, _, cx| {
                            if let Some(saved) = d.ops_editor().and_then(|e| e.journal.clone()) {
                                d.request_audit(Some(saved), cx);
                            }
                        }),
                    )),
                );
        }
        body = body
            .child(muted(i18n::t(
                "仅保存最近 4096 条任务元数据。可按时间、动作、目标标识、结果或编号搜索。",
            )))
            .child(
                row()
                    .gap_2()
                    .child(div().flex_1().child(e.filter.clone()))
                    .child(
                        btn("audit-refresh", i18n::t("刷新"))
                            .glyph("refresh")
                            .on_click(cx.listener(|d, _, _, cx| d.fetch_audit(cx))),
                    )
                    .child(
                        btn("audit-clear", i18n::t("清空"))
                            .danger()
                            .disabled_when(
                                e.journal.as_ref().is_none_or(|j| j.data.records.is_empty()),
                                i18n::t("没有可清空的记录"),
                            )
                            .on_click(cx.listener(|d, _, _, cx| {
                                if let Some(e) = d.ops_mut() {
                                    e.step = Step::ClearAudit;
                                    cx.notify();
                                }
                            })),
                    ),
            );
        let Some(j) = &e.journal else {
            return body;
        };
        let query = string(&e.filter, cx);
        let rows = j
            .data
            .records
            .iter()
            .rev()
            .filter(|i| i.matches(&query))
            .collect::<Vec<_>>();
        let n = rows.len();
        let start = e.page.min(n.saturating_sub(1) / 40) * 40;
        body.child(
            self.tool_scroll
                .body("audit-list")
                .flex_1()
                .when(n == 0, |s| s.child(muted(i18n::t("没有符合条件的记录"))))
                .children(rows.into_iter().skip(start).take(40).map(|r| {
                    block()
                        .child(
                            row()
                                .gap_3()
                                .flex_wrap()
                                .child(muted(r.stamp()))
                                .child(r.action.label())
                                .child(
                                    div()
                                        .text_color(rgb(outcome_color(r.outcome)))
                                        .child(r.outcome.label()),
                                ),
                        )
                        .child(muted(i18n::fmt!(
                            "目标  {}    批次  {}",
                            "Target  {}    Batch  {}",
                            r.target,
                            r.job
                        )))
                        .child(muted(i18n::fmt!("任务  {}", "Task  {}", r.task)))
                })),
        )
        .child(self.pages(e, n, cx))
    }
}
