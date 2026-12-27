use super::*;
use anyhow::{Context as _, Result};
use nexterm_session::{
    Encoding,
    profile::Profile,
    settings::{Appearance, Cursor, Theme},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Global,
    Group,
    Profile,
}

pub(in crate::workspace) struct Editor {
    prefs: Preferences,
    profile: Option<Profile>,
    scope: Scope,
    draft: Appearance,
    font: Entity<Field>,
    fallback: Entity<Field>,
    size: Entity<Field>,
    height: Entity<Field>,
    spacing: Entity<Field>,
    history: Entity<Field>,
    foreground: Entity<Field>,
    background: Entity<Field>,
    keywords: Entity<Field>,
}

fn optional(field: &Entity<Field>, cx: &App) -> Option<String> {
    let s = field.read(cx).text().trim();
    (!s.is_empty()).then(|| s.to_owned())
}

fn number<T: std::str::FromStr>(field: &Entity<Field>, cx: &App) -> Result<Option<T>> {
    optional(field, cx)
        .map(|s| {
            s.parse()
                .ok()
                .context(i18n::t("请填写整数，留空可继承上一级设置"))
        })
        .transpose()
}

fn color(field: &Entity<Field>, cx: &App) -> Result<Option<u32>> {
    optional(field, cx)
        .map(|s| {
            let hex = s.strip_prefix('#').unwrap_or(&s);
            anyhow::ensure!(
                hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
                i18n::t("请输入六位十六进制颜色")
            );
            Ok(u32::from_str_radix(hex, 16)?)
        })
        .transpose()
}

impl Editor {
    fn new(
        prefs: Preferences,
        profile: Option<Profile>,
        scope: Scope,
        cx: &mut Context<Workspace>,
    ) -> Self {
        let draft = match (scope, &profile) {
            (Scope::Group, Some(p)) => prefs.groups.get(&p.group).cloned().unwrap_or_default(),
            (Scope::Profile, Some(p)) => prefs
                .sessions
                .get(&p.id.to_string())
                .cloned()
                .unwrap_or_default(),
            _ => prefs.terminal.clone(),
        };
        let mut index = 0;
        let mut input = |hint: &'static str, value: Option<String>| {
            index += 1;
            let f = Field::new(cx, index, hint, value.as_deref().unwrap_or(""), false);
            cx.observe(&f, |_, _, cx| cx.notify()).detach();
            f
        };
        Self {
            prefs,
            profile,
            scope,
            font: input(MONO, draft.font.clone()),
            fallback: input(i18n::t("逗号分隔的后备字体"), draft.fallback.clone()),
            size: input("15", draft.size.map(|v| v.to_string())),
            height: input("145", draft.height.map(|v| v.to_string())),
            spacing: input("0", draft.spacing.map(|v| v.to_string())),
            history: input("5000", draft.history.map(|v| v.to_string())),
            foreground: input("D5DCE8", draft.foreground.map(|v| format!("{v:06X}"))),
            background: input("10141B", draft.background.map(|v| format!("{v:06X}"))),
            keywords: input(
                i18n::t("附加关键词，逗号分隔"),
                draft.keywords.as_ref().map(|v| v.join(", ")),
            ),
            draft,
        }
    }

    fn style(&self, cx: &App) -> Result<Appearance> {
        let mut style = Appearance {
            font: optional(&self.font, cx),
            fallback: optional(&self.fallback, cx),
            size: number(&self.size, cx)?,
            spacing: number(&self.spacing, cx)?,
            height: number(&self.height, cx)?,
            history: number(&self.history, cx)?,
            foreground: color(&self.foreground, cx)?,
            background: color(&self.background, cx)?,
            keywords: optional(&self.keywords, cx).map(|s| {
                s.split([',', '，'])
                    .map(str::trim)
                    .filter(|v| !v.is_empty())
                    .map(str::to_owned)
                    .collect()
            }),
            ..self.draft.clone()
        };
        style.muted_keywords.retain(|word| {
            style
                .keywords
                .as_ref()
                .is_some_and(|words| words.contains(word))
        });
        style.validate()?;
        Ok(style)
    }

    fn with(&self, style: Appearance) -> Preferences {
        let mut result = self.prefs.clone();
        let (map, key) = match (self.scope, &self.profile) {
            (Scope::Group, Some(p)) => (&mut result.groups, p.group.clone()),
            (Scope::Profile, Some(p)) => (&mut result.sessions, p.id.to_string()),
            _ => {
                result.terminal = style;
                return result;
            }
        };
        if style == Appearance::default() {
            map.remove(&key);
        } else {
            map.insert(key, style);
        }
        result
    }
}

