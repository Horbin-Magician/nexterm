//! Window-owned tools. While a panel is open its text fields and actions are
//! local. Losing focus disarms PTY input and discards any pending paste.
mod backup;
mod commands;
mod connections;
mod language;
mod layouts;
pub(super) mod local;
mod organize;
mod recovery;
mod settings;
mod updates;
use super::{Pane, Workspace};
use crate::{field::Field, ui::*};
use gpui::{prelude::*, *};
use nexterm_session::settings::Preferences;

pub(super) enum Tool {
    Recovery(Box<recovery::Editor>),
    Updates(Box<updates::Editor>),
    Language(Box<language::Editor>),
    Backup(Box<backup::Editor>),
    Operations(Box<super::operations::Editor>),
    Bindings(super::bindings::Editor),
    Commands(Box<commands::Editor>),
    Files {
        panel: Entity<crate::manager::Manager>,
        _observer: Subscription,
    },
    Connections(Box<connections::Editor>),
    Settings(Box<settings::Editor>),
    Lock(super::lock::Setup),
    Layout(layouts::Editor),
    Local(local::Editor),
    Organize(organize::Editor),
}

impl Workspace {
    pub(crate) fn open_manager(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() || self.pane != Pane::Terminal {
            return;
        }
        let Some(tab) = self.active(cx).cloned() else {
            return;
        };
        if tab.read(cx).local.is_some() {
            return;
        }
        let panel = crate::manager::Manager::open(&tab, self.directory.clone(), cx);
        let observer = cx.subscribe_in(&panel, w, |d, panel, _: &crate::manager::Close, w, cx| {
            if matches!(&d.tool,Some(Tool::Files{panel:current,..}) if current==panel) {
                d.close_tool(w, cx);
            }
        });
        let focus = panel.read(cx).focus.clone();
        self.open_tool(
            Tool::Files {
                panel,
                _observer: observer,
            },
            Some(focus),
            w,
            cx,
        );
    }
    pub(crate) fn tools_button(&self, focused: bool, cx: &Context<Self>) -> Stateful<Div> {
        Button::icon(
            if self.in_profiles() {
                "profile-tools"
            } else {
                "workspace-tools"
            },
            "settings",
        )
        .focused(focused)
        .on_click(cx.listener(|ui, _, w, cx| ui.open_settings(w, cx)))
        .tooltip(hint(if cfg!(target_os = "macos") {
            i18n::t("终端设置  ⌘,")
        } else {
            i18n::t("终端设置  Ctrl+,")
        }))
    }

    pub(super) fn open_tool(
        &mut self,
        tool: Tool,
        focus: Option<FocusHandle>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.locked
            || self.quitting
            || self.confirmation.is_some()
            || self.profiles.pending.is_some()
            || self.tool_busy
        {
            return;
        }
        if self.tool.is_none() {
            self.leave(w, cx);
        }
        self.tool_scroll = Default::default();
        self.tool = Some(tool);
        self.tool_error = None;
        focus.as_ref().unwrap_or(&self.tool_focus).focus(w, cx);
        w.refresh();
        cx.notify();
    }

    pub(super) fn close_tool(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        self.tool = None;
        self.tool_error = None;
        self.restore(w, cx);
    }

