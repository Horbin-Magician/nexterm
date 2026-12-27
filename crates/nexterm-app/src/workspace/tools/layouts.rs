use super::*;
use crate::tab::{TabId, Target};
use crate::workspace::layout::{Axis, Layouts};
use nexterm_session::profile::Method;

pub(in crate::workspace) struct Editor {
    id: Option<TabId>,
    name: Entity<Field>,
    title: Entity<Field>,
    tint: Option<u32>,
    width: Entity<Field>,
}

#[derive(Clone, Copy)]
enum Action {
    Across,
    Down,
    Duplicate,
    Zoom,
    Move,
    Window,
    Next,
    Previous,
}

impl Workspace {
    pub(crate) fn layout_button(&self, cx: &Context<Self>) -> Stateful<Div> {
        Button::icon(
            if self.in_profiles() {
                "profile-layout"
            } else {
                "tab-layout"
            },
            "panel",
        )
        .on_click(cx.listener(|ui, _, w, cx| ui.open_layout_tools(w, cx)))
        .tooltip(hint(i18n::fmt!(
            "分屏与工作空间  {}",
            "Splits and workspaces  {}",
            crate::workspace::bindings::label("layout", cx)
        )))
    }

    pub(in crate::workspace) fn open_layout_tools(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked() || self.profiles.busy {
            return;
        }
        let g = self.current_group();
        let title = Field::new(
            cx,
            1,
            "留空使用会话名称",
            g.map(|g| g.title.as_str()).unwrap_or(""),
            false,
        );
        let name = Field::new(cx, 3, "工作空间名称", "", false);
        let width = self
            .active(cx)
            .and_then(|t| t.read(cx).files_width)
            .map(|n| n.to_string())
            .unwrap_or_default();
        let width = Field::new(cx, 2, "自动", &width, false);
        let focus = self.selected.map(|_| title.read(cx).clone_focus());
        self.open_tool(
            Tool::Layout(Editor {
                id: self.selected,
                name,
                title,
                tint: g.and_then(|g| g.tint),
                width,
            }),
            focus,
            w,
            cx,
        );
        self.tool_error = self.layout_error.clone();
    }

