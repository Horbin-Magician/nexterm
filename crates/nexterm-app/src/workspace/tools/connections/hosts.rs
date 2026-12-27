use super::*;
use nexterm_session::trust::{self, Record};

pub(in crate::workspace) struct Draft {
    list: Vec<Record>,
    selected: Option<Record>,
    key: Entity<Field>,
    confirm: Option<Option<Record>>,
    filter: Entity<Field>,
}
impl Draft {
    pub(super) fn new(cx: &mut Context<Workspace>) -> Self {
        let filter = Field::search(cx, "筛选主机或端口");
        cx.observe(&filter, |_, _, cx| cx.notify()).detach();
        Self {
            list: Vec::new(),
            selected: None,
            key: Field::new(cx, 1, "算法和公钥内容，如 ssh-ed25519 AAAA…", "", false),
            confirm: None,
            filter,
        }
    }
    pub(super) fn view(&self, w: &Window, cx: &Context<Workspace>) -> Stateful<Div> {
        let mut body=decision::body("hosts-panel").gap(px(10.)).px(px(3.))
            .child(note(i18n::t("仅管理 Nexterm 的 known_hosts。替换前请从管理员或可信渠道获取公钥，独立核对 SHA-256 指纹。")));
        if let Some(old) = &self.selected {
            body = body.child(line(old.address.clone())).child(note(i18n::fmt!(
                "原指纹    {}    {}",
                "Old fingerprint    {}    {}",
                old.algorithm,
                old.fingerprint
            )));
            let back = Button::action("key-back", i18n::t("返回列表"))
                .on_click(cx.listener(|ui, _, w, cx| ui.connection_page(Page::Hosts, w, cx)));
            if let Some(new) = &self.confirm {
                return body
                    .child(if let Some(info) = new {
                        line(i18n::fmt!(
                            "新指纹    {}    {}",
                            "New fingerprint    {}    {}",
                            info.algorithm,
                            info.fingerprint
                        ))
                    } else {
                        line(i18n::t("移除此记录后，下一次连接需要重新核验指纹。"))
                    })
                    .child(
                        decision::actions().child(back).child(
                            Button::action(
                                "key-apply",
                                if new.is_some() {
                                    i18n::t("已核对，替换记录")
                                } else {
                                    i18n::t("确认移除记录")
                                },
                            )
                            .danger()
                            .on_click(cx.listener(|ui, _, w, cx| ui.commit_host(w, cx))),
                        ),
                    );
            }
            return body
                .child(form::labeled(
                    i18n::t("管理员提供的新 OpenSSH 公钥"),
                    &self.key,
                    false,
                    w,
                    cx,
                ))
                .child(
                    decision::actions()
                        .child(back)
                        .child(
                            Button::action("key-remove", i18n::t("移除…"))
                                .danger()
                                .on_click(cx.listener(|ui, _, _, cx| ui.preview_host(true, cx))),
                        )
                        .child(
                            Button::action("key-replace", i18n::t("预览替换"))
                                .on_click(cx.listener(|ui, _, _, cx| ui.preview_host(false, cx))),
                        ),
                );
        }
        let filter = self.filter.read(cx).text().trim().to_lowercase();
        body.child(self.filter.clone())
            .when(self.list.is_empty(), |s| {
                s.child(note(i18n::t("当前没有已保存的主机密钥。")))
            })
            .children(
                self.list
                    .iter()
                    .filter(|r| r.address.to_lowercase().contains(&filter))
                    .take(200)
                    .enumerate()
                    .map(|(i, r)| {
                        let old = r.clone();
                        item("known-host", i, false)
                            .map(smoke_target!(Button("host-entry")))
                            .child(line(r.address.clone()))
                            .child(note(format!("{}   {}", r.algorithm, r.fingerprint)))
                            .on_click(cx.listener(move |ui, _, w, cx| {
                                if let Some(Editor::Hosts(d)) = ui.edit_connection() {
                                    d.selected = Some(old.clone());
                                    d.key.read(cx).clone_focus().focus(w, cx);
                                    cx.notify();
                                }
                            }))
                    }),
            )
            .when(self.list.len() > 200, |s| {
                s.child(note(i18n::t(
                    "只列出前 200 条匹配记录，可通过搜索缩小范围。",
                )))
            })
    }
}
impl Workspace {
    pub(super) fn read_hosts(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = &self.directory else { return };
        let path = dir.join("known_hosts");
        self.tool_busy = true;
        let job = self.runtime.spawn_blocking(move || trust::records(&path));
        cx.spawn_in(w, async move |view, cx| {
            let result = job.await.context(i18n::t("读取记录中断")).and_then(|v| v);
            let _ = view.update_in(cx, |ui, w, cx| {
                ui.tool_busy = false;
                if let Some(Editor::Hosts(d)) = ui.edit_connection() {
                    match result {
                        Ok(list) => {
                            d.list = list;
                            d.filter.read(cx).clone_focus().focus(w, cx)
                        }
                        Err(e) => ui.notice(e, cx),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn preview_host(&mut self, remove: bool, cx: &mut Context<Self>) {
        let Some(Editor::Hosts(d)) = self.edit_connection() else {
            return;
        };
        let proposed = if remove {
            None
        } else {
            match trust::preview_key(d.key.read(cx).text()) {
                Ok(r) => Some(r),
                Err(e) => {
                    self.notice(e, cx);
                    return;
                }
            }
        };
        d.confirm = Some(proposed);
        self.tool_error = None;
        cx.notify();
    }
    fn commit_host(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(dir) = &self.directory else { return };
        if self.tool_busy {
            return;
        }
        let path = dir.join("known_hosts");
        let Some(Editor::Hosts(d)) = self.connection() else {
            return;
        };
        let (Some(old), Some(new)) = (d.selected.clone(), d.confirm.clone()) else {
            return;
        };
        let key = d.key.read(cx).text().to_owned();
        self.tool_busy = true;
        let job = self.runtime.spawn_blocking(move || {
            trust::update_record(
                &path,
                &old,
                new.as_ref().map(|r| (key.as_str(), r.fingerprint.as_str())),
            )
        });
        cx.spawn_in(w, async move |view, cx| {
            let result = job.await.context(i18n::t("保存记录中断")).and_then(|v| v);
            let _ = view.update_in(cx, |ui, w, cx| {
                ui.tool_busy = false;
                match result {
                    Ok(()) => ui.connection_page(Page::Hosts, w, cx),
                    Err(e) => ui.notice(e, cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}
