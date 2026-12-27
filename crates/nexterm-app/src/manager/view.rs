use super::*;
mod dialog;

#[derive(Clone, Copy)]
struct DragFile {
    panel: EntityId,
    side: usize,
    revision: usize,
    row: usize,
}
impl Render for DragFile {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .bg(rgb(RAISED))
            .text_color(rgb(ACCENT))
            .rounded_md()
            .p_2()
            .child(if self.side == 0 {
                i18n::t("预览上传")
            } else {
                i18n::t("预览下载")
            })
    }
}
fn detail(item: &Item) -> String {
    let mtime = item
        .mtime
        .and_then(|n| time::OffsetDateTime::from_unix_timestamp(n as i64).ok())
        .map(|d| format!("{} {:02}:{:02} UTC", d.date(), d.hour(), d.minute()))
        .unwrap_or_else(|| i18n::t("时间未知").into());
    let perm = item.mode.map(|m| format!("  {m:04o}")).unwrap_or_default();
    let size = item.size.map(|n| format!("{n} B")).unwrap_or_else(|| {
        if item.kind == EntryKind::Folder {
            i18n::t("目录").into()
        } else {
            i18n::t("链接或特殊项").into()
        }
    });
    format!("{size}   {mtime}{perm}")
}
fn caption(title: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(SUBTLE))
        .child(title.into())
}

