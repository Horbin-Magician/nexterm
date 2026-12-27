//! A batch action captures IDs before displaying its target list. It never
//! reads a password from the editor or from another running tab.
use super::*;
use crate::{
    profiles::{Navigation, Recent},
    tab::Target,
    workspace::layout::Group,
};
use nexterm_session::{
    Trust,
    profile::{Change, Method, ProfileId},
};

pub(in crate::workspace) struct Editor {
    ids: Vec<ProfileId>,
    group: Entity<Field>,
    tags: Entity<Field>,
    notes: Entity<Field>,
    flags: [Option<bool>; 3],
    confirm_login: bool,
}
impl Workspace {
    pub(crate) fn open_organize(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() || self.profiles.busy || !self.in_profiles() {
            return;
        }
        let p = &self.profiles;
        let ids: Vec<_> = p
            .book
            .filtered("")
            .into_iter()
            .filter(|item| {
                if p.selected.is_empty() {
                    item.id == p.editor.id
                } else {
                    p.selected.contains(&item.id)
                }
            })
            .map(|item| item.id)
            .collect();
        let mut editor = Editor {
            ids,
            group: Field::new(cx, 1, "按 / 分级，批量留空保持不变", "", false),
            tags: Field::new(cx, 2, "用逗号分隔多个标签", "", false),
            notes: Field::new(cx, 3, "可检索的备注，勿填写口令", "", false),
            flags: [None; 3],
            confirm_login: false,
        };
        if let [id] = editor.ids.as_slice()
            && let Some(item) = p.book.get(*id)
        {
            let info = p.book.details(*id);
            editor.group.update(cx, |f, cx| f.set(&item.group, cx));
            editor
                .tags
                .update(cx, |f, cx| f.set(&info.tags.join(", "), cx));
            editor.notes.update(cx, |f, cx| f.set(&info.notes, cx));
            editor.flags = [
                Some(info.favorite),
                Some(info.pinned),
                Some(info.production),
            ];
        }
        let focus = (!editor.ids.is_empty()).then(|| editor.group.read(cx).clone_focus());
        self.open_tool(Tool::Organize(editor), focus, w, cx);
    }