    pub(super) fn tool_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if matches!(self.tool, Some(Tool::Commands(_))) && self.command_key(event, w, cx) {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if let Some(Tool::Files { panel, .. }) = &self.tool
            && panel.update(cx, |p, cx| p.key(event, w, cx))
        {
            w.prevent_default();
            cx.stop_propagation();
            return;
        }
        if self.tool_busy {
            // A write in progress owns the dialog.
        } else if event.prefer_character_input {
            return;
        } else if key == "tab" && !modifiers.control && !modifiers.platform && !modifiers.alt {
            // The page remains painted behind this overlay. Skip the underlying
            // page's tab stops in both directions, including when wrapping.
            let first = w.focused(cx);
            for _ in 0..128 {
                if modifiers.shift {
                    w.focus_prev(cx)
                } else {
                    w.focus_next(cx)
                }
                if self.tool_focus.contains_focused(w, cx) {
                    break;
                }
                if first == w.focused(cx) {
                    break;
                }
            }
            if !self.tool_focus.contains_focused(w, cx) {
                self.tool_focus.focus(w, cx);
            } else {
                scroll::reveal(w, cx);
            }
        } else if !modifiers.modified() && self.tool_scroll.page(key, w) {
            // Scroll the current tool, never the PTY beneath it.
        } else if matches!(self.tool, Some(Tool::Language(_)))
            && matches!(key, "left" | "right" | "up" | "down")
        {
            self.step_language(matches!(key, "right" | "down"), cx);
        } else if key == "escape" {
            if !self.back_ops(w, cx) {
                self.close_tool(w, cx);
            }
        } else if key == "enter" && (modifiers.control || modifiers.platform) && !event.is_held {
            match self.tool {
                Some(Tool::Recovery(_))
                | Some(Tool::Updates(_))
                | Some(Tool::Backup(_))
                | Some(Tool::Operations(_))
                | Some(Tool::Commands(_))
                | Some(Tool::Files { .. }) => {
                    return;
                }
                Some(Tool::Language(_)) => self.save_language(w, cx),
                Some(Tool::Bindings(_)) => self.save_bindings(w, cx),
                Some(Tool::Connections(_)) => self.save_connection_panel(w, cx),
                Some(Tool::Settings(_)) => self.save_settings(w, cx),
                Some(Tool::Organize(_)) => self.apply_organization(w, cx),
                Some(Tool::Lock(_)) => self.start_guard(w, cx),
                Some(Tool::Local(_)) => self.launch_shell(w, cx),
                Some(Tool::Layout(_)) => self.edit_group(w, cx),
                None => return,
            }
        } else {
            return;
        }
        w.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn tool_view(&self, tool: &Tool, window: &Window, cx: &Context<Self>) -> Div {
        let body = match tool {
            Tool::Recovery(e) => self.recovery_view(e, window, cx),
            Tool::Updates(e) => self.updates_view(e, window, cx),
            Tool::Language(e) => self.language_view(e, window, cx),
            Tool::Backup(e) => self.backup_view(e, window, cx),
            Tool::Operations(e) => self.ops_view(e, window, cx),
            Tool::Commands(editor) => self.command_view(editor, window, cx),
            Tool::Files { panel, .. } => div()
                .w(relative(0.975))
                .h(relative(0.94))
                .child(panel.clone()),
            Tool::Bindings(editor) => self.bindings_view(editor, cx),
            Tool::Connections(editor) => self.connection_panel(editor, window, cx),
            Tool::Settings(editor) => self.settings_view(editor, window, cx),
            Tool::Organize(editor) => self.organize_view(editor, window, cx),
            Tool::Local(editor) => self.local_view(editor, window, cx),
            Tool::Lock(editor) => self.setup_guard(editor, window, cx),
            Tool::Layout(editor) => self.layout_view(editor, window, cx),
        };
        decision::overlay(CLOSE_SCRIM)
            .tab_index(1000)
            .tab_group()
            .tab_stop(false)
            .track_focus(&self.tool_focus)
            .child(
                body.when_some(self.tool_error.as_ref(), |s, err| {
                    s.child(form::error(err.clone()))
                })
                .when(self.tool_busy, |s| {
                    s.child(div().text_color(rgb(SUBTLE)).child(i18n::t("处理中…")))
                }),
            )
    }

    pub(crate) fn apply_preferences(&mut self, cx: &mut Context<Self>) {
        for tab in &self.tabs {
            tab.update(cx, |t, cx| {
                t.apply_style(self.preferences.data.resolve(&t.target.profile), cx)
            });
        }
    }

    fn save_preferences(&mut self, data: Preferences, w: &mut Window, cx: &mut Context<Self>) {
        if self.tool_busy {
            return;
        }
        if let Some(error) = &self.preference_error {
            self.tool_error = Some(error.clone());
            cx.notify();
            return;
        }
        let Some(directory) = self.directory.clone() else {
            self.tool_error = Some(i18n::t("找不到用户配置目录").into());
            cx.notify();
            return;
        };
        self.tool_busy = true;
        self.tool_error = None;
        let old = self.preferences.clone();
        let job = self
            .runtime
            .spawn_blocking(move || old.save(&directory, data));
        cx.spawn_in(w, async move |view, cx| {
            let result = job
                .await
                .unwrap_or_else(|_| Err(anyhow::anyhow!(i18n::t("保存任务中断"))));
            let _ = view.update_in(cx, |ui, w, cx| {
                ui.tool_busy = false;
                match result {
                    Ok(saved) => {
                        ui.preferences = saved;
                        ui.apply_preferences(cx);
                        ui.close_tool(w, cx);
                    }
                    Err(err) => ui.tool_error = Some(err.to_string()),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(feature = "ui-smoke")]
impl Workspace {
    pub(crate) fn tool_status(&self) -> (bool, Option<&str>) {
        (self.tool_busy, self.tool_error.as_deref())
    }
}
