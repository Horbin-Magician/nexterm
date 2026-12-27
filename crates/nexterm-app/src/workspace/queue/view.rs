use super::*;

#[derive(Clone, Copy)]
struct Columns {
    gap: f32,
    inset: f32,
    owner: f32,
    status: f32,
}

const ACTIONS: f32 = 104.;

impl Columns {
    fn new(width: Pixels) -> Self {
        if width < px(metrics::NARROW) {
            Self {
                gap: 12.,
                inset: 16.,
                owner: 176.,
                status: 196.,
            }
        } else {
            Self {
                gap: 20.,
                inset: 20.,
                owner: 224.,
                status: 240.,
            }
        }
    }
    fn row(self) -> Div {
        row().w_full().px(px(self.inset)).gap(px(self.gap))
    }
    fn heading(self) -> Div {
        self.row()
            .flex_shrink_0()
            .h(px(metrics::QUEUE_COLUMNS))
            .bg(rgb(PANEL))
            .text_size(px(metrics::META))
            .text_color(rgb(SUBTLE))
            .child(div().flex_1().child(i18n::t("文件与远程路径")))
            .child(div().w(px(self.owner)).child(i18n::t("标签与主机")))
            .child(div().w(px(self.status)).child(i18n::t("状态与进度")))
            .child(row().w(px(ACTIONS)).justify_end().child(i18n::t("操作")))
    }
}

