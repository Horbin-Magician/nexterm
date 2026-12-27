use super::*;
use nexterm_session::profile::{Method, Profile};

fn hint_line(s: impl Into<SharedString>) -> Div {
    div()
        .text_color(rgb(SUBTLE))
        .flex_shrink_0()
        .child(s.into())
}
fn warning(s: impl Into<SharedString>) -> Div {
    div().text_color(rgb(AMBER)).flex_shrink_0().child(s.into())
}
fn identity(p: &Profile, name: &str) -> Div {
    let auth = match p.auth {
        Method::Key => i18n::t("私钥"),
        Method::Password => i18n::t("密码"),
        Method::Interactive => i18n::t("交互"),
        Method::Agent => "SSH Agent",
    };
    let group = if p.group.is_empty() {
        i18n::t("未分组")
    } else {
        p.group.as_str()
    };
    col()
        .flex_shrink_0()
        .gap_1()
        .child(format!("{group}   /   {name}"))
        .child(hint_line(format!("{}  ·  {auth}", p.address())))
}
fn action(choice: Choice) -> &'static str {
    match choice {
        Choice::Add => "backup-add",
        Choice::Skip => "backup-skip",
        Choice::Rename => "backup-rename",
        Choice::Replace => "backup-replace",
    }
}

impl Workspace {
    fn backup_form(&self, e: &Editor, w: &Window, cx: &Context<Self>) -> Div {
        let export = matches!(e.page, Page::Export);
        col().gap_3().flex_shrink_0()
            .when_else(export, |v| v
                .child(i18n::fmt!("导出已保存的 {} 个会话", "Export {} saved sessions",self.profiles.book.entries().len()))
                .child(hint_line(i18n::t("包含名称、分组、标签、收藏、排序、环境标记、目标、认证方式、跳板、代理和生效的连接策略。")))
                .child(hint_line(i18n::t("排除凭据、私钥与本机路径、主机信任、备注、登录动作、命令、日志、布局和运行记录。请勿在名称或标签中写入秘密。")))
                .child(warning(i18n::t("请单独保管口令。无法找回遗失的口令，已有文件不会被覆盖。"))),
            |v| v.child(hint_line(i18n::t("先解密并预览。导入后需重新核对目标、选择本机凭据并确认主机指纹。不会发起连接或执行命令。"))))
            .child(row().items_end().gap_2()
                .child(form::labeled(i18n::t("备份文件"),&e.path,false,w,cx).flex_1())
                .child(Button::action("backup-browse",i18n::t("选择文件")).on_click(cx.listener(|d,_,w,cx|d.backup_path(w,cx)))))
            .child(row().gap_2()
                .child(form::labeled(i18n::t("独立备份口令"),&e.pass,false,w,cx).flex_1())
                .when(export,|v|v.child(form::labeled(i18n::t("确认口令"),&e.repeat,false,w,cx).flex_1())))
    }
    fn backup_pager(&self, index: usize, len: usize, cx: &Context<Self>) -> Div {
        row()
            .gap_2()
            .flex_shrink_0()
            .child(format!("{} / {}", index + 1, len))
            .child(div().flex_1())
            .children(
                [
                    ("backup-prev", i18n::t("上一项"), false),
                    ("backup-next", i18n::t("下一项"), true),
                ]
                .map(|(id, label, next)| {
                    let dest = if next {
                        index + 1
                    } else {
                        index.wrapping_sub(1)
                    };
                    Button::action(id, label)
                        .compact()
                        .disabled_when(dest >= len, i18n::t("没有更多项目"))
                        .on_click(cx.listener(move |d, _, _, cx| {
                            if !d.tool_busy
                                && let Some(Tool::Backup(e)) = &mut d.tool
                                && e.index == index
                                && dest < len
                            {
                                e.index = dest;
                                d.tool_error = None;
                                cx.notify()
                            }
                        }))
                }),
            )
    }
    fn backup_preview(&self, e: &Editor, cx: &Context<Self>) -> Div {
        let index = e.index;
        let Some(import) = &e.import else {
            return div();
        };
        let Some(r) = import.rows().get(index) else {
            return div();
        };
        let link = r.link.as_ref();
        let jump = link
            .and_then(|l| l.jump)
            .and_then(|id| import.rows().iter().find(|item| item.profile.id == id));
        col()
            .gap_2()
            .flex_shrink_0()
            .child(hint_line(import.counts().summary()))
            .child(self.backup_pager(index, import.rows().len(), cx))
            .when(r.production, |s| s.child(row().child(production_label())))
            .child(identity(&r.profile, r.name()))
            .when_some(jump, |s, j| {
                s.child(hint_line(i18n::fmt!(
                    "跳板   {}   {}",
                    "Jump host   {}   {}",
                    j.name(),
                    j.profile.address()
                )))
            })
            .when_some(link.and_then(|l| l.proxy.as_ref()), |s, p| {
                s.child(hint_line(p.address()))
            })
            .when(r.conflict, |v| {
                v.child(warning(i18n::t(
                    "名称或标识冲突。覆盖会移除本机旧条目和原凭据关联。",
                )))
            })
            .when_some(r.existing.as_ref(), |v, p| {
                v.child(hint_line(i18n::t("本机原有会话")))
                    .child(identity(p, &p.name))
            })
            .child(
                row()
                    .gap_2()
                    .children(r.choices().iter().copied().map(|choice| {
                        Button::action(action(choice), choice.label())
                            .selected(choice == r.choice)
                            .on_click(cx.listener(move |d, _, _, cx| {
                                if !d.tool_busy
                                    && let Some(Tool::Backup(e)) = &mut d.tool
                                    && e.index == index
                                    && matches!(e.page, Page::Preview)
                                    && let Some(import) = &mut e.import
                                {
                                    d.tool_error = import
                                        .choice(index, choice)
                                        .err()
                                        .map(|err| err.to_string());
                                    cx.notify();
                                }
                            }))
                    })),
            )
    }

