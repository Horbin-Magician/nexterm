use super::*;
use health::{Monitor, Sample, Sort, Usage};
use std::sync::Arc;

fn pct(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |n| format!("{n:.1}%"))
}
fn space(n: u64) -> String {
    if n < 1024 * 1024 {
        format!("{} KiB", n / 1024)
    } else if n < 1024 * 1024 * 1024 {
        format!("{:.1} MiB", n as f64 / 1048576.)
    } else {
        format!("{:.1} GiB", n as f64 / 1073741824.)
    }
}
fn usage(v: Option<Usage>) -> String {
    v.map_or_else(
        || "—".into(),
        |u| {
            if u.total == 0 {
                i18n::t("未启用").into()
            } else {
                format!("{} / {}", space(u.used), space(u.total))
            }
        },
    )
}
fn cell(label: &'static str, value: String) -> Div {
    col()
        .flex_1()
        .min_w(px(152.))
        .bg(rgb(BG))
        .rounded_md()
        .px_3()
        .py_2()
        .child(muted(label))
        .child(
            div()
                .text_color(rgb(TEXT))
                .font_weight(FontWeight::SEMIBOLD)
                .child(value),
        )
}
fn values(s: &Sample) -> Div {
    let net = |rx| {
        s.network.map_or_else(
            || "—".into(),
            |(a, b)| format!("{}/s", space(if rx { a as u64 } else { b as u64 })),
        )
    };
    col()
        .gap_2()
        .flex_shrink_0()
        .child(row().flex_wrap().gap_2().children([
            cell("CPU", pct(s.cpu)),
            cell(i18n::t("内存"), usage(s.memory)),
            cell("Swap", usage(s.swap)),
        ]))
        .child(row().flex_wrap().gap_2().children([
            cell(i18n::t("磁盘  /"), usage(s.root)),
            cell(i18n::t("接收"), net(true)),
            cell(i18n::t("发送"), net(false)),
        ]))
        .child(
            row().flex_wrap().gap_2().children([
                cell(
                    i18n::t("负载  1 / 5 / 15 分钟"),
                    s.load
                        .map_or_else(|| "—".into(), |[a, b, c]| format!("{a:.2}  {b:.2}  {c:.2}")),
                ),
                cell(
                    i18n::t("运行时间"),
                    s.uptime.map_or_else(
                        || "—".into(),
                        |t| {
                            let v = t.as_secs();
                            i18n::fmt!(
                                "{} 天 {:02}:{:02}",
                                "{} days {:02}:{:02}",
                                v / 86400,
                                v / 3600 % 24,
                                v / 60 % 60
                            )
                        },
                    ),
                ),
                cell(
                    i18n::t("SSH 通道往返"),
                    format!("{:.1} ms", s.latency.as_secs_f64() * 1000.),
                ),
            ]),
        )
        .when_some(s.temporary, |v, volume| {
            v.child(muted(i18n::fmt!(
                "独立卷  /tmp   {}",
                "Separate volume  /tmp   {}",
                usage(Some(volume))
            )))
        })
        .child(muted(format!(
            "{}   ·   Linux {}",
            s.os.as_deref().unwrap_or("—"),
            s.kernel.as_deref().unwrap_or("—")
        )))
        .child(muted(i18n::t(
            "— 表示数据不可用或正在等待下一次采样。网络速率排除回环接口。",
        )))
}

