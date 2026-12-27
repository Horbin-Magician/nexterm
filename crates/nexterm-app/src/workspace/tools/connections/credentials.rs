use super::*;
use nexterm_session::{profile::Method, trust};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
    Replace(ProfileId),
    Remove(ProfileId),
    Bind(ProfileId),
    Clear,
}
pub(in crate::workspace) struct Draft {
    profile: Option<Profile>,
    identity: Option<String>,
    label: Entity<Field>,
    secret: Entity<Field>,
    action: Option<Action>,
}
impl Draft {
    pub(super) fn new(profile: Option<Profile>, cx: &mut App) -> Self {
        let label = Field::new(cx, 1, "仅用于区分凭据的名称", "", false);
        let secret = Field::new(cx, 2, "密码或私钥口令", "", true);
        Self {
            profile,
            identity: None,
            label,
            secret,
            action: None,
        }
    }
    pub(super) fn focus(&self, cx: &App) -> FocusHandle {
        self.label.read(cx).clone_focus()
    }
    pub(super) fn view(
        &self,
        ui: &Workspace,
        w: &Window,
        cx: &Context<Workspace>,
    ) -> Stateful<Div> {
        let book = &ui.profiles.book;
        let data = &book.network;
        let p = self.profile.as_ref();
        let current = p.and_then(|p| data.reference(p));
        let allowed = p.is_some_and(|p| p.auth.accepts_secret());
        let mut body = decision::body("credentials-panel")
            .px(px(3.))
            .gap(px(10.))
            .child(note(if cfg!(target_os = "macos") {
                i18n::t("口令仅存入 macOS 钥匙串。取消系统授权时可当次输入。")
            } else {
                i18n::t("口令仅存入 Windows 凭据管理器。无法读取时可当次输入。")
            }))
            .child(line(p.map_or_else(
                || i18n::t("当前未选择已保存的会话").into(),
                |p| format!("{}   ·   {}", p.name, p.address()),
            )))
            .when_some(p.and_then(|p| p.key_path.as_ref()), |s, path| {
                s.child(note(path.display().to_string()))
            })
            .when_some(self.identity.clone(), |s, info| s.child(note(info)));
        if let Some(action) = self.action {
            let (id, name) = match action {
                Action::Remove(id) => (Some(id), i18n::t("移除系统凭据")),
                Action::Replace(id) => (Some(id), i18n::t("替换口令")),
                Action::Clear => (current, i18n::t("解除当前关联")),
                Action::Bind(id) => (Some(id), i18n::t("关联此凭据")),
            };
            let Some(id) = id else { return body };
            let Some(item) = data.vault.get(&id) else {
                return body;
            };
            let users = data
                .users(id)
                .filter_map(|key| book.get(key))
                .collect::<Vec<_>>();
            return body
                .child(line(format!("{name}  ·  {}", item.label)))
                .child(note(i18n::fmt!(
                    "现有 {} 个会话引用此凭据。替换或移除会影响下次登录。",
                    "Referenced by {} sessions. Changes take effect on next login.",
                    users.len()
                )))
                .children(
                    users
                        .iter()
                        .map(|p| note(format!("{}    {}", p.name, p.address()))),
                )
                .when(matches!(action, Action::Replace(_)), |s| {
                    s.child(form::labeled(i18n::t("新口令"), &self.secret, false, w, cx))
                })
                .child(
                    decision::actions()
                        .child(
                            Button::action("vault-back", i18n::t("取消"))
                                .on_click(cx.listener(|ui, _, w, cx| ui.vault_action(None, w, cx))),
                        )
                        .child(Button::action("vault-confirm", name).danger().on_click(
                            cx.listener(move |ui, _, w, cx| ui.apply_vault(Some(action), w, cx)),
                        )),
                );
        }
        if allowed {
            body = body
                .child(
                    row()
                        .gap(px(8.))
                        .flex_shrink_0()
                        .child(
                            form::labeled(i18n::t("新凭据名称"), &self.label, false, w, cx)
                                .flex_1(),
                        )
                        .child(
                            form::labeled(i18n::t("系统存储内容"), &self.secret, false, w, cx)
                                .flex_1(),
                        ),
                )
                .child(
                    decision::actions().child(
                        Button::action("vault-save", i18n::t("新建并关联当前会话"))
                            .primary(true)
                            .on_click(cx.listener(|ui, _, w, cx| ui.apply_vault(None, w, cx))),
                    ),
                );
        } else {
            body = body.child(note(i18n::t(
                "先保存并选择使用密码或私钥的会话，即可创建和关联凭据。",
            )))
        }
        body.child(line(i18n::t("系统凭据引用")))
            .when(data.vault.is_empty(), |s| {
                s.child(note(i18n::t("尚无已保存的凭据。")))
            })
            .children(data.vault.iter().enumerate().map(|(i, (key, entry))| {
                let key = *key;
                let bound = Some(key) == current;
                let bind = p.is_some_and(|p| p.auth == entry.method);
                let act = |id, label, action| {
                    Button::action(id, label).queue(i as u64).on_click(
                        cx.listener(move |ui, _, w, cx| ui.vault_action(Some(action), w, cx)),
                    )
                };
                row()
                    .gap(px(6.))
                    .flex_wrap()
                    .flex_shrink_0()
                    .child(
                        col()
                            .min_w(px(120.))
                            .flex_1()
                            .child(line(entry.label.clone()))
                            .child(note(i18n::fmt!(
                                "{}   ·   {} 个引用  {}",
                                "{}   ·   {} references  {}",
                                if entry.method == Method::Key {
                                    i18n::t("私钥口令")
                                } else {
                                    i18n::t("密码")
                                },
                                data.users(key).count(),
                                if bound { i18n::t("当前使用") } else { "" }
                            ))),
                    )
                    .when(bind, |s| {
                        s.child(if bound {
                            act("vault-clear", i18n::t("解除关联"), Action::Clear)
                        } else {
                            act("vault-bind", i18n::t("关联"), Action::Bind(key))
                        })
                    })
                    .child(act("vault-replace", i18n::t("替换"), Action::Replace(key)))
                    .child(act("vault-remove", i18n::t("移除"), Action::Remove(key)))
            }))
    }
}
impl Workspace {
    pub(super) fn read_identity(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Editor::Credentials(d)) = self.connection() else {
            return;
        };
        let Some(path) = d.profile.as_ref().and_then(|p| p.key_path.clone()) else {
            return;
        };
        let token = d.label.clone();
        let job = self.runtime.spawn_blocking(move || trust::identity(&path));
        cx.spawn_in(w, async move |view, cx| {
            let result = job.await.context(i18n::t("读取公钥失败")).and_then(|v| v);
            let _ = view.update_in(cx, |ui, _, cx| {
                if let Some(Editor::Credentials(d)) = ui.edit_connection()
                    && d.label == token
                {
                    d.identity = Some(match result {
                        Ok(info) => format!("{}    {}", info.algorithm, info.fingerprint),
                        Err(e) => e.to_string(),
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn vault_action(&mut self, action: Option<Action>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Editor::Credentials(d)) = self.edit_connection() else {
            return;
        };
        d.action = action;
        d.secret.update(cx, |f, cx| {
            f.take(cx);
        });
        if matches!(action, Some(Action::Replace(_))) {
            d.secret.read(cx).clone_focus().focus(w, cx)
        } else {
            self.root_focus.focus(w, cx)
        }
        self.tool_error = None;
        cx.notify();
    }
    fn apply_vault(&mut self, action: Option<Action>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Editor::Credentials(d)) = self.connection() else {
            return;
        };
        if d.action != action {
            return;
        }
        let value = d.secret.update(cx, |f, cx| f.take(cx));
        let op = match action {
            Some(Action::Remove(id)) => vault::Update::Remove(id),
            Some(Action::Replace(id)) => vault::Update::Replace { id, value },
            Some(Action::Bind(_) | Action::Clear) => {
                let Some(p) = &d.profile else { return };
                let mut network = self.profiles.book.network.clone();
                if let Err(e) = network.bind(
                    p,
                    if let Some(Action::Bind(id)) = action {
                        Some(id)
                    } else {
                        None
                    },
                ) {
                    self.notice(e, cx);
                    return;
                }
                self.apply_book(Change::Network(Box::new(network)), w, cx);
                return;
            }
            None => {
                let Some(p) = &d.profile else { return };
                let label = d.label.read(cx).text().trim().to_string();
                if label.is_empty() {
                    self.notice(i18n::t("请填写凭据名称"), cx);
                    return;
                }
                vault::Update::Create {
                    profile: p.id,
                    label,
                    value,
                }
            }
        };
        self.book_change(move |book, dir| vault::commit(&book, dir, op), w, cx);
    }
}
