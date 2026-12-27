//! Editor for opt-in connection settings. Each save is checked against
//! the profile book that was used to render the review step.
mod credentials;
mod hosts;
mod policy;
mod source;
use super::*;
use anyhow::{Context as _, Result};
use nexterm_session::{
    profile::{Change, Profile, ProfileBook, ProfileId},
    vault,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Network,
    Credentials,
    Hosts,
    Import,
}
pub(in crate::workspace) enum Editor {
    Policy(Box<policy::Draft>),
    Credentials(credentials::Draft),
    Hosts(hosts::Draft),
    Import(source::Draft),
}

impl Workspace {
    fn selected_profile(&self, cx: &App) -> Option<Profile> {
        let id = if self.in_profiles() {
            self.profiles.editor.id
        } else {
            self.active(cx)?.read(cx).target.profile.id
        };
        self.profiles.book.get(id).cloned()
    }
    pub(crate) fn open_network(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.connection_page(Page::Network, w, cx);
    }
    fn connection_page(&mut self, page: Page, w: &mut Window, cx: &mut Context<Self>) {
        if self.profiles.busy || self.tool_busy {
            return;
        }
        let profile = self.selected_profile(cx);
        let (editor, focus) = match page {
            Page::Network => {
                let draft = policy::Draft::new(self.profiles.book.network.clone(), profile, cx);
                let focus = draft.focus(cx);
                (Editor::Policy(Box::new(draft)), Some(focus))
            }
            Page::Credentials => {
                let draft = credentials::Draft::new(profile, cx);
                let focus = draft.focus(cx);
                (Editor::Credentials(draft), Some(focus))
            }
            Page::Hosts => (Editor::Hosts(hosts::Draft::new(cx)), None),
            Page::Import => {
                let draft = source::Draft::new(self, cx);
                let focus = draft.focus(cx);
                (Editor::Import(draft), Some(focus))
            }
        };
        self.open_tool(Tool::Connections(Box::new(editor)), focus, w, cx);
        if page == Page::Hosts {
            self.read_hosts(w, cx);
        }
        if page == Page::Credentials {
            self.read_identity(w, cx);
        }
    }
    fn edit_connection(&mut self) -> Option<&mut Editor> {
        if self.tool_busy {
            return None;
        }
        if let Some(Tool::Connections(e)) = &mut self.tool {
            Some(e)
        } else {
            None
        }
    }
    fn connection(&self) -> Option<&Editor> {
        if let Some(Tool::Connections(e)) = &self.tool {
            Some(e)
        } else {
            None
        }
    }
    fn notice(&mut self, message: impl ToString, cx: &mut Context<Self>) {
        self.tool_error = Some(message.to_string());
        cx.notify();
    }
    fn book_change(
        &mut self,
        change: impl FnOnce(ProfileBook, &std::path::Path) -> Result<ProfileBook> + Send + 'static,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tool_busy || self.profiles.busy {
            return;
        }
        if self.profiles.load_error.is_some() {
            self.notice(i18n::t("请先修复会话配置并刷新"), cx);
            return;
        }
        let Some(directory) = self.directory.clone() else {
            self.notice(i18n::t("无法找到配置目录"), cx);
            return;
        };
        self.tool_busy = true;
        self.tool_error = None;
        let book = self.profiles.book.clone();
        let job = self
            .runtime
            .spawn_blocking(move || change(book, &directory));
        cx.spawn_in(w, async move |view, cx| {
            let result = job.await.context(i18n::t("配置任务中断")).and_then(|r| r);
            let _ = view.update_in(cx, |ui, w, cx| {
                ui.tool_busy = false;
                match result {
                    Ok(book) => {
                        ui.profiles.book = book;
                        ui.publish_production(None, cx);
                        ui.mark_production(cx);
                        ui.profiles.notice = Some(i18n::t("连接设置已保存").into());
                        ui.profiles.error = None;
                        ui.profiles.reset_results();
                        ui.close_tool(w, cx);
                    }
                    Err(err) => ui.notice(format!("{err:#}"), cx),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
    fn apply_book(&mut self, change: Change, w: &mut Window, cx: &mut Context<Self>) {
        self.book_change(move |book, dir| book.commit(dir, change), w, cx)
    }
    pub(super) fn save_connection_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        match self.connection() {
            Some(Editor::Policy(draft)) => match draft.data(&self.profiles.book, cx) {
                Ok(data) => self.apply_book(Change::Network(Box::new(data)), w, cx),
                Err(err) => self.notice(err, cx),
            },
            Some(Editor::Import(draft)) => {
                if let Some(preview) = &draft.preview {
                    match preview.changes(&self.profiles.book) {
                        Ok(change) => self.apply_book(change, w, cx),
                        Err(err) => self.notice(err, cx),
                    }
                } else {
                    self.preview_source(w, cx)
                }
            }
            _ => {}
        }
    }
    pub(super) fn connection_panel(&self, e: &Editor, w: &Window, cx: &Context<Self>) -> Div {
        let (which, body, primary) = match e {
            Editor::Policy(d) => (
                Page::Network,
                d.view(self, w, cx),
                Some(i18n::t("保存连接设置")),
            ),
            Editor::Credentials(d) => (Page::Credentials, d.view(self, w, cx), None),
            Editor::Hosts(d) => (Page::Hosts, d.view(w, cx), None),
            Editor::Import(d) => (
                Page::Import,
                d.view(w, cx),
                Some(if d.preview.is_none() {
                    i18n::t("预览")
                } else {
                    i18n::t("导入已选项")
                }),
            ),
        };
        let tabs = row().flex_wrap().flex_shrink_0().gap(px(6.)).children(
            [
                (Page::Network, "net-options", i18n::t("连接")),
                (Page::Credentials, "net-credentials", i18n::t("系统凭据")),
                (Page::Hosts, "net-hosts", i18n::t("主机密钥")),
                (Page::Import, "net-import", i18n::t("导入 SSH Config")),
            ]
            .into_iter()
            .map(|(page, id, name)| {
                Button::action(id, name)
                    .compact()
                    .selected(page == which)
                    .on_click(cx.listener(move |ui, _, w, cx| {
                        if page != which {
                            ui.connection_page(page, w, cx)
                        }
                    }))
            }),
        );
        decision::panel(
            "connections-title",
            690.,
            "lock",
            ACCENT,
            i18n::t("连接与安全"),
        )
        .child(
            tabs.child(
                Button::action("network-lock", i18n::t("锁定"))
                    .glyph("lock")
                    .compact()
                    .on_click(cx.listener(|ui, _, w, cx| ui.request_lock(w, cx))),
            ),
        )
        .child(self.tool_scroll.track("connections", body))
        .child(
            decision::actions()
                .child(
                    Button::action("network-close", i18n::t("返回"))
                        .on_click(cx.listener(|d, _, w, cx| d.close_tool(w, cx))),
                )
                .when_some(primary, |s, label| {
                    s.child(
                        Button::action("network-apply", label)
                            .primary(true)
                            .on_click(cx.listener(|d, _, w, cx| d.save_connection_panel(w, cx))),
                    )
                }),
        )
    }
}
fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_color(rgb(SUBTLE))
        .text_size(px(metrics::META))
        .flex_shrink_0()
        .child(text.into())
}
fn line(title: impl Into<SharedString>) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .flex_shrink_0()
        .child(title.into())
}
fn item(id: &'static str, index: usize, selected: bool) -> Stateful<Div> {
    col()
        .id((id, index))
        .gap(px(4.))
        .bg(rgb(if selected { SELECTED } else { BG }))
        .hover(|s| s.bg(rgb(HOVER)))
        .rounded(px(5.))
        .p(px(9.))
        .flex_shrink_0()
        .cursor_pointer()
}
