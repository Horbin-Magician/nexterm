use super::*;
impl Workspace {
    pub(super) fn prepare_command(
        &mut self,
        kind: Delivery,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let result = (|| {
            let e = self.palette().context(i18n::t("命令面板已关闭"))?;
            ensure!(!e.body.read(cx).composing(), i18n::t("请先完成输入法编辑"));
            let parsed = Template::parse(e.body.read(cx).text())?;
            ensure!(
                e.posix || parsed.parameters.is_empty(),
                i18n::t("参数模板仅支持 Bash 和 zsh，请先确认 Shell 类型")
            );
            if e.broadcast {
                ensure!(
                    kind == Delivery::Broadcast,
                    i18n::t("广播需要单独的发送确认")
                );
            } else {
                e.targets = vec![
                    e.original
                        .clone()
                        .context(i18n::t("请先进入在线的普通终端"))?,
                ];
            }
            ensure!(!e.targets.is_empty(), i18n::t("请选择目标窗格"));
            ensure!(
                parsed.parameters.is_empty() || e.targets.iter().all(|t| t.accepts_posix),
                i18n::t("目标包含非 Bash 或 zsh 的本地终端，无法使用参数模板")
            );
            e.sending = kind;
            e.arguments = parsed
                .parameters
                .into_iter()
                .enumerate()
                .map(|(i, p)| {
                    let field = Field::new(
                        cx,
                        10 + i as isize,
                        if p.secret {
                            i18n::t("敏感参数 · 必填")
                        } else {
                            i18n::t("必填")
                        },
                        p.default.as_deref().unwrap_or(""),
                        p.secret,
                    );
                    (p, field)
                })
                .collect();
            if let Some((_, f)) = e.arguments.first() {
                focus(f, w, cx);
                e.page = Page::Values;
            } else {
                self.preview_values(w, cx)?;
            }
            Ok::<_, anyhow::Error>(())
        })();
        self.tool_error = result.err().map(|e| e.to_string());
        cx.notify();
    }
    fn preview_values(&mut self, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        let e = self.palette().context(i18n::t("命令已取消"))?;
        let parsed = Template::parse(e.body.read(cx).text())?;
        let values = e
            .arguments
            .iter()
            .map(|(_, f)| {
                ensure!(!f.read(cx).composing(), i18n::t("请先结束输入法编辑"));
                Ok(Zeroizing::new(f.read(cx).text().to_owned()))
            })
            .collect::<Result<Vec<_>>>()?;
        let expanded = parsed.expand(&values, e.posix)?;
        ensure!(
            !expanded.command.contains(['\n', '\t'])
                || e.targets.iter().all(|t| t.mode.bracketed_paste),
            i18n::t("目标未启用括号粘贴，请使用单行命令")
        );
        e.expanded = Some(expanded);
        e.arguments.clear();
        e.page = Page::Preview;
        self.tool_focus.focus(w, cx);
        Ok(())
    }
    pub(super) fn expand_values(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.tool_error = self.preview_values(w, cx).err().map(|e| e.to_string());
        if self.tool_error.is_some()
            && let Some(e) = self.editor()
            && let Some((_, input)) = e.arguments.iter().find(|(p, f)| {
                f.read(cx).composing() || (p.default.is_none() && f.read(cx).text().is_empty())
            })
        {
            focus(input, w, cx);
        }
        cx.notify();
    }
    pub(super) fn broadcast_write(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.palette() else { return };
        if e.targets.is_empty() {
            self.tool_error = Some(i18n::t("请勾选至少一个在线目标").into());
        } else {
            e.broadcast = true;
            // The original pane's shell selection says nothing about the
            // other recipients. Confirm it again after a target change.
            e.posix = false;
            e.page = Page::Write;
            focus(&e.body, w, cx);
            self.tool_error = None;
        }
        cx.notify();
    }
    pub(in crate::workspace) fn invalidate_targets(&mut self, cx: &mut Context<Self>) {
        if self.editor().is_some_and(|e| {
            (e.broadcast || matches!(e.page, Page::Values | Page::Preview | Page::Production))
                && e.targets
                    .iter()
                    .any(|t| self.tab(t.id, cx).is_none_or(|v| !t.valid(v.read(cx))))
        }) {
            self.cancel_broadcast(
                i18n::t("目标连接、终端模式或生产标记已变化，已停止发送。请重新选择目标。"),
                cx,
            );
        }
    }
    pub(super) fn cancel_broadcast(&mut self, note: &str, cx: &mut Context<Self>) {
        if let Some(e) = self.palette() {
            e.broadcast = false;
            e.targets.clear();
            e.expanded = None;
            e.arguments.clear();
            e.page = Page::Write;
            e.note = Some(note.into());
            self.tool_error = None;
            cx.notify();
        }
    }
    pub(super) fn deliver(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if crate::workspace::lock::active(cx) {
            return;
        }
        self.invalidate_targets(cx);
        let Some(e) = self.editor() else { return };
        if !matches!(e.page, Page::Preview | Page::Production) || e.targets.is_empty() {
            return;
        }
        if e.page == Page::Preview
            && e.targets.iter().any(|t| t.production)
            && (e.broadcast || e.sending != Delivery::Insert)
        {
            self.palette().unwrap().page = Page::Production;
            cx.notify();
            return;
        }
        let Some(expanded) = e.expanded.as_ref() else {
            return;
        };
        let execute = e.sending != Delivery::Insert;
        let sensitive = expanded.sensitive;
        let broadcast = e.broadcast;
        let mut refused = vec![];
        for target in &e.targets {
            let Some(tab) = self.tab(target.id, cx).cloned() else {
                continue;
            };
            let queued = tab.update(cx, |t, cx| {
                let session = t.session.as_ref().context(i18n::t("终端已关闭"))?;
                if sensitive && let Some(log) = t.output_log.as_ref() {
                    log.pause(true);
                }
                let result = session.submit(expanded.command.clone(), target.mode, execute)?;
                let generation = t.generation;
                let history_epoch = t.history_epoch;
                let history = (execute && !sensitive && t.history.is_some())
                    .then(|| expanded.command.clone());
                cx.spawn(async move |weak, cx| {
                    let ack = result
                        .await
                        .context(i18n::t("通道已关闭，发送结果未知"))
                        .and_then(|r| r);
                    let _ = weak.update(cx, |t, cx| {
                        if t.generation != generation {
                            return;
                        }
                        match ack {
                            Ok(()) => {
                                if t.history_epoch == history_epoch
                                    && let (Some(body), Some(store)) = (history, &mut t.history)
                                {
                                    if store.front().map(|v| v.as_ref()) != Some(&body) {
                                        store.push_front(std::rc::Rc::new(body));
                                    }
                                    store.truncate(200);
                                }
                                let label = if sensitive {
                                    i18n::t("敏感命令已提交。若有输出日志，已暂停。")
                                } else if execute {
                                    i18n::t("已提交，执行结果请查看终端")
                                } else {
                                    i18n::t("已插入，按回车执行")
                                };
                                t.terminal_notice(label.to_owned(), cx);
                            }
                            Err(err) => t.terminal_notice(err.to_string(), cx),
                        }
                        cx.notify();
                    });
                })
                .detach();
                Ok::<_, anyhow::Error>(())
            });
            if queued.is_err() {
                refused.push(format!("#{}", target.id.0));
            }
        }
        if !refused.is_empty() {
            self.cancel_broadcast(
                &i18n::fmt!(
                    "以下窗格未入队 {}。请逐项核对其他终端，避免重复执行。",
                    "Could not queue for panes {}. Check the other terminals before retrying.",
                    refused.join("、")
                ),
                cx,
            );
        } else if broadcast {
            let e = self.palette().unwrap();
            e.expanded = None;
            e.page = Page::Write;
            e.note = Some(i18n::fmt!(
                "已向 {} 个窗格提交。执行结果请查看各终端。",
                "Sent to {} panes. Check each terminal for results.",
                e.targets.len()
            ));
            e.body.update(cx, |f, cx| {
                f.take(cx);
            });
            e.name.update(cx, |f, cx| f.set("", cx));
            e.id = None;
            focus(&e.body, w, cx);
            cx.notify();
        } else {
            self.close_tool(w, cx);
        }
    }
    pub(crate) fn startup_prompt(
        &mut self,
        action: &Launch,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(command) = action.render() else { return };
        let mut e = Editor::new(self, cx);
        let Some(current) = e.original.clone() else {
            return;
        };
        if command.contains(['\n', '\t']) && !current.mode.bracketed_paste {
            if let Some(t) = self.active(cx) {
                t.update(cx, |t, cx| {
                    t.terminal_notice(i18n::t("登录动作需要括号粘贴，已跳过"), cx)
                });
            }
            return;
        }
        e.targets = vec![current];
        e.page = Page::Preview;
        e.sending = Delivery::Startup;
        e.expanded = Some(Expansion {
            command: Zeroizing::new(command.clone()),
            preview: command,
            sensitive: false,
        });
        self.open_tool(Tool::Commands(Box::new(e)), None, w, cx);
    }
}
