use super::*;
use nexterm_session::manager::Transfer;

fn title(c: &Command) -> &'static str {
    match c {
        Command::Create(true) => i18n::t("新建目录"),
        Command::Create(false) => i18n::t("新建空文件"),
        Command::Rename(_) => i18n::t("重命名"),
        Command::Mode(_) => i18n::t("设置远程权限"),
        Command::Delete(_) => i18n::t("永久删除"),
        Command::Copy(plan) if plan.destination().remote() => i18n::t("上传到远程目录"),
        Command::Copy(_) => i18n::t("下载到本地目录"),
        Command::Save => i18n::t("保存到原文件"),
        Command::SaveAs => i18n::t("另存到新的远端路径"),
        Command::Discard => i18n::t("放弃未保存的草稿"),
        Command::Link(_) => i18n::t("终端命令预览"),
        Command::Limit => i18n::t("并发传输上限"),
        Command::Bookmarks => i18n::t("收藏目录"),
    }
}
fn path(value: String) -> Div {
    div()
        .w_full()
        .font_family(MONO)
        .text_color(rgb(TEXT))
        .child(value)
}
fn full_line(label: &str, p: &Location) -> Div {
    col()
        .gap_1()
        .child(caption(label.to_owned()))
        .child(path(p.display()))
}
fn warning(text: &'static str) -> Div {
    div().text_color(rgb(AMBER)).child(text)
}

