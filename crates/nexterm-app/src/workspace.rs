//! The window owns the profile book and the tab order. PTY and SFTP
//! callbacks capture a weak Tab entity, never the selected index.
mod bar;
pub(crate) mod bindings;
mod closing;
pub(crate) mod layout;
pub(crate) mod lock;
pub(crate) mod notifications;
mod operations;
mod panes;
mod production;
pub(crate) mod queue;
mod tools;
mod windows;

use directories::ProjectDirs;
use gpui::{prelude::*, *};
use nexterm_session::{Trust, profile::Method};
use std::path::PathBuf;
use tokio::runtime::Handle;

use crate::{
    profiles::{Issue, Navigation, Profiles, Slot},
    tab::{Login, Tab, TabEvent, TabId, Target},
    ui::*,
};
use closing::Confirmation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Pane {
    Profiles,
    Terminal,
    Queue,
}

pub struct Workspace {
    pub(super) runtime: Handle,
    pub(super) directory: Option<PathBuf>,
    pub(super) profiles: Profiles,
    pub(super) preferences:
        nexterm_session::settings::Store<nexterm_session::settings::Preferences>,
    pub(super) preference_error: Option<String>,
    ops: operations::State,
    tool: Option<tools::Tool>,
    tool_busy: bool,
    tool_error: Option<String>,
    pub(crate) tabs: Vec<Entity<Tab>>,
    pub(crate) pane: Pane,
    pub(crate) selected: Option<TabId>,
    pub(crate) confirmation: Option<Confirmation>,
    pub(super) navigation_id: u64,
    queue_return: Pane,
    queue: queue::QueueView,
    groups: Vec<layout::Group>,
    pub(super) layouts: nexterm_session::settings::Store<layout::Layouts>,
    pub(super) layout_error: Option<String>,
    pub(super) primary: bool,
    pending_layout: Option<layout::Layout>,
    checkpoint: Option<Task<()>>,
    pub(crate) launch: Option<crate::launch::Request>,
    root_focus: FocusHandle,
    tool_focus: FocusHandle,
    tool_scroll: scroll::ToolScroll,
    pub(crate) locked: bool,
    unlock: Entity<crate::field::Field>,
    unlock_message: Option<String>,
    resume_search: bool,
    quitting: bool,
}

impl Workspace {
    pub(crate) fn config_directory() -> Option<PathBuf> {
        #[cfg(feature = "ui-smoke")]
        if let Some(root) = crate::smoke::test_directory() {
            return Some(root);
        }
        ProjectDirs::from("", "", "Nexterm").map(|p| p.config_dir().to_owned())
    }

