//! Local shortcuts always require the platform command modifier plus Shift.
//! A single Ctrl key combination remains available to the remote terminal.
use super::{Pane, Workspace, tools::Tool};
use crate::{field::Field, ui::*};
use anyhow::{Result, ensure};
use gpui::{prelude::*, *};
use nexterm_session::settings::{Settings, Store};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Window,
    Terminal,
    Search,
    Form,
}
impl Scope {
    fn overlaps(self, other: Scope) -> bool {
        self == other || self == Self::Window || other == Self::Window
    }
    fn title(self) -> &'static str {
        match self {
            Self::Window => i18n::t("窗口"),
            Self::Terminal => i18n::t("终端"),
            Self::Search => i18n::t("查找"),
            Self::Form => i18n::t("会话表单"),
        }
    }
}
#[derive(Clone, Copy)]
struct Binding(&'static str, &'static str, Scope, &'static str);
const ALL: &[Binding] = &[
    Binding("palette", "命令面板", Scope::Window, "p"),
    Binding("connections", "连接与安全", Scope::Window, "i"),
    Binding("local", "本地 Shell", Scope::Window, "u"),
    Binding("window", "新窗口", Scope::Window, "n"),
    Binding("layout", "布局与分屏", Scope::Window, "b"),
    Binding("queue", "传输队列", Scope::Window, "j"),
    Binding("operations", "运维中心", Scope::Window, "y"),
    Binding("files", "双栏文件管理", Scope::Terminal, "g"),
    Binding("side", "左右分屏", Scope::Terminal, "d"),
    Binding("stack", "上下分屏", Scope::Terminal, "e"),
    Binding("zoom", "缩放窗格", Scope::Terminal, "m"),
    Binding("organize", "会话管理", Scope::Form, "o"),
    Binding("next", "下一个匹配", Scope::Search, ""),
    Binding("previous", "上一个匹配", Scope::Search, ""),
];
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Keys {
    keys: BTreeMap<String, String>,
}
impl Keys {
    fn get(&self, binding: Binding) -> &str {
        self.keys.get(binding.0).map_or(binding.3, String::as_str)
    }
    fn lookup(&self, key: &str, scope: Scope) -> Option<Binding> {
        ALL.iter().copied().find(|b| {
            (b.2 == Scope::Window || b.2 == scope) && !key.is_empty() && self.get(*b) == key
        })
    }
    fn issue(&self, saved: &Keys) -> Option<(usize, String)> {
        for (i, &b) in ALL.iter().enumerate() {
            let key = self.get(b);
            if key.is_empty() {
                continue;
            }
            if !(key.len() == 1 && key.as_bytes()[0].is_ascii_lowercase()
                || (1..=12).any(|n| key == format!("f{n}")))
            {
                return Some((
                    i,
                    i18n::fmt!(
                        "{} 需填写 A–Z 或 F1–F12",
                        "{} requires A–Z or F1–F12",
                        i18n::t(b.1)
                    ),
                ));
            }
            if matches!(
                key,
                "a" | "c" | "f" | "k" | "l" | "r" | "s" | "t" | "v" | "w" | "q"
            ) {
                return Some((
                    i,
                    i18n::fmt!(
                        "{} 与保留操作冲突",
                        "{} conflicts with a reserved action",
                        key.to_ascii_uppercase()
                    ),
                ));
            }
            if let Some(j) = ALL[..i]
                .iter()
                .position(|other| b.2.overlaps(other.2) && self.get(*other) == key)
            {
                // Focus the edited field, including when the existing shortcut
                // appears further down the list.
                let edited = if saved.get(b) == key { j } else { i };
                return Some((
                    edited,
                    i18n::fmt!(
                        "{} 和 {} 同时使用了 {}",
                        "{} and {} both use {}",
                        i18n::t(ALL[j].1),
                        i18n::t(b.1),
                        key.to_ascii_uppercase()
                    ),
                ));
            }
        }
        None
    }
}
impl Settings for Keys {
    const FILE: &'static str = "shortcuts.toml";
    fn validate(&self) -> Result<()> {
        ensure!(
            self.keys.keys().all(|name| ALL.iter().any(|b| b.0 == name)),
            i18n::t("存在未知快捷键动作")
        );
        if let Some((_, msg)) = self.issue(self) {
            anyhow::bail!(msg);
        }
        Ok(())
    }
}
struct Active {
    store: Store<Keys>,
    warning: Option<String>,
}
impl Global for Active {}
pub(super) struct Editor {
    fields: Vec<Entity<Field>>,
}
fn modifiers() -> &'static str {
    if cfg!(target_os = "macos") {
        "⇧⌘"
    } else {
        "Ctrl+Shift+"
    }
}
pub(crate) fn label(action: &str, cx: &App) -> String {
    let Some(active) = cx.try_global::<Active>() else {
        return String::new();
    };
    let Some(b) = ALL.iter().find(|b| b.0 == action) else {
        return String::new();
    };
    let key = active.store.data.get(*b);
    if key.is_empty() {
        String::new()
    } else {
        format!("{}{}", modifiers(), key.to_ascii_uppercase())
    }
}
impl Workspace {
    pub(super) fn init_bindings(cx: &mut App) {
        if cx.has_global::<Active>() {
            return;
        }
        let mut state = Active {
            store: Store::default(),
            warning: None,
        };
        if crate::launch::safe_mode() {
            state.warning = Some(i18n::t("安全启动期间已恢复默认快捷键").into());
        } else if let Some(dir) = Self::config_directory() {
            match Store::load(&dir) {
                Ok(store) => state.store = store,
                Err(e) => state.warning = Some(e.to_string()),
            }
        }
        cx.set_global(state);
    }
    pub(super) fn open_bindings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let state = cx.global::<Active>();
        let keys = state.store.data.clone();
        let warning = state.warning.clone();
        let fields = ALL
            .iter()
            .enumerate()
            .map(|(i, b)| {
                Field::new(
                    cx,
                    i as isize + 1,
                    "未设置",
                    &keys.get(*b).to_ascii_uppercase(),
                    false,
                )
            })
            .collect::<Vec<_>>();
        let first = fields[0].read(cx).clone_focus();
        self.open_tool(Tool::Bindings(Editor { fields }), Some(first), w, cx);
        self.tool_error = warning;
    }
    pub(super) fn save_bindings(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let Some(Tool::Bindings(e)) = &self.tool else {
            return;
        };
        let data = Keys {
            keys: ALL
                .iter()
                .zip(e.fields.iter())
                .map(|(b, f)| {
                    (
                        b.0.to_owned(),
                        f.read(cx).text().trim().to_ascii_lowercase(),
                    )
                })
                .collect(),
        };
        if let Some((i, msg)) = data.issue(&cx.global::<Active>().store.data) {
            e.fields[i].update(cx, |f, cx| {
                f.clone_focus().focus(w, cx);
                f.select_all(cx);
            });
            self.tool_error = Some(msg);
            cx.notify();
            return;
        }
        let Some(dir) = self.directory.as_deref() else {
            self.tool_error = Some(i18n::t("找不到配置目录").into());
            cx.notify();
            return;
        };
        match cx.global::<Active>().store.save(dir, data) {
            Err(e) => {
                self.tool_error = Some(e.to_string());
                cx.notify();
            }
            Ok(store) => {
                cx.set_global(Active {
                    store,
                    warning: None,
                });
                self.close_tool(w, cx);
                cx.refresh_windows();
            }
        }
    }
    pub(super) fn bindings_view(&self, e: &Editor, cx: &Context<Self>) -> Div {
        decision::panel(
            "bindings-title",
            586.,
            "settings",
            ACCENT,
            i18n::t("自定义快捷键"),
        )
        .child(div().text_color(rgb(SUBTLE)).child(i18n::t(
            "填写字母或 F1–F12，留空取消快捷键。查找框仍支持 F3 和 Shift+F3。",
        )))
        .child(
            self.tool_scroll
                .body("binding-keys")
                .children(ALL.iter().zip(e.fields.iter()).map(|(b, f)| {
                    row()
                        .id(b.0)
                        .gap_2()
                        .child(div().w(px(78.)).text_color(rgb(MUTED)).child(b.2.title()))
                        .child(div().flex_1().child(i18n::t(b.1)))
                        .child(div().text_color(rgb(SUBTLE)).child(modifiers()))
                        .child(div().w(px(98.)).child(f.clone()))
                        .child(
                            Button::icon("reset-binding", "refresh")
                                .tabbable()
                                .on_click(cx.listener({
                                    let f = f.clone();
                                    move |_, _, _, cx| {
                                        f.update(cx, |v, cx| v.set(&b.3.to_ascii_uppercase(), cx))
                                    }
                                }))
                                .tooltip(hint(i18n::t("恢复默认值"))),
                        )
                })),
        )
        .child(
            decision::actions()
                .child(
                    Button::action("reset-all-bindings", i18n::t("还原全部"))
                        .ghost()
                        .on_click(cx.listener(|d, _, _, cx| {
                            if let Some(Tool::Bindings(e)) = &d.tool {
                                for (b, f) in ALL.iter().zip(&e.fields) {
                                    f.update(cx, |f, cx| f.set(&b.3.to_ascii_uppercase(), cx));
                                }
                                d.tool_error = None;
                                cx.notify();
                            }
                        })),
                )
                .child(div().flex_1())
                .child(
                    Button::action("cancel-bindings", i18n::t("取消"))
                        .on_click(cx.listener(|d, _, w, cx| d.close_tool(w, cx))),
                )
                .child(
                    Button::action("save-bindings", i18n::t("应用"))
                        .primary(true)
                        .on_click(cx.listener(|d, _, w, cx| d.save_bindings(w, cx))),
                ),
        )
    }
    pub(super) fn run_binding(
        &mut self,
        key: &str,
        held: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let scope = if self.in_profiles() {
            Scope::Form
        } else if self.pane == Pane::Terminal
            && let Some(t) = self.active(cx)
        {
            let t = t.read(cx);
            if t.find_open() {
                Scope::Search
            } else if t.focus.is_focused(w) {
                Scope::Terminal
            } else {
                Scope::Window
            }
        } else {
            Scope::Window
        };
        let Some(binding) = cx.global::<Active>().store.data.lookup(key, scope) else {
            return false;
        };
        if held {
            return true;
        }
        match binding.0 {
            "palette" => self.open_commands(w, cx),
            "connections" => self.open_network(w, cx),
            "local" => self.open_local(w, cx),
            "window" => self.new_window(None, w, cx),
            "layout" => self.open_layout_tools(w, cx),
            "queue" => self.toggle_queue(w, cx),
            "operations" => self.open_ops(w, cx),
            "files" => self.open_manager(w, cx),
            "side" => self.duplicate(Some(super::layout::Axis::Across), w, cx),
            "stack" => self.duplicate(Some(super::layout::Axis::Down), w, cx),
            "zoom" => self.zoom_pane(w, cx),
            "organize" => self.open_organize(w, cx),
            "next" | "previous" => {
                if let Some(t) = self.active(cx) {
                    t.update(cx, |t, cx| t.move_find(binding.0 == "previous", cx));
                }
            }
            _ => return false,
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::{Keys, Scope, Settings};
    #[test]
    fn overlapping_keys_disallow_collisions_but_disjoint_scopes_can_share() {
        let mut k = Keys::default();
        k.validate().unwrap();
        k.keys.insert("next".into(), "g".into());
        k.validate().unwrap();
        assert_eq!(k.lookup("g", Scope::Search).unwrap().0, "next");
        assert_eq!(k.lookup("g", Scope::Terminal).unwrap().0, "files");
        for input in ["g", "v", "ctrl-c", "f13", "r"] {
            k.keys.insert("palette".into(), input.into());
            assert!(k.validate().is_err());
        }
    }
}
