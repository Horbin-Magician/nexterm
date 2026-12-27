use super::*;

fn muted(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(SUBTLE))
        .child(text.into())
}
fn risk(text: &'static str) -> Div {
    div().text_size(px(13.)).text_color(rgb(AMBER)).child(text)
}
fn compact(id: &'static str, label: &'static str) -> Button {
    Button::action(id, label).compact()
}
fn target(t: &Target) -> Div {
    row()
        .gap_2()
        .when(t.production, |s| s.child(production_label()))
        .child(div().min_w_0().flex_1().child(t.label.clone()))
}
fn content() -> Div {
    col().min_h_0().flex_1().gap_2()
}
fn code(text: String) -> Stateful<Div> {
    div()
        .id("command-preview")
        .bg(rgb(BG))
        .border_1()
        .border_color(rgb(RULE))
        .rounded_md()
        .min_h_0()
        .flex_1()
        .overflow_y_scroll()
        .p_3()
        .font_family(MONO)
        .child(text)
}
impl Workspace {
    fn command_item(&self, e: &Editor, i: usize, cx: &Context<Self>) -> Stateful<Div> {
        let item = &e.rows[i];
        let choice = item.choice.clone();
        row()
            .id(("command-item", i))
            .map(smoke_target!(Command(i)))
            .w_full()
            .h(px(36.))
            .gap_2()
            .px_2()
            .rounded_md()
            .cursor_pointer()
            .when_else(
                e.cursor == i,
                |s| s.bg(rgb(SELECTED)),
                |s| s.hover(|s| s.bg(rgb(HOVER))),
            )
            .child(
                muted(item.kind)
                    .w(px(42.))
                    .text_color(rgb(if e.cursor == i { ACCENT } else { MUTED })),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(item.title.clone()),
            )
            .child(muted(item.extra.clone()).max_w(relative(0.5)).truncate())
            .child(icon("chevron", SUBTLE, 14.))
            .on_click(cx.listener(move |d, _, w, cx| d.choose(choice.clone(), w, cx)))
    }
    fn command_picker(&self, e: &Editor, cx: &Context<Self>) -> Div {
        content()
            .child(e.search.clone())
            .when(e.rows.is_empty(), |s| {
                s.child(muted(i18n::t("未找到匹配项")))
            })
            .child(
                div().flex_1().min_h_0().child(
                    uniform_list(
                        "commands",
                        e.rows.len(),
                        cx.processor(|d, r: std::ops::Range<usize>, _, cx| {
                            let Some(e) = d.editor() else { return vec![] };
                            r.filter(|i| *i < e.rows.len())
                                .map(|i| d.command_item(e, i, cx))
                                .collect()
                        }),
                    )
                    .track_scroll(&e.offset)
                    .size_full(),
                ),
            )
            .child(
                row()
                    .gap_2()
                    .child(muted(if e.page == Page::History {
                        i18n::t("↑ ↓ 选择    Enter 载入草稿    Esc 返回")
                    } else {
                        i18n::t("↑ ↓ 选择    Enter 打开    Esc 关闭")
                    }))
                    .child(div().flex_1())
                    .when(e.page == Page::Search, |s| {
                        s.child(
                            compact("command-new", i18n::t("新建片段"))
                                .glyph("plus")
                                .on_click(cx.listener(|d, _, w, cx| d.choose(Choice::New, w, cx))),
                        )
                    }),
            )
    }
    fn command_write(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let favorite = compact("snippet-favorite", i18n::t("收藏"))
            .selected(e.favorite)
            .on_click(cx.listener(|d, _, _, cx| {
                if let Some(e) = d.palette() {
                    e.favorite = !e.favorite;
                    cx.notify();
                }
            }));
        let template = compact("posix-template", "Bash / zsh")
            .selected(e.posix)
            .on_click(cx.listener(|d, _, _, cx| {
                if let Some(e) = d.palette() {
                    e.posix = !e.posix;
                    cx.notify();
                }
            }));
        let header = row()
            .gap_2()
            .child(div().flex_1().min_w_0().child(e.name.clone()))
            .child(div().flex_1().min_w_0().child(e.group.clone()))
            .child(favorite);
        content()
            .child(header)
            .child(div().flex_1().min_h(px(76.)).child(e.body.clone()))
            .when_some(e.body.read(cx).edit_error(), |s, error| s.child(risk(error)))
            .child(muted(i18n::t("每个参数独占一个单词。用 {{name}}、{{dir=/tmp}}、{{!secret}} 指定必填、默认和敏感值。")))
            .child(row().gap_2().child(template)
                .child(risk(i18n::t("片段以明文保存。请勿在正文或默认值中填写凭据。"))))
            .child(self.command_actions(e, cx))
    }

