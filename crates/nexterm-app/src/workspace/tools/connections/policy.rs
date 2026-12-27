use super::*;
use anyhow::ensure;
use nexterm_session::network::{Link, Network, Policy, Proxy, ProxyKind};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    All,
    Group,
    Profile,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Direct,
    Jump,
    Proxy(ProxyKind),
}
pub(in crate::workspace) struct Draft {
    profile: Option<Profile>,
    scope: Scope,
    original: Network,
    fields: [Entity<Field>; 5],
    kind: Kind,
    jump: Option<ProfileId>,
    aliases: Entity<Field>,
    proxy: Entity<Field>,
    port: Entity<Field>,
}
fn number<T: std::str::FromStr>(f: &Entity<Field>, cx: &App) -> Result<Option<T>> {
    let s = f.read(cx).text().trim();
    if s.is_empty() {
        return Ok(None);
    }
    Ok(Some(
        s.parse()
            .ok()
            .context(i18n::t("请输入整数，留空表示继承"))?,
    ))
}
impl Draft {
    fn values(p: Policy, cx: &mut Context<Workspace>) -> [Entity<Field>; 5] {
        [
            p.timeout,
            p.keepalive,
            p.max_misses.map(u16::from),
            p.retries.map(u16::from),
            p.backoff,
        ]
        .into_iter()
        .enumerate()
        .map(|(i, v)| {
            let f = Field::new(
                cx,
                i as isize + 1,
                "继承",
                &v.map(|n| n.to_string()).unwrap_or_default(),
                false,
            );
            cx.observe(&f, |_, _, cx| cx.notify()).detach();
            f
        })
        .collect::<Vec<_>>()
        .try_into()
        .ok()
        .unwrap()
    }
    pub(super) fn new(
        original: Network,
        profile: Option<Profile>,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let link = profile
            .as_ref()
            .and_then(|p| original.links.get(&p.id))
            .cloned()
            .unwrap_or_default();
        let (scope, p) = profile
            .as_ref()
            .map(|p| {
                (
                    Scope::Profile,
                    original.sessions.get(&p.id).copied().unwrap_or_default(),
                )
            })
            .unwrap_or((Scope::All, original.default));
        let aliases = Field::search(cx, "搜索会话名称、地址或分组");
        cx.observe(&aliases, |_, _, cx| cx.notify()).detach();
        let kind = match (link.jump, &link.proxy) {
            (Some(_), _) => Kind::Jump,
            (_, Some(p)) => Kind::Proxy(p.kind),
            _ => Kind::Direct,
        };
        let proxy = Field::new(
            cx,
            7,
            "地址",
            link.proxy.as_ref().map_or("", |p| &p.host),
            false,
        );
        let port = Field::new(
            cx,
            8,
            "端口",
            &link.proxy.map(|p| p.port.to_string()).unwrap_or_default(),
            false,
        );
        for f in [&proxy, &port] {
            cx.observe(f, |_, _, cx| cx.notify()).detach();
        }
        Self {
            profile,
            scope,
            original,
            fields: Self::values(p, cx),
            kind,
            jump: link.jump,
            aliases,
            proxy,
            port,
        }
    }
    pub(super) fn focus(&self, cx: &App) -> FocusHandle {
        self.fields[0].read(cx).clone_focus()
    }
    fn current(&self, cx: &App) -> Result<Network> {
        let mut data = self.original.clone();
        let [t, k, m, r, b] = &self.fields;
        let p = Policy {
            timeout: number(t, cx)?,
            keepalive: number(k, cx)?,
            max_misses: number(m, cx)?,
            retries: number(r, cx)?,
            backoff: number(b, cx)?,
        };
        p.validate()?;
        match (self.scope, &self.profile) {
            (Scope::All, _) => data.default = p,
            (Scope::Group, Some(profile)) => {
                if p == Policy::default() {
                    data.groups.remove(&profile.group);
                } else {
                    data.groups.insert(profile.group.clone(), p);
                }
            }
            (Scope::Profile, Some(profile)) => {
                if p == Policy::default() {
                    data.sessions.remove(&profile.id);
                } else {
                    data.sessions.insert(profile.id, p);
                }
            }
            _ => {}
        }
        Ok(data)
    }
    fn switch(&mut self, scope: Scope, w: &mut Window, cx: &mut Context<Workspace>) -> Result<()> {
        self.original = self.current(cx)?;
        self.scope = scope;
        let p = match (scope, &self.profile) {
            (Scope::Group, Some(profile)) => self
                .original
                .groups
                .get(&profile.group)
                .copied()
                .unwrap_or_default(),
            (Scope::Profile, Some(profile)) => self
                .original
                .sessions
                .get(&profile.id)
                .copied()
                .unwrap_or_default(),
            _ => self.original.default,
        };
        self.fields = Self::values(p, cx);
        self.focus(cx).focus(w, cx);
        Ok(())
    }
    pub(super) fn data(&self, book: &ProfileBook, cx: &App) -> Result<Network> {
        let mut data = self.current(cx)?;
        if let Some(profile) = &self.profile {
            data.links.remove(&profile.id);
            match self.kind {
                Kind::Jump => {
                    ensure!(self.jump.is_some(), i18n::t("请选择跳板会话"));
                    data.links.insert(
                        profile.id,
                        Link {
                            jump: self.jump,
                            proxy: None,
                        },
                    );
                }
                Kind::Proxy(kind) => {
                    let host = self.proxy.read(cx).text().trim();
                    let host = host
                        .strip_prefix('[')
                        .and_then(|s| s.strip_suffix(']'))
                        .unwrap_or(host);
                    let port = number(&self.port, cx)?.context(i18n::t("请输入代理端口"))?;
                    data.links.insert(
                        profile.id,
                        Link {
                            jump: None,
                            proxy: Some(Proxy {
                                kind,
                                host: host.to_owned(),
                                port,
                            }),
                        },
                    );
                }
                Kind::Direct => {}
            }
            data.plan(book, profile)?;
        }
        Ok(data)
    }