    fn backup_content(&self, e: &Editor, w: &Window, cx: &Context<Self>) -> Div {
        match &e.page {
            Page::Open|Page::Export=>self.backup_form(e,w,cx),
            Page::Preview=>self.backup_preview(e,cx),
            Page::Confirm(v)=>{
                let overwritten=e.import.iter().flat_map(|m|m.rows()).filter(|r|r.choice==Choice::Replace);
                col().gap_2().flex_shrink_0()
                    .child(v.counts.summary())
                    .when_some(v.local_copy(),|s,name|s.child(hint_line(i18n::fmt!("写入前先保存本机原文件   {name}", "The current file will be saved first as {name}"))))
                    .child(warning(i18n::t("不会继承本机凭据、信任或登录动作。请核对代理、跳板和所有覆盖项，保存后再连接。")))
                    .when(v.counts.replaced>0,|s|s.child(warning(i18n::t("将覆盖以下本机条目"))))
                    .children(overwritten.filter_map(|r| r.existing.as_ref().map(|old|
                        col().gap_1().child(identity(old,&old.name)).child(warning(format!("→  {}  {}",r.name(),r.profile.address())))
                    )))
            }
            Page::Local(names)=>{
                let Some(name)=names.get(e.index).cloned() else {return hint_line(i18n::t("暂无本机会话备份。导入替换或升级配置时会自动保留副本。"))};
                col().flex_shrink_0().gap_3()
                    .child(hint_line(i18n::t("仅显示当前配置目录内的自动副本，最新的排在前面。这些文件可能含本机路径与凭据引用，请勿分享。")))
                    .child(self.backup_pager(e.index,names.len(),cx))
                    .child(name.clone())
                    .child(row().child(Button::action("backup-inspect",i18n::t("查看副本")).on_click(cx.listener(move|d,_,w,cx|{
                        let name=name.clone();
                        d.backup_job(move|dir,_|Ok(Outcome::Page(Page::Revert(Box::new(Rollback::load(&dir,&name)?)))),w,cx);
                    }))))
            }
            Page::Revert(old)=>{
                col().flex_shrink_0().gap_2()
                    .child(hint_line(old.name().to_string()))
                    .child(i18n::fmt!("配置 v{}   ·   {} 个会话", "Schema v{}   ·   {} sessions",old.version(),old.entries().len()))
                    .child(warning(i18n::t("将替换全部会话和原本的本机凭据引用。当前配置会另存一份。不会重新连接、还原命令或恢复传输。")))
                    .when_some(old.entries().get(e.index),|s,p|s.child(self.backup_pager(e.index,old.entries().len(),cx)).child(identity(p,&p.name)))
            }
            Page::Done(reason)=> col().gap_2().child(div().text_color(rgb(SUCCESS)).child(i18n::t("已完成"))).child(reason.clone()),
        }
    }