    fn command_actions(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let targets = if e.broadcast {
            i18n::t("更改目标")
        } else {
            i18n::t("广播")
        };
        let select = compact("snippet-targets", targets)
            .disabled_when(self.tabs.is_empty(), i18n::t("请先连接终端"))
            .on_click(cx.listener(|d, _, w, cx| {
                if let Some(e) = d.palette() {
                    e.broadcast = true;
                    e.page = Page::Targets;
                    d.tool_focus.focus(w, cx);
                    cx.notify();
                }
            }));
        let actions = row()
            .flex_wrap()
            .gap_1()
            .child(
                compact("snippet-save", i18n::t("保存片段"))
                    .glyph("save")
                    .on_click(cx.listener(|d, _, w, cx| d.save_snippet(false, w, cx))),
            )
            .when(e.id.is_some(), |s| {
                s.child(
                    compact("snippet-remove", i18n::t("删除"))
                        .danger()
                        .on_click(cx.listener(|d, _, _, cx| {
                            if let Some(e) = d.palette() {
                                e.page = Page::Remove;
                                cx.notify();
                            }
                        })),
                )
            })
            .child(div().flex_1())
            .child(select);
        if e.broadcast {
            return actions.child(
                compact("preview-broadcast", i18n::t("预览广播"))
                    .primary(true)
                    .on_click(
                        cx.listener(|d, _, w, cx| d.prepare_command(Delivery::Broadcast, w, cx)),
                    ),
            );
        }
        let offline = e.original.is_none();
        let hint = i18n::t("请从在线窗格打开命令面板");
        actions
            .child(
                compact("preview-run", i18n::t("预览执行"))
                    .disabled_when(offline, hint)
                    .on_click(
                        cx.listener(|d, _, w, cx| d.prepare_command(Delivery::Execute, w, cx)),
                    ),
            )
            .child(
                compact("preview-insert", i18n::t("预览插入"))
                    .primary(true)
                    .disabled_when(offline, hint)
                    .on_click(
                        cx.listener(|d, _, w, cx| d.prepare_command(Delivery::Insert, w, cx)),
                    ),
            )
    }

