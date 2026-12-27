mod card;

use super::{
    editor::Edit,
    navigation::{Route, crumbs, parent},
    transfer::readable,
};
use crate::{
    tab::{Phase, Tab},
    ui::*,
};
use gpui::{prelude::*, *};
use nexterm_session::{EntryKind, remote_child};

impl Tab {
    fn file_row(&self, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let dir = self.files.directory.as_ref().unwrap();
        let entry = &dir.entries[index];
        let id = dir.id;
        let name = entry.name.clone();
        let kind = entry.kind;
        let folder = kind == EntryKind::Folder;
        let highlight = self.files.report.as_ref().is_some_and(|report| {
            matches!(&report.operation,nexterm_session::Operation::Upload {remote, ..}
                if parent(remote) == dir.path && super::transfer::name(&report.operation) == name)
        });
        let enabled = if folder {
            self.browse_available()
        } else {
            self.files_available() && kind == EntryKind::File
        };
        let tip = match kind {
            EntryKind::Folder => format!("打开 {name}"),
            EntryKind::File => format!("下载 {name}"),
            EntryKind::Other => format!("{name} · 仅支持普通文件"),
        };
        row()
            .id(("entry", index))
            .map(smoke_target!(Entry(self.id, id, index)))
            .w_full()
            .h(px(metrics::FILE_ROW))
            .px(px(8.))
            .gap(px(6.))
            .rounded(px(4.))
            .when(highlight, |s| s.bg(rgb(SELECTED)).text_color(rgb(ACCENT)))
            .tooltip(hint(tip))
            .child(icon(
                if folder { "folder" } else { "file" },
                if folder { INFO } else { SUBTLE },
                16.,
            ))
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .when(enabled, |s| {
                s.cursor_pointer()
                    .hover(|s| s.bg(rgb(HOVER)))
                    .on_click(cx.listener(move |ui, _, window, cx| {
                        let Some(dir) = ui.files.directory.as_ref().filter(|d| d.id == id) else {
                            return;
                        };
                        if folder {
                            if let Ok(path) = remote_child(&dir.path, &name) {
                                ui.list_directory(path);
                            }
                        } else {
                            ui.pick_file(Some(name.clone()), window, cx);
                        }
                        cx.notify();
                    }))
            })
            .when(kind == EntryKind::File, |s| {
                s.child(
                    div()
                        .text_size(px(metrics::META))
                        .text_color(rgb(MUTED))
                        .child(entry.size.map(readable).unwrap_or_default()),
                )
                .child(icon("download", if enabled { SUBTLE } else { MUTED }, 14.))
            })
            .when(folder, |s| s.child(icon("chevron", MUTED, 14.)))
            .when(kind == EntryKind::Other, |s| {
                s.child(div().text_color(rgb(MUTED)).child("—"))
            })
    }

    fn nav_button(
        &self,
        id: &'static str,
        glyph: &'static str,
        title: &'static str,
        route: Option<Route>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let button = Button::icon(id, glyph);
        if self.browse_available()
            && let Some(route) = route
        {
            button
                .on_click(cx.listener(move |ui, _, _, cx| {
                    ui.browse_route(route.clone());
                    cx.notify();
                }))
                .tooltip(hint(title))
                .map(smoke_target!(Navigation(glyph)))
        } else {
            button
                .disabled_when(
                    true,
                    if !self.browse_available() {
                        "远程目录暂不可用"
                    } else if id == "directory-up" {
                        "已在根目录"
                    } else {
                        "没有可访问的历史记录"
                    },
                )
                .build()
                .map(smoke_target!(Navigation(glyph)))
        }
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let history = &self.files.history;
        let path = self.files.path();
        let up = (path != "." && path != "/").then(|| Route::visit(parent(path)));
        row()
            .mx(px(12.))
            .h(px(32.))
            .gap(px(4.))
            .flex_shrink_0()
            .child(self.nav_button("history-back", "back", "后退", history.offset(-1), cx))
            .child(self.nav_button("history-forward", "arrow", "前进", history.offset(1), cx))
            .child(self.nav_button("directory-up", "parent", "上一级", up, cx))
            .child(div().mx(px(4.)).w(px(1.)).h(px(15.)).bg(rgb(RULE)))
            .child(self.nav_button(
                "directory-home",
                "home",
                "主目录",
                Some(Route::visit(".")),
                cx,
            ))
            .child(self.nav_button(
                "directory-refresh",
                "refresh",
                "刷新目录",
                Some(Route::visit(path)),
                cx,
            ))
            .child(div().flex_1())
            .child(
                Button::icon("edit-path", "edit")
                    .disabled_when(!self.browse_available(), "当前无法编辑目录路径")
                    .on_click(cx.listener(|ui, _, w, cx| ui.open_editor(Edit::Path, w, cx)))
                    .when(self.browse_available(), |s| {
                        s.tooltip(hint(shortcut::EDIT_PATH))
                    }),
            )
    }