impl Workspace {
    fn queue_row(&self, entry: Entry, columns: Columns, cx: &Context<Self>) -> Stateful<Div> {
        let key = entry.key;
        let selected = self.queue.selected(key);
        let focused = selected && !self.queue.in_details();
        let item = columns
            .row()
            .id(("queue-row", key.job.0))
            .map(smoke_target!(QueueRow(key)))
            .h(px(metrics::QUEUE_ROW))
            .border_b_1()
            .border_color(rgb(RULE))
            .when_else(
                selected,
                |s| s.bg(rgb(SELECTED)),
                |s| s.hover(|s| s.bg(rgb(HOVER))),
            )
            .when(focused && self.queue.focus == Focus::Rows, |s| {
                s.child(decision::ring(metrics::COMPACT_RADIUS, false).inset(px(1.)))
            });
        let Some((t, r)) = self.queue_lookup(key, cx) else {
            return item;
        };
        let profile = &t.target.profile;
        let state = r.stage.present(r.operation, r.total, r.cleanup.is_some());
        let color = state.color;
        let (symbol, remote) = match r.operation {
            Operation::Upload { .. } => ("upload", files::destination(r.operation)),
            Operation::Download { remote, .. } => ("download", remote.clone()),
            Operation::List(_) => return item,
        };
        let file = row()
            .gap(px(10.))
            .flex_1()
            .min_w_0()
            .child(icon(symbol, SUBTLE, metrics::ICON))
            .child(
                col()
                    .gap(px(3.))
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(files::name(r.operation).to_owned()),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(metrics::META))
                            .text_color(rgb(SUBTLE))
                            .child(remote),
                    ),
            );
        let owner = col()
            .id(("queue-owner", key.job.0))
            .map(smoke_target!(QueueOwner(key)))
            .gap(px(3.))
            .w(px(columns.owner))
            .flex_shrink_0()
            .cursor_pointer()
            .tooltip(hint(i18n::fmt!(
                "进入 #{}   {}   ·   {}",
                "Go to #{}   {}   ·   {}",
                t.id.0,
                profile.name,
                endpoint::full(profile)
            )))
            .child(
                row()
                    .gap(px(6.))
                    .child(
                        div()
                            .flex_shrink_0()
                            .font_family(MONO)
                            .child(format!("#{}", t.id.0)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .child(profile.name.clone()),
                    )
                    .child(icon("chevron", MUTED, 13.)),
            )
            .child(
                endpoint::inline(profile, true)
                    .text_color(rgb(SUBTLE))
                    .text_size(px(metrics::META)),
            )
            .on_click(cx.listener(move |ui, _, w, cx| ui.queue_action(key, Action::Visit, w, cx)));
        let amount = if let Some(note) = state.note {
            note.to_owned()
        } else if let Some(total) = r.total {
            format!("{} / {}", files::readable(r.bytes), files::readable(total))
        } else if r.stage == Stage::Done(Status::Success) {
            files::readable(r.bytes)
        } else {
            r.detail.to_string()
        };
        let glyph = if r.attention() || r.stage == Stage::Done(Status::Failed) {
            "alert"
        } else {
            match r.stage {
                Stage::Done(Status::Success) => "check",
                Stage::Done(_) => "close",
                _ => "queue",
            }
        };
        let progress =
            col()
                .w(px(columns.status))
                .flex_shrink_0()
                .gap(px(3.))
                .child(
                    row()
                        .gap(px(8.))
                        .child(icon(glyph, color, metrics::SMALL_ICON))
                        .child(div().text_color(rgb(color)).child(state.title))
                        .when_some(
                            r.percent.filter(|_| !matches!(r.stage, Stage::Done(_))),
                            |s, n| {
                                s.child(div().flex_1().h(px(4.)).bg(rgb(RULE)).child(
                                    div().h_full().w(relative(n as f32 / 100.)).bg(rgb(color)),
                                ))
                                .child(
                                    div()
                                        .text_size(px(metrics::META))
                                        .text_color(rgb(color))
                                        .child(format!("{n}%")),
                                )
                            },
                        ),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(rgb(SUBTLE))
                        .text_size(px(metrics::META))
                        .child(amount),
                );
        let actions = row()
            .w(px(ACTIONS))
            .gap(px(6.))
            .flex_shrink_0()
            .justify_end()
            .child(
                Button::icon("queue-details", "info")
                    .queue(key.job.0)
                    .focused(focused && self.queue.focus == Focus::Command(Action::Details))
                    .disabled_when(t.blocked(), i18n::t("正在关闭标签"))
                    .on_click(
                        cx.listener(move |d, _, w, cx| d.queue_action(key, Action::Details, w, cx)),
                    )
                    .map(smoke_target!(QueueAction(key, Action::Details)))
                    .when(!t.blocked(), |s| {
                        s.tooltip(hint(i18n::t("查看完整路径与任务详情")))
                    }),
            )
            .when_some(entry.action, |s, action| {
                let (label, glyph) = match action {
                    Action::Cancel => (i18n::t("取消"), "close"),
                    Action::Retry => (i18n::t("重试"), "refresh"),
                    Action::Visit if t.phase == Phase::Closed => (i18n::t("查看"), "arrow"),
                    Action::Visit => (i18n::t("处理"), "arrow"),
                    Action::Details => unreachable!(),
                };
                s.child(
                    Button::new("queue-action", label)
                        .glyph(glyph)
                        .queue(key.job.0)
                        .focused(focused && self.queue.focus == Focus::Command(action))
                        .on_click(
                            cx.listener(move |d, _, w, cx| d.queue_action(key, action, w, cx)),
                        )
                        .map(smoke_target!(QueueAction(key, action))),
                )
            });
        item.child(file).child(owner).child(progress).child(actions)
    }

    fn queue_title(&self, clear: Vec<Key>, columns: Columns, cx: &Context<Self>) -> Div {
        let n = clear.len();
        columns.row().h(px(metrics::QUEUE_HEADER)).flex_shrink_0()
            .child(div().text_size(px(metrics::PAGE_TITLE)).font_weight(FontWeight::SEMIBOLD).child(i18n::t("传输队列")))
            .child(div().text_size(px(metrics::META)).text_color(rgb(SUBTLE)).child(i18n::fmt!("{} 个标签", "{} tabs",self.tabs.len())))
            .child(row().flex_1().min_w_0().justify_end().when(n>0,|s|s.child(
                div().text_size(px(metrics::META)).text_color(rgb(SUBTLE)).child(i18n::t("全部标签，含普通失败，保留冲突和待核对项")))))
            .child(Button::new("clear-history",i18n::t("清除")).glyph("trash").compact().ghost()
                .focused(self.queue.focus==Focus::Clear).disabled_when(n==0,i18n::t("没有可清除的记录"))
                .on_click(cx.listener(move |ui,_,_,cx|ui.clear_queue(&clear,cx)))
                .child(i18n::fmt!("{n} 条记录", "{n} records"))
                .when(n>0,|s|s.tooltip(hint(i18n::t("跨筛选、跨标签清除成功、失败、取消和跳过的记录，保留冲突与待核对项。不会删除文件。")))))
            .child(Button::new("close-queue",i18n::t("返回")).glyph("back").compact()
                .focused(self.queue.focus==Focus::Back).on_click(cx.listener(|d,_,w,cx|d.toggle_queue(w,cx))))
    }

    fn queue_filters(&self, counts: [usize; 5], columns: Columns, cx: &Context<Self>) -> Div {
        let mut filters = row()
            .px(px(columns.inset))
            .h(px(metrics::QUEUE_FILTERS))
            .flex_shrink_0()
            .gap(px(6.));
        for (kind, name) in FILTERS {
            let selected = self.queue.filter == kind;
            let focus = selected && self.queue.focus == Focus::Filters && !self.queue.in_details();
            filters = filters.child(
                row()
                    .id(name)
                    .when(kind == Filter::Attention, smoke_target!(AttentionFilter))
                    .px(px(12.))
                    .gap(px(8.))
                    .rounded(px(metrics::COMPACT_RADIUS))
                    .h(px(metrics::COMPACT))
                    .cursor_pointer()
                    .text_color(rgb(SUBTLE))
                    .when_else(
                        selected,
                        |s| {
                            s.bg(rgb(SELECTED))
                                .text_color(rgb(TEXT))
                                .child(status::underline().left(px(10.)).right(px(10.)))
                        },
                        |s| s.hover(|s| s.bg(rgb(RAISED))),
                    )
                    .child(i18n::t(name))
                    .child(
                        div()
                            .text_size(px(metrics::META))
                            .child(counts[kind as usize].to_string()),
                    )
                    .when(focus, |s| {
                        s.child(decision::ring(metrics::COMPACT_RADIUS, false).inset(px(-2.)))
                    })
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.queue.set_filter(kind);
                        cx.notify();
                    })),
            );
        }
        filters
    }

    pub(in crate::workspace) fn queue_view(&mut self, w: &Window, cx: &mut Context<Self>) -> Div {
        let columns = Columns::new(w.viewport_size().width);
        let projection = Projection::read(self, cx);
        self.queue.reconcile(&projection);
        let Projection {
            entries,
            counts,
            clear,
        } = projection;
        #[cfg(feature = "ui-smoke")]
        let painted = entries.len();
        let mut base = col()
            .size_full()
            .line_height(px(18.))
            .child(self.queue_title(clear, columns, cx))
            .child(self.queue_filters(counts, columns, cx))
            .child(columns.heading());
        if entries.is_empty() {
            base = base.child(
                col()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .justify_center()
                    .gap(px(10.))
                    .text_color(rgb(SUBTLE))
                    .child(icon("queue", MUTED, 24.))
                    .child(if counts[0] == 0 {
                        i18n::t("还没有文件传输")
                    } else {
                        i18n::t("没有符合条件的任务")
                    }),
            );
        } else {
            base = base.child(
                uniform_list(
                    "queue-list",
                    entries.len(),
                    cx.processor(move |d, range: std::ops::Range<usize>, _, cx| {
                        range
                            .map(|index| d.queue_row(entries[index], columns, cx))
                            .collect()
                    }),
                )
                .track_scroll(&self.queue.scroll)
                .flex_1()
                .min_h_0(),
            );
        }
        let guide = if self.queue.copied.is_some() {
            i18n::t("已复制路径    ·    Esc 返回")
        } else if matches!(self.queue.focus, Focus::Back | Focus::Clear) {
            i18n::t("← → 选择返回或清除    空格 执行    Tab 切换操作组    Esc 返回")
        } else if let Focus::Command(action) = self.queue.focus {
            match action {
                Action::Details => {
                    i18n::t("已聚焦详情    ← → 切换操作    空格 查看完整路径    Esc 返回")
                }
                _ => i18n::t(
                    "← → 切换操作    空格 执行已聚焦的操作    Enter 前往所属标签    Esc 返回",
                ),
            }
        } else if self.queue.focus == Focus::Rows {
            i18n::t("↑ ↓ 选择任务    Enter 前往所属标签    Tab 聚焦操作    Esc 返回")
        } else {
            i18n::t(
                "← → 筛选    ↑ ↓ 选择任务    Enter 前往所属标签    Tab 切换操作组    空格 执行    Esc 返回",
            )
        };
        base.child(
            row()
                .px(px(columns.inset))
                .h(px(metrics::FOOTER))
                .flex_shrink_0()
                .bg(rgb(PANEL))
                .text_size(px(metrics::META))
                .text_color(rgb(SUBTLE))
                .child(guide),
        )
        .map(smoke_target!(QueueResults(
            self.queue.filter as usize,
            painted
        )))
    }
}