impl Manager {
    fn file_row(&self, i: usize, row_index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = &self.sides[i];
        let key = s.rows[row_index];
        let data = s.data.as_ref().unwrap();
        let item = &data.items[key];
        let hint_text = format!("{}\n{}", item.path.display(), detail(item));
        let folder = item.kind == EntryKind::Folder;
        let drag = DragFile {
            panel: cx.entity_id(),
            side: i,
            revision: s.revision,
            row: row_index,
        };
        let path = item.path.clone();
        let selected = s.selected.contains(&key);
        row()
            .id(("file-entry", row_index))
            .w_full()
            .map(smoke_target!(Managed(i, row_index)))
            .h(px(29.))
            .px_2()
            .gap_2()
            .rounded_sm()
            .cursor_pointer()
            .when_else(
                selected,
                |s| s.bg(rgb(SELECTED)),
                |s| s.hover(|s| s.bg(rgb(HOVER))),
            )
            .child(icon(
                if folder { "folder" } else { "file" },
                if folder { INFO } else { SUBTLE },
                15.,
            ))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .child(if data.recursive {
                        path.display()
                    } else {
                        path.name().to_owned()
                    }),
            )
            .when_some(item.size, |s, b| s.child(caption(readable(b))))
            .when(selected, |s| s.child(icon("check", ACCENT, 14.)))
            .tooltip(hint(hint_text))
            .on_drag(drag, |d, _, _, cx| cx.new(|_| *d))
            .on_click(cx.listener(move |p, e: &ClickEvent, w, cx| {
                if !p.ready() || p.sides[i].revision != drag.revision {
                    return;
                }
                let mods = e.modifiers();
                p.select(
                    i,
                    row_index,
                    mods.control || mods.platform,
                    mods.shift,
                    w,
                    cx,
                );
                if e.click_count() == 2 {
                    if folder {
                        p.goto(i, path.clone(), cx);
                    } else if i == 1
                        && let Some(item) = p.one()
                    {
                        p.start(Request::Read(item), cx);
                    }
                }
            }))
    }
    fn column(&self, i: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let s = &self.sides[i];
        let here = s.location();
        let total = s.data.as_ref().map_or(0, |d| d.items.len());
        let skipped = s.data.as_ref().map_or(0, |d| d.skipped);
        let selected = s.selected.len();
        let body = if s.rows.is_empty() {
            col()
                .size_full()
                .justify_center()
                .items_center()
                .gap_2()
                .child(icon("folder", SUBTLE, 24.))
                .child(caption(if here.is_none() {
                    i18n::t("尚未读取")
                } else if total == 0 {
                    i18n::t("目录为空")
                } else {
                    i18n::t("没有匹配项")
                }))
        } else {
            let revision = s.revision;
            div().size_full().child(
                uniform_list(
                    ("manage-rows", revision),
                    s.rows.len(),
                    cx.processor(move |p, r: std::ops::Range<usize>, _, cx| {
                        if p.sides[i].revision != revision {
                            return vec![];
                        }
                        r.map(|idx| p.file_row(i, idx, cx)).collect()
                    }),
                )
                .track_scroll(&s.scroll)
                .size_full(),
            )
        };
        let count = if skipped == 0 {
            i18n::fmt!(
                "{}/{} 项   已选 {selected}",
                "{}/{} items   {selected} selected",
                s.rows.len(),
                total
            )
        } else {
            i18n::fmt!(
                "{} 项   跳过 {skipped}   已选 {selected}",
                "{} items   {skipped} skipped   {selected} selected",
                s.rows.len()
            )
        };
        let summary = if selected == 1 {
            let item = &s.data.as_ref().unwrap().items[*s.selected.first().unwrap()];
            detail(item)
        } else {
            count
        };
        let label = match s.sort {
            Sort::Name => i18n::t("名称"),
            Sort::Kind => i18n::t("类型"),
            Sort::Modified => i18n::t("时间"),
            Sort::Size => i18n::t("大小"),
        };
        col()
            .id(("manage-column", i))
            .map(smoke_target!(Column(i)))
            .min_w_0()
            .flex_1()
            .h_full()
            .p_2()
            .gap_2()
            .border_1()
            .border_color(rgb(if i == self.side { FOCUS } else { RULE }))
            .rounded_md()
            .bg(rgb(BG))
            .child(
                row()
                    .gap_1()
                    .child(
                        Button::action(
                            "activate",
                            if i == 0 {
                                i18n::t("本地")
                            } else {
                                i18n::t("远程")
                            },
                        )
                        .compact()
                        .selected(self.side == i)
                        .on_click(cx.listener(move |p, _, w, cx| {
                            p.side = i;
                            p.focus.focus(w, cx);
                            cx.notify();
                        })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::action("sort", label)
                            .compact()
                            .glyph(if s.descending { "down" } else { "parent" })
                            .ghost()
                            .on_click(cx.listener(move |m, e: &ClickEvent, _, cx| {
                                let side = &mut m.sides[i];
                                if e.modifiers().shift {
                                    side.descending = !side.descending;
                                } else {
                                    side.sort = match side.sort {
                                        Sort::Name => Sort::Modified,
                                        Sort::Modified => Sort::Size,
                                        Sort::Size => Sort::Kind,
                                        Sort::Kind => Sort::Name,
                                    };
                                }
                                side.reorder(cx);
                                m.side = i;
                                cx.notify();
                            }))
                            .tooltip(hint(i18n::t("切换排序字段，按住 Shift 点击切换升降序"))),
                    )
                    .child(
                        Button::action("hidden", i18n::t("隐藏项"))
                            .compact()
                            .selected(s.hidden)
                            .on_click(cx.listener(move |p, _, _, cx| {
                                p.sides[i].hidden = !p.sides[i].hidden;
                                p.sides[i].reorder(cx);
                                p.side = i;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::action("bookmarks", i18n::t("收藏"))
                            .compact()
                            .ghost()
                            .on_click(cx.listener(move |p, _, w, cx| {
                                p.side = i;
                                p.ask(Command::Bookmarks, w, cx);
                            })),
                    ),
            )
            .child(
                row()
                    .gap_1()
                    .child(
                        Button::icon("up", "parent")
                            .tabbable()
                            .on_click(cx.listener(move |p, _, _, cx| {
                                if let Some(parent) = p.sides[i].location().and_then(|d| d.parent())
                                {
                                    p.goto(i, parent, cx);
                                }
                            }))
                            .map(smoke_target!(Button("manager-up")))
                            .tooltip(hint(i18n::t("上级目录"))),
                    )
                    .child(div().flex_1().min_w_0().child(s.address.clone()))
                    .child(
                        Button::icon("enter", "arrow")
                            .tabbable()
                            .on_click(
                                cx.listener(move |p, _, _, cx| p.goto(i, p.entered(i, cx), cx)),
                            )
                            .tooltip(hint(i18n::t("打开目录"))),
                    ),
            )
            .child(
                row()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(s.filter.clone()))
                    .child(
                        Button::icon("recursive", "search")
                            .tabbable()
                            .on_click(cx.listener(move |p, _, _, cx| p.search(i, cx)))
                            .tooltip(hint(i18n::t("递归搜索文件名"))),
                    )
                    .child(
                        Button::icon("reload", "refresh")
                            .tabbable()
                            .on_click(cx.listener(move |p, _, _, cx| {
                                if let Some(path) = p.sides[i].location() {
                                    p.goto(i, path, cx);
                                } else {
                                    p.goto(i, p.entered(i, cx), cx);
                                }
                            }))
                            .map(smoke_target!(Button("manager-reload")))
                            .tooltip(hint(i18n::t("返回目录并刷新"))),
                    ),
            )
            .when_some(s.error.clone(), |s, err| s.child(form::error(err)))
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
            .child(caption(summary).truncate())
            .on_drop(cx.listener(move |p, d: &DragFile, w, cx| {
                if p.ready()
                    && d.panel == cx.entity_id()
                    && d.side != i
                    && p.sides[d.side].revision == d.revision
                {
                    let source = &p.sides[d.side];
                    if !source.selected.contains(&source.rows[d.row]) {
                        p.select(d.side, d.row, false, false, w, cx);
                    }
                    p.side = d.side;
                    p.scan(cx);
                }
            }))
    }
    fn browser(&self, cx: &mut Context<Self>) -> Div {
        let side = &self.sides[self.side];
        let disabled = !self.ready();
        let count = side.selected.len();
        let remote = self.side == 1;
        let busy = i18n::t("请等待当前操作结束");
        let single = i18n::t("请先选择一个条目");
        col()
            .flex_1()
            .min_h_0()
            .gap_2()
            .child(
                row()
                    .items_start()
                    .min_h_0()
                    .flex_1()
                    .gap_2()
                    .child(self.column(0, cx))
                    .child(self.column(1, cx)),
            )
            .child(
                row()
                    .flex_wrap()
                    .gap_1()
                    .child(
                        Button::action(
                            "manage-transfer",
                            if remote {
                                i18n::t("下载")
                            } else {
                                i18n::t("上传")
                            },
                        )
                        .primary(true)
                        .compact()
                        .glyph(if remote { "download" } else { "upload" })
                        .disabled_when(disabled || count == 0, i18n::t("请先选择要传输的条目"))
                        .on_click(cx.listener(|p, _, _, cx| p.scan(cx))),
                    )
                    .child(
                        Button::action("manage-new", i18n::t("新建文件"))
                            .compact()
                            .disabled_when(disabled, busy)
                            .on_click(
                                cx.listener(|p, _, w, cx| p.ask(Command::Create(false), w, cx)),
                            ),
                    )
                    .child(
                        Button::action("manage-folder", i18n::t("新建目录"))
                            .compact()
                            .disabled_when(disabled, busy)
                            .on_click(
                                cx.listener(|p, _, w, cx| p.ask(Command::Create(true), w, cx)),
                            ),
                    )
                    .child(
                        Button::action("manage-rename", i18n::t("改名"))
                            .compact()
                            .disabled_when(disabled || count != 1, single)
                            .on_click(cx.listener(|p, _, w, cx| {
                                if let Some(item) = p.one() {
                                    p.ask(Command::Rename(item), w, cx);
                                }
                            })),
                    )
                    .when(remote, |s| {
                        s.child(
                            Button::action("manage-edit", i18n::t("编辑文本"))
                                .compact()
                                .disabled_when(
                                    disabled
                                        || self.one().is_none_or(|i| i.kind != EntryKind::File),
                                    i18n::t("选择一个远端 UTF-8 文件"),
                                )
                                .on_click(cx.listener(|p, _, _, cx| {
                                    if let Some(item) = p.one() {
                                        p.start(Request::Read(item), cx);
                                    }
                                })),
                        )
                        .child(
                            Button::action("manage-mode", i18n::t("权限"))
                                .compact()
                                .disabled_when(disabled || count != 1, single)
                                .on_click(cx.listener(|p, _, w, cx| {
                                    if let Some(item) = p.one() {
                                        p.ask(Command::Mode(item), w, cx);
                                    }
                                })),
                        )
                    })
                    .when(remote, |s| {
                        s.child(
                            Button::action("open-terminal-dir", i18n::t("在终端打开"))
                                .compact()
                                .disabled_when(disabled, busy)
                                .on_click(
                                    cx.listener(|m, _, w, cx| m.shell_dialog(None, true, w, cx)),
                                ),
                        )
                    })
                    .child(
                        Button::action("manage-delete", i18n::t("删除"))
                            .compact()
                            .danger()
                            .disabled_when(disabled || count == 0, i18n::t("请先选择文件或空目录"))
                            .on_click(cx.listener(|p, _, w, cx| {
                                p.ask(Command::Delete(p.sides[p.side].selected_items()), w, cx)
                            })),
                    ),
            )
    }
    fn progress(&self, b: &Busy, cx: &mut Context<Self>) -> Div {
        let p = &b.progress;
        let speed = (p.bytes as f64 / b.since.elapsed().as_secs_f64().max(0.01)) as u64;
        let eta = p
            .size
            .saturating_sub(p.bytes)
            .checked_div(speed)
            .map_or_else(
                || i18n::t("剩余未知").into(),
                |s| i18n::fmt!("约 {s} 秒", "About {s} s"),
            );
        let mut status = if p.total > 0 {
            format!("{}   {}/{}", b.label, p.items, p.total)
        } else {
            format!("{}   {}", b.label, p.items)
        };
        if p.size > 0 {
            status.push_str(&format!(
                "   {} / {}   {}/s   {eta}",
                readable(p.bytes),
                readable(p.size),
                readable(speed)
            ));
        }
        row()
            .gap_2()
            .child(caption(status))
            .child(caption(p.current.clone()).flex_1().truncate())
            .child(
                Button::action(
                    "cancel-management",
                    if b.cancel.is_cancelled() {
                        i18n::t("取消中")
                    } else if p.committing {
                        i18n::t("提交中")
                    } else {
                        i18n::t("取消")
                    },
                )
                .compact()
                .disabled_when(
                    p.committing || b.cancel.is_cancelled(),
                    i18n::t("等待操作确认"),
                )
                .on_click(cx.listener(|p, _, _, cx| {
                    if let Some(b) = &p.busy {
                        b.cancel.cancel();
                        cx.notify();
                    }
                })),
            )
    }
}

impl Render for Manager {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let title = if self.dialog.is_some() {
            i18n::t("核对操作")
        } else if self.draft.is_some() {
            i18n::t("文本编辑")
        } else if self.report_open {
            i18n::t("操作结果")
        } else {
            i18n::t("文件管理")
        };
        let content = if let Some(d) = &self.dialog {
            self.dialog_body(d, cx)
        } else if let Some(draft) = &self.draft {
            self.editor(draft, cx)
        } else if self.report_open {
            self.records(cx)
        } else {
            self.browser(cx)
        };
        col()
            .size_full()
            .track_focus(&self.focus)
            .p_3()
            .rounded_lg()
            .bg(rgb(PANEL))
            .border_1()
            .border_color(rgb(RULE))
            .text_color(rgb(TEXT))
            .text_size(px(14.))
            .gap_2()
            .child(
                row()
                    .gap_2()
                    .child(icon("folder", ACCENT, 18.))
                    .child(
                        div()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title),
                    )
                    .when(self.production, |s| s.child(production_label()))
                    .child(caption(self.peer.clone()).truncate().min_w_0().flex_1())
                    .when(
                        self.dialog.is_none() && self.draft.is_none() && !self.report_open,
                        |s| {
                            let linked = self
                                .tab
                                .upgrade()
                                .is_some_and(|t| t.read(cx).integration.is_some());
                            s.child(
                                Button::action(
                                    "shell-link",
                                    if linked {
                                        i18n::t("停止联动")
                                    } else {
                                        i18n::t("目录联动")
                                    },
                                )
                                .compact()
                                .selected(linked)
                                .on_click(
                                    cx.listener(|m, _, w, cx| m.shell_dialog(None, false, w, cx)),
                                ),
                            )
                            .when(self.report.is_some(), |s| {
                                s.child(
                                    Button::action("manage-log", i18n::t("结果"))
                                        .ghost()
                                        .compact()
                                        .on_click(cx.listener(|m, _, _, cx| {
                                            m.report_open = true;
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                Button::action("manage-slots", i18n::t("并发"))
                                    .ghost()
                                    .compact()
                                    .on_click(
                                        cx.listener(|m, _, w, cx| m.ask(Command::Limit, w, cx)),
                                    ),
                            )
                        },
                    )
                    .child(
                        Button::icon("dismiss-manager", "close")
                            .tabbable()
                            .on_click(cx.listener(|m, _, w, cx| m.back(w, cx)))
                            .tooltip(hint(i18n::t("返回  Esc"))),
                    ),
            )
            .child(content)
            .when_some(self.error.as_ref(), |s, e| s.child(form::error(e.clone())))
            .when_some(self.busy.as_ref(), |s, b| s.child(self.progress(b, cx)))
            .when(
                self.busy.is_none()
                    && self.error.is_none()
                    && self.dialog.is_none()
                    && !self.report_open,
                |s| {
                    s.child(
                        caption(self.status.clone().unwrap_or_else(|| {
                            if self.draft.is_some() {
                                i18n::t("UTF-8   保存前会复核远端版本，并保留原件备份。")
                            } else {
                                i18n::t(
                                    "双击打开   Ctrl / ⌘ 多选   Shift 连选   拖到另一栏预览传输",
                                )
                            }
                            .to_owned()
                        }))
                        .truncate(),
                    )
                },
            )
    }
}
