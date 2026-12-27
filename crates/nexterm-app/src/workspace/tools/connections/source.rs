use super::*;
use nexterm_session::import;
use std::path::PathBuf;

pub(in crate::workspace) struct Draft {
    path: Entity<Field>,
    user: Entity<Field>,
    pub(super) preview: Option<import::Preview>,
    home: PathBuf,
}
impl Draft {
    pub(super) fn new(ui: &Workspace, cx: &mut App) -> Self {
        let home = directories::UserDirs::new()
            .map(|d| d.home_dir().to_owned())
            .unwrap_or_default();
        let path = Field::new(
            cx,
            1,
            "SSH Config 路径",
            &home.join(".ssh").join("config").display().to_string(),
            false,
        );
        let username = ui.profiles.editor.user.read(cx).text().to_owned();
        let user = Field::new(cx, 2, "没有 User 时使用，留空则跳过", &username, false);
        Self {
            home,
            path,
            user,
            preview: None,
        }
    }
    pub(super) fn focus(&self, cx: &App) -> FocusHandle {
        self.path.read(cx).clone_focus()
    }
    pub(super) fn view(&self, w: &Window, cx: &Context<Workspace>) -> Stateful<Div> {
        let body=decision::body("ssh-import-panel").px(px(4.)).gap(px(10.))
            .child(note(i18n::t("仅读取所选文件，不运行命令、不展开 Include 或 Match、不读取私钥。导入只新增配置，不会连接。")));
        let Some(result) = &self.preview else {
            return body.child(form::labeled(i18n::t("本机 SSH Config 文件"),&self.path,false,w,cx))
                .child(form::labeled(i18n::t("默认用户名"),&self.user,false,w,cx))
                .child(note(i18n::t("支持显式 Host、HostName、Port、User、IdentityFile、ProxyJump 别名、连接超时及心跳。")));
        };
        let count = result.entries.iter().filter(|e| e.selected).count();
        let header = row()
            .gap(px(6.))
            .flex_shrink_0()
            .child(line(i18n::fmt!(
                "已选 {count} / {}    提醒 {}",
                "Selected {count} / {}    Warnings {}",
                result.entries.len(),
                result.warnings.len()
            )))
            .child(div().flex_1())
            .child(
                Button::action("source-again", i18n::t("重新选择"))
                    .compact()
                    .on_click(cx.listener(|ui, _, w, cx| {
                        if let Some(Editor::Import(d)) = ui.edit_connection() {
                            d.preview = None;
                            d.focus(cx).focus(w, cx);
                            ui.tool_error = None;
                            cx.notify();
                        }
                    })),
            )
            .child(
                Button::action("source-clear", i18n::t("全不选"))
                    .compact()
                    .on_click(cx.listener(|ui, _, _, cx| {
                        if let Some(Editor::Import(d)) = ui.edit_connection()
                            && let Some(p) = d.preview.as_mut()
                        {
                            for e in &mut p.entries {
                                e.selected = false;
                            }
                            cx.notify();
                        }
                    })),
            );
        body.child(header)
            .children(
                result
                    .warnings
                    .iter()
                    .take(128)
                    .map(|s| note(s.clone()).text_color(rgb(AMBER))),
            )
            .when(result.warnings.len() > 128, |s| {
                s.child(note(i18n::t(
                    "只显示前 128 条提醒。请拆分源文件以逐项检查。",
                )))
            })
            .children(result.entries.iter().enumerate().map(|(i, entry)| {
                let p = &entry.profile;
                let toggle = |id, label, yes, field| {
                    Button::action(id, label)
                        .queue(i as u64)
                        .selected(yes)
                        .on_click(cx.listener(move |ui, _, _, cx| {
                            if let Some(Editor::Import(d)) = ui.edit_connection()
                                && let Some(entry) =
                                    d.preview.as_mut().and_then(|v| v.entries.get_mut(i))
                            {
                                match field {
                                    0 => entry.selected = !entry.selected,
                                    1 => entry.use_key = !entry.use_key,
                                    _ => entry.use_policy = !entry.use_policy,
                                }
                                cx.notify();
                            }
                        }))
                };
                col()
                    .flex_shrink_0()
                    .bg(rgb(BG))
                    .rounded(px(6.))
                    .p(px(10.))
                    .gap(px(6.))
                    .child(line(format!(
                        "{}    {}{}",
                        p.name,
                        p.address(),
                        if entry.conflict {
                            i18n::t("    另建同名会话")
                        } else {
                            ""
                        }
                    )))
                    .when_some(p.key_path.as_ref(), |s, path| {
                        s.child(note(path.display().to_string()))
                    })
                    .when_some(entry.jump.as_ref(), |s, alias| {
                        s.child(note(i18n::fmt!("跳板    {alias}", "Jump    {alias}")))
                    })
                    .when(entry.policy != Default::default(), |s| {
                        let p = entry.policy;
                        let timing = [
                            (i18n::t("超时"), p.timeout),
                            (i18n::t("心跳"), p.keepalive),
                            (i18n::t("阈值"), p.max_misses.map(u16::from)),
                        ]
                        .into_iter()
                        .filter_map(|(label, value)| value.map(|n| format!("{label} {n}")))
                        .collect::<Vec<_>>()
                        .join("    ");
                        s.child(note(timing))
                    })
                    .child(
                        row()
                            .flex_wrap()
                            .gap(px(6.))
                            .child(toggle(
                                "import-row",
                                if entry.selected {
                                    i18n::t("已选")
                                } else {
                                    i18n::t("跳过")
                                },
                                entry.selected,
                                0,
                            ))
                            .when(p.key_path.is_some(), |s| {
                                s.child(toggle("import-key", i18n::t("私钥路径"), entry.use_key, 1))
                            })
                            .when(entry.policy != Default::default(), |s| {
                                s.child(toggle(
                                    "import-policy",
                                    i18n::t("连接参数"),
                                    entry.use_policy,
                                    2,
                                ))
                            }),
                    )
            }))
    }
}
impl Workspace {
    pub(super) fn preview_source(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        let Some(Editor::Import(d)) = self.connection() else {
            return;
        };
        let path = PathBuf::from(d.path.read(cx).text().trim());
        let home = d.home.clone();
        let user = d.user.read(cx).text().trim().to_string();
        let book = self.profiles.book.clone();
        self.tool_busy = true;
        self.tool_error = None;
        let job = self
            .runtime
            .spawn_blocking(move || import::load(&path, &book, &home, &user));
        cx.spawn_in(w, async move |view, cx| {
            let result = job.await.context(i18n::t("导入预览中断")).and_then(|v| v);
            let _ = view.update_in(cx, |ui, w, cx| {
                ui.tool_busy = false;
                if let Some(Editor::Import(d)) = ui.edit_connection() {
                    match result {
                        Ok(preview) => {
                            d.preview = Some(preview);
                            ui.root_focus.focus(w, cx);
                        }
                        Err(e) => ui.notice(format!("{e:#}"), cx),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}