    pub(super) fn apply_organization(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Tool::Organize(e)) = &self.tool else {
            return;
        };
        if e.ids.is_empty() || e.confirm_login {
            return;
        }
        if self.profiles.modified(cx) {
            self.tool_error = Some(i18n::t("请先保存或放弃表单改动").into());
            cx.notify();
            return;
        }
        let group = e.group.read(cx).text().trim();
        if !group.is_empty() && (group.split('/').any(|v| v.trim().is_empty()) || group.len() > 512)
        {
            self.tool_error = Some(i18n::t("每级分组不能为空，路径最多 512 字节").into());
            cx.notify();
            return;
        }
        let tags = e.tags.read(cx).text().trim();
        let notes = e.notes.read(cx).text().trim();
        let single = e.ids.len() == 1;
        let mut changes = Vec::new();
        for id in &e.ids {
            let Some(item) = self.profiles.book.get(*id) else {
                return;
            };
            if (single || !group.is_empty()) && group != item.group {
                changes.push(Change::Save(nexterm_session::profile::Profile {
                    group: group.to_owned(),
                    ..item.clone()
                }));
            }
            let mut meta = self.profiles.book.details(*id).clone();
            if single || !tags.is_empty() {
                meta.tags = tags
                    .split([',', '，'])
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
                    .collect();
            }
            if single || !notes.is_empty() {
                meta.notes = notes.to_owned();
            }
            if let Some(value) = e.flags[0] {
                meta.favorite = value
            }
            if let Some(value) = e.flags[1] {
                meta.pinned = value
            }
            if let Some(value) = e.flags[2] {
                meta.production = value
            }
            changes.push(Change::Details(*id, meta));
        }
        self.close_tool(w, cx);
        self.sync_profiles(Some(Change::Batch(changes)), w, cx);
    }

    fn start_batch(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Tool::Organize(e)) = &mut self.tool else {
            return;
        };
        if e.ids.is_empty() || e.ids.len() > 50 {
            return;
        }
        if !e.confirm_login {
            e.confirm_login = true;
            self.root_focus.focus(w, cx);
            cx.notify();
            return;
        }
        let Some(dir) = &self.directory else { return };
        let trust = Trust::KnownHosts(dir.join("known_hosts"));
        let items = e
            .ids
            .iter()
            .filter_map(|id| self.profiles.book.get(*id).cloned())
            .collect::<Vec<_>>();
        if items.len() != e.ids.len() {
            return;
        }
        self.profiles.selected.clear();
        self.close_tool(w, cx);
        for profile in items {
            let target = Target {
                ask_secret: profile.auth == Method::Password,
                profile,
                trust: trust.clone(),
            };
            let tab = self.create_pane(target, w, cx);
            let id = tab.read(cx).id;
            self.groups.push(Group::new(id));
            self.select_tab(id, w, cx);
            // Retain each failed target and its error on its own pane.
            tab.update(cx, |t, cx| t.reconnect(w, cx));
        }
    }

    pub(super) fn organize_view(&self, e: &Editor, w: &Window, cx: &Context<Self>) -> Div {
        let targets = e.ids.iter().filter_map(|id| self.profiles.book.get(*id));
        let editing = !e.ids.is_empty() && !e.confirm_login;
        let flags = [
            ("favorite-profile", i18n::t("收藏")),
            ("pin-profile", i18n::t("置顶")),
            ("production-profile", i18n::t("生产环境")),
        ];
        let mut body = self
            .tool_scroll
            .body("organize-body")
            .gap(px(10.))
            .px(px(2.))
            .py(px(4.))
            .child(div().text_color(rgb(SUBTLE)).child(if e.ids.is_empty() {
                i18n::t("选中一个会话或按住 Ctrl / ⌘ 多选，右键可直接管理。拖动可调整顺序和分组。")
                    .to_owned()
            } else if e.confirm_login {
                i18n::fmt!(
                    "将独立打开 {} 个标签。请核对以下主机，口令需要逐一填写。",
                    "Opens {} tabs. Review hosts below and enter each password separately.",
                    e.ids.len()
                )
            } else {
                i18n::fmt!(
                    "已选 {} 个会话。批量修改时，空白项保持原值。",
                    "{} sessions selected. Empty fields keep their values in bulk edits.",
                    e.ids.len()
                )
            }))
            .children(targets.map(|p| {
                let production = self.profiles.book.details(p.id).production;
                row()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .when(production, |s| s.child(production_label()))
                    .child(div().min_w_0().flex_1().child(format!(
                        "{}    {}",
                        p.name,
                        endpoint::full(p)
                    )))
            }));
        if editing {
            let field = |label, f| form::labeled(label, f, false, w, cx).min_w_0().flex_1();
            body = body
                .child(
                    row()
                        .gap(px(12.))
                        .flex_shrink_0()
                        .child(field(i18n::t("分组"), &e.group))
                        .child(field(i18n::t("标签"), &e.tags)),
                )
                .child(form::labeled(i18n::t("备注"), &e.notes, false, w, cx).flex_shrink_0())
                .child(row().gap(px(9.)).flex_shrink_0().children(
                    flags.into_iter().enumerate().map(|(i, (key, label))| {
                        let value = e.flags[i];
                        Button::action(key, label)
                            .compact()
                            .selected(value == Some(true))
                            .on_click(cx.listener(move |ui, _, _, cx| {
                                if let Some(Tool::Organize(e)) = &mut ui.tool {
                                    e.flags[i] = match e.flags[i] {
                                        Some(false) if e.ids.len() > 1 => None,
                                        Some(true) => Some(false),
                                        _ => Some(true),
                                    };
                                    cx.notify();
                                }
                            }))
                            .child(div().text_size(px(11.)).child(match value {
                                Some(true) => i18n::t("开"),
                                Some(false) => i18n::t("关"),
                                None => i18n::t("保留"),
                            }))
                    }),
                ));
        }
        if !e.confirm_login {
            body = body.child(
                row()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .pt(px(6.))
                    .border_t_1()
                    .border_color(rgb(RULE))
                    .child(div().flex_1().child(i18n::t("最近连接")))
                    .child(
                        Button::action("clear-recent", i18n::t("清空记录"))
                            .compact()
                            .on_click(cx.listener(|ui, _, _, cx| ui.update_recents(None, cx))),
                    ),
            );
            let recent = cx
                .try_global::<Recent>()
                .into_iter()
                .flat_map(|r| r.ids.iter())
                .filter_map(|id| self.profiles.book.get(*id));
            body = body.children(recent.map(|p| {
                let key = p.id;
                row()
                    .id(SharedString::from(format!("recent-{key}")))
                    .cursor_pointer()
                    .p(px(5.))
                    .gap(px(6.))
                    .flex_shrink_0()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .when(self.profiles.book.details(p.id).production, |s| {
                        s.child(production_label())
                    })
                    .child(
                        div()
                            .truncate()
                            .child(format!("{}   {}", p.name, p.address())),
                    )
                    .on_click(cx.listener(move |ui, _, w, cx| {
                        ui.profiles.selected.clear();
                        ui.close_tool(w, cx);
                        ui.navigate(Navigation::Select(key), w, cx);
                    }))
            }));
        }
        decision::panel("organize-title", 570., "list", ACCENT, i18n::t("会话管理"))
            .child(body)
            .child(
                decision::actions()
                    .child(
                        Button::action("organize-close", i18n::t("返回"))
                            .on_click(cx.listener(|ui, _, w, cx| ui.close_tool(w, cx))),
                    )
                    .when(!e.ids.is_empty(), |s| {
                        s.child(
                            Button::action(
                                "batch-connect",
                                if e.confirm_login {
                                    i18n::t("确认连接")
                                } else {
                                    i18n::t("连接所选…")
                                },
                            )
                            .disabled_when(e.ids.len() > 50, i18n::t("请分批连接，每批最多 50 个"))
                            .on_click(cx.listener(|ui, _, w, cx| ui.start_batch(w, cx))),
                        )
                    })
                    .when(editing, |s| {
                        s.child(
                            Button::action("organize-save", i18n::t("保存设置"))
                                .primary(true)
                                .on_click(cx.listener(|ui, _, w, cx| ui.apply_organization(w, cx))),
                        )
                    }),
            )
    }
}
