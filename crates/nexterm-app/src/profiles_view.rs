use gpui::{prelude::*, *};
use nexterm_session::profile::{Method, Profile};

use crate::{
    field::Field,
    profiles::{Navigation, ProfileRow},
    tab::Phase,
    ui::*,
    workspace::Workspace,
};

impl Workspace {
    pub(super) fn profiles_view(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let compact =
            window.viewport_size().height < px(if self.tabs.is_empty() { 640. } else { 694. });
        let right = col()
            .id("connection-settings")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_y_scroll()
            .child(
                col()
                    .w_full()
                    .min_h(relative(1.))
                    .flex_shrink_0()
                    .px(px(20.))
                    .py(px(if compact { 9. } else { 22. }))
                    .items_center()
                    .justify_center()
                    .child(self.profile_form(compact, cx)),
            );
        div()
            .flex()
            .size_full()
            .child(self.sidebar(cx))
            .child(right)
    }

    pub(super) fn navigation_dialog(&self, action: Navigation, cx: &mut Context<Self>) -> Div {
        let p = &self.profiles;
        let deleting = action == Navigation::Delete;
        let (title, label, message) = match action {
            Navigation::Delete => (
                "删除保存的会话？",
                "确认删除",
                "仅删除这条配置。已打开的连接、私钥文件和已知主机记录都会保留。",
            ),
            Navigation::Quit => (
                "放弃未保存的更改并退出？",
                "放弃并退出",
                "当前编辑不会保存。退出前仍会检查打开的连接和文件任务。",
            ),
            _ => (
                "放弃未保存的更改？",
                "放弃更改",
                "当前编辑不会保存。已打开的连接将继续使用原来的目标。",
            ),
        };
        let mut details = p.decision.body("profile-decision-details");
        if let Some(saved) = p.book.get(p.editor.id) {
            details = details.child(div().child(saved.name.clone())).child(
                div()
                    .font_family(MONO)
                    .text_color(rgb(SUBTLE))
                    .child(endpoint::full(saved)),
            );
        } else {
            let name = p.editor.name.read(cx).text();
            details = details.child(div().child(if name.is_empty() {
                "新建会话".to_owned()
            } else {
                name.to_owned()
            }));
        }
        let actions = decision::actions()
            .child(
                Button::new("cancel-change", "取消")
                    .glyph("close")
                    .focused(p.decision.selected(false))
                    .on_click(cx.listener(|ui, _, w, cx| ui.cancel_navigation(w, cx))),
            )
            .child(
                Button::new("confirm-change", label)
                    .glyph(if deleting { "trash" } else { "check" })
                    .danger()
                    .focused(p.decision.selected(true))
                    .on_click(cx.listener(move |ui, _, w, cx| {
                        if ui.profiles.pending == Some(action) {
                            ui.confirm_navigation(w, cx);
                        }
                    })),
            );
        decision::overlay(CLOSE_SCRIM).child(
            decision::panel("profile-decision-title", 456., "alert", AMBER, title)
                .child(details)
                .child(div().flex_shrink_0().text_color(rgb(SUBTLE)).child(message))
                .child(decision::help())
                .child(actions),
        )
    }

    fn sidebar(&self, cx: &mut Context<Self>) -> Div {
        let p = &self.profiles;
        let search = p.search.read(cx).text().trim().to_owned();
        let (count, rows) = p.rows(cx);
        let total = p.book.entries().len();
        let mut items = Vec::with_capacity(rows.len());
        for item in rows {
            let (group, group_count, collapsed) = match item {
                ProfileRow::Entry(profile) => {
                    items.push(self.profile_row(profile, cx));
                    continue;
                }
                ProfileRow::Group {
                    name,
                    count,
                    collapsed,
                } => (name.to_owned(), count, collapsed),
            };
            let label = if group.is_empty() {
                "未分组".to_owned()
            } else {
                group.clone()
            };
            let heading = row()
                .id(SharedString::from(format!("group-{group}")))
                .px(px(8.))
                .mt(px(5.))
                .h(px(31.))
                .flex_shrink_0()
                .gap(px(7.))
                .text_color(rgb(SUBTLE))
                .child(icon(
                    if collapsed { "chevron" } else { "down" },
                    SUBTLE,
                    13.,
                ))
                .child(icon("folder", SUBTLE, 15.))
                .child(div().flex_1().truncate().child(label))
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .text_size(px(11.))
                        .child(group_count.to_string()),
                )
                .when(search.is_empty(), |s| {
                    s.cursor_pointer()
                        .on_click(cx.listener(move |ui, _, _, cx| {
                            if !ui.profiles.collapsed.remove(&group) {
                                ui.profiles.collapsed.insert(group.clone());
                            }
                            ui.profiles.highlighted = None;
                            cx.notify();
                        }))
                });
            items.push(heading);
        }