impl Manager {
    pub(super) fn editor(&self, d: &Draft, cx: &mut Context<Self>) -> Div {
        let changed = d.changed(cx);
        let busy = !self.ready();
        col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(d.document.item().path.display()),
                    )
                    .child(caption(readable(d.input.read(cx).text().len() as u64)))
                    .when(changed, |s| s.child(warning(i18n::t("未保存")))),
            )
            .child(div().min_h_0().flex_1().child(d.input.clone()))
            .when_some(d.input.read(cx).edit_error(), |s, e| s.child(warning(e)))
            .child(
                row()
                    .gap_2()
                    .child(
                        Button::action("draft-back", i18n::t("返回"))
                            .on_click(cx.listener(|m, _, w, cx| m.back(w, cx))),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::action("draft-copy", i18n::t("复制全文")).on_click(cx.listener(
                            |m, _, _, cx| {
                                if let Some(d) = m.draft.as_ref() {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        d.input.read(cx).text().into(),
                                    ));
                                    m.status = Some(i18n::t("草稿已复制到系统剪贴板").into());
                                    cx.notify();
                                }
                            },
                        )),
                    )
                    .child(
                        Button::action("draft-as", i18n::t("另存为"))
                            .disabled_when(busy, i18n::t("等待保存结果"))
                            .on_click(cx.listener(|m, _, w, cx| m.ask(Command::SaveAs, w, cx))),
                    )
                    .child(
                        Button::action("draft-save", i18n::t("保存"))
                            .primary(true)
                            .disabled_when(busy || !changed, i18n::t("没有待保存的修改"))
                            .on_click(cx.listener(|m, _, w, cx| m.ask(Command::Save, w, cx))),
                    ),
            )
    }
    pub(super) fn records(&self, cx: &mut Context<Self>) -> Div {
        let Some(report) = &self.report else {
            return div();
        };
        let count = report.records.len();
        col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(caption(report.summary()))
            .child(
                div().flex_1().min_h_0().child(
                    uniform_list(
                        "management-report",
                        count,
                        cx.processor(|m, r: std::ops::Range<usize>, _, cx| {
                            let Some(report) = &m.report else {
                                return vec![];
                            };
                            r.filter_map(|i| {
                                report.records.get(i).map(|record| {
                                    let color = match record.status {
                                        Outcome::Success => SUCCESS,
                                        Outcome::Cancelled | Outcome::Skipped => SUBTLE,
                                        _ => RED,
                                    };
                                    let note =
                                        format!("{}  {}", record.path.display(), record.message);
                                    row()
                                        .id(("status", i))
                                        .w_full()
                                        .gap_2()
                                        .h(px(32.))
                                        .cursor_pointer()
                                        .hover(|s| s.bg(rgb(HOVER)))
                                        .child(
                                            div()
                                                .text_color(rgb(color))
                                                .child(record.status.label()),
                                        )
                                        .child(div().flex_1().truncate().child(note.clone()))
                                        .child(caption(readable(record.bytes)))
                                        .tooltip(hint(note.clone()))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                note.clone(),
                                            ))
                                        }))
                                })
                            })
                            .collect()
                        }),
                    )
                    .size_full(),
                ),
            )
            .child(
                row()
                    .gap_2()
                    .child(
                        Button::action("report-close", i18n::t("返回目录"))
                            .on_click(cx.listener(|m, _, w, cx| m.back(w, cx))),
                    )
                    .child(caption(i18n::t("点击一行可复制完整路径和结果"))),
            )
    }
    fn preview(&self, plan: &Plan, cx: &mut Context<Self>) -> Div {
        let skipped = plan
            .steps()
            .iter()
            .filter(|s| matches!(s.operation, Transfer::Skip(_) | Transfer::Error(_)))
            .count();
        col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(full_line(i18n::t("目标目录"), plan.destination()))
            .child(caption(i18n::fmt!(
                "共 {} 项   {}   预计跳过或失败 {skipped} 项。合并目录，保留同名文件。", "{} items   {}   {skipped} may fail or be skipped. Folders merge and existing files stay intact.",
                plan.steps().len(),
                readable(plan.size())
            )))
            .child(
                div().flex_1().min_h_0().child(
                    uniform_list(
                        "management-plan",
                        plan.steps().len(),
                        cx.processor(|m, r: std::ops::Range<usize>, _, _| {
                            let Some(Dialog {
                                command: Command::Copy(p),
                                ..
                            }) = &m.dialog
                            else {
                                return vec![];
                            };
                            r.filter_map(|i| {
                                p.steps().get(i).map(|step| {
                                    let note = format!(
                                        "{}   →   {}",
                                        step.source.path.display(),
                                        step.target.display()
                                    );
                                    let label = step.operation.label().to_owned();
                                    row()
                                        .id(("preview", i))
                                        .w_full()
                                        .gap_2()
                                        .h(px(32.))
                                        .child(
                                            div().min_w_0().flex_1().truncate().child(note.clone()),
                                        )
                                        .child(caption(label.clone()).max_w(px(245.)).truncate())
                                        .tooltip(hint(format!("{note}\n{label}")))
                                })
                            })
                            .collect()
                        }),
                    )
                    .size_full(),
                ),
            )
    }
    fn choices(&self, cx: &mut Context<Self>) -> Div {
        let key = self.key_name();
        let list = self.prefs.data.paths.get(&key);
        let current = self.sides[self.side].location();
        let active = current
            .as_ref()
            .is_some_and(|p| list.is_some_and(|v| v.contains(&p.display())));
        col()
            .gap_2()
            .flex_1()
            .min_h_0()
            .when_some(current, |s, p| s.child(full_line(i18n::t("当前目录"), &p)))
            .child(
                row().child(
                    Button::action(
                        "favorite-toggle",
                        if active {
                            i18n::t("取消收藏")
                        } else {
                            i18n::t("收藏当前目录")
                        },
                    )
                    .on_click(cx.listener(|m, _, _, cx| m.bookmark(cx))),
                ),
            )
            .child(
                col()
                    .id("favorite-paths")
                    .overflow_y_scroll()
                    .flex_1()
                    .gap_1()
                    .children(list.into_iter().flatten().enumerate().map(|(i, dir)| {
                        let path = dir.clone();
                        div()
                            .id(("favorite-place", i))
                            .map(smoke_target!(Favorite(i)))
                            .p_2()
                            .bg(rgb(RAISED))
                            .rounded_md()
                            .cursor_pointer()
                            .child(dir.clone())
                            .on_click(cx.listener(move |m, _, w, cx| {
                                let target = if m.side == 0 {
                                    Location::Local(PathBuf::from(&path))
                                } else {
                                    Location::Remote(path.clone())
                                };
                                m.back(w, cx);
                                m.goto(m.side, target, cx);
                            }))
                    })),
            )
    }
    pub(super) fn dialog_body(&self, dialog: &Dialog, cx: &mut Context<Self>) -> Div {
        let cmd = &dialog.command;
        let danger = matches!(cmd, Command::Delete(_) | Command::Discard);
        let sheet = col().flex_1().min_h_0().gap_3().p_2().child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(18.))
                .child(title(cmd)),
        );
        let sheet=match cmd{
            Command::Create(_)=>sheet.when_some(self.sides[self.side].location(),|s,p|s.child(full_line(i18n::t("所在目录"),&p))),
            Command::Rename(i)=>sheet.child(full_line(i18n::t("原路径"),&i.path)),
            Command::Mode(i)=>sheet.child(full_line(i18n::t("设置普通权限位，特殊位将被移除"),&i.path)).child(caption(detail(i))),
            Command::Delete(items)=>sheet.child(warning(i18n::t("永久删除文件和空目录，无法撤销。非空目录和链接会保留。")))
                .child(caption(i18n::fmt!("{}   将处理 {} 项", "{}   {} items to process",if self.side==0{i18n::t("本机")}else{&self.peer},items.len())))
                .child(col().id("delete-items").overflow_y_scroll().flex_1().min_h_0().gap_1().children(items.iter().map(|item|path(item.path.display())))),
            Command::Copy(p)=>sheet.child(self.preview(p,cx)),
            Command::Save|Command::SaveAs|Command::Discard=>sheet
                .when_some(self.draft.as_ref(),|s,d|s.child(full_line(i18n::t("当前路径"),&d.document.item().path)))
                .child(warning(match cmd{
                    Command::Save=>i18n::t("保存前再次核对内容。会把原件改名保留在同目录，再发布新文件。两步之间原路径会短暂不可用。"),
                    Command::SaveAs=>i18n::t("不会覆盖已有条目。成功后编辑器切换到新文件。"),
                    _=>i18n::t("未保存的内容将从此窗格中清除。"),
                })),
            Command::Link(link)=>sheet.child(self.shell_view(link,cx)),
            Command::Bookmarks=>sheet.child(self.choices(cx)),
            Command::Limit=>sheet.child(caption(i18n::t("所有会话共用 1–16 个传输位置。调低时等待现有任务完成。"))),
        };
        sheet
            .when_some(dialog.field.as_ref(), |s, f| s.child(f.clone()))
            .child(div().flex_1().max_h(px(
                if matches!(
                    cmd,
                    Command::Copy(_) | Command::Delete(_) | Command::Bookmarks | Command::Link(_)
                ) {
                    0.
                } else {
                    640.
                },
            )))
            .child(
                row()
                    .gap_2()
                    .child(
                        Button::action("manager-back", i18n::t("返回"))
                            .on_click(cx.listener(|m, _, w, cx| m.back(w, cx))),
                    )
                    .when(!matches!(cmd, Command::Bookmarks), |s| {
                        s.child(div().flex_1())
                            .child(caption(if cfg!(target_os = "macos") {
                                "⌘ Enter"
                            } else {
                                "Ctrl + Enter"
                            }))
                            .child(
                                (if danger {
                                    Button::action("manager-confirm", i18n::t("确认并继续"))
                                        .danger()
                                } else {
                                    Button::action("manager-confirm", i18n::t("确认")).primary(true)
                                })
                                .on_click(cx.listener(|p, _, w, cx| p.confirm(w, cx))),
                            )
                    }),
            )
    }
}