    fn command_targets(&self, e: &Editor, cx: &Context<Self>) -> Div {
        content()
            .child(muted(i18n::t(
                "仅发送这里确认的命令。切换目标后需要重新预览。离线、重连或锁定会停止广播。",
            )))
            .child(
                self.tool_scroll.body("possible-targets").flex_1().children(
                    self.tabs
                        .iter()
                        .filter_map(|tab| Target::current(tab.read(cx)))
                        .map(|t| {
                            let selected = e.targets.iter().any(|s| s.id == t.id);
                            row()
                                .id(("target", t.id.0))
                                .map(smoke_target!(Recipient(t.id)))
                                .p_2()
                                .gap_2()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(rgb(if selected { SELECTED } else { BG }))
                                .hover(|s| s.bg(rgb(HOVER)))
                                .child(icon(
                                    if selected { "check" } else { "plus" },
                                    if selected { ACCENT } else { SUBTLE },
                                    16.,
                                ))
                                .child(target(&t).flex_1())
                                .on_click(cx.listener(move |d, _, _, cx| {
                                    if let Some(e) = d.palette() {
                                        if let Some(i) = e.targets.iter().position(|v| v.id == t.id)
                                        {
                                            e.targets.remove(i);
                                        } else {
                                            e.targets.push(t.clone());
                                        }
                                        d.tool_error = None;
                                        cx.notify();
                                    }
                                }))
                        }),
                ),
            )
            .child(
                row().justify_end().child(
                    Button::action("set-recipients", i18n::t("编写广播命令"))
                        .primary(true)
                        .disabled_when(e.targets.is_empty(), i18n::t("请先选择目标"))
                        .on_click(cx.listener(|d, _, w, cx| d.broadcast_write(w, cx))),
                ),
            )
    }
    fn command_review(&self, e: &Editor, cx: &Context<Self>) -> Div {
        if e.page == Page::Values {
            return content()
                .child(self.tool_scroll.body("parameter-values").flex_1().children(
                    e.arguments.iter().map(|(p, f)| {
                        col()
                            .gap_1()
                            .child(muted(format!(
                                "{}   {}",
                                p.name,
                                if p.secret {
                                    i18n::t("敏感值 · 不保存")
                                } else if p.default.is_some() {
                                    i18n::t("留空使用默认值")
                                } else {
                                    i18n::t("必填")
                                }
                            )))
                            .child(f.clone())
                    }),
                ))
                .child(
                    row().justify_end().child(
                        Button::action("resolve-parameters", i18n::t("预览最终命令"))
                            .primary(true)
                            .on_click(cx.listener(|d, _, w, cx| d.expand_values(w, cx))),
                    ),
                );
        }
        let Some(expanded) = &e.expanded else {
            return div();
        };
        let prod = e.page == Page::Production;
        let next = !prod && e.targets.iter().any(|t| t.production) && e.sending != Delivery::Insert;
        let caption = if prod {
            i18n::t("已核对生产环境，执行")
        } else if next {
            i18n::t("核对生产目标")
        } else {
            match e.sending {
                Delivery::Insert => i18n::t("仅插入"),
                Delivery::Execute => i18n::t("立即执行"),
                Delivery::Broadcast => i18n::t("确认广播执行"),
                Delivery::Startup => i18n::t("仅本次执行登录动作"),
            }
        };
        content()
            .when(prod, |s| {
                s.child(risk(i18n::t(
                    "请单独核对以下生产环境。确认后将向完整目标清单执行。",
                )))
            })
            .when(prod || !e.broadcast, |s| {
                s.child(
                    self.tool_scroll
                        .body("review-recipients")
                        .max_h(px(125.))
                        .children(
                            e.targets
                                .iter()
                                .filter(|t| !prod || t.production)
                                .map(target),
                        ),
                )
            })
            .when(expanded.sensitive, |s| {
                s.child(risk(i18n::t(
                    "敏感值不会写入工具历史。输出日志会暂停，但远端仍可能回显或记录命令。",
                )))
            })
            .child(code(expanded.preview.clone()))
            .child(
                row()
                    .gap_2()
                    .child(muted(if e.sending == Delivery::Insert {
                        i18n::t("不发送回车")
                    } else {
                        i18n::t("请确认每个目标均停在空白 Shell 提示符。")
                    }))
                    .child(div().flex_1())
                    .child(
                        (if prod {
                            Button::action("production-send", caption).danger()
                        } else {
                            Button::action("submit-command", caption).primary(true)
                        })
                        .on_click(cx.listener(|d, _, w, cx| d.deliver(w, cx))),
                    ),
            )
    }
    fn set_history(&mut self, enabled: bool, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.command_owner(cx) {
            tab.update(cx, |t, _| {
                t.history_epoch += 1;
                t.history = enabled.then(Default::default);
            });
        }
        if let Some(e) = self.palette() {
            e.search.update(cx, |f, cx| f.set("", cx));
            if enabled {
                focus(&e.search, w, cx);
            } else {
                self.tool_focus.focus(w, cx);
            }
        }
        self.refresh_suggestions(cx);
    }
    fn history_view(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let Some(tab) = self.command_owner(cx) else {
            return div().child(i18n::t("连接已更换"));
        };
        let enabled = tab.read(cx).history.is_some();
        content()
            .child(muted(i18n::t("仅记录本面板主动执行、未标记为敏感的命令。最多 200 条，仅存内存，关闭窗格或停用后清除。")))
            .child(row().gap_2()
                .child(compact("toggle-history", if enabled { i18n::t("停用并清除") } else { i18n::t("在当前窗格启用") })
                    .selected(enabled)
                    .on_click(cx.listener(move |d, _, w, cx| d.set_history(!enabled, w, cx))))
                .when(enabled, |s| s.child(compact("clear-history", i18n::t("清空"))
                    .on_click(cx.listener(|d, _, w, cx| d.set_history(true, w, cx))))))
            .when(enabled, |s| s.child(self.command_picker(e, cx)))
    }
    fn startup_view(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let Some(setup) = e.startup.as_ref() else {
            return div();
        };
        let active = e.library.data.launch(&setup.profile).is_some();
        let preview = e.page == Page::Enable;
        content()
            .child(div().child(endpoint::full(&setup.profile)))
            .child(muted(i18n::t(
                "仅限手动登录。连接成功后单独确认一次。自动重连、布局恢复和导入不会执行。",
            )))
            .child(risk(i18n::t(
                "Bash / zsh。设置保存在本机明文文件，请勿填写凭据。",
            )))
            .when_else(
                preview,
                |s| {
                    s.child(code(
                        setup
                            .review
                            .as_ref()
                            .and_then(|r| r.render().ok())
                            .unwrap_or_default(),
                    ))
                },
                |s| {
                    s.child(setup.cwd.clone())
                        .child(muted(i18n::t("环境变量，每行 NAME=value")))
                        .child(div().h(px(78.)).child(setup.environment.clone()))
                        .child(muted(i18n::t("登录后命令")))
                        .child(div().flex_1().min_h(px(76.)).child(setup.command.clone()))
                },
            )
            .child(
                row()
                    .gap_2()
                    .when(active, |s| {
                        s.child(
                            compact("remove-startup", i18n::t("停用并移除"))
                                .danger()
                                .on_click(cx.listener(|d, _, w, cx| d.update_startup(true, w, cx))),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        compact(
                            "save-startup",
                            if preview {
                                i18n::t("启用并保存")
                            } else {
                                i18n::t("预览登录动作")
                            },
                        )
                        .primary(true)
                        .on_click(cx.listener(|d, _, w, cx| d.update_startup(false, w, cx))),
                    ),
            )
    }
    fn log_view(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let Some(opts) = &e.log else { return div() };
        let Some(tab) = self.command_owner(cx) else {
            return div().child(i18n::t("连接已更换"));
        };
        let log = tab.read(cx).output_log.as_ref();
        let active = log.is_some_and(|l| l.active());
        let status = log.map(|l| l.status.borrow().clone());
        content()
            .child(risk(i18n::t(
                "日志为明文，远端回显可能包含隐私。仅在当前连接记录输出，重连后停止。",
            )))
            .child(muted(i18n::t(
                "选择已有目录。每次开始会清理 Nexterm-logs 中超过保留天数的本工具日志。",
            )))
            .when(!active, |s| {
                s.child(opts.dir.clone()).child(
                    row()
                        .gap_2()
                        .child(muted(i18n::t("每卷 MiB")))
                        .child(div().w(px(80.)).child(opts.mib.clone()))
                        .child(muted(i18n::t("保留天数")))
                        .child(div().w(px(80.)).child(opts.days.clone()))
                        .child(
                            compact("log-time", i18n::t("UTC 时间戳"))
                                .selected(opts.time)
                                .on_click(cx.listener(|d, _, _, cx| {
                                    if let Some(opt) = d.palette().and_then(|e| e.log.as_mut()) {
                                        opt.time = !opt.time;
                                        cx.notify();
                                    }
                                })),
                        ),
                )
            })
            .when_some(status.as_ref(), |s, status| {
                s.when_some(status.path.as_ref(), |s, p| {
                    s.child(muted(format!(
                        "{}   {}",
                        crate::files::readable(status.bytes),
                        p.display()
                    )))
                })
                .when_some(status.error.as_ref(), |s, msg| {
                    s.child(form::error(msg.clone()))
                })
            })
            .child(div().flex_1())
            .child(
                row()
                    .gap_2()
                    .when(status.is_some_and(|s| s.path.is_some()), |s| {
                        s.child(
                            compact("reveal-log", i18n::t("定位文件"))
                                .on_click(cx.listener(|d, _, w, cx| d.log_action("show", w, cx))),
                        )
                    })
                    .child(div().flex_1())
                    .when_else(
                        active,
                        |s| {
                            s.child(
                                compact(
                                    "pause-log",
                                    if log.unwrap().paused() {
                                        i18n::t("继续记录")
                                    } else {
                                        i18n::t("暂停")
                                    },
                                )
                                .on_click(cx.listener(|d, _, w, cx| d.log_action("pause", w, cx))),
                            )
                            .child(
                                compact("stop-log", i18n::t("停止记录")).danger().on_click(
                                    cx.listener(|d, _, w, cx| d.log_action("stop", w, cx)),
                                ),
                            )
                        },
                        |s| {
                            s.child(
                                compact("start-log", i18n::t("开始记录"))
                                    .primary(true)
                                    .on_click(cx.listener(|d, _, w, cx| d.start_log(w, cx))),
                            )
                        },
                    ),
            )
    }

    pub(in crate::workspace) fn command_view(
        &self,
        e: &Editor,
        _: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let title = match e.page {
            Page::Search => i18n::t("命令面板"),
            Page::Write => i18n::t("编辑命令"),
            Page::Targets => i18n::t("选择目标"),
            Page::Values => i18n::t("填写参数"),
            Page::Preview => i18n::t("核对目标与命令"),
            Page::Production => i18n::t("生产环境确认"),
            Page::History => i18n::t("本窗格命令历史"),
            Page::Log => i18n::t("终端输出日志"),
            Page::Startup | Page::Enable => i18n::t("登录动作"),
            Page::Remove => i18n::t("删除已保存的片段"),
        };
        let body = match e.page {
            Page::Search => self.command_picker(e, cx),
            Page::Write => self.command_write(e, cx),
            Page::Targets => self.command_targets(e, cx),
            Page::Values | Page::Preview | Page::Production => self.command_review(e, cx),
            Page::History => self.history_view(e, cx),
            Page::Log => self.log_view(e, cx),
            Page::Startup | Page::Enable => self.startup_view(e, cx),
            Page::Remove => content().child(muted(string(&e.name, cx))).child(
                row().child(
                    Button::action("confirm-snippet-remove", i18n::t("确认删除"))
                        .danger()
                        .on_click(cx.listener(|d, _, w, cx| d.save_snippet(true, w, cx))),
                ),
            ),
        };
        decision::panel("commands-title", 720., "terminal", ACCENT, title)
            .h(px(540.))
            .gap_2()
            .when(e.broadcast, |s| {
                s.child(
                    row()
                        .gap_2()
                        .child(div().text_color(rgb(AMBER)).child(i18n::fmt!(
                            "广播目标   {}",
                            "Broadcast targets   {}",
                            e.targets.len()
                        )))
                        .child(div().flex_1())
                        .child(
                            compact("broadcast-stop", i18n::t("停止广播"))
                                .danger()
                                .on_click(cx.listener(|d, _, _, cx| {
                                    d.cancel_broadcast(i18n::t("已停止广播"), cx)
                                })),
                        ),
                )
                .when(e.page != Page::Targets && !e.targets.is_empty(), |s| {
                    s.child(
                        self.tool_scroll
                            .body("recipients")
                            .max_h(px(86.))
                            .children(e.targets.iter().map(target)),
                    )
                })
            })
            .when_some(e.note.as_ref(), |s, t| {
                s.child(muted(t.clone()).text_color(rgb(ACCENT)))
            })
            .child(body)
            .child(
                row()
                    .gap_2()
                    .child(
                        compact(
                            "command-back",
                            if e.page == Page::Search {
                                i18n::t("关闭")
                            } else {
                                i18n::t("返回")
                            },
                        )
                        .ghost()
                        .on_click(cx.listener(|d, _, w, cx| d.command_back(w, cx))),
                    )
                    .when(e.page == Page::Write && !e.broadcast, |s| {
                        s.when_some(e.original.as_ref(), |s, t| {
                            s.child(target(t).min_w_0().flex_1())
                        })
                    }),
            )
    }
}