        let header = row()
            .px(px(17.))
            .h(px(72.))
            .flex_shrink_0()
            .justify_between()
            .child(brand())
            .child(
                button("new-profile", "plus", "新建", false)
                    .h(px(31.))
                    .px(px(10.))
                    .on_click(
                        cx.listener(|ui, _, window, cx| ui.navigate(Navigation::New, window, cx)),
                    ),
            );
        let search_box = row()
            .mx(px(15.))
            .gap(px(5.))
            .child(div().flex_1().min_w_0().child(p.search.clone()))
            .when(!search.is_empty(), |s| {
                s.child(
                    small_button("clear-search", "close")
                        .on_click(cx.listener(|ui, _, _, cx| ui.profiles.clear_search(cx))),
                )
            });
        let tools = row()
            .mt(px(12.))
            .mx(px(15.))
            .h(px(30.))
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .text_color(rgb(SUBTLE))
                    .text_size(px(metrics::META))
                    .child(if search.is_empty() {
                        format!("已保存的会话   {total}")
                    } else {
                        format!("搜索结果   {count} / {total}")
                    }),
            )
            .child(
                small_button("reload-profiles", "refresh").on_click(cx.listener(
                    |ui, _, window, cx| {
                        ui.navigate(Navigation::Reload, window, cx);
                    },
                )),
            );

        let mut list = col()
            .id("profile-list")
            .px(px(10.))
            .gap(px(3.))
            .pb(px(15.))
            .flex_1()
            .min_h_0()
            .track_scroll(&p.scroll)
            .overflow_y_scroll();
        if let Some(error) = &p.load_error {
            list = list.child(
                col()
                    .p(px(10.))
                    .gap(px(10.))
                    .child(div().text_color(rgb(RED)).child(error.clone()))
                    .child(
                        div()
                            .text_color(rgb(SUBTLE))
                            .child("原文件已保留。修复后点刷新。"),
                    ),
            );
        }
        if count > 0 {
            list = list.children(items);
        } else if p.load_error.is_none() {
            let searching = !search.is_empty();
            list = list.child(
                col()
                    .mx(px(9.))
                    .mt(px(28.))
                    .gap(px(10.))
                    .items_center()
                    .child(icon(
                        if searching { "search" } else { "server" },
                        MUTED,
                        23.,
                    ))
                    .child(div().text_color(rgb(SUBTLE)).child(if p.busy {
                        "正在读取…"
                    } else if searching {
                        "没有匹配的会话"
                    } else {
                        "还没有保存的会话"
                    }))
                    .when(!p.busy && !searching, |s| {
                        s.child(
                            div()
                                .text_color(rgb(MUTED))
                                .text_size(px(metrics::META))
                                .child("填写右侧信息后点击「保存」"),
                        )
                    }),
            );
        }
        let mut rail = col()
            .w(px(264.))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(RULE))
            .child(header)
            .child(search_box)
            .child(tools)
            .child(list);
        if let Some(tab) = self.active(cx) {
            let tab = tab.read(cx);
            let last = &tab.target;
            let active = tab.session.is_some();
            rail = rail.child(
                col()
                    .p(px(13.))
                    .gap(px(10.))
                    .border_t_1()
                    .border_color(rgb(RULE))
                    .child(
                        row()
                            .gap(px(7.))
                            .child(div().size(px(7.)).rounded_full().bg(rgb(
                                if tab.phase == Phase::Live {
                                    ACCENT
                                } else if tab.phase == Phase::Connecting {
                                    AMBER
                                } else {
                                    MUTED
                                },
                            )))
                            .child(
                                div()
                                    .text_color(rgb(SUBTLE))
                                    .text_size(px(metrics::META))
                                    .child(format!("#{}  {}", tab.id.0, tab.status())),
                            )
                            .child(div().flex_1().truncate().child(last.profile.name.clone())),
                    )
                    .child(
                        row()
                            .gap(px(6.))
                            .child(
                                button(
                                    "back-to-terminal",
                                    "back",
                                    if active {
                                        "返回终端"
                                    } else {
                                        "查看末屏"
                                    },
                                    false,
                                )
                                .flex_1()
                                .on_click(
                                    cx.listener(|ui, _, window, cx| ui.show_terminal(window, cx)),
                                ),
                            )
                            .when(!active, |s| {
                                s.child(button("quick-retry", "refresh", "重连", true).on_click(
                                    cx.listener(|ui, _, window, cx| ui.reconnect(window, cx)),
                                ))
                            }),
                    ),
            );
        } else {
            rail = rail.child(
                row()
                    .gap(px(8.))
                    .p(px(17.))
                    .border_t_1()
                    .border_color(rgb(RULE))
                    .text_color(rgb(MUTED))
                    .text_size(px(metrics::META))
                    .child(icon("search", MUTED, 14.))
                    .child(shortcut::PROFILES),
            );
        }
        rail.map(smoke_target!(Results(count, search.len())))
    }

    // A saved profile can be edited while its old endpoint is still open.
    // Count distinct live tabs, matching both the profile and the endpoint.
    pub(crate) fn live_tab_numbers(&self, profile: &Profile, cx: &App) -> Vec<u64> {
        self.tabs
            .iter()
            .filter_map(|tab| {
                let tab = tab.read(cx);
                let live = &tab.target.profile;
                (tab.phase == Phase::Live
                    && live.id == profile.id
                    && live.host == profile.host
                    && live.port == profile.port
                    && live.user == profile.user)
                    .then_some(tab.id.0)
            })
            .collect()
    }

    fn profile_row(&self, profile: &Profile, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = profile.id;
        let selected = id == self.profiles.editor.id;
        let active = self.live_tab_numbers(profile, cx);
        let color = if selected { ACCENT } else { TEXT };
        row()
            .id(SharedString::from(format!("profile-{id}")))
            .map(smoke_target!(Profile {
                selected,
                candidate: self.profiles.highlighted == Some(id)
            }))
            .w_full()
            .h(px(57.))
            .flex_shrink_0()
            .gap(px(10.))
            .rounded(px(7.))
            .px(px(11.))
            .cursor_pointer()
            .when_else(
                selected,
                |s| s.bg(rgb(SELECTED)),
                |s| s.hover(|s| s.bg(rgb(RAISED))),
            )
            .when(self.profiles.highlighted == Some(id), |s| {
                s.border_1().border_color(rgb(ACCENT))
            })
            .child(icon(
                "terminal",
                if selected { ACCENT } else { SUBTLE },
                16.,
            ))
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(3.))
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(color))
                            .child(profile.name.clone()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_color(rgb(SUBTLE))
                            .text_size(px(11.))
                            .child(profile.address()),
                    ),
            )
            .when(!active.is_empty(), |s| {
                let ids = active
                    .iter()
                    .map(|id| format!("#{id}"))
                    .collect::<Vec<_>>()
                    .join("、");
                s.tooltip(hint(format!("已连接的标签   {ids}")))
            })
            .child(if !active.is_empty() {
                row()
                    .gap(px(5.))
                    .text_size(px(metrics::META))
                    .text_color(rgb(ACCENT))
                    .child(div().size(px(7.)).rounded_full().bg(rgb(ACCENT)))
                    .child(active.len().to_string())
            } else {
                div().child(icon(
                    if profile.auth == Method::Key {
                        "key"
                    } else {
                        "lock"
                    },
                    MUTED,
                    14.,
                ))
            })
            .on_click(cx.listener(move |ui, event: &ClickEvent, window, cx| {
                ui.navigate(Navigation::Select(id), window, cx);
                if event.click_count() == 2
                    && ui.profiles.editor.id == id
                    && ui.profiles.editor.method == Method::Key
                    && !ui.profiles.modified(cx)
                {
                    ui.submit(window, cx);
                }
            }))
    }

    fn profile_form(&self, compact: bool, cx: &mut Context<Self>) -> Div {
        let p = &self.profiles;
        let editor = &p.editor;
        let existing = p.book.get(editor.id).is_some();
        let dirty = p.modified(cx);
        let use_key = editor.method == Method::Key;
        let field = |name: &'static str, editor: &Entity<Field>| {
            col()
                .min_w_0()
                .gap(px(5.))
                .child(div().text_color(rgb(SUBTLE)).child(name))
                .child(editor.clone())
        };
        let auth = |method, label: &'static str, symbol: &'static str| {
            let selected = method == editor.method;
            row()
                .id(label)
                .h(px(32.))
                .flex_1()
                .rounded(px(5.))
                .gap(px(6.))
                .justify_center()
                .cursor_pointer()
                .text_color(rgb(if selected { TEXT } else { MUTED }))
                .when(selected, |s| s.bg(rgb(RAISED)))
                .on_click(cx.listener(move |ui, _, _, cx| {
                    if ui.profiles.editor.method != method {
                        ui.profiles.editor.method = method;
                        ui.profiles.editor.clear_secret(cx);
                        ui.profiles.error = None;
                        ui.profiles.notice = None;
                        cx.notify();
                    }
                }))
                .child(icon(symbol, if selected { ACCENT } else { MUTED }, 15.))
                .child(label)
        };
        let key_name = editor
            .identity
            .as_deref()
            .and_then(|path| path.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "选择 OpenSSH 私钥文件".into());
        let parent = editor
            .identity
            .as_deref()
            .and_then(|path| path.parent())
            .map(|path| path.display().to_string());
        let title = row()
            .gap(px(9.))
            .child(
                div()
                    .text_size(px(20.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(if existing {
                        "会话设置"
                    } else {
                        "新建会话"
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .text_size(px(metrics::META))
                    .text_color(rgb(if dirty { SUBTLE } else { ACCENT }))
                    .child(if dirty {
                        "未保存"
                    } else if existing {
                        "已保存"
                    } else {
                        "SSH  /  SFTP"
                    }),
            )
            .when(existing, |s| {
                s.child(
                    button("duplicate-profile", "copy", "创建副本", false)
                        .px(px(9.))
                        .h(px(30.))
                        .on_click(
                            cx.listener(|ui, _, w, cx| ui.navigate(Navigation::Duplicate, w, cx)),
                        ),
                )
                .child(
                    Button::new("remove-profile", "删除")
                        .glyph("trash")
                        .danger()
                        .build()
                        .px(px(9.))
                        .h(px(30.))
                        .on_click(
                            cx.listener(|ui, _, w, cx| ui.navigate(Navigation::Delete, w, cx)),
                        ),
                )
            });
        let feedback = if let Some(err) = &p.error {
            div()
                .map(smoke_target!(Error("profile")))
                .text_color(rgb(RED))
                .child(err.clone())
        } else if let Some(note) = &p.notice
            && !dirty
        {
            row()
                .gap(px(5.))
                .text_color(rgb(ACCENT))
                .child(icon("check", ACCENT, 14.))
                .child(note.clone())
        } else {
            row()
                .gap(px(7.))
                .text_color(rgb(MUTED))
                .child(icon("lock", MUTED, 13.))
                .child("密码和私钥口令仅用于本次连接")
        };
        let disabled = p.busy || p.load_error.is_some();
        let actions = row()
            .gap(px(11.))
            .child(
                Button::new("save-profile", "保存")
                    .glyph("save")
                    .disabled_when(
                        disabled,
                        if p.busy {
                            "正在处理会话，请稍候"
                        } else {
                            "会话列表读取失败，已停用保存"
                        },
                    )
                    .on_click(cx.listener(|ui, _, w, cx| ui.save_profile(w, cx)))
                    .flex_1()
                    .h(px(40.)),
            )
            .child(
                Button::new(
                    "connect",
                    if self.tabs.is_empty() {
                        "连接"
                    } else {
                        "在新标签中连接"
                    },
                )
                .glyph("arrow")
                .primary(true)
                .disabled_when(p.busy, "正在处理会话，请稍候")
                .on_click(cx.listener(|ui, _, w, cx| ui.submit(w, cx)))
                .flex_1()
                .h(px(40.)),
            );
        col()
            .w_full()
            .max_w(px(510.))
            .flex_shrink_0()
            .px(px(24.))
            .py(px(if compact { 15. } else { 24. }))
            .gap(px(if compact { 8. } else { 14. }))
            .rounded(px(14.))
            .border_1()
            .border_color(rgb(RULE))
            .bg(rgb(PANEL))
            .child(title)
            .child(
                row()
                    .gap(px(12.))
                    .child(field("会话名称", &editor.name).flex_1())
                    .child(field("分组", &editor.group).w(px(140.))),
            )
            .child(
                row()
                    .gap(px(12.))
                    .child(field("主机", &editor.host).flex_1())
                    .child(field("端口", &editor.port).w(px(90.))),
            )
            .child(field("用户名", &editor.user))
            .child(
                row()
                    .rounded(px(7.))
                    .bg(rgb(BG))
                    .p(px(3.))
                    .child(auth(Method::Password, "密码", "lock"))
                    .child(auth(Method::Key, "私钥", "key")),
            )
            .when(use_key, |s| {
                s.child(
                    row()
                        .id("choose-key")
                        .h(px(35.))
                        .gap(px(8.))
                        .px(px(10.))
                        .bg(rgb(RAISED))
                        .rounded(px(6.))
                        .cursor_pointer()
                        .on_click(cx.listener(|ui, _, _, cx| ui.choose_identity(cx)))
                        .child(icon("folder", SUBTLE, 16.))
                        .child(div().max_w(relative(0.65)).truncate().child(key_name))
                        .when_some(parent, |s, dir| {
                            s.child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(11.))
                                    .text_color(rgb(SUBTLE))
                                    .child(dir),
                            )
                        }),
                )
            })
            .child(field(
                if use_key {
                    "私钥口令（可选）"
                } else {
                    "密码"
                },
                &editor.secret,
            ))
            .child(feedback.text_size(px(metrics::META)))
            .child(actions)
    }
}
