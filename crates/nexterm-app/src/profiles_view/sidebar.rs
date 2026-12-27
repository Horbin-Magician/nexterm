use super::*;

impl Workspace {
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
                self.tabs.is_empty(),
                |s| s.child(brand()),
                |s| {
                    s.child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(metrics::PAGE_TITLE))
                            .child("会话"),
                    )
                },
            )
            .child(
                Button::new("new-profile", "新建")
                    .glyph("plus")
                    .compact()
                    .focused(focused(0))
                    .disabled_when(p.busy, "正在处理会话，请稍候")
                    .on_click(cx.listener(|d, _, w, cx| d.navigate(Navigation::New, w, cx))),
            );
        let search_box = row()
            .gap(px(4.))
            .child(div().flex_1().min_w_0().child(p.search.clone()))
            .when(!search.is_empty(), |s| {
                s.child(
                    Button::icon("clear-search", "close")
                        .focused(focused(2))
                        .on_click(cx.listener(|d, _, w, cx| {
                            d.profiles.clear_search(cx);
                            d.profiles.search.read(cx).clone_focus().focus(w, cx);
                        }))
                        .tooltip(hint("清空搜索  Esc")),
                )
            });
        let tools = row()
            .h(px(42.))
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .text_color(rgb(SUBTLE))
                    .text_size(px(metrics::META))
                    .child(if filtering {
                        format!("搜索结果   {count} / {total}")
                    } else if p.search.read(cx).clone_focus().is_focused(w) {
                        "名称、分组、主机、账号或端口".into()
                    } else {
                        format!("已保存的会话   {total}")
                    }),
            )
            .child(self.layout_button(cx))
            .child(self.tools_button(cx))
            .child(
                Button::icon("reload-profiles", "refresh")
                    .focused(focused(1))
                    .disabled_when(p.busy, "正在读取会话")
                    .on_click(cx.listener(|d, _, w, cx| d.navigate(Navigation::Reload, w, cx)))
                    .when(!p.busy, |s| s.tooltip(hint("重新读取会话"))),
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
                            .child("已保留原文件。保存和删除已停用，修复后请刷新。"),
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
                            d.profile_row(profile, cx).into_any_element()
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
                        "正在读取…"
                    } else if filtering {
                        "没有匹配的会话"
                    } else {
                        "还没有保存的会话"
                    }))
                    .when(!p.busy, |s| {
                        s.child(
                            div()
                                .text_size(px(metrics::META))
                                .text_color(rgb(MUTED))
                                .child(if filtering {
                                    "按 Esc 清空搜索"
                                } else {
                                    "填写右侧信息后点击「保存」"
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
            .child(list)
            .child(self.sidebar_footer(w, cx))
            .map(smoke_target!(results(count, p.search.read(cx).text(), cx)))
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
                    .child(shortcut::PROFILES),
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
                            "返回终端"
                        } else {
                            "查看末屏"
                        },
                    )
                    .glyph("back")
                    .focused(focus && (!controls.retry || active))
                    .on_click(cx.listener(|d, _, w, cx| d.show_terminal(w, cx)))
                    .flex_1(),
                )
                .when(!active, |s| {
                    s.child(
                        Button::new("quick-retry", "重连")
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
            "未分组".to_owned()
        } else {
            name.clone()
        };
        row()
            .id(SharedString::from(format!("group-{group}")))
            .px(px(8.))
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

    fn profile_row(&self, profile: &Profile, cx: &mut Context<Self>) -> Stateful<Div> {
        let id = profile.id;
        let selected = id == self.profiles.editor.id;
        let active = self.live_tab_numbers(profile, cx);
        let candidate = self.profiles.highlighted == Some(id);
        let mut description = format!("{}\n{}", profile.name, endpoint::full(profile));
        if !active.is_empty() {
            let ids = active
                .iter()
                .map(|id| format!("#{id}"))
                .collect::<Vec<_>>()
                .join("、");
            description.push_str(&format!("\n已连接的标签   {ids}"));
        }
        if profile.auth == Method::Key {
            description.push_str("\n未修改的配置可双击连接");
        }
        col()
            .id(SharedString::from(format!("profile-{id}")))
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
            .pl(px(14.))
            .pr(px(10.))
            .rounded(px(metrics::COMPACT_RADIUS))
            .cursor_pointer()
            .tooltip(hint(description))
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
                    .gap(px(6.))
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
                                    .child(format!("已连接 {}", active.len())),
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
