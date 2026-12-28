mod form_view;
mod sidebar;

use gpui::{prelude::*, *};
use nexterm_session::profile::{Method, Profile};

use crate::{
    field::Field,
    profiles::{Area, Manage, Navigation, ProfileRow, Side, Slot},
    tab::Phase,
    ui::*,
    workspace::Workspace,
};

impl Workspace {
    pub(super) fn profiles_view(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let view = window.viewport_size();
        let compact = view.height
            < px(624.
                + if !cfg!(windows) && self.tabs.is_empty() {
                    0.
                } else {
                    metrics::TABS
                });
        row().size_full().child(self.sidebar(window, cx)).child(
            col()
                .flex_1()
                .min_w_0()
                .h_full()
                .px(px(metrics::FORM_INSET - 6.))
                .justify_center()
                .items_center()
                .child(self.profile_form(compact, window, cx)),
        )
    }

    pub(super) fn navigation_dialog(&self, action: Navigation, cx: &mut Context<Self>) -> Div {
        let p = &self.profiles;
        let deleting = action == Navigation::Delete;
        let (title, label, message) = match action {
            Navigation::Delete => (
                i18n::t("删除保存的会话？"),
                i18n::t("确认删除"),
                i18n::t("仅删除这条配置。已打开的连接、私钥文件和已知主机记录都会保留。"),
            ),
            Navigation::Quit => (
                i18n::t("放弃未保存的更改并退出？"),
                i18n::t("放弃并退出"),
                i18n::t("当前编辑不会保存。退出前仍会检查打开的连接和文件任务。"),
            ),
            _ => (
                i18n::t("放弃未保存的更改？"),
                i18n::t("放弃更改"),
                i18n::t("当前编辑不会保存。已打开的连接将继续使用原来的目标。"),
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
                i18n::t("新建会话").to_owned()
            } else {
                name.to_owned()
            }));
        }
        let actions = decision::actions()
            .child(
                Button::new("cancel-change", i18n::t("取消"))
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
}