    pub fn new(
        runtime: Handle,
        primary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::init_lock(window, cx);
        Self::observe_layouts(window, cx);
        Self::init_bindings(cx);
        Self::init_updates(&runtime, window, cx);
        let mut view = Self {
            runtime,
            directory: Self::config_directory(),
            profiles: Profiles::new(window, cx),
            preferences: Default::default(),
            preference_error: None,
            ops: Default::default(),
            tool: None,
            tool_busy: false,
            tool_error: None,
            tabs: Vec::new(),
            pane: Pane::Profiles,
            selected: None,
            confirmation: None,
            navigation_id: 0,
            queue_return: Pane::Profiles,
            queue: Default::default(),
            groups: Vec::new(),
            layouts: Default::default(),
            layout_error: None,
            primary,
            locked: false,
            unlock: crate::field::Field::new(cx, 1, "解锁口令", "", true),
            unlock_message: None,
            pending_layout: None,
            checkpoint: None,
            launch: None,
            root_focus: cx.focus_handle(),
            tool_scroll: Default::default(),
            tool_focus: cx.focus_handle().tab_index(1000).tab_stop(false),
            resume_search: false,
            quitting: false,
        };
        view.focus_editor(window, cx);
        if primary
            && !crate::launch::safe_mode()
            && let Some(dir) = view.directory.as_ref()
        {
            crate::manager::load_settings(dir);
        }
        if crate::launch::safe_mode() {
            view.preference_error = Some(i18n::t("安全启动期间暂停使用已保存的终端偏好").into());
        }
        Self::observe_production(window, cx);
        view.sync_profiles(None, window, cx);
        view.refresh_guard(window, cx);
        // A tool may replace its focused button with a confirmation page.
        // Keep Esc and Tab routed to the modal, without implicitly focusing
        // the next (potentially destructive) action or the PTY behind it.
        cx.on_focus_lost(window, |ui, w, cx| {
            if ui.tool.is_some() && !ui.locked && !ui.quitting {
                ui.tool_focus.focus(w, cx);
            }
        })
        .detach();
        cx.observe_window_activation(window, |ui, w, cx| {
            if !w.is_window_active() {
                if let Some(request) = &mut ui.confirmation {
                    request.focus = DecisionFocus::default();
                }
                ui.profiles.decision = DecisionFocus::default();
                ui.queue.blur();
                if ui.confirmation.is_some() || ui.profiles.pending.is_some() {
                    cx.notify();
                }
            }
        })
        .detach();
        let weak = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |ui, cx| ui.window_close(window, cx))
                .unwrap_or(true)
        });
        #[cfg(feature = "ui-smoke")]
        if primary {
            crate::smoke::start(window, cx);
        }
        view
    }

    pub(super) fn focus_root(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.root_focus.focus(window, cx);
    }

    pub(crate) fn tab(&self, id: TabId, cx: &App) -> Option<&Entity<Tab>> {
        self.tabs.iter().find(|tab| tab.read(cx).id == id)
    }

    pub(crate) fn active(&self, cx: &App) -> Option<&Entity<Tab>> {
        self.tab(self.selected?, cx)
    }

    fn focus_workspace_tools(&self, w: &mut Window, cx: &mut Context<Self>) {
        if self.pane == Pane::Terminal
            && !self.blocked()
            && let Some(tab) = self.active(cx)
        {
            tab.update(cx, |t, cx| t.focus_tools(None, w, cx));
        }
    }

    pub(crate) fn blocked(&self) -> bool {
        self.locked || self.confirmation.is_some() || self.quitting || self.tool.is_some()
    }

    pub(super) fn in_profiles(&self) -> bool {
        self.pane == Pane::Profiles
    }

    fn leave(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.navigation_id += 1;
        self.hide_siblings(window, cx);
        match self.pane {
            Pane::Terminal => {
                if let Some(tab) = self.active(cx) {
                    tab.update(cx, |t, cx| t.set_foreground(false, window, cx));
                }
            }
            Pane::Profiles => {
                self.resume_search = self
                    .profiles
                    .search
                    .read(cx)
                    .clone_focus()
                    .is_focused(window);
                self.profiles
                    .editor
                    .clear_secret(Some("离开会话页后已清空凭据"), cx);
                self.profiles.pending = None;
            }
            Pane::Queue => self.queue.blur(),
        }
    }

    fn restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() {
            self.root_focus.focus(window, cx);
            return;
        }
        if self.tabs.is_empty() {
            self.pane = Pane::Profiles;
        }
        match self.pane {
            Pane::Terminal => {
                if let Some(tab) = self.active(cx) {
                    tab.update(cx, |t, cx| t.set_foreground(true, window, cx));
                }
            }
            Pane::Profiles if self.resume_search => self
                .profiles
                .search
                .read(cx)
                .clone_focus()
                .focus(window, cx),
            Pane::Profiles => self.focus_editor(window, cx),
            Pane::Queue => self.root_focus.focus(window, cx),
        }
        self.update_panes(window, cx);
        // Replace the old tab's focus tree and native input handler together.
        window.refresh();
        cx.notify();
    }

    pub(crate) fn select_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() || self.tab(id, cx).is_none() {
            return;
        }
        if self.pane == Pane::Terminal && self.selected == Some(id) {
            return;
        }
        self.leave(window, cx);
        self.selected = Some(id);
        if let Some(g) = self.groups.iter_mut().find(|g| g.tree.contains(id)) {
            g.active = id;
        }
        self.pane = Pane::Terminal;
        self.restore(window, cx);
    }

    pub(super) fn show_profiles(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() || self.in_profiles() {
            return;
        }
        self.leave(window, cx);
        self.pane = Pane::Profiles;
        self.restore(window, cx);
    }

    pub(super) fn show_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected {
            self.select_tab(id, window, cx);
        }
    }

    pub(super) fn reconnect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() {
            return;
        }
        self.show_terminal(window, cx);
        if let Some(tab) = self.active(cx) {
            tab.update(cx, |t, cx| t.reconnect(window, cx));
        }
    }

    pub(crate) fn toggle_queue(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() || self.tabs.is_empty() {
            return;
        }
        self.leave(window, cx);
        if self.pane == Pane::Queue {
            self.pane = self.queue_return;
        } else {
            self.queue_return = self.pane;
            self.queue = Default::default();
            self.pane = Pane::Queue;
        }
        self.restore(window, cx);
    }

    fn form_login(&self, cx: &mut Context<Self>) -> Result<Login, Issue> {
        if self.profiles.book.network.pending(self.profiles.editor.id) {
            return Err(Issue::general(i18n::t(
                "请先核对导入的连接信息、设置认证方式并保存",
            )));
        }
        let profile = self.profiles.editor.profile(cx)?;
        let file = self
            .directory
            .as_ref()
            .ok_or_else(|| Issue::general(i18n::t("找不到用户配置目录")))?
            .join("known_hosts");
        let secret = self.profiles.editor.secret.update(cx, |f, cx| f.take(cx));
        if profile.auth == Method::Password
            && secret.is_empty()
            && self.profiles.book.network.reference(&profile).is_none()
        {
            return Err(Issue::at(Slot::Secret, i18n::t("请输入密码")));
        }
        Ok(Login {
            target: Target {
                ask_secret: profile.auth == Method::Password || !secret.is_empty(),
                profile,
                trust: Trust::KnownHosts(file),
            },
            secret,
        })
    }

    pub(super) fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_profiles()
            || self.blocked()
            || self.profiles.busy
            || self.profiles.pending.is_some()
        {
            return;
        }
        self.profiles.error = None;
        self.profiles.notice = None;
        match self.form_login(cx) {
            Err(issue) => self.profiles.report(issue, window, cx),
            Ok(login) => self.start_login(login, window, cx),
        }
        cx.notify();
    }

    pub(crate) fn start_login(
        &mut self,
        login: Login,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.blocked() {
            return;
        }
        let tab = self.create_pane(login.target, window, cx);
        let id = tab.read(cx).id;
        self.groups.push(layout::Group::new(id));
        self.select_tab(id, window, cx);
        let offer = self
            .directory
            .as_deref()
            .and_then(|dir| {
                nexterm_session::settings::Store::<nexterm_session::commands::Library>::load(dir)
                    .ok()
            })
            .and_then(|library| library.data.launch(&tab.read(cx).target.profile).cloned());
        tab.update(cx, |t, cx| {
            t.offer = offer;
            t.start_login(login.secret, false, window, cx);
        });
        cx.notify();
    }

    fn lifecycle(
        &mut self,
        tab: &Entity<Tab>,
        event: &TabEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = tab.read(cx).id;
        if self.tab(id, cx).is_none() {
            return;
        }
        match event {
            TabEvent::Offer(launch) => {
                if self.pane == Pane::Terminal && self.selected == Some(id) && !self.blocked() {
                    self.startup_prompt(launch, window, cx);
                }
            }
            TabEvent::Operations => {
                if self.pane == Pane::Terminal && self.selected == Some(id) && !self.blocked() {
                    self.open_ops(window, cx);
                }
            }
            TabEvent::Manage => {
                if self.pane == Pane::Terminal && self.selected == Some(id) && !self.blocked() {
                    self.open_manager(window, cx);
                }
            }
            TabEvent::Connected => {
                let profile = &tab.read(cx).target.profile;
                if self.profiles.book.get(profile.id) == Some(profile) {
                    self.update_recents(Some(profile.id), cx);
                }
            }
            TabEvent::FirstLoginFailed(error) => {
                // A background failure belongs to its own tab. It cannot
                // replace a different form, focus, or in-progress login.
                if self.pane == Pane::Terminal && self.selected == Some(id) && !self.blocked() {
                    self.resume_search = false;
                    self.show_profiles(window, cx);
                    self.profiles.error = error.as_ref().map(Issue::general);
                    self.forget(id, window, cx);
                }
            }
            TabEvent::Remove => self.forget(id, window, cx),
            TabEvent::Retain => {
                // The badge and queue signal a background cleanup problem.
                // Only interrupt a window close, never another shell's input.
                if self.quitting {
                    self.quitting = false;
                    self.select_tab(id, window, cx);
                    self.restore(window, cx);
                }
            }
        }
        cx.notify();
    }

    fn forget(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|t| t.read(cx).id == id) else {
            return;
        };
        let selected = self.selected == Some(id);
        self.tabs
            .remove(index)
            .update(cx, |t, cx| t.set_foreground(false, window, cx));
        self.remove_from_tree(id);
        if self.tabs.is_empty() && !self.quitting {
            // Explicitly closing every pane must not resurrect the old
            // desktop next time. An empty startup never reaches this path.
            self.remember_layout(window, cx, false);
        }
        if self.tabs.is_empty() && self.quitting {
            self.finish_when_idle(window, cx);
        } else if self.tabs.is_empty() || (selected && self.pane == Pane::Terminal) {
            self.restore(window, cx);
        } else {
            self.update_panes(window, cx);
        }
        cx.notify();
    }

    fn profile_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.in_profiles()
            || self.blocked()
            || event.prefer_character_input
            || self.profiles.composing(window, cx)
        {
            return;
        }
        if self.profile_control_key(event, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
            cx.notify();
            return;
        }
        let mods = event.keystroke.modifiers;
        let command = if cfg!(target_os = "macos") {
            mods.platform
        } else {
            mods.control
        };
        let name = event.keystroke.key.as_str();
        if command && mods.shift && !mods.alt && name == "r" && self.selected.is_some() {
            self.reconnect(window, cx);
        } else {
            let searching = self
                .profiles
                .search
                .read(cx)
                .clone_focus()
                .is_focused(window);
            match name {
                "escape" if searching && !self.profiles.search.read(cx).text().is_empty() => {
                    self.profiles.clear_search(cx)
                }
                "escape" if self.selected.is_some() => self.show_terminal(window, cx),
                "s" if command => self.save_profile(window, cx),
                "n" if command => self.navigate(Navigation::New, window, cx),
                "f" if command => {
                    self.profiles.reset_results();
                    self.profiles.search.update(cx, |field, cx| {
                        field.clone_focus().focus(window, cx);
                        field.select_all(cx);
                    });
                }
                "up" | "down" if searching => {
                    self.profiles
                        .move_highlight(if name == "up" { -1 } else { 1 }, cx);
                    cx.notify();
                }
                "enter" if event.is_held => {}
                "enter" if searching => {
                    if let Some(id) = self.profiles.move_highlight(0, cx) {
                        self.navigate(Navigation::Select(id), window, cx);
                    }
                }
                "enter" => self.submit(window, cx),
                _ => return,
            }
        }
        cx.stop_propagation();
        window.prevent_default();
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.locked {
            let locked = self.locked_view(window, cx);
            #[cfg(windows)]
            let locked = col()
                .size_full()
                .child(bar::caption(window))
                .child(div().flex_1().min_h_0().child(locked));
            return locked;
        }
        let root = col()
            .relative()
            .size_full()
            .map(smoke_target!(Frame))
            .track_focus(&self.root_focus)
            .bg(rgb(BG))
            .text_color(rgb(TEXT))
            .text_size(px(metrics::BODY))
            .on_action(cx.listener(|d, _: &crate::FocusWorkspaceTools, w, cx| {
                d.focus_workspace_tools(w, cx);
            }))
            .on_action(cx.listener(|_, _: &crate::QuitNexterm, _, cx| {
                crate::desktop::request(crate::desktop::Command::Quit, cx);
            }))
            .on_action(cx.listener(|_, _: &crate::ShowNexterm, _, cx| {
                crate::desktop::request(crate::desktop::Command::Show, cx);
            }))
            .on_action(cx.listener(|_, _: &crate::HideNexterm, _, cx| {
                crate::desktop::request(crate::desktop::Command::Hide, cx);
            }))
            .on_drop(
                cx.listener(|ui, drag: &windows::TabDrag, w, cx| ui.drop_group(drag, None, w, cx)),
            )
            .capture_any_mouse_down(lock::pointer_activity)
            .on_mouse_move(lock::pointer_activity)
            .on_scroll(lock::pointer_activity)
            .capture_key_down(cx.listener(Self::shortcut))
            .capture_key_up(cx.listener(Self::decision_key_up))
            .on_key_down(cx.listener(Self::profile_key))
            .when(!self.tabs.is_empty(), |s| s.child(self.tab_bar(window, cx)));
        #[cfg(windows)]
        let root = root.when(self.tabs.is_empty(), |s| s.child(bar::caption(window)));
        let body = div().flex_1().min_h_0().min_w_0().overflow_hidden();
        let body = match self.pane {
            Pane::Profiles => body.child(self.profiles_view(window, cx)),
            Pane::Queue => body.child(self.queue_view(window, cx)),
            Pane::Terminal => body.child(self.pane_tree(window, cx)),
        };
        root.child(body)
            .when_some(self.tool.as_ref(), |s, tool| {
                s.child(self.tool_view(tool, window, cx))
            })
            .when(self.pane == Pane::Queue && self.queue.in_details(), |s| {
                s.child(self.queue_details(cx))
            })
            .when(self.in_profiles() && !self.blocked(), |s| {
                s.when_some(self.profiles.pending, |s, action| {
                    s.child(self.navigation_dialog(action, cx))
                })
            })
            .when_some(self.confirmation.as_ref(), |s, request| {
                s.child(self.close_dialog(request, cx))
            })
            .when(self.quitting, |s| {
                s.child(
                    col()
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(rgba(EXIT_SCRIM))
                        .items_center()
                        .justify_center()
                        .child(i18n::t("正在清理临时文件并关闭连接…")),
                )
            })
    }
}
