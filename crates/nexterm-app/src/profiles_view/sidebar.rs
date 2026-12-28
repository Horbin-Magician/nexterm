use super::*;

use nexterm_session::profile::{Change, ProfileId};

#[derive(Clone)]
struct DragProfile(ProfileId, String, AnyWindowHandle);
impl Render for DragProfile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .max_w(px(256.))
            .truncate()
            .p(px(6.))
            .bg(rgb(SELECTED))
            .text_color(rgb(TEXT))
            .child(self.1.clone())
    }
}

impl Workspace {
    fn move_profile(
        &mut self,
        drag: &DragProfile,
        group: &str,
        before: Option<ProfileId>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        if drag.2 != w.window_handle()
            || before == Some(drag.0)
            || self.profiles.busy
            || self.profiles.pending.is_some()
        {
            return;
        }
        if self.profiles.modified(cx) {
            self.profiles.notice = Some(i18n::t("请先保存会话，再调整分组").into());
            cx.notify();
            return;
        }
        self.sync_profiles(
            Some(Change::Move {
                id: drag.0,
                group: group.to_owned(),
                before,
            }),
            w,
            cx,
        );
    }
    pub(super) fn sidebar(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let p = &self.profiles;
        let (count, rows) = p.rows(cx);
        let search = p.search.read(cx).text();
        let filtering = !search.trim().is_empty();
        let side = p.controls.handle(Area::Sidebar);
        let focused = |i| side.is_focused(w) && p.controls.side == i;
        let total = p.book.entries().len();
        let header = row()
            .h(px(56.))
            .justify_between()
            .when_else(
                !cfg!(windows) && self.tabs.is_empty(),
                |s| s.child(brand()),
                |s| {
                    s.child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(metrics::PAGE_TITLE))
                            .child(i18n::t("会话")),
                    )
                },
            )
            .child(self.local_button(focused(Side::Local), cx))
            .child(
                Button::new("new-profile", i18n::t("新建"))
                    .glyph("plus")
                    .compact()
                    .focused(focused(Side::New))
                    .disabled_when(p.busy, i18n::t("正在处理会话，请稍候"))
                    .on_click(cx.listener(|d, _, w, cx| d.navigate(Navigation::New, w, cx))),
            );
        let search_box = row()
            .gap(px(4.))
            .child(div().flex_1().min_w_0().child(p.search.clone()))
            .when(!search.is_empty(), |s| {
                s.child(
                    Button::icon("clear-search", "close")
                        .focused(focused(Side::Clear))
                        .on_click(cx.listener(|d, _, w, cx| {
                            d.profiles.clear_search(cx);
                            d.profiles.search.read(cx).clone_focus().focus(w, cx);
                        }))
                        .tooltip(hint(i18n::t("清空搜索  Esc"))),
                )
            });
        // Keep the count visible next to five tool buttons, even in the
        // 232 px sidebar. Wrap between the caption and the number only.
        let (caption, number, detail) = if !p.selected.is_empty() {
            (
                i18n::t("已选"),
                p.selected.len(),
                i18n::fmt!("已选 {} 项", "{} selected", p.selected.len()),
            )
        } else if filtering {
            (
                i18n::t("匹配项"),
                count,
                i18n::fmt!(
                    "搜索结果   {count} / {total}",
                    "Results   {count} / {total}"
                ),
            )
        } else {
            let detail = if p.search.read(cx).clone_focus().is_focused(w) {
                i18n::t("名称、主机、标签…").to_owned()
            } else {
                i18n::fmt!("已保存的会话   {total}", "Saved   {total}")
            };
            (i18n::t("已保存"), total, detail)
        };
        let tools = row()
            .h(px(42.))
            .gap(px(3.))
            .child(
                row()
                    .id("profile-count")
                    .flex_1()
                    .min_w_0()
                    .flex_wrap()
                    .gap_x(px(4.))
                    .text_color(rgb(SUBTLE))
                    .text_size(px(metrics::META))
                    .line_height(px(16.))
                    .child(div().flex_shrink_0().child(caption))
                    .child(div().flex_shrink_0().child(number.to_string()))
                    .tooltip(hint(detail)),
            )
            .child(
                Button::icon("manage-profiles", "list")
                    .focused(focused(Side::Organize))
                    .selected(!p.selected.is_empty())
                    .on_click(cx.listener(|d, _, w, cx| d.open_organize(w, cx)))
                    .tooltip(hint(i18n::t("会话管理与最近连接 · 按住 Ctrl / ⌘ 多选"))),
            )
            .child(self.command_button(focused(Side::Palette), cx))
            .child(self.layout_button(focused(Side::Layout), cx))
            .child(self.tools_button(focused(Side::Settings), cx))
            .child(
                Button::icon("reload-profiles", "refresh")
                    .focused(focused(Side::Reload))
                    .disabled_when(p.busy, i18n::t("正在读取会话"))
                    .on_click(cx.listener(|d, _, w, cx| d.navigate(Navigation::Reload, w, cx)))
                    .when(!p.busy, |s| s.tooltip(hint(i18n::t("重新读取会话")))),
            );

        let groups = p.controls.handle(Area::Groups);
        let mut list = col()
            .id("profile-list")
            .px(px(8.))
            .pb(px(12.))
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .when(!filtering && count > 0, |s| s.track_focus(groups));
        if let Some(error) = &p.load_error {
            list = list.child(
                col()
                    .id("profile-load-error")
                    .max_h(px(130.))
                    .overflow_y_scroll()
                    .flex_shrink_0()
                    .gap(px(8.))
                    .p(px(8.))
                    .child(form::error(error.clone()))
                    .child(
                        div()
                            .text_color(rgb(SUBTLE))
                            .child(i18n::t("已保留原文件。保存和删除已停用，修复后请刷新。")),
                    ),
            );
        }
        // Preserve the two natural row heights. GPUI measures visible items
        // and a small overscan, with a provisional estimate for offscreen rows.
        if p.scroll.item_count() != rows.len() {
            let old = p.scroll.logical_scroll_top();
            p.scroll
                .reset_with_uniform_height(rows.len(), px(metrics::PROFILE_ROW));
            p.scroll.scroll_to(old);
        }
        if let Some(index) = p.reveal.take().filter(|index| *index < rows.len()) {
            p.scroll.scroll_to_reveal_item(index);
        }
        if count > 0 {
            list = list.child(
                gpui::list(
                    p.scroll.clone(),
                    cx.processor(move |d, index: usize, w, cx| match &rows[index] {
                        ProfileRow::Entry(id) => {
                            let Some(profile) = d.profiles.book.get(*id) else {
                                return div().into_any_element();
                            };
                            d.profile_row(profile, w, cx).into_any_element()
                        }
                        ProfileRow::Group {
                            name,
                            count,
                            collapsed,
                            ordinal,
                        } => {
                            let controls = &d.profiles.controls;
                            let focused = controls.handle(Area::Groups).is_focused(w)
                                && controls.group == *ordinal;
                            d.group_heading(name, *count, *collapsed, filtering, focused, cx)
                                .into_any_element()
                        }
                    }),
                )
                .flex_1()
                .min_h_0()
                .w_full(),
            );
        } else if p.load_error.is_none() {
            list = list.child(
                col()
                    .mx(px(8.))
                    .mt(px(28.))
                    .gap(px(10.))
                    .items_center()
                    .child(icon(
                        if filtering { "search" } else { "server" },
                        MUTED,
                        22.,
                    ))
                    .child(div().text_color(rgb(SUBTLE)).child(if p.busy {
                        i18n::t("正在读取…")
                    } else if filtering {
                        i18n::t("没有匹配的会话")
                    } else {
                        i18n::t("还没有保存的会话")
                    }))
                    .when(!p.busy, |s| {
                        s.child(
                            div()
                                .text_size(px(metrics::META))
                                .text_color(rgb(MUTED))
                                .child(if filtering {
                                    i18n::t("按 Esc 清空搜索")
                                } else {
                                    i18n::t("填写右侧信息后点击「保存」")
                                }),
                        )
                    }),
            );
        }
        col()
            .w(px(metrics::sidebar_width(w.viewport_size().width.into())))
            .map(smoke_target!(Region("profile-sidebar")))
            .flex_shrink_0()
            .h_full()
            .bg(rgb(PANEL))
            .border_r_1()
            .border_color(rgb(RULE))
            .child(
                col()
                    .track_focus(side)
                    .px(px(metrics::INSET))
                    .flex_shrink_0()
                    .child(header)
                    .child(search_box)
                    .child(tools),
            )
            .when(self.has_update(cx), |s| {
                s.child(
                    row().px(px(metrics::INSET)).pb_2().child(
                        Button::new("new-release", i18n::t("可用更新 · 查看说明"))
                            .compact()
                            .primary(true)
                            .on_click(cx.listener(|d, _, w, cx| d.open_updates(w, cx))),
                    ),
                )
            })
            .child(list)
            .child(self.sidebar_footer(w, cx))
            .map(smoke_target!(results(
                count,
                p.search.read(cx).text(),
                w,
                cx
            )))
    }

    fn sidebar_footer(&self, w: &Window, cx: &mut Context<Self>) -> Div {
        let base = col()
            .mx(px(12.))
            .py(px(12.))
            .gap(px(10.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(RULE));
        let Some(tab) = self.active(cx) else {
            return base.child(
                row()
                    .gap(px(8.))
                    .text_color(rgb(MUTED))
                    .text_size(px(metrics::META))
                    .child(icon("search", MUTED, 14.))
                    .child(i18n::t(shortcut::PROFILES)),
            );
        };
        let tab = tab.read(cx);
        let active = tab.session.is_some();
        let controls = &self.profiles.controls;
        let handle = controls.handle(Area::Return);
        let focus = handle.is_focused(w);
        let status_color = match tab.phase {
            Phase::Live => SUCCESS,
            Phase::Connecting => AMBER,
            _ => MUTED,
        };
        base.child(
            row()
                .gap(px(6.))
                .text_size(px(metrics::META))
                .child(status::dot(status_color))
                .child(div().child(format!("#{}", tab.id.0)))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(tab.target.profile.name.clone()),
                )
                .child(
                    div()
                        .text_color(rgb(SUBTLE))
                        .flex_shrink_0()
                        .child(tab.status()),
                ),
        )
        .child(
            row()
                .track_focus(handle)
                .gap(px(6.))
                .child(
                    Button::new(
                        "back-to-terminal",
                        if active {
                            i18n::t("返回终端")
                        } else {
                            i18n::t("查看末屏")
                        },
                    )
                    .glyph("back")
                    .focused(focus && (!controls.retry || active))
                    .on_click(cx.listener(|d, _, w, cx| d.show_terminal(w, cx)))
                    .flex_1(),
                )
                .when(!active, |s| {
                    s.child(
                        Button::new("quick-retry", i18n::t("重连"))
                            .glyph("refresh")
                            .focused(focus && controls.retry)
                            .on_click(cx.listener(|d, _, w, cx| d.reconnect(w, cx))),
                    )
                }),
        )
    }

    fn group_heading(
        &self,
        group: &str,
        count: usize,
        collapsed: bool,
        filtering: bool,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let name = group.to_owned();
        let title = if name.is_empty() {
            i18n::t("未分组").to_owned()
        } else {
            name.rsplit('/')
                .next()
                .filter(|v| !v.is_empty())
                .unwrap_or(&name)
                .to_owned()
        };
        let dest = name.clone();
        row()
            .id(SharedString::from(format!("group-{group}")))
            .map(smoke_target!(GroupLevel(group.matches('/').count())))
            .pl(px(8. + group.matches('/').count().min(6) as f32 * 9.))
            .pr(px(8.))
            .on_drop(
                cx.listener(move |ui, d: &DragProfile, w, cx| {
                    ui.move_profile(d, &dest, None, w, cx)
                }),
            )
            .tooltip(hint(if name.is_empty() {
                i18n::t("未分组").to_string()
            } else {
                name.clone()
            }))
            .h(px(metrics::GROUP_ROW))
            .gap(px(6.))
            .flex_shrink_0()
            .text_color(rgb(SUBTLE))
            .text_size(px(metrics::META))
            .child(icon(if collapsed { "chevron" } else { "down" }, MUTED, 13.))
            .child(div().flex_1().min_w_0().truncate().child(title))
            .child(div().text_color(rgb(MUTED)).child(count.to_string()))
            .when(!filtering, |s| {
                s.cursor_pointer()
                    .hover(|s| s.bg(rgb(RAISED)))
                    .on_click(cx.listener(move |d, _, _, cx| d.profiles.toggle_group(&name, cx)))
            })
            .when(focused, |s| {
                s.child(decision::ring(metrics::COMPACT_RADIUS, false))
            })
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

    fn profile_row(&self, profile: &Profile, w: &Window, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = profile.id;
        let marked = self.profiles.selected.contains(&id);
        let selected = if self.profiles.selected.is_empty() {
            id == self.profiles.editor.id
        } else {
            marked
        };
        let info = self.profiles.book.details(id);
        let dest = profile.group.clone();
        let drag_name = profile.name.clone();
        let active = self.live_tab_numbers(profile, cx);
        let candidate = self.profiles.highlighted == Some(id);
        let mut description = format!("{}\n{}", profile.name, endpoint::full(profile));
        if !info.tags.is_empty() {
            description.push_str(&format!("\n{}", info.tags.join(" · ")));
        }
        if !info.notes.is_empty() {
            description.push_str(&format!("\n{}", info.notes));
        }
        if !active.is_empty() {
            let ids = active
                .iter()
                .map(|id| format!("#{id}"))
                .collect::<Vec<_>>()
                .join("、");
            description.push_str(&i18n::fmt!(
                "\n已连接的标签   {ids}",
                "\nConnected tabs   {ids}"
            ));
        }
        if profile.auth == Method::Key {
            description.push_str(i18n::t("\n未修改的配置可双击连接"));
        }
        col()
            .id(SharedString::from(format!("profile-{id}")))
            .map(smoke_target!(ProfileId(id)))
            .map(smoke_target!(Profile {
                selected,
                candidate
            }))
            .relative()
            .w_full()
            .h(px(metrics::PROFILE_ROW))
            .flex_shrink_0()
            .justify_center()
            .gap(px(2.))
            .pl(px(
                14. + profile.group.matches('/').count().min(6) as f32 * 9.
            ))
            .pr(px(10.))
            .rounded(px(metrics::COMPACT_RADIUS))
            .cursor_pointer()
            .tooltip(hint(description))
            .on_drag(
                DragProfile(id, drag_name, w.window_handle()),
                |d, _, _, cx| cx.new(|_| d.clone()),
            )
            .on_drop(cx.listener(move |ui, d: &DragProfile, w, cx| {
                ui.move_profile(d, &dest, Some(id), w, cx)
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |ui, _, w, cx| {
                    if !ui.profiles.selected.contains(&id) {
                        ui.profiles.selected = std::collections::HashSet::from([id]);
                    }
                    ui.open_organize(w, cx);
                }),
            )
            .when_else(
                selected,
                |s| {
                    s.bg(rgb(SELECTED)).child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(6.))
                            .bottom(px(6.))
                            .w(px(2.))
                            .bg(rgb(ACCENT)),
                    )
                },
                |s| s.hover(|s| s.bg(rgb(HOVER))),
            )
            .when(candidate, |s| {
                s.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(metrics::COMPACT_RADIUS))
                        .border_1()
                        .border_color(rgb(SUBTLE)),
                )
            })
            .child(
                row()
                    .gap(px(5.))
                    .when(self.profiles.is_production(id, cx), |s| {
                        s.child(production_label())
                    })
                    .when(self.profiles.book.network.pending(id), |s| {
                        s.child(div().text_color(rgb(AMBER)).child(i18n::t("待核对")))
                    })
                    .when(info.pinned, |s| s.child(icon("parent", ACCENT, 12.)))
                    .when(info.favorite, |s| {
                        s.child(div().text_color(rgb(AMBER)).child("★"))
                    })
                    .when(marked, |s| s.child(icon("check", ACCENT, 12.)))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(profile.name.clone()),
                    )
                    .when_else(
                        active.is_empty(),
                        |s| {
                            s.child(icon(
                                if profile.auth == Method::Key {
                                    "key"
                                } else {
                                    "lock"
                                },
                                MUTED,
                                13.,
                            ))
                        },
                        |s| {
                            s.child(
                                div()
                                    .text_color(rgb(SUCCESS))
                                    .text_size(px(metrics::META))
                                    .flex_shrink_0()
                                    .child(i18n::fmt!("已连接 {}", "Live {}", active.len())),
                            )
                        },
                    ),
            )
            .child(
                endpoint::inline(profile, false)
                    .text_size(px(metrics::META))
                    .text_color(rgb(SUBTLE)),
            )
            .on_click(cx.listener(move |ui, event: &ClickEvent, window, cx| {
                if event.modifiers().control || event.modifiers().platform {
                    if !ui.profiles.selected.remove(&id) {
                        ui.profiles.selected.insert(id);
                    }
                    cx.notify();
                    return;
                }
                ui.profiles.selected.clear();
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
}