fn options<T: PartialEq + Copy + 'static>(
    id: &'static str,
    label: &'static str,
    selected: Option<T>,
    values: &[(&'static str, T)],
    change: fn(&mut Appearance, Option<T>),
    cx: &Context<Workspace>,
) -> Div {
    let buttons = std::iter::once((i18n::t("继承"), None))
        .chain(values.iter().map(|(name, v)| (*name, Some(*v))));
    row()
        .gap(px(6.))
        .flex_shrink_0()
        .child(div().w(px(80.)).text_color(rgb(SUBTLE)).child(label))
        .children(buttons.enumerate().map(|(index, (text, value))| {
            Button::action(id, text)
                .compact()
                .selected(value == selected)
                .build()
                .id((id, index))
                .on_click(cx.listener(move |ui, _, _, cx| {
                    if let Some(Tool::Settings(edit)) = &mut ui.tool {
                        change(&mut edit.draft, value);
                        ui.tool_error = None;
                        cx.notify();
                    }
                }))
        }))
}

impl Workspace {
    pub(crate) fn open_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.profiles.busy || self.blocked() {
            return;
        }
        let profile = if self.pane == Pane::Profiles {
            self.profiles.book.get(self.profiles.editor.id).cloned()
        } else {
            self.active(cx)
                .map(|t| t.read(cx).target.profile.clone())
                .filter(|p| self.profiles.book.get(p.id).is_some())
        };
        let editor = Editor::new(self.preferences.data.clone(), profile, Scope::Global, cx);
        let focus = editor.font.read(cx).clone_focus();
        self.open_tool(Tool::Settings(Box::new(editor)), Some(focus), w, cx);
        self.tool_error = self.preference_error.clone();
    }

    fn switch_scope(&mut self, scope: Scope, reset: bool, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Tool::Settings(e)) = &self.tool else {
            return;
        };
        let style = if reset {
            Ok(Appearance::default())
        } else {
            e.style(cx)
        };
        match style {
            Ok(style) => {
                let editor = Editor::new(e.with(style), e.profile.clone(), scope, cx);
                let focus = editor.font.read(cx).clone_focus();
                self.open_tool(Tool::Settings(Box::new(editor)), Some(focus), w, cx);
            }
            Err(err) => self.tool_error = Some(err.to_string()),
        }
        cx.notify();
    }

    pub(super) fn save_settings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Tool::Settings(e)) = &self.tool else {
            return;
        };
        match e.style(cx) {
            Ok(style) => self.save_preferences(e.with(style), w, cx),
            Err(err) => {
                self.tool_error = Some(err.to_string());
                cx.notify();
            }
        }
    }

    pub(super) fn settings_view(&self, e: &Editor, w: &Window, cx: &Context<Self>) -> Div {
        let target = e.profile.as_ref();
        let scope = e.scope;
        let scopes = row()
            .gap(px(6.))
            .flex_shrink_0()
            .children(
                [
                    ("scope-all", i18n::t("全局"), Scope::Global, false),
                    (
                        "scope-group",
                        i18n::t("当前分组"),
                        Scope::Group,
                        target.is_none_or(|p| p.group.is_empty()),
                    ),
                    (
                        "scope-profile",
                        i18n::t("当前会话"),
                        Scope::Profile,
                        target.is_none(),
                    ),
                ]
                .into_iter()
                .map(|(id, name, which, disabled)| {
                    Button::action(id, name)
                        .compact()
                        .selected(which == scope)
                        .disabled_when(disabled, i18n::t("请先选中已保存的会话或分组"))
                        .on_click(
                            cx.listener(move |ui, _, w, cx| ui.switch_scope(which, false, w, cx)),
                        )
                }),
            )
            .when_some(target, |s, p| {
                s.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(SUBTLE))
                        .child(format!(
                            "{}  /  {}",
                            if p.group.is_empty() {
                                i18n::t("未分组")
                            } else {
                                &p.group
                            },
                            p.name
                        )),
                )
            });
        let field = |name, f| form::labeled(name, f, false, w, cx).flex_1().min_w_0();
        let style = e.style(cx);
        let rules = style
            .as_ref()
            .ok()
            .and_then(|s| s.keywords.clone())
            .filter(|words| !words.is_empty());
        let preview = match style {
            Ok(s) => {
                let prefs = e.with(s);
                let effective = target
                    .map(|p| prefs.resolve(p))
                    .unwrap_or_else(|| prefs.terminal.clone());
                let (fg, bg) = crate::terminal_view::appearance::colors(&effective, w);
                let size = effective.size.unwrap_or(15);
                let mut source = i18n::t("系统默认");
                if prefs.terminal.size.is_some() {
                    source = i18n::t("全局");
                }
                if let Some(p) = target {
                    if prefs.groups.iter().any(|(k, a)| {
                        a.size.is_some() && (k == &p.group || p.group.starts_with(&format!("{k}/")))
                    }) {
                        source = i18n::t("分组");
                    }
                    if prefs
                        .sessions
                        .get(&p.id.to_string())
                        .is_some_and(|a| a.size.is_some())
                    {
                        source = i18n::t("会话");
                    }
                }
                row()
                    .bg(rgb(bg))
                    .text_color(rgb(fg))
                    .px(px(12.))
                    .h(px(54.))
                    .rounded(px(6.))
                    .flex_shrink_0()
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .font_family(effective.font.clone().unwrap_or_else(|| MONO.to_owned()))
                            .text_size(px(size as f32))
                            .child(i18n::t("demo  ~  $  中文 Aa 0123")),
                    )
                    .child(div().text_size(px(metrics::META)).child(i18n::fmt!(
                        "{size} px · {source}    {} 行    {}",
                        "{size} px · {source}    {} lines    {}",
                        effective.terminal().history,
                        effective.terminal().encoding.name()
                    )))
            }
            Err(err) => form::error(err.to_string()),
        };
        let d = &e.draft;
        let yesno = [(i18n::t("开"), true), (i18n::t("关"), false)];
        let body = self
            .tool_scroll
            .body("settings-body")
            .px(px(2.))
            .py(px(3.))
            .gap(px(10.))
            .child(
                row()
                    .gap(px(10.))
                    .child(field(i18n::t("等宽字体"), &e.font))
                    .child(field(i18n::t("后备字体"), &e.fallback)),
            )
            .child(
                row()
                    .gap(px(10.))
                    .child(field(i18n::t("字号 · px"), &e.size))
                    .child(field(i18n::t("行高 · %"), &e.height))
                    .child(field(i18n::t("字距 · px"), &e.spacing))
                    .child(field(i18n::t("历史行数"), &e.history)),
            )
            .child(options(
                "appearance",
                i18n::t("终端配色"),
                d.theme,
                &[
                    (i18n::t("深色"), Theme::Dark),
                    (i18n::t("浅色"), Theme::Light),
                    (i18n::t("跟随系统"), Theme::System),
                    (i18n::t("自定义"), Theme::Custom),
                ],
                |s, v| s.theme = v,
                cx,
            ))
            .when(d.theme == Some(Theme::Custom), |s| {
                s.child(
                    row()
                        .gap(px(10.))
                        .child(field(i18n::t("文字 · RGB"), &e.foreground))
                        .child(field(i18n::t("背景 · RGB"), &e.background)),
                )
            })
            .child(options(
                "cursor",
                i18n::t("光标"),
                d.cursor,
                &[
                    (i18n::t("程序指定"), Cursor::Terminal),
                    (i18n::t("方块"), Cursor::Block),
                    (i18n::t("竖线"), Cursor::Beam),
                    (i18n::t("下划线"), Cursor::Underline),
                ],
                |s, v| s.cursor = v,
                cx,
            ))
            .child(options(
                "blink",
                i18n::t("光标闪烁"),
                d.blink,
                &yesno,
                |s, v| s.blink = v,
                cx,
            ))
            .child(options(
                "codec",
                i18n::t("字符编码"),
                d.encoding,
                &[
                    ("UTF-8", Encoding::Utf8),
                    ("GBK", Encoding::Gbk),
                    ("GB18030", Encoding::Gb18030),
                ],
                |s, v| s.encoding = v,
                cx,
            ))
            .child(options(
                "mark",
                i18n::t("关键词高亮"),
                d.highlights,
                &yesno,
                |s, v| s.highlights = v,
                cx,
            ))
            .child(field(
                i18n::t("高亮词 · 内置 ERROR、WARN 和 IP"),
                &e.keywords,
            ))
            .when_some(rules, |s, words| {
                s.child(row().flex_wrap().flex_shrink_0().gap(px(5.)).children(
                    words.into_iter().enumerate().map(|(index, word)| {
                        let on = !d.muted_keywords.contains(&word);
                        Button::action(
                            "style-keyword",
                            if on { i18n::t("开") } else { i18n::t("关") },
                        )
                        .compact()
                        .selected(on)
                        .build()
                        .id(("style-keyword", index))
                        .child(div().max_w(px(170.)).truncate().child(word.clone()))
                        .tooltip(hint(word.clone()))
                        .on_click(cx.listener(move |ui, _, _, cx| {
                            if let Some(Tool::Settings(editor)) = &mut ui.tool {
                                if !editor.draft.muted_keywords.remove(&word) {
                                    editor.draft.muted_keywords.insert(word.clone());
                                }
                                cx.notify();
                            }
                        }))
                    }),
                ))
            })
            .child(self.notification_controls(cx));
        decision::panel(
            "preferences-title",
            654.,
            "settings",
            ACCENT,
            i18n::t("终端设置"),
        )
        .child(scopes)
        .child(preview)
        .child(body)
        .child(
            div()
                .flex_shrink_0()
                .text_color(rgb(SUBTLE))
                .text_size(px(metrics::META))
                .child(i18n::t(
                    "留空继承上一级。缩短历史会丢弃旧行。编码从下一次连接生效。",
                )),
        )
        .child(
            decision::actions()
                .child(
                    Button::action("connection-options", i18n::t("连接与安全"))
                        .on_click(cx.listener(|ui, _, w, cx| ui.open_network(w, cx))),
                )
                .child(
                    Button::action("style-reset", i18n::t("还原此层"))
                        .ghost()
                        .on_click(
                            cx.listener(move |ui, _, w, cx| ui.switch_scope(scope, true, w, cx)),
                        ),
                )
                .child(div().flex_1())
                .child(
                    Button::action("style-cancel", i18n::t("取消"))
                        .on_click(cx.listener(|ui, _, w, cx| ui.close_tool(w, cx))),
                )
                .child(
                    Button::action("style-save", i18n::t("应用并保存"))
                        .primary(true)
                        .disabled_when(
                            self.tool_busy || self.preference_error.is_some(),
                            i18n::t("暂时无法保存"),
                        )
                        .on_click(cx.listener(|ui, _, w, cx| ui.save_settings(w, cx))),
                ),
        )
    }
}