    pub(super) fn edit_group(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Tool::Layout(e)) = &self.tool else {
            return;
        };
        let Some(id) = e.id else { return };
        let title = e.title.read(cx).text().trim();
        let width = e.width.read(cx).text().trim();
        let width = if width.is_empty() {
            None
        } else {
            Some(width.parse::<u16>().unwrap_or_default())
        };
        if title.len() > 128 || width.is_some_and(|v| !(240..=960).contains(&v)) {
            self.tool_error =
                Some(i18n::t("标题上限 128 字节，文件面板宽度范围为 240–960 px").into());
            cx.notify();
            return;
        }
        if let Some(g) = self.groups.iter_mut().find(|g| g.active == id) {
            g.title = title.to_owned();
            g.tint = e.tint;
        }
        if let Some(tab) = self.tab(id, cx) {
            tab.update(cx, |t, cx| {
                t.files_width = width;
                cx.notify();
            });
        }
        self.close_tool(w, cx);
    }

    fn layout_action(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        let Some(Tool::Layout(e)) = &self.tool else {
            return;
        };
        if !matches!(action, Action::Window) && (self.selected != e.id || e.id.is_none()) {
            return;
        }
        self.close_tool(w, cx);
        match action {
            Action::Window => self.new_window(None, w, cx),
            Action::Move => self.new_window(self.selected, w, cx),
            Action::Zoom => {
                self.show_terminal(w, cx);
                self.zoom_pane(w, cx);
            }
            Action::Across => self.duplicate(Some(Axis::Across), w, cx),
            Action::Down => self.duplicate(Some(Axis::Down), w, cx),
            Action::Duplicate => self.duplicate(None, w, cx),
            Action::Previous | Action::Next => {
                self.next_pane(matches!(action, Action::Previous), w, cx)
            }
        }
    }

    fn persist_layouts(&mut self, data: Layouts, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy || self.layout_error.is_some() {
            return;
        }
        let Some(directory) = self.directory.clone() else {
            return;
        };
        let old = self.layouts.clone();
        self.tool_busy = true;
        let job = self
            .runtime
            .spawn_blocking(move || old.save(&directory, data));
        cx.spawn_in(w, async move |view, cx| {
            let result = job
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!(i18n::t("布局保存中断"))));
            let _ = view.update_in(cx, |ui, w, cx| {
                ui.tool_busy = false;
                match result {
                    Ok(state) => {
                        ui.publish_layout(state, cx);
                        ui.track_layout(w, cx);
                        ui.close_tool(w, cx);
                    }
                    Err(err) => ui.tool_error = Some(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn save_workspace(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Tool::Layout(e)) = &self.tool else {
            return;
        };
        let name = e.name.read(cx).text().trim().to_owned();
        let mut data = self.layouts.data.clone();
        if name.is_empty() || data.named.contains_key(&name) {
            self.tool_error = Some(i18n::t("请填写未使用的名称，已有工作空间将保留").into());
            cx.notify();
            return;
        }
        if let Ok(Some(snapshot)) = self.capture_layout(w, cx, false) {
            data.named.insert(name, snapshot);
            self.persist_layouts(data, w, cx);
        } else {
            self.tool_error = Some(i18n::t("窗口正在恢复，请稍后重试").into());
            cx.notify();
        }
    }

    pub(super) fn layout_view(&self, e: &Editor, w: &Window, cx: &Context<Self>) -> Div {
        let g = self.current_group();
        let multiple = g.is_some_and(|g| g.tree.ids().len() > 1);
        let data = &self.layouts.data;
        let action = |id, label, kind, enabled| {
            Button::action(id, label)
                .compact()
                .disabled_when(!enabled, i18n::t("请先打开对应的窗格"))
                .on_click(cx.listener(move |ui, _, w, cx| ui.layout_action(kind, w, cx)))
        };
        let mut body = self
            .tool_scroll
            .body("layout-items")
            .gap(px(12.))
            .px(px(2.))
            .py(px(2.));
        if let Some(t) = self.active(cx).map(|t| t.read(cx)) {
            let missing = t.target.profile.host.is_empty();
            body = body.child(
                row()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .text_color(rgb(SUBTLE))
                    .child(icon("terminal", ACCENT, 16.))
                    .child(format!("#{}", t.id.0))
                    .child(div().flex_1().truncate().child(if missing {
                        i18n::t("原配置已移除，请选择替代项").to_owned()
                    } else {
                        endpoint::full(&t.target.profile)
                    })),
            );
            if missing {
                let key = t.id;
                body = body.children(self.profiles.book.entries().iter().map(|p| {
                    let profile = p.clone();
                    row()
                        .id(SharedString::from(format!("rebind-{}", p.id)))
                        .cursor_pointer()
                        .p(px(6.))
                        .hover(|s| s.bg(rgb(HOVER)))
                        .child(format!("{}    {}", p.name, p.address()))
                        .on_click(cx.listener(move |ui, _, w, cx| {
                            if let Some(tab) = ui.tab(key, cx)
                                && tab.read(cx).target.profile.host.is_empty()
                            {
                                tab.update(cx, |t, cx| {
                                    t.target = Target {
                                        profile: profile.clone(),
                                        trust: t.target.trust.clone(),
                                        ask_secret: profile.auth == Method::Password,
                                    };
                                    t.configure_network(&ui.profiles.book);
                                    t.production = ui.profiles.book.details(profile.id).production;
                                    t.message = None;
                                    t.apply_style(ui.preferences.data.resolve(&profile), cx);
                                    cx.notify();
                                });
                            }
                            ui.close_tool(w, cx);
                        }))
                }));
            }
            body = body
                .child(
                    row()
                        .gap(px(6.))
                        .flex_wrap()
                        .flex_shrink_0()
                        .child(action(
                            "split-x",
                            i18n::t("左右分屏"),
                            Action::Across,
                            !missing,
                        ))
                        .child(action(
                            "split-y",
                            i18n::t("上下分屏"),
                            Action::Down,
                            !missing,
                        ))
                        .child(action(
                            "duplicate-tab",
                            i18n::t("复制会话"),
                            Action::Duplicate,
                            !missing,
                        ))
                        .child(action(
                            "detach-tab",
                            i18n::t("移到新窗口"),
                            Action::Move,
                            true,
                        )),
                )
                .when(multiple, |s| {
                    s.child(
                        row()
                            .gap(px(6.))
                            .flex_shrink_0()
                            .child(action(
                                "pane-prev",
                                i18n::t("上一窗格"),
                                Action::Previous,
                                true,
                            ))
                            .child(action("pane-next", i18n::t("下一窗格"), Action::Next, true))
                            .child(action(
                                "pane-zoom",
                                if g.is_some_and(|g| g.zoomed) {
                                    i18n::t("还原布局")
                                } else {
                                    i18n::t("最大化窗格")
                                },
                                Action::Zoom,
                                true,
                            )),
                    )
                })
                .child(
                    row()
                        .gap(px(10.))
                        .flex_shrink_0()
                        .child(form::labeled(i18n::t("标签标题"), &e.title, false, w, cx).flex_1())
                        .child(
                            form::labeled(i18n::t("文件面板宽度 · px"), &e.width, false, w, cx)
                                .w(px(154.)),
                        ),
                )
                .child(
                    row()
                        .gap(px(10.))
                        .flex_shrink_0()
                        .child(i18n::t("编号颜色"))
                        .children(
                            [
                                None,
                                Some(ACCENT),
                                Some(FOCUS),
                                Some(AMBER),
                                Some(RED),
                                Some(0xcba8ef),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(index, tint)| {
                                div()
                                    .id(("tab-tint", index))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .size(px(24.))
                                    .rounded(px(12.))
                                    .bg(rgb(tint.unwrap_or(RAISED)))
                                    .cursor_pointer()
                                    .when(e.tint == tint, |s| {
                                        s.child(icon(
                                            "check",
                                            if tint.is_some() { INK } else { TEXT },
                                            15.,
                                        ))
                                    })
                                    .on_click(cx.listener(move |ui, _, _, cx| {
                                        if let Some(Tool::Layout(e)) = &mut ui.tool {
                                            e.tint = tint;
                                            cx.notify();
                                        }
                                    }))
                            }),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::action("apply-tab", i18n::t("应用标签设置"))
                                .compact()
                                .on_click(cx.listener(|ui, _, w, cx| ui.edit_group(w, cx))),
                        ),
                )
                .child(div().h(px(1.)).bg(rgb(RULE)).flex_shrink_0())
                .child(
                    row()
                        .gap(px(8.))
                        .flex_shrink_0()
                        .child(div().flex_1().child(e.name.clone()))
                        .child(
                            Button::action("save-workspace", i18n::t("保存布局"))
                                .primary(true)
                                .on_click(cx.listener(|ui, _, w, cx| ui.save_workspace(w, cx))),
                        ),
                );
        }
        body = body.child(
            row()
                .gap(px(10.))
                .flex_shrink_0()
                .child(
                    Button::action(
                        "restore-layout",
                        if data.restore_on_start {
                            i18n::t("启动时恢复所有窗口 ✓")
                        } else {
                            i18n::t("启动时恢复所有窗口")
                        },
                    )
                    .selected(data.restore_on_start)
                    .compact()
                    .on_click(cx.listener(|ui, _, w, cx| {
                        let mut data = ui.layouts.data.clone();
                        data.restore_on_start = !data.restore_on_start;
                        data.last = if data.restore_on_start {
                            let Ok(snapshot) = ui.capture_layout(w, cx, false) else {
                                ui.tool_error = Some(i18n::t("窗口正在恢复，请稍后重试").into());
                                cx.notify();
                                return;
                            };
                            snapshot
                        } else {
                            None
                        };
                        ui.persist_layouts(data, w, cx);
                    })),
                )
                .child(action(
                    "new-window",
                    i18n::t("新建窗口"),
                    Action::Window,
                    true,
                )),
        );
        for (i, (name, layout)) in data.named.iter().enumerate() {
            let key = name.clone();
            let open = layout.clone();
            body = body.child(
                row()
                    .gap(px(8.))
                    .flex_shrink_0()
                    .child(div().flex_1().truncate().child(i18n::fmt!(
                            "{}  ·  {} 个窗口 · {} 个标签",
                            "{}  ·  {} windows · {} tabs",
                            name,
                            1 + layout.windows.len(),
                            layout.groups.len()
                                + layout
                                    .windows
                                    .iter()
                                    .map(|other| other.groups.len())
                                    .sum::<usize>()
                        )))
                    .child(
                        Button::action("open-layout", i18n::t("打开"))
                            .queue(i as u64)
                            .on_click(cx.listener(move |ui, _, w, cx| {
                                if ui.tool_busy {
                                    return;
                                }
                                ui.close_tool(w, cx);
                                ui.restore_layout(open.clone(), w, cx);
                            })),
                    )
                    .child(
                        Button::action("remove-layout", i18n::t("移除"))
                            .queue(i as u64)
                            .danger()
                            .on_click(cx.listener(move |ui, _, w, cx| {
                                let mut data = ui.layouts.data.clone();
                                data.named.remove(&key);
                                ui.persist_layouts(data, w, cx);
                            })),
                    ),
            );
        }
        decision::panel(
            "layout-title",
            550.,
            "panel",
            ACCENT,
            i18n::t("分屏与工作空间"),
        )
        .child(body)
        .child(
            div()
                .text_size(px(metrics::META))
                .text_color(rgb(SUBTLE))
                .child(i18n::t(
                    "分屏时独立登录。恢复布局只打开离线窗格，不重放命令或传输。",
                )),
        )
        .child(
            decision::actions().child(
                Button::action("layout-done", i18n::t("关闭"))
                    .on_click(cx.listener(|ui, _, w, cx| ui.close_tool(w, cx))),
            ),
        )
    }
}