    fn address_bar(&self, cx: &mut Context<Self>) -> Div {
        if let Some(editor) = self.files.editor.as_ref().filter(|e| e.kind == Edit::Path) {
            return col()
                .mx(px(12.))
                .flex_shrink_0()
                .gap(px(4.))
                .child(
                    row()
                        .gap(px(3.))
                        .child(div().flex_1().min_w_0().child(editor.field.clone()))
                        .child(
                            small_button("submit-path", "check")
                                .tooltip(hint("前往  Enter"))
                                .on_click(cx.listener(|ui, _, w, cx| ui.submit_file_edit(w, cx))),
                        )
                        .child(
                            small_button("cancel-path", "close")
                                .tooltip(hint("取消  Esc"))
                                .on_click(cx.listener(|ui, _, w, cx| ui.close_editor(w, cx))),
                        ),
                )
                .when_some(editor.error.clone(), |s, error| {
                    s.child(
                        div()
                            .text_size(px(metrics::META))
                            .text_color(rgb(RED))
                            .child(error),
                    )
                });
        }
        let path = self.files.path();
        let mut bar = row()
            .mx(px(12.))
            .h(px(32.))
            .my(px(2.))
            .px(px(5.))
            .gap(px(1.))
            .flex_shrink_0()
            .bg(rgb(BG))
            .rounded(px(4.))
            .overflow_hidden();
        if path == "." {
            return bar.child(div().pl(px(7.)).text_color(rgb(MUTED)).child("主目录"));
        }
        let parts = crumbs(path);
        let last = parts.len() - 1;
        for (i, (label, target)) in parts.into_iter().enumerate() {
            let route = target.map(Route::visit);
            if i != 0 {
                bar = bar.child(icon("chevron", MUTED, 12.));
            }
            bar = bar.child(
                row()
                    .id(("crumb", i))
                    .map(smoke_target!(Crumb(i)))
                    .rounded(px(4.))
                    .px(px(5.))
                    .h(px(26.))
                    .min_w_0()
                    .when(i == 0 || target.is_none(), |s| s.flex_shrink_0())
                    .when(i == 0, |s| s.min_w(px(23.)).justify_center())
                    .text_color(rgb(if i == last { TEXT } else { SUBTLE }))
                    .tooltip(hint(target.unwrap_or(path)))
                    .child(div().min_w_0().truncate().child(label.to_string()))
                    .when(self.browse_available(), |s| {
                        s.cursor_pointer()
                            .hover(|s| s.bg(rgb(HOVER)))
                            .on_click(cx.listener(move |ui, _, w, cx| {
                                if let Some(route) = &route {
                                    ui.browse_route(route.clone());
                                } else {
                                    ui.open_editor(Edit::Path, w, cx);
                                }
                                cx.notify();
                            }))
                    }),
            );
        }
        if !self.browse_available() {
            return bar;
        }
        bar.child(
            div()
                .id("edit-address")
                .h_full()
                .flex_1()
                .cursor(CursorStyle::IBeam)
                .tooltip(hint(path))
                .on_click(cx.listener(|ui, _, w, cx| ui.open_editor(Edit::Path, w, cx))),
        )
    }