    pub(in crate::workspace) fn backup_view(
        &self,
        e: &Editor,
        w: &Window,
        cx: &Context<Self>,
    ) -> Div {
        let tabs = row()
            .flex_shrink_0()
            .gap_1()
            .child(
                Button::action("backup-export", i18n::t("加密导出"))
                    .compact()
                    .selected(matches!(e.page, Page::Export))
                    .on_click(cx.listener(|d, _, w, cx| d.backup_mode(Page::Export, w, cx))),
            )
            .child(
                Button::action("backup-open", i18n::t("导入备份"))
                    .compact()
                    .selected(matches!(
                        e.page,
                        Page::Open | Page::Confirm(_) | Page::Preview
                    ))
                    .on_click(cx.listener(|d, _, w, cx| d.backup_mode(Page::Open, w, cx))),
            )
            .child(
                Button::action("backup-local", i18n::t("本机回退"))
                    .compact()
                    .selected(matches!(e.page, Page::Local(_) | Page::Revert(_)))
                    .on_click(cx.listener(|d, _, w, cx| d.backup_mode(Page::Local(vec![]), w, cx))),
            );
        let actions = row().flex_shrink_0().gap_2().justify_end().child(
            Button::action("backup-close", i18n::t("关闭"))
                .on_click(cx.listener(|d, _, w, cx| d.close_tool(w, cx))),
        );
        let actions = match e.page {
            Page::Open | Page::Export => actions.child(
                Button::action(
                    "backup-go",
                    if matches!(e.page, Page::Export) {
                        i18n::t("加密并保存")
                    } else {
                        i18n::t("解密预览")
                    },
                )
                .primary(true)
                .on_click(cx.listener(|d, _, w, cx| d.portable(w, cx))),
            ),
            Page::Preview => actions.child(
                Button::action("backup-check", i18n::t("核对变更"))
                    .primary(true)
                    .on_click(cx.listener(|d, _, w, cx| d.review_backup(w, cx))),
            ),
            Page::Confirm(_) => actions
                .child(
                    Button::action("backup-back", i18n::t("返回预览"))
                        .on_click(cx.listener(|d, _, w, cx| d.backup_mode(Page::Preview, w, cx))),
                )
                .child(
                    Button::action("backup-confirm", i18n::t("确认导入"))
                        .danger()
                        .on_click(cx.listener(|d, _, w, cx| d.apply_backup(w, cx))),
                ),
            Page::Revert(_) => actions.child(
                Button::action("backup-rollback", i18n::t("确认回退全部会话"))
                    .danger()
                    .on_click(cx.listener(|d, _, w, cx| d.apply_backup(w, cx))),
            ),
            _ => actions,
        };
        decision::panel("backup-title", 680., "lock", ACCENT, i18n::t("备份与恢复"))
            .h(px(524.))
            .child(tabs)
            .child(
                self.tool_scroll
                    .body("backup-body")
                    .flex_1()
                    .child(self.backup_content(e, w, cx)),
            )
            .child(actions)
    }
}
