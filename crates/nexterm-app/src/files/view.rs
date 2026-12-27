mod card;

use super::{
    Tool,
    editor::Edit,
    navigation::{Route, crumbs, parent},
    transfer::readable,
};
use crate::{
    tab::{Phase, Tab},
    ui::*,
};
use gpui::{prelude::*, *};
use nexterm_session::EntryKind;

impl Tab {
    fn file_row(&self, index: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let dir = self.files.directory.as_ref().unwrap();
        let entry = &dir.entries[index];
        let name = entry.name.clone();
        let kind = entry.kind;
        let folder = kind == EntryKind::Folder;
        let highlight = self.files.report.as_ref().is_some_and(|report| {
            matches!(&report.operation,nexterm_session::Operation::Upload {remote, ..}
                if parent(remote) == dir.path && super::transfer::name(&report.operation) == name)
        });
        let action = self.entry_action(kind);
        let tip = match action {
            Some(EntryKind::Folder) => i18n::fmt!("打开 {name}", "Open {name}"),
            Some(EntryKind::File) => i18n::fmt!("下载 {name}", "Download {name}"),
            _ => i18n::fmt!("仅查看详情  {name}", "Details only  {name}"),
        };
        row()
            .id(("entry", index))
            .map(smoke_target!(Entry(self.id, dir.id, index)))
            .w_full()
            .h(px(metrics::FILE_ROW))
            .px(px(8.))
            .gap(px(6.))
            .rounded(px(4.))
            .when(highlight, |s| s.bg(rgb(SELECTED)).text_color(rgb(ACCENT)))
            .when(self.files.tool_focused(Tool::Entry(index)), |s| {
                s.bg(rgb(SELECTED))
                    .child(decision::ring(metrics::COMPACT_RADIUS, false))
            })
            .tooltip(hint(tip))
            .child(icon(
                if folder { "folder" } else { "file" },
                if folder { INFO } else { SUBTLE },
                16.,
            ))
            .child(div().flex_1().min_w_0().truncate().child(name.clone()))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(HOVER)))
            .on_click(self.tool_click(Tool::Entry(index), cx))
            .when(kind == EntryKind::File, |s| {
                s.child(
                    div()
                        .text_size(px(metrics::META))
                        .text_color(rgb(MUTED))
                        .child(entry.size.map(readable).unwrap_or_default()),
                )
            })
            .child(match action {
                Some(EntryKind::Folder) => icon("chevron", MUTED, 14.),
                Some(EntryKind::File) => icon("download", SUBTLE, 14.),
                _ => icon("info", MUTED, 14.),
            })
    }

    fn nav_button(
        &self,
        id: &'static str,
        glyph: &'static str,
        title: &'static str,
        tool: Tool,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let enabled = self.tool_enabled(tool);
        let reason = if !self.browse_available() {
            i18n::t("远程目录暂不可用")
        } else if tool == Tool::Parent {
            i18n::t("已在根目录")
        } else {
            i18n::t("没有可访问的历史记录")
        };
        Button::icon(id, glyph)
            .focused(self.files.tool_focused(tool))
            .disabled_when(!enabled, reason)
            .on_click(self.tool_click(tool, cx))
            .when(enabled, |s| s.tooltip(hint(title)))
            .map(smoke_target!(Navigation(glyph)))
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        row()
            .mx(px(12.))
            .h(px(32.))
            .gap(px(4.))
            .flex_shrink_0()
            .child(self.nav_button("history-back", "back", i18n::t("后退"), Tool::Back, cx))
            .child(self.nav_button(
                "history-forward",
                "arrow",
                i18n::t("前进"),
                Tool::Forward,
                cx,
            ))
            .child(self.nav_button(
                "directory-up",
                "parent",
                i18n::t("上一级"),
                Tool::Parent,
                cx,
            ))
            .child(status::divider().mx(px(4.)))
            .child(self.nav_button("directory-home", "home", i18n::t("主目录"), Tool::Home, cx))
            .child(self.nav_button(
                "directory-refresh",
                "refresh",
                i18n::t("刷新目录"),
                Tool::Refresh,
                cx,
            ))
            .child(div().flex_1())
            .child(
                Button::icon("manage-files", "folder")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(crate::tab::TabEvent::Manage)))
                    .tooltip(hint(i18n::fmt!(
                        "双栏文件管理  {}",
                        "File manager  {}",
                        crate::workspace::bindings::label("files", cx)
                    ))),
            )
            .child(self.nav_button(
                "edit-path",
                "edit",
                i18n::t(shortcut::EDIT_PATH),
                Tool::EditPath,
                cx,
            ))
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
                            Button::icon("submit-path", "check")
                                .build()
                                .tooltip(hint(i18n::t("前往  Enter")))
                                .on_click(cx.listener(|ui, _, w, cx| ui.submit_file_edit(w, cx))),
                        )
                        .child(
                            Button::icon("cancel-path", "close")
                                .build()
                                .tooltip(hint(i18n::t("取消  Esc")))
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
        let available = self.tool_enabled(Tool::Directory);
        let info = Button::icon("current-directory", "info")
            .focused(self.files.tool_focused(Tool::Directory))
            .disabled_when(!available, i18n::t("尚未读取目录"))
            .on_click(self.tool_click(Tool::Directory, cx))
            .map(smoke_target!(Button("current-directory")))
            .when(available, |s| {
                s.tooltip(hint(i18n::t("查看或复制当前目录路径")))
            });
        if path == "." {
            return bar
                .child(
                    div()
                        .flex_1()
                        .pl(px(7.))
                        .text_color(rgb(MUTED))
                        .child(i18n::t("主目录")),
                )
                .child(info);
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
            return bar.child(div().flex_1()).child(info);
        }
        bar.child(
            div()
                .id("edit-address")
                .h_full()
                .flex_1()
                .tooltip(hint(path))
                .when(self.tool_enabled(Tool::EditPath), |s| {
                    s.cursor(CursorStyle::IBeam)
                        .on_click(self.tool_click(Tool::EditPath, cx))
                }),
        )
        .child(info)
    }

    fn file_error(&self, message: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let retry = self.files.history.failed.as_ref();
        let summary = retry.map_or_else(
            || message.to_owned(),
            |r| i18n::fmt!("无法读取  {}", "Cannot read  {}", r.path),
        );
        let tip = if retry.is_some() {
            format!("{summary}\n{message}")
        } else {
            message.to_owned()
        };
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
                    .when(self.files.tool_focused(Tool::BrowseError), |s| {
                        s.child(decision::ring(metrics::COMPACT_RADIUS, false))
                    })
                    .on_click(self.tool_click(Tool::BrowseError, cx))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(metrics::META))
                    .text_color(rgb(RED))
                    .tooltip(hint(i18n::fmt!(
                        "{tip} · 点击查看详情",
                        "{tip} · Click for details"
                    )))
                    .child(summary),
            )
            .when_some(retry, |s, route| {
                s.child(
                    Button::icon("retry-browse", "refresh")
                        .focused(self.files.tool_focused(Tool::RetryBrowse))
                        .disabled_when(
                            !self.tool_enabled(Tool::RetryBrowse),
                            i18n::t("远程目录暂不可用"),
                        )
                        .on_click(self.tool_click(Tool::RetryBrowse, cx))
                        .when(self.tool_enabled(Tool::RetryBrowse), |s| {
                            s.tooltip(hint(i18n::fmt!("重试 {}", "Retry {}", route.path)))
                        }),
                )
            })
            .child(
                Button::icon("dismiss-file-error", "close")
                    .focused(self.files.tool_focused(Tool::DismissError))
                    .on_click(self.tool_click(Tool::DismissError, cx))
                    .map(smoke_target!(Button("dismiss-file-error")))
                    .tooltip(hint(i18n::t("关闭目录错误"))),
            )
    }

    pub(crate) fn file_panel_width(&self, window: &Window) -> Pixels {
        let width = f32::from(window.viewport_size().width);
        px(self
            .files_width
            .map(f32::from)
            .unwrap_or_else(|| metrics::files_width(width))
            .min(width * 0.7))
    }

    pub(crate) fn files_view(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let offline = self.phase == Phase::Closed;
        let dir = self.files.directory.as_ref();
        let count = dir.map_or(0, |d| d.entries.len());
        let skipped = dir.map_or(0, |d| d.skipped);
        let available = self.tool_enabled(Tool::Upload);
        let loading = self.files.history.loading();
        let waiting = self.files.waiting_count();
        let upload = Button::new(
            "upload",
            if self.files.busy() {
                i18n::t("加入队列")
            } else {
                i18n::t("上传")
            },
        )
        .glyph("upload")
        .focused(self.files.tool_focused(Tool::Upload))
        .compact()
        .disabled_when(
            !available,
            if self.files.needs_decision() {
                i18n::t("请先处理前一项任务")
            } else if self.files.editor.is_some() {
                i18n::t("请先完成当前编辑")
            } else if !self.files.has_capacity() {
                i18n::t("此标签的等待队列已满")
            } else {
                i18n::t("当前目录不可用，无法上传")
            },
        )
        .on_click(self.tool_click(Tool::Upload, cx));
        let count_label = if loading {
            i18n::t("正在读取…").into()
        } else if skipped > 0 {
            i18n::fmt!(
                "{count} 项 · 已跳过 {skipped} 项",
                "{count} items · {skipped} skipped"
            )
        } else {
            i18n::fmt!("{count} 项", "{count} items")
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
                        i18n::t("读取中…")
                    } else if self.files.error.is_some() {
                        i18n::t("无法读取目录")
                    } else if dir.is_some() {
                        i18n::t("此目录为空")
                    } else {
                        i18n::t("暂无文件列表")
                    }),
            )
        };
        col()
            .w(self.file_panel_width(window))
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
                            .child(i18n::t("远程文件")),
                    )
                    .child(
                        div()
                            .flex_1()
                            .text_size(px(metrics::META))
                            .text_color(rgb(MUTED))
                            .truncate()
                            .child(if offline {
                                i18n::t("断开前的目录").into()
                            } else if waiting > 0 {
                                i18n::fmt!("排队 {waiting}", "Queued {waiting}")
                            } else {
                                "SFTP".into()
                            }),
                    )
                    .when(!offline,|s|s
                        .child(Button::new("checked-transfers",i18n::t("续传")).compact().ghost()
                            .selected(self.files.checked).focused(self.files.tool_focused(Tool::Checked))
                            .disabled_when(!self.tool_enabled(Tool::Checked),i18n::t("请等待当前任务结束"))
                            .on_click(self.tool_click(Tool::Checked,cx))
                            .when(self.tool_enabled(Tool::Checked),|s|s.tooltip(hint(i18n::t("启用后新任务支持暂停和断线续传。将额外读取文件以校验内容。")))))
                        .child(upload)),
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
                    .child(div().flex_1().child(i18n::t("名称")))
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
