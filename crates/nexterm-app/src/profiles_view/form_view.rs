use super::*;

impl Workspace {
    pub(super) fn profile_form(&self, compact: bool, w: &Window, cx: &mut Context<Self>) -> Div {
        let p = &self.profiles;
        let e = &p.editor;
        let use_key = e.method == Method::Key;
        let credential = e
            .profile(cx)
            .ok()
            .and_then(|profile| p.book.network.reference(&profile))
            .and_then(|id| p.book.network.vault.get(&id));
        let error_at = p.error.as_ref().and_then(|issue| issue.field);
        let field = |label, field: &Entity<Field>, slot| {
            form::labeled(label, field, error_at == Some(slot), w, cx)
        };
        // The five/six scroll children correspond directly to Slot::row.
        // Keep feedback with its entire row so the narrow port field can
        // show a readable error without moving the other input.
        let line = |index: usize, content: Div| {
            col().flex_shrink_0().gap(px(6.)).child(content).when_some(
                p.error
                    .as_ref()
                    .filter(|issue| issue.field.is_some_and(|slot| slot.row(use_key) == index)),
                |s, issue| {
                    s.child(form::error(issue.message.clone()).map(smoke_target!(Error("profile"))))
                },
            )
        };
        let auth_focus = p.controls.handle(Area::Auth);
        let auth = |method, id, label, glyph| {
            let selected = e.method == method;
            Button::new(id, label)
                .glyph(if selected { "check" } else { glyph })
                .ghost()
                .selected(selected)
                .focused(selected && auth_focus.is_focused(w))
                .disabled_when(p.busy, i18n::t("正在处理会话，请稍候"))
                .on_click(cx.listener(move |d, _, _, cx| d.profiles.change_method(method, cx)))
                .flex_1()
        };
        let settings = col()
            .id("connection-settings")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&p.controls.scroll)
            .px(px(6.))
            .py(px(6.))
            .gap(px(if compact { 10. } else { 16. }))
            .child(line(
                0,
                row()
                    .gap(px(12.))
                    .child(field(i18n::t("会话名称"), &e.name, Slot::Name).flex_1())
                    .child(field(i18n::t("分组"), &e.group, Slot::Group).w(relative(0.35))),
            ))
            .child(line(
                1,
                row()
                    .gap(px(12.))
                    .child(field(i18n::t("主机"), &e.host, Slot::Host).flex_1())
                    .child(field(i18n::t("端口"), &e.port, Slot::Port).w(px(100.))),
            ))
            .child(line(2, field(i18n::t("用户名"), &e.user, Slot::User)))
            .child(
                row()
                    .flex_shrink_0()
                    .track_focus(auth_focus)
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .bg(rgb(PANEL))
                    .child(auth(
                        Method::Password,
                        "auth-password",
                        i18n::t("密码"),
                        "lock",
                    ))
                    .child(auth(Method::Key, "auth-key", i18n::t("私钥"), "key"))
                    .child(auth(Method::Agent, "auth-agent", "Agent", "key"))
                    .child(auth(
                        Method::Interactive,
                        "auth-mfa",
                        i18n::t("交互"),
                        "lock",
                    )),
            )
            .when(use_key, |s| s.child(line(4, self.key_picker(w, cx))))
            .when(e.method.accepts_secret(), |s| {
                s.child(line(
                    Slot::Secret.row(use_key),
                    field(
                        if credential.is_some() {
                            i18n::t("留空使用系统凭据，输入仅用于本次")
                        } else if use_key {
                            i18n::t("私钥口令（可选）")
                        } else {
                            i18n::t("密码")
                        },
                        &e.secret,
                        Slot::Secret,
                    ),
                ))
            })
            .when_some(credential, |s, item| {
                s.child(div().text_color(rgb(SUBTLE)).child(i18n::fmt!(
                    "系统凭据  ·  {}",
                    "System credential  ·  {}",
                    item.label
                )))
            })
            .when(!e.method.accepts_secret(), |s| {
                s.child(
                    div()
                        .text_color(rgb(SUBTLE))
                        .child(if e.method == Method::Agent {
                            i18n::t("使用本机 SSH Agent。请先添加密钥，连接时按系统提示授权。")
                        } else {
                            i18n::t("核对主机后，根据服务器提示逐轮输入密码或验证码。")
                        }),
                )
            });
        col()
            .w_full()
            .max_w(px(metrics::FORM_WIDTH + 12.))
            .map(smoke_target!(Region("profile-form")))
            .h_full()
            .max_h(px(if compact { 532. } else { 568. }))
            .line_height(px(18.))
            .child(self.form_title(compact, w, cx))
            .child(settings)
            .child(self.form_actions(compact, w, cx))
    }

    fn form_title(&self, compact: bool, w: &Window, cx: &mut Context<Self>) -> Div {
        let p = &self.profiles;
        let existing = p.book.get(p.editor.id).is_some();
        let dirty = p.modified(cx);
        let (state, color) = if p.busy {
            (i18n::t("处理中…"), MUTED)
        } else if p.book.network.pending(p.editor.id) {
            (i18n::t("导入待核对"), AMBER)
        } else if dirty && p.editor.external {
            (i18n::t("外部链接 · 请核对"), AMBER)
        } else if dirty {
            (i18n::t("未保存"), AMBER)
        } else if existing {
            (i18n::t("已保存"), SUCCESS)
        } else if let Some(notice) = p.notice.as_deref() {
            (notice, SUCCESS)
        } else {
            ("SSH  /  SFTP", MUTED)
        };
        let handle = p.controls.handle(Area::Manage);
        let focused = |item| handle.is_focused(w) && item == p.controls.manage;
        row()
            .track_focus(handle)
            .mx(px(6.))
            .gap(px(12.))
            .h(px(if compact { 54. } else { 68. }))
            .flex_shrink_0()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(metrics::PAGE_TITLE))
                    .child(if existing {
                        i18n::t("会话设置")
                    } else {
                        i18n::t("新建会话")
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .text_color(rgb(color))
                    .text_size(px(metrics::META))
                    .child(state.to_owned()),
            )
            .child(
                Button::icon("advanced-connection", "shield")
                    .focused(focused(Manage::Connection))
                    .on_click(cx.listener(|ui, _, w, cx| ui.open_network(w, cx)))
                    .tooltip(hint(i18n::t("连接与安全 · 跳板、凭据与导入"))),
            )
            .when(existing, |s| {
                s.child(
                    row()
                        .gap(px(8.))
                        .child(
                            Button::new("duplicate-profile", i18n::t("创建副本"))
                                .glyph("copy")
                                .compact()
                                .ghost()
                                .focused(focused(Manage::Duplicate))
                                .disabled_when(p.busy, i18n::t("正在处理会话，请稍候"))
                                .on_click(cx.listener(|d, _, w, cx| {
                                    d.navigate(Navigation::Duplicate, w, cx)
                                })),
                        )
                        .child(
                            Button::new("remove-profile", i18n::t("删除"))
                                .glyph("trash")
                                .compact()
                                .danger()
                                .focused(focused(Manage::Delete))
                                .disabled_when(p.busy, i18n::t("正在处理会话，请稍候"))
                                .disabled_when(
                                    p.load_error.is_some(),
                                    i18n::t("修复并重新载入配置后才能删除"),
                                )
                                .on_click(
                                    cx.listener(|d, _, w, cx| {
                                        d.navigate(Navigation::Delete, w, cx)
                                    }),
                                ),
                        ),
                )
            })
    }

    fn key_picker(&self, w: &Window, cx: &Context<Self>) -> Div {
        let p = &self.profiles;
        let file = p.editor.identity.as_deref();
        let name = file
            .and_then(|path| path.file_name())
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| i18n::t("选择 OpenSSH 私钥文件").into());
        let focus = p.controls.handle(Area::Identity);
        let focused = focus.is_focused(w);
        let path = file.map(|f| f.display().to_string());
        col()
            .gap(px(6.))
            .child(
                row()
                    .id("choose-key")
                    .map(smoke_target!(Button("choose-key")))
                    .track_focus(focus)
                    .h(px(metrics::CONTROL))
                    .px(px(10.))
                    .gap(px(8.))
                    .rounded(px(metrics::CONTROL_RADIUS))
                    .bg(rgb(RAISED))
                    .when(!p.busy, |s| {
                        s.cursor_pointer()
                            .hover(|s| s.bg(rgb(HOVER)))
                            .on_click(cx.listener(|d, _, w, cx| d.choose_identity(w, cx)))
                    })
                    .when_some(path.clone(), |s, path| s.tooltip(hint(path)))
                    .child(icon("folder", SUBTLE, metrics::ICON))
                    .child(div().flex_1().truncate().child(name))
                    .child(
                        div()
                            .text_size(px(metrics::META))
                            .text_color(rgb(SUBTLE))
                            .child(if file.is_some() {
                                i18n::t("更换…")
                            } else {
                                i18n::t("浏览…")
                            }),
                    )
                    .when(focused, |s| {
                        s.child(decision::ring(metrics::CONTROL_RADIUS, false))
                    }),
            )
            .when_some(path.filter(|_| focused), |s, path| {
                s.child(
                    div()
                        .text_color(rgb(SUBTLE))
                        .text_size(px(metrics::META))
                        .map(smoke_target!(Region("key-path")))
                        .child(path),
                )
            })
    }

    fn form_actions(&self, compact: bool, w: &Window, cx: &mut Context<Self>) -> Div {
        let p = &self.profiles;
        let focus = p.controls.handle(Area::Actions);
        let focused = focus.is_focused(w);
        col()
            .mx(px(6.))
            .flex_shrink_0()
            .when_some(
                p.error.as_ref().filter(|err| err.field.is_none()),
                |s, err| {
                    s.child(
                        div()
                            .id("profile-feedback")
                            .max_h(px(76.))
                            .overflow_y_scroll()
                            .child(
                                form::error(err.message.clone())
                                    .map(smoke_target!(Error("profile"))),
                            ),
                    )
                },
            )
            .child(
                row()
                    .gap(px(8.))
                    .h(px(if compact { 32. } else { 40. }))
                    .text_size(px(metrics::META))
                    .text_color(rgb(SUBTLE))
                    .child(icon("lock", MUTED, metrics::SMALL_ICON))
                    .child(if p.book.network.pending(p.editor.id) {
                        i18n::t("核对目标和认证方式后保存。首次连接须核验主机指纹。")
                    } else if !p.editor.method.accepts_secret() {
                        i18n::t("不会保存认证回答或转发本机 Agent。")
                    } else if p.editor.method == Method::Key {
                        i18n::t("私钥口令仅用于本次连接，保存配置只记录文件路径。")
                    } else {
                        i18n::t("密码仅用于本次连接，保存配置不会保存密码。")
                    }),
            )
            .child(
                row()
                    .track_focus(focus)
                    .h(px(if compact { 60. } else { 68. }))
                    .gap(px(12.))
                    .border_t_1()
                    .border_color(rgb(RULE))
                    .justify_end()
                    .child(
                        Button::new("save-profile", i18n::t("保存"))
                            .glyph("save")
                            .focused(focused && !p.controls.connect)
                            .disabled_when(p.busy, i18n::t("正在处理会话，请稍候"))
                            .disabled_when(
                                p.load_error.is_some(),
                                i18n::t("会话列表读取失败，已停用保存"),
                            )
                            .on_click(cx.listener(|d, _, w, cx| d.save_profile(w, cx))),
                    )
                    .child(
                        Button::new(
                            "connect",
                            if self.tabs.is_empty() {
                                i18n::t("连接")
                            } else {
                                i18n::t("在新标签中连接")
                            },
                        )
                        .glyph("arrow")
                        .primary(true)
                        .focused(focused && p.controls.connect)
                        .disabled_when(p.busy, i18n::t("正在处理会话，请稍候"))
                        .disabled_when(
                            p.book.network.pending(p.editor.id),
                            i18n::t("核对导入的会话后请先保存"),
                        )
                        .on_click(cx.listener(|d, _, w, cx| d.submit(w, cx))),
                    ),
            )
    }
}
