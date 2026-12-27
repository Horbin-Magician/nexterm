use super::*;
use batch::State as Phase;
fn all_hosts(hosts: &[Host]) -> Div {
    block().children(hosts.iter().map(host_row))
}
fn text_panel(text: String) -> Div {
    block().font_family(MONO).child(text)
}
fn limit(n: usize, s: u32, stop: bool) -> Div {
    muted(i18n::fmt!(
        "并发 {n} 台   ·   每台限时 {s} 秒   ·   {}",
        "{n} concurrent hosts   ·   {s} s per host   ·   {}",
        if stop {
            i18n::t("失败后停止排队项")
        } else {
            i18n::t("失败后继续")
        }
    ))
}
impl Workspace {
    fn batch_current(&self, hosts: &[Host], cx: &App) -> bool {
        hosts
            .iter()
            .all(|h| self.ops_host(h.id, cx).is_some_and(|now| h.same(&now)))
    }

    pub(in crate::workspace) fn invalidate_batch_review(&mut self, cx: &mut Context<Self>) {
        let Some(Step::ReviewBatch(hosts, _, _)) = self.ops_editor().map(|e| &e.step) else {
            return;
        };
        if !self.batch_current(hosts, cx) {
            if let Some(e) = self.ops_mut() {
                e.step = Step::Home;
            }
            self.ops_error(i18n::t("连接或环境标记已变更，未提交，请重新预览"), cx);
        }
    }

