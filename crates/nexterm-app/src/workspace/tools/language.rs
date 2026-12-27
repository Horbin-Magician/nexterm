use super::*;
use crate::language::{Language, Preference};
use nexterm_session::settings::Store;

pub(in crate::workspace) struct Editor {
    store: Store<Preference>,
    selected: Language,
    writable: bool,
}

const OPTIONS: [Language; 3] = [Language::System, Language::ZhCn, Language::En];

impl Workspace {
    pub(crate) fn open_language(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let (store, error) = match self.directory.as_deref().map(Store::<Preference>::load) {
            Some(Ok(s)) => (s, None),
            Some(Err(e)) => (Store::default(), Some(e.to_string())),
            None => (Store::default(), Some(i18n::t("找不到用户配置目录").into())),
        };
        let editor = Editor {
            selected: store.data.language,
            store,
            writable: error.is_none(),
        };
        self.open_tool(
            Tool::Language(Box::new(editor)),
            Some(self.tool_focus.clone()),
            w,
            cx,
        );
        self.tool_error = error;
    }

    pub(super) fn step_language(&mut self, forward: bool, cx: &mut Context<Self>) {
        if let Some(Tool::Language(e)) = &mut self.tool {
            let pos = OPTIONS.iter().position(|&v| v == e.selected).unwrap_or(0);
            let step = if forward { 1 } else { OPTIONS.len() - 1 };
            e.selected = OPTIONS[(pos + step) % OPTIONS.len()];
            cx.notify();
        }
    }

    pub(super) fn save_language(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        let (Some(Tool::Language(e)), Some(dir)) = (&self.tool, self.directory.clone()) else {
            return;
        };
        if !e.writable {
            return;
        }
        let old = e.store.clone();
        let language = e.selected;
        self.tool_busy = true;
        self.tool_error = None;
        let job = self
            .runtime
            .spawn_blocking(move || old.save(&dir, Preference { language }));
        cx.spawn_in(w, async move |this, cx| {
            let result = job
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!(i18n::t("语言设置保存中断"))));
            let _ = this.update_in(cx, |d, w, cx| {
                d.tool_busy = false;
                match result {
                    Ok(saved) => {
                        saved.data.language.activate();
                        crate::desktop::refresh_menu(cx);
                        crate::install_menus(cx);
                        d.close_tool(w, cx);
                        cx.refresh_windows();
                    }
                    Err(e) => d.tool_error = Some(e.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn language_view(&self, e: &Editor, _: &Window, cx: &Context<Self>) -> Div {
        decision::panel(
            "language-title",
            510.,
            "settings",
            ACCENT,
            "语言 / Language",
        )
        .child(
            col()
                .gap_3()
                .child(
                    row().gap_2().flex_wrap().children(
                        [
                            (Language::System, "language-system", i18n::t("跟随系统语言")),
                            (Language::ZhCn, "language-zh", "简体中文"),
                            (Language::En, "language-en", "English"),
                        ]
                        .into_iter()
                        .map(|(language, id, label)| {
                            Button::action(id, label)
                                .selected(e.selected == language)
                                .on_click(cx.listener(move |d, _, _, cx| {
                                    if !d.tool_busy
                                        && let Some(Tool::Language(e)) = &mut d.tool
                                    {
                                        e.selected = language;
                                        cx.notify();
                                    }
                                }))
                        }),
                    ),
                )
                .child(div().text_color(rgb(SUBTLE)).child(i18n::t(
                    "未支持的系统语言会使用英文。已有消息保持原文，远端文本、路径和命令始终不变。",
                ))),
        )
        .child(
            decision::actions()
                .child(
                    Button::action("language-cancel", i18n::t("取消"))
                        .ghost()
                        .on_click(cx.listener(|d, _, w, cx| d.close_tool(w, cx))),
                )
                .child(
                    Button::action("language-apply", i18n::t("应用并保存"))
                        .primary(true)
                        .disabled_when(!e.writable || self.tool_busy, i18n::t("暂时无法保存"))
                        .on_click(cx.listener(|d, _, w, cx| d.save_language(w, cx))),
                ),
        )
    }
}