    fn file_error(&self, message: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let retry = self.files.history.failed.clone();
        row()
            .id("directory-error")
            .map(smoke_target!(Error("directory")))
            .mx(px(14.))
            .mb(px(5.))
            .px(px(7.))
            .rounded(px(5.))
            .h(px(35.))
            .flex_shrink_0()
            .gap(px(6.))
            .bg(rgb(ERROR_BG))
            .child(icon("alert", RED, 14.))
            .child(
                div()
                    .id("file-error")
                    .map(smoke_target!(Button("directory-details")))
                    .cursor_pointer()
                    .on_click(
                        cx.listener(|ui, _, w, cx| ui.open_detail(super::Detail::Directory, w, cx)),
                    )
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(metrics::META))
                    .text_color(rgb(RED))
                    .tooltip(hint(format!("{message} · 点击查看详情")))
                    .child(message.to_owned()),
            )
            .when_some(retry, |s, route| {
                s.child(
                    small_button("retry-browse", "refresh")
                        .tooltip(hint(format!("重试 {}", route.path)))
                        .on_click(cx.listener(move |ui, _, _, cx| {
                            ui.browse_route(route.clone());
                            cx.notify();
                        })),
                )
            })
            .child(
                small_button("dismiss-file-error", "close").on_click(cx.listener(
                    |ui, _, _, cx| {
                        ui.files.error = None;
                        ui.files.history.failed = None;
                        cx.notify();
                    },
                )),
            )
    }

    pub(crate) fn files_view(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let offline = self.phase == Phase::Closed;
        let dir = self.files.directory.as_ref();
        let count = dir.map_or(0, |d| d.entries.len());
        let skipped = dir.map_or(0, |d| d.skipped);
        let available = self.files_available() && dir.is_some();
        let loading = self.files.history.loading();
        let waiting = self.files.waiting_count();
        let upload = Button::new(
            "upload",
            if self.files.busy() {
                "加入队列"
            } else {
                "上传"
            },
        )
        .glyph("upload")
        .compact()
        .disabled_when(
            !available,
            if self.files.needs_decision() {
                "请先处理前一项任务"
            } else if self.files.editor.is_some() {
                "请先完成当前编辑"
            } else if !self.files.has_capacity() {
                "此标签的等待队列已满"
            } else {
                "当前目录不可用，无法上传"
            },
        )
        .on_click(cx.listener(|this, _, window, cx| this.pick_file(None, window, cx)));
        let count_label = if loading {
            "正在读取…".into()
        } else if skipped > 0 {
            format!("{count} 项 · 已跳过 {skipped} 项")
        } else {
            format!("{count} 项")
        };
        let list = div().px(px(6.)).flex_1().min_h_0().overflow_hidden();
        let list = if count > 0 {
            let id = dir.unwrap().id;
            list.child(
                uniform_list(
                    ("files", id as usize),
                    count,
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        if this.files.directory.as_ref().is_none_or(|d| d.id != id) {
                            return vec![];
                        }
                        range.map(|i| this.file_row(i, cx)).collect()
                    }),
                )
                .track_scroll(&self.files.scroll)
                .size_full(),
            )
        } else {
            list.child(
                col()
                    .items_center()
                    .justify_center()
                    .size_full()
                    .gap(px(8.))
                    .text_color(rgb(MUTED))
                    .child(icon("folder", MUTED, 22.))
                    .child(if loading {
                        "读取中…"
                    } else if self.files.error.is_some() {
                        "无法读取目录"
                    } else if dir.is_some() {
                        "此目录为空"
                    } else {
                        "暂无文件列表"
                    }),
            )
        };
        col()
            .w(px(metrics::files_width(
                window.viewport_size().width.into(),
            )))
            .map(smoke_target!(Region("sftp")))
            .flex_shrink_0()
            .bg(rgb(PANEL))
            .border_l_1()
            .border_color(rgb(RULE))
            .child(
                row()
                    .h(px(36.))
                    .px(px(12.))
                    .gap(px(9.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(metrics::TITLE))
                            .child("远程文件"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(metrics::META))
                            .text_color(rgb(MUTED))
                            .truncate()
                            .child(if offline {
                                "断开前的目录".into()
                            } else if waiting > 0 {
                                format!("排队 {waiting}")
                            } else {
                                "SFTP".into()
                            }),
                    )
                    .when(!offline, |s| s.child(upload)),
            )
            .when(!offline, |s| s.child(self.toolbar(cx)))
            .child(self.address_bar(cx))
            .child(
                row()
                    .px(px(14.))
                    .h(px(28.))
                    .border_b_1()
                    .border_color(rgb(RULE))
                    .flex_shrink_0()
                    .text_color(rgb(MUTED))
                    .text_size(px(metrics::META))
                    .child(div().flex_1().child("名称"))
                    .child(count_label),
            )
            .when_some(self.files.error.as_ref(), |s, error| {
                s.child(self.file_error(error, cx))
            })
            .child(list)
            .when(
                self.files.active.is_some() || self.files.report.is_some(),
                |s| s.child(self.transfer_card(cx)),
            )
    }
}