impl Workspace {
    fn sample_now(&mut self, stop: bool, cx: &mut Context<Self>) {
        let Some(e) = self.ops_editor() else {
            return;
        };
        let Some(h) = self.ops_current(e, cx) else {
            return self.ops_error(i18n::t("请先选择在线 SSH 会话"), cx);
        };
        let processes = e.view == View::Processes;
        let value = string(&e.seconds, cx).parse::<u32>().unwrap_or_default();
        let next = if stop {
            None
        } else {
            match h.target.connection.monitor(&self.runtime, value, processes) {
                Ok(m) => Some(m),
                Err(err) => return self.ops_error(err, cx),
            }
        };
        if let Some(tab) = self.tab(h.id, cx) {
            tab.update(cx, |t, cx| {
                if let Some(m) = &next {
                    let mut changes = m.updates.clone();
                    cx.spawn(async move |weak, cx| {
                        while changes.changed().await.is_ok() {
                            if weak.update(cx, |_, cx| cx.notify()).is_err() {
                                return;
                            }
                        }
                    })
                    .detach();
                }
                t.monitor = next;
                cx.notify();
            });
        }
        self.tool_error = None;
        if let Some(e) = self.ops_mut() {
            e.note = None;
            e.page = 0;
        }
        cx.notify();
    }
    fn pick_process(&mut self, sample: &Sample, pid: u32, cx: &mut Context<Self>) {
        let Some(h) = self.ops_editor().and_then(|e| self.ops_current(e, cx)) else {
            return;
        };
        let Some(m) = self.tab(h.id, cx).and_then(|t| t.read(cx).monitor.as_ref()) else {
            return;
        };
        match m.select_displayed(sample, pid) {
            Ok(item) => {
                if let Some(e) = self.ops_mut() {
                    e.step = Step::Kill(h, item);
                    e.note = None;
                }
                self.tool_error = None;
            }
            Err(err) => self.tool_error = Some(err.to_string()),
        }
        cx.notify();
    }
    fn send_signal(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.ops.signal.is_some() || lock::active(cx) {
            return;
        }
        let Some(dir) = self.directory.clone() else {
            return self.ops_error(i18n::t("找不到配置目录"), cx);
        };
        let Some(e) = self.ops_mut() else {
            return;
        };
        let token = e.token;
        let Step::Kill(host, selection) = std::mem::replace(&mut e.step, Step::Home) else {
            return;
        };
        if !self
            .ops_host(host.id, cx)
            .is_some_and(|now| host.same(&now) && selection.same(&now.target.connection))
        {
            return self.ops_error(i18n::t("连接已变化，未发送信号"), cx);
        }
        let stop = CancellationToken::new();
        self.ops.signal = Some(stop.clone());
        self.tool_error = None;
        let handle = self
            .runtime
            .spawn(async move { selection.confirm(&dir, host.profile.id, &stop).await });
        cx.spawn_in(w, async move |ui, cx| {
            let result = handle
                .await
                .context(i18n::t("请求中断，结果未知"))
                .and_then(|v| v);
            let _ = ui.update_in(cx, |d, w, cx| {
                d.ops.signal = None;
                if let Some(e) = d.ops_mut().filter(|e| e.token == token) {
                    match result {
                        Ok(r) if r.outcome == Outcome::Success && !r.audit_failed => {
                            e.note = Some(r.note.into())
                        }
                        Ok(r) => {
                            d.tool_error = Some(format!(
                                "{}{}",
                                r.note,
                                if r.audit_failed {
                                    i18n::t("。审计写入失败")
                                } else {
                                    ""
                                }
                            ))
                        }
                        Err(err) => d.tool_error = Some(err.to_string()),
                    }
                }
                d.finish_when_idle(w, cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn rotate_host(&mut self, cx: &mut Context<Self>) {
        let options = self.online(cx);
        if options.is_empty() {
            return;
        }
        let next = self
            .ops_editor()
            .and_then(|e| options.iter().position(|h| Some(h.id) == e.host))
            .map_or(0, |i| (i + 1) % options.len());
        let id = options[next].id;
        let n = self
            .tab(id, cx)
            .and_then(|t| t.read(cx).monitor.as_ref())
            .map_or(5, |m| m.interval.as_secs());
        if let Some(e) = self.ops_mut() {
            e.host = Some(id);
            e.seconds.update(cx, |f, cx| f.set(&n.to_string(), cx));
            e.note = None;
            e.page = 0;
        }
        self.tool_error = None;
        cx.notify();
    }
    pub(super) fn host_picker(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let h = self.ops_current(e, cx);
        row()
            .flex_shrink_0()
            .gap_2()
            .child(
                div().flex_1().min_w_0().child(
                    h.as_ref()
                        .map_or_else(|| muted(i18n::t("请先连接 SSH 主机")), host_row),
                ),
            )
            .when(self.online(cx).len() > usize::from(h.is_some()), |s| {
                s.child(
                    btn("ops-next-host", i18n::t("切换主机"))
                        .on_click(cx.listener(|d, _, _, cx| d.rotate_host(cx))),
                )
            })
    }
    pub(super) fn health_view(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let mut body = col().gap_2().min_h_0().flex_1();
        if let Step::Kill(h, p) = &e.step {
            return body.child(self.tool_scroll.body("check-signal").flex_1()
                .child(host_row(h))
                .child(block().child(format!("PID {}   {}",p.process().pid(),p.process().name())))
                .child(risk(i18n::t("向上述进程发送 SIGTERM？该进程可能丢失未保存的数据。")))
                .child(muted(i18n::t("将在同一连接复核系统启动标识、PID、进程名称与启动时间。需要支持 pidfd 的 Linux 和 Python 3.9+。"))))
                .child(row().child(btn("confirm-signal",i18n::t("确认发送 SIGTERM")).danger().on_click(cx.listener(|d,_,w,cx|d.send_signal(w,cx)))));
        }
        body = body.child(self.host_picker(e, cx));
        let Some(h) = self.ops_current(e, cx) else {
            return body;
        };
        let monitor = self.tab(h.id, cx).and_then(|t| t.read(cx).monitor.as_ref());
        let procs = e.view == View::Processes;
        let title = match (procs, monitor) {
            (true, Some(m)) if m.processes => i18n::t("更新间隔"),
            (true, _) => i18n::t("采集进程"),
            (false, Some(m)) if !m.processes => i18n::t("更新间隔"),
            (false, Some(_)) => i18n::t("仅采集资源"),
            _ => i18n::t("开始采集"),
        };
        body = body.child(
            row()
                .gap_2()
                .flex_wrap()
                .child(muted(i18n::t("间隔（秒）")))
                .child(div().w(px(72.)).child(e.seconds.clone()))
                .child(
                    btn("health-start", title)
                        .primary(true)
                        .on_click(cx.listener(|d, _, _, cx| d.sample_now(false, cx))),
                )
                .when(monitor.is_some(), |s| {
                    s.child(
                        btn("health-stop", i18n::t("停止采集"))
                            .on_click(cx.listener(|d, _, _, cx| d.sample_now(true, cx))),
                    )
                }),
        );
        let Some(m) = monitor.filter(|m| !procs || m.processes) else {
            return body.child(self.tool_scroll.body("health-start-help").child(block()
                .child(i18n::t("Linux · 使用当前 SSH 连接"))
                .child(muted(i18n::t("定期读取 /proc 和磁盘用量。不会安装代理，断开后停止，不自动恢复。")))
                .child(if procs{risk(i18n::t("进程采集将额外读取 PID、名称、CPU 和内存。仅在内存中保留当前样本。"))}else{muted(i18n::t("基础资源采集不读取进程列表。"))})));
        };
        let state = m.updates.borrow().clone();
        if let Some(err) = state.error {
            body = body.child(risk(err));
        }
        if let Some(s) = state.sample {
            let expired = state.error.is_some() || s.stale(m.interval);
            body = body.child(
                muted(i18n::fmt!(
                    "{}  ·  {} 秒一次  ·  {}{}",
                    "{}  ·  every {} s  ·  {}{}",
                    s.timestamp,
                    m.interval.as_secs(),
                    if expired {
                        i18n::t("样本过期")
                    } else {
                        i18n::t("采集中")
                    },
                    if m.processes {
                        i18n::t("  ·  含进程")
                    } else {
                        ""
                    }
                ))
                .text_color(rgb(if expired { AMBER } else { ACCENT })),
            );
            if procs {
                return body.child(self.process_table(e, m, s, cx));
            }
            body.child(
                self.tool_scroll
                    .body("resource-values")
                    .flex_1()
                    .child(values(&s)),
            )
        } else if state.error.is_none() {
            body.child(muted(i18n::t("等候首个样本…")))
        } else {
            body
        }
    }
    fn process_table(&self, e: &Editor, m: &Monitor, s: Arc<Sample>, cx: &Context<Self>) -> Div {
        let list = s.matching(&string(&e.filter, cx), e.sort, e.reverse);
        let n = list.len();
        let start = e.page.min(n.saturating_sub(1) / 40) * 40;
        let disabled =
            m.updates.borrow().error.is_some() || s.stale(m.interval) || self.ops.signal.is_some();
        col()
            .min_h_0()
            .flex_1()
            .gap_1()
            .child(muted(i18n::t(
                "按名称、PID 或 cpu>5、mem>100（MiB）筛选。CPU 为整机占比。",
            )))
            .child(
                row()
                    .flex_wrap()
                    .gap_1()
                    .child(div().flex_1().min_w(px(110.)).child(e.filter.clone()))
                    .children(
                        [
                            (Sort::Pid, "sort-pid", "PID"),
                            (Sort::Name, "sort-name", i18n::t("名称")),
                            (Sort::Cpu, "sort-cpu", "CPU"),
                            (Sort::Memory, "sort-mem", i18n::t("内存")),
                        ]
                        .into_iter()
                        .map(|(key, id, label)| {
                            btn(id, label).selected(e.sort == key).on_click(cx.listener(
                                move |d, _, _, cx| {
                                    if let Some(e) = d.ops_mut() {
                                        e.reverse = if e.sort == key {
                                            !e.reverse
                                        } else {
                                            matches!(key, Sort::Cpu | Sort::Memory)
                                        };
                                        e.sort = key;
                                        e.page = 0;
                                        cx.notify();
                                    }
                                },
                            ))
                        }),
                    )
                    .child(muted(if e.reverse { "↓" } else { "↑" })),
            )
            .when(s.partial, |v| {
                v.child(risk(i18n::t("部分进程不可读或已超过 4096 项。")))
            })
            .child(
                self.tool_scroll
                    .body("process-rows")
                    .flex_1()
                    .gap_0()
                    .children(list.into_iter().skip(start).take(40).map(|p| {
                        let pid = p.pid();
                        let shown = s.clone();
                        row()
                            .id(("proc", pid as usize))
                            .gap_1()
                            .h(px(36.))
                            .flex_shrink_0()
                            .border_b_1()
                            .border_color(rgb(RULE))
                            .child(muted(pid.to_string()).w(px(68.)))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(p.name().to_owned()),
                            )
                            .child(muted(pct(p.cpu())).w(px(72.)))
                            .child(muted(p.memory().map_or_else(|| "—".into(), space)).w(px(96.)))
                            .child(
                                btn("select-process", i18n::t("终止…"))
                                    .danger()
                                    .disabled_when(
                                        disabled || pid <= 1,
                                        i18n::t("进程受保护或采样已过期"),
                                    )
                                    .on_click(cx.listener(move |d, _, _, cx| {
                                        d.pick_process(&shown, pid, cx)
                                    })),
                            )
                    })),
            )
            .child(self.pages(e, n, cx))
    }
}