    pub(super) fn view(
        &self,
        ui: &Workspace,
        w: &Window,
        cx: &Context<Workspace>,
    ) -> Stateful<Div> {
        let book = &ui.profiles.book;
        let p = self.profile.as_ref();
        let scopes = row().flex_wrap().gap(px(6.)).flex_shrink_0().children(
            [
                ("net-global", i18n::t("全局"), Scope::All, false),
                (
                    "net-group",
                    i18n::t("当前分组"),
                    Scope::Group,
                    p.is_none_or(|p| p.group.is_empty()),
                ),
                (
                    "net-session",
                    i18n::t("当前会话"),
                    Scope::Profile,
                    p.is_none(),
                ),
            ]
            .into_iter()
            .map(|(id, name, scope, disabled)| {
                Button::action(id, name)
                    .compact()
                    .selected(scope == self.scope)
                    .disabled_when(disabled, i18n::t("请先选中已保存的会话或分组"))
                    .on_click(cx.listener(move |ui: &mut Workspace, _, w, cx| {
                        if let Some(Editor::Policy(d)) = ui.edit_connection() {
                            let error = d.switch(scope, w, cx).err().map(|e| e.to_string());
                            ui.tool_error = error;
                            cx.notify();
                        }
                    }))
            }),
        );
        let labels = [
            i18n::t("超时（秒）"),
            i18n::t("心跳（秒）"),
            i18n::t("失联阈值"),
            i18n::t("重试次数"),
            i18n::t("退避（秒）"),
        ];
        let values = self.current(cx).ok().map(|data| {
            let v = p.map_or_else(|| data.default.with_defaults(), |p| data.resolve(p));
            i18n::fmt!(
                "生效值   超时 {} 秒    心跳 {} 秒    失联 {} 次    重试 {} 次    初始退避 {} 秒", "Effective   timeout {}s    keepalive {}s    misses {}    retries {}    backoff {}s",
                v.timeout.unwrap(),
                v.keepalive.unwrap(),
                v.max_misses.unwrap(),
                v.retries.unwrap(),
                v.backoff.unwrap()
            )
        });
        let mut body = decision::body("network-panel")
            .gap(px(12.))
            .px(px(3.))
            .child(line(p.map_or_else(
                || i18n::t("全局默认").into(),
                |p| {
                    format!(
                        "{}  ·  {}  /  {}",
                        p.address(),
                        if p.group.is_empty() {
                            i18n::t("未分组")
                        } else {
                            &p.group
                        },
                        p.name
                    )
                },
            )))
            .child(scopes)
            .child(row().flex_wrap().gap(px(8.)).flex_shrink_0().children(
                self.fields.iter().zip(labels).map(|(f, label)| {
                    form::labeled(label, f, false, w, cx)
                        .flex_1()
                        .min_w(px(90.))
                }),
            ))
            .when_some(values, |s, v| s.child(note(v)))
            .child(note(i18n::t(
                "留空继承。心跳和重试可填 0 关闭，重试最多 10 次，间隔翻倍至 300 秒。",
            )))
            .child(note(i18n::t(
                "保存后新建的连接使用这些设置，现有窗格保持原路径。",
            )));
        let Some(p) = p else {
            return body.child(note(i18n::t(
                "选中已保存的会话后，可以配置跳板、代理和专属设置。",
            )));
        };
        let kinds = [
            ("net-direct", i18n::t("直连"), Kind::Direct),
            ("net-jump", i18n::t("跳板"), Kind::Jump),
            ("net-socks", "SOCKS5", Kind::Proxy(ProxyKind::Socks5)),
            ("net-http", "HTTP CONNECT", Kind::Proxy(ProxyKind::Http)),
        ];
        body = body.child(line(i18n::t("当前会话路径"))).child(
            row()
                .flex_wrap()
                .gap(px(6.))
                .flex_shrink_0()
                .children(kinds.into_iter().map(|(id, label, kind)| {
                    Button::action(id, label)
                        .compact()
                        .selected(self.kind == kind)
                        .on_click(cx.listener(move |ui, _, w, cx| {
                            if let Some(Editor::Policy(d)) = ui.edit_connection() {
                                d.kind = kind;
                                if kind == Kind::Jump {
                                    d.aliases.read(cx).clone_focus().focus(w, cx)
                                }
                                if let Kind::Proxy(pr) = kind {
                                    if d.port.read(cx).text().is_empty() {
                                        d.port.update(cx, |f, cx| {
                                            f.set(
                                                if pr == ProxyKind::Http {
                                                    "8080"
                                                } else {
                                                    "1080"
                                                },
                                                cx,
                                            )
                                        });
                                    }
                                    d.proxy.read(cx).clone_focus().focus(w, cx)
                                }
                                cx.notify();
                            }
                        }))
                })),
        );
        if let Ok(data) = self.data(book, cx)
            && let Ok(plan) = data.plan(book, p)
        {
            body = body.child(note(plan.describe()));
        }
        match self.kind {
            Kind::Direct => body,
            Kind::Jump => {
                let filtered = book.filtered(self.aliases.read(cx).text());
                body.child(self.aliases.clone())
                    .child(note(i18n::t("匹配列表最多显示 30 项。每一跳分别认证。")))
                    .children(
                        filtered
                            .into_iter()
                            .filter(|candidate| candidate.id != p.id)
                            .take(30)
                            .enumerate()
                            .map(|(i, candidate)| {
                                let key = candidate.id;
                                item("choose-jump", i, self.jump == Some(key))
                                    .child(format!("{}    {}", candidate.name, candidate.address()))
                                    .on_click(cx.listener(move |ui, _, _, cx| {
                                        if let Some(Editor::Policy(d)) = ui.edit_connection() {
                                            d.jump = Some(key);
                                            cx.notify();
                                        }
                                    }))
                            }),
                    )
            }
            Kind::Proxy(_) => body
                .child(
                    row()
                        .gap(px(8.))
                        .flex_shrink_0()
                        .child(
                            form::labeled(i18n::t("代理主机"), &self.proxy, false, w, cx).flex_1(),
                        )
                        .child(
                            form::labeled(i18n::t("端口"), &self.port, false, w, cx).w(px(112.)),
                        ),
                )
                .child(note(i18n::t(
                    "支持无需认证的代理。协商失败停止连接，不会尝试直连。",
                ))),
        }
    }
}