    fn review_batch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.ops_editor() else {
            return;
        };
        let Some(hosts) = e
            .selection
            .iter()
            .map(|id| self.ops_host(*id, cx))
            .collect::<Option<Vec<_>>>()
        else {
            return self.ops_error(i18n::t("部分连接已离线，请更新目标清单"), cx);
        };
        let review = batch::Review {
            targets: hosts.iter().map(|h| h.target.clone()).collect(),
            command: Zeroizing::new(e.body.read(cx).text().to_owned()),
            parallel: string(&e.parallel, cx).parse().unwrap_or(0),
            seconds: string(&e.deadline, cx).parse().unwrap_or(0),
            stop_on_failure: e.stop_early,
        };
        if let Err(err) = review.validate() {
            return self.ops_error(err, cx);
        }
        if let Some(e) = self.ops_mut() {
            e.step = Step::ReviewBatch(hosts, review, false);
            e.note = None;
        }
        self.tool_error = None;
        self.tool_focus.focus(w, cx);
        cx.notify();
    }
    fn run_batch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if lock::active(cx) || self.ops.job.is_some() {
            return;
        }
        let Some(dir) = self.directory.clone() else {
            return self.ops_error(i18n::t("找不到配置目录"), cx);
        };
        let Some(e) = self.ops_mut() else {
            return;
        };
        let Step::ReviewBatch(hosts, review, approved) = std::mem::replace(&mut e.step, Step::Home)
        else {
            return;
        };
        if review.production() && !approved {
            e.step = Step::ReviewBatch(hosts, review, true);
            cx.notify();
            return;
        }
        if !self.batch_current(&hosts, cx) {
            return self.ops_error(i18n::t("连接或环境标记已变更，未提交，请重新预览"), cx);
        }
        let command = review.command.clone();
        let (parallel, seconds, stop_on_failure) =
            (review.parallel, review.seconds, review.stop_on_failure);
        let control = match review.start(&self.runtime, dir, approved) {
            Ok(control) => control,
            Err(err) => return self.ops_error(err, cx),
        };
        let mut changes = control.updates.clone();
        self.ops.job = Some(Job {
            control,
            hosts,
            command,
            parallel,
            seconds,
            stop_on_failure,
        });
        if let Some(e) = self.ops_mut() {
            e.selection.clear();
            e.body.update(cx, |f, cx| {
                f.take(cx);
            });
        }
        self.tool_error = None;
        cx.spawn_in(w, async move |ui, cx| {
            loop {
                let done = changes.borrow_and_update().done;
                if ui
                    .update_in(cx, |d, w, cx| {
                        d.finish_when_idle(w, cx);
                        cx.notify();
                    })
                    .is_err()
                    || done
                    || changes.changed().await.is_err()
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }
    fn reset_job(&mut self, retry: Option<usize>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self
            .ops
            .job
            .as_ref()
            .filter(|j| j.control.updates.borrow().done)
        else {
            return;
        };
        if let Some(i) = retry {
            let Some(h) = job.hosts.get(i) else {
                return;
            };
            if !self.ops_host(h.id, cx).is_some_and(|now| h.same(&now)) {
                return self.ops_error(i18n::t("原连接已关闭或变化，请新建批次并重新选择主机"), cx);
            }
        }
        let Some(job) = self.ops.job.take() else {
            return;
        };
        if let Some(e) = self.ops_mut() {
            e.step = Step::Home;
            e.selection.clear();
            if let Some(i) = retry {
                e.selection.push(job.hosts[i].id);
                e.parallel.update(cx, |f, cx| f.set("1", cx));
                e.deadline
                    .update(cx, |f, cx| f.set(&job.seconds.to_string(), cx));
                e.stop_early = job.stop_on_failure;
                e.body.update(cx, |f, cx| f.set(&job.command, cx));
                e.note = Some(
                    i18n::t("已将单个目标放入草稿，请核对原任务结果。非幂等操作可能重复执行。")
                        .into(),
                );
            } else {
                e.body.update(cx, |f, cx| f.set("", cx));
            }
            e.body.read(cx).clone_focus().focus(w, cx);
        }
        self.tool_error = None;
        cx.notify();
    }
    pub(super) fn batch_view(&self, e: &Editor, cx: &Context<Self>) -> Div {
        if let Step::ReviewBatch(hosts, review, production) = &e.step {
            let highlighted = *production;
            let title = if highlighted {
                i18n::t("确认在生产主机执行")
            } else if review.production() {
                i18n::t("核对生产清单")
            } else {
                i18n::t("提交执行")
            };
            return col()
                .flex_1()
                .min_h_0()
                .gap_2()
                .child(
                    self.tool_scroll
                        .body(if highlighted {
                            "batch-production"
                        } else {
                            "batch-review"
                        })
                        .flex_1()
                        .when(highlighted, |s| {
                            s.child(risk(i18n::t(
                                "本次执行涉及生产环境。再次确认以下生产主机。",
                            )))
                            .child(block().children(
                                hosts.iter().filter(|h| h.target.production).map(host_row),
                            ))
                        })
                        .child(limit(
                            review.parallel,
                            review.seconds,
                            review.stop_on_failure,
                        ))
                        .child(text_panel(review.command.to_string()))
                        .child(muted(i18n::fmt!(
                            "本批次全部 {} 个目标",
                            "All {} targets in this batch",
                            hosts.len()
                        )))
                        .child(all_hosts(hosts))
                        .child(risk(i18n::t(
                            "超时或请求停止不代表远程进程已退出。请核对结果，避免重复操作。",
                        ))),
                )
                .child(
                    row().child(
                        (if highlighted {
                            Button::action("batch-production-run", title).danger()
                        } else {
                            Button::action("batch-run", title).primary(true)
                        })
                        .on_click(cx.listener(|d, _, w, cx| d.run_batch(w, cx))),
                    ),
                );
        }
        if let Some(job) = &self.ops.job {
            return self.batch_results(e, job, cx);
        }
        let online = self.online(cx);
        let stale = e
            .selection
            .iter()
            .any(|id| !online.iter().any(|h| h.id == *id));
        let policy = if e.stop_early {
            i18n::t("失败后停止排队项")
        } else {
            i18n::t("失败后继续")
        };
        let options = row()
            .gap_2()
            .flex_wrap()
            .child(muted(i18n::t("并发")))
            .child(div().w(px(62.)).child(e.parallel.clone()))
            .child(muted(i18n::t("超时（秒）")))
            .child(div().w(px(80.)).child(e.deadline.clone()))
            .child(
                btn("batch-policy", policy)
                    .selected(e.stop_early)
                    .on_click(cx.listener(|d, _, _, cx| {
                        if let Some(e) = d.ops_mut() {
                            e.stop_early = !e.stop_early;
                            cx.notify();
                        }
                    })),
            );
        let controls = row()
            .gap_2()
            .flex_shrink_0()
            .child(muted(i18n::fmt!(
                "已选择 {} 个目标",
                "{} targets selected",
                e.selection.len()
            )))
            .child(
                btn("batch-reset", i18n::t("清空选择"))
                    .ghost()
                    .on_click(cx.listener(|d, _, _, cx| {
                        if let Some(e) = d.ops_mut() {
                            e.selection.clear();
                            d.tool_error = None;
                            cx.notify();
                        }
                    })),
            )
            .child(div().flex_1())
            .child(
                btn("batch-preview", i18n::t("预览批量执行"))
                    .primary(true)
                    .disabled_when(stale || e.selection.is_empty(), i18n::t("请先选择在线主机"))
                    .on_click(cx.listener(|d, _, w, cx| d.review_batch(w, cx))),
            );
        let targets = self
            .tool_scroll
            .body("batch-target-list")
            .flex_1()
            .when(online.is_empty(), |s| {
                s.child(muted(i18n::t("本窗口没有在线 SSH 会话")))
            })
            .children(online.iter().map(|h| self.batch_target(e, h, cx)));
        col().gap_2().flex_1().min_h_0()
            .child(muted(i18n::t("每台主机使用独立 SSH 通道。无终端输入，不继承交互 Shell 目录或临时变量。请勿填写凭据。")))
            .child(options)
            .child(div().h(px(95.)).min_h(px(58.)).child(e.body.clone()))
            .child(controls)
            .when(stale, |s| s.child(risk(i18n::t("部分目标已失效，请清空后重新选择。"))))
            .child(targets)
    }

    fn batch_target(&self, e: &Editor, h: &Host, cx: &Context<Self>) -> Stateful<Div> {
        let id = h.id;
        let checked = e.selection.contains(&id);
        row()
            .id(("batch-target", id.0))
            .map(smoke_target!(Recipient(id)))
            .px_2()
            .py_1()
            .min_h(px(36.))
            .flex_shrink_0()
            .gap_2()
            .cursor_pointer()
            .rounded_md()
            .bg(rgb(if checked { SELECTED } else { BG }))
            .hover(|s| s.bg(rgb(HOVER)))
            .child(icon(
                if checked { "check" } else { "plus" },
                if checked { ACCENT } else { MUTED },
                16.,
            ))
            .child(host_row(h).flex_1())
            .on_click(cx.listener(move |d, _, _, cx| {
                if let Some(e) = d.ops_mut() {
                    if let Some(i) = e.selection.iter().position(|v| *v == id) {
                        e.selection.remove(i);
                    } else {
                        e.selection.push(id);
                    }
                    d.tool_error = None;
                    cx.notify();
                }
            }))
    }
    fn batch_results(&self, e: &Editor, job: &Job, cx: &Context<Self>) -> Div {
        let s = job.control.updates.borrow().clone();
        if let Step::Details(index) = e.step
            && let Some(t) = s.tasks.get(index)
        {
            return col()
                .gap_2()
                .min_h_0()
                .flex_1()
                .child(host_row(&job.hosts[index]))
                .child(muted(i18n::fmt!(
                    "任务  {}    ·    {}",
                    "Task  {}    ·    {}",
                    t.record.task,
                    t.note
                )))
                .when(t.truncated, |v| {
                    v.child(risk(i18n::t(
                        "输出已截断，仅显示标准输出和标准错误各前 32 KiB。",
                    )))
                })
                .child(
                    self.tool_scroll
                        .body("batch-details")
                        .flex_1()
                        .child(text_panel(t.output.to_string())),
                )
                .when(s.done, |v| {
                    v.child(row().child(
                        btn("batch-retry", i18n::t("单台重试…")).on_click(
                            cx.listener(move |d, _, w, cx| d.reset_job(Some(index), w, cx)),
                        ),
                    ))
                });
        }
        let summary = [
            Outcome::Success,
            Outcome::Failure,
            Outcome::TimedOut,
            Outcome::Cancelled,
            Outcome::Unknown,
        ]
        .into_iter()
        .map(|r| format!("{} {}", r.label(), s.count(r)))
        .collect::<Vec<_>>()
        .join("    ");
        col()
            .min_h_0()
            .flex_1()
            .gap_2()
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(muted(summary).flex_1())
                    .child(if s.done {
                        btn("batch-new", i18n::t("清除结果并新建"))
                            .on_click(cx.listener(|d, _, w, cx| d.reset_job(None, w, cx)))
                    } else {
                        btn("batch-stop", i18n::t("请求全部停止"))
                            .danger()
                            .on_click(cx.listener(|d, _, _, cx| {
                                if let Some(j) = &d.ops.job {
                                    j.control.cancel();
                                    cx.notify();
                                }
                            }))
                    }),
            )
            .child(muted(i18n::fmt!("批次  {}", "Batch  {}", s.job)))
            .child(limit(job.parallel, job.seconds, job.stop_on_failure))
            .when_some(s.warning.clone(), |v, n| v.child(risk(n)))
            .child(self.tool_scroll.body("batch-progress").flex_1().children(
                s.tasks.iter().enumerate().map(|(i, t)| {
                    let stopping = job.control.stopping(i);
                    let (label, color) = match t.state {
                        Phase::Complete(outcome) => (outcome.label(), outcome_color(outcome)),
                        _ if stopping => (i18n::t("请求停止中"), AMBER),
                        Phase::Queued => (i18n::t("排队中"), MUTED),
                        Phase::Running => (i18n::t("执行中"), INFO),
                    };
                    block()
                        .id(("result", i))
                        .child(
                            row()
                                .gap_2()
                                .child(div().text_color(rgb(color)).child(label))
                                .child(host_row(&job.hosts[i]).flex_1())
                                .child(if matches!(t.state, Phase::Complete(_)) {
                                    btn("batch-details", i18n::t("查看结果")).on_click(cx.listener(
                                        move |d, _, _, cx| {
                                            if let Some(e) = d.ops_mut() {
                                                e.step = Step::Details(i);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                } else {
                                    btn("batch-stop-one", i18n::t("请求停止"))
                                        .disabled_when(stopping, i18n::t("已请求停止"))
                                        .on_click(cx.listener(move |d, _, _, cx| {
                                            if let Some(job) = &d.ops.job {
                                                job.control.cancel_one(i);
                                                cx.notify();
                                            }
                                        }))
                                }),
                        )
                        .child(muted(format!(
                            "{}   {}   {:.2} s",
                            t.note,
                            t.code.map_or_else(String::new, |n| format!("exit {n}")),
                            t.elapsed.as_secs_f64()
                        )))
                }),
            ))
    }
}
