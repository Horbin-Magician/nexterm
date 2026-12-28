//! The editable form, the committed book and a running login are distinct.
//! Changing a profile never redirects a live terminal or a reconnect.
mod controls;
mod recent;
pub(super) use controls::{Area, Controls, Issue, Manage, Side, Slot};
pub(crate) use recent::Recent;

use std::{collections::HashSet, path::PathBuf};

use anyhow::{Context as _, Result};
use gpui::{prelude::*, *};
use nexterm_session::profile::{Change, ListState, Method, Profile, ProfileBook, ProfileId};

use crate::{
    field::{Edited, Field},
    workspace::{Workspace, lock},
};

// Called only after validation failed. Isolate the host with valid companion
// fields so the UI does not maintain a second hostname / IPv6 grammar.
// Match Profile::validate's order when multiple fields are invalid.
fn invalid_field(profile: &Profile) -> Slot {
    let host_only = Profile {
        id: profile.id,
        name: "host".into(),
        group: String::new(),
        host: profile.host.clone(),
        port: 22,
        user: "user".into(),
        auth: Method::Password,
        key_path: None,
    };
    if host_only.validate().is_err() {
        Slot::Host
    } else if profile.port == 0 {
        Slot::Port
    } else if profile.user.is_empty() || profile.user.contains(char::is_control) {
        Slot::User
    } else if profile.name.contains(char::is_control) {
        Slot::Name
    } else if profile.group.contains(char::is_control) {
        Slot::Group
    } else {
        Slot::Identity
    }
}

pub(super) struct Editor {
    pub id: ProfileId,
    pub name: Entity<Field>,
    pub group: Entity<Field>,
    pub host: Entity<Field>,
    pub port: Entity<Field>,
    pub user: Entity<Field>,
    pub secret: Entity<Field>,
    pub method: Method,
    pub identity: Option<PathBuf>,
    pub external: bool,
}

impl Editor {
    fn new(cx: &mut Context<Workspace>) -> Self {
        let value = Self {
            id: ProfileId::new_v4(),
            name: Field::new(cx, 1, "默认使用 用户名@主机", "", false),
            group: Field::new(cx, 2, "未分组", "", false),
            host: Field::new(cx, 3, "主机名或 IP 地址", "", false),
            port: Field::new(cx, 4, "22", "22", false),
            user: Field::new(cx, 5, "用户名", "", false),
            secret: Field::new(cx, 6, "", "", true),
            method: Method::Password,
            identity: None,
            external: false,
        };
        for field in [
            &value.name,
            &value.group,
            &value.host,
            &value.port,
            &value.user,
        ] {
            cx.observe(field, |_, _, cx| cx.notify()).detach();
        }
        for (field, slot) in [
            (&value.name, Slot::Name),
            (&value.group, Slot::Group),
            (&value.host, Slot::Host),
            (&value.port, Slot::Port),
            (&value.user, Slot::User),
            (&value.secret, Slot::Secret),
        ] {
            cx.subscribe(field, move |ui, _, _: &Edited, cx| {
                if ui
                    .profiles
                    .error
                    .as_ref()
                    .is_some_and(|e| e.field.is_none() || e.field == Some(slot))
                {
                    ui.profiles.error = None;
                    cx.notify();
                }
            })
            .detach();
        }
        // Do not silently submit a credential to a different host or account.
        for field in [&value.host, &value.port, &value.user] {
            cx.subscribe(field, |ui, _, _: &Edited, cx| {
                if !ui.profiles.editor.secret.read(cx).text().is_empty() {
                    ui.profiles
                        .editor
                        .clear_secret(Some("连接目标已更改，凭据已清空"), cx);
                }
            })
            .detach();
        }
        value
    }

    pub fn profile(&self, cx: &App) -> Result<Profile, Issue> {
        let profile = self.draft(cx)?;
        if let Err(error) = profile.validate() {
            return Err(Issue::at(invalid_field(&profile), error));
        }
        Ok(profile)
    }

    // An imported key profile intentionally has no local path. Compare
    // draft fields before requiring it to become a valid login.
    fn draft(&self, cx: &App) -> Result<Profile, Issue> {
        let host = self.host.read(cx).text().trim();
        let host = host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(host);
        let port = self
            .port
            .read(cx)
            .text()
            .trim()
            .parse::<u16>()
            .map_err(|_| Issue::at(Slot::Port, i18n::t("端口范围为 1–65535")))?;
        let mut profile = Profile {
            id: self.id,
            name: self.name.read(cx).text().trim().to_owned(),
            group: self.group.read(cx).text().trim().to_owned(),
            host: host.to_owned(),
            port,
            user: self.user.read(cx).text().trim().to_owned(),
            auth: self.method,
            key_path: match self.method {
                Method::Password | Method::Agent | Method::Interactive => None,
                Method::Key => self.identity.clone(),
            },
        };
        if profile.name.is_empty() {
            profile.name = profile.address();
        }
        Ok(profile)
    }

    fn install(&mut self, item: Option<&Profile>, cx: &mut App) {
        let port = item.map_or(22, |p| p.port).to_string();
        for (field, text) in [
            (&self.name, item.map_or("", |p| p.name.as_str())),
            (&self.group, item.map_or("", |p| p.group.as_str())),
            (&self.host, item.map_or("", |p| p.host.as_str())),
            (&self.port, &port),
            (&self.user, item.map_or("", |p| p.user.as_str())),
        ] {
            field.update(cx, |f, cx| f.set(text, cx));
        }
        self.clear_secret(None, cx);
        self.external = false;
        self.id = item.map_or_else(ProfileId::new_v4, |p| p.id);
        self.method = item.map_or(Method::Password, |p| p.auth);
        self.identity = item.and_then(|p| p.key_path.clone());
    }

    pub fn clear_secret(&self, reason: Option<&'static str>, cx: &mut App) {
        self.secret.update(cx, |f, cx| f.clear_secret(reason, cx));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Navigation {
    New,
    Select(ProfileId),
    Duplicate,
    Delete,
    Reload,
    Quit,
}

pub(super) enum ProfileRow {
    Group {
        name: String,
        ordinal: usize,
        count: usize,
        collapsed: bool,
    },
    Entry(ProfileId),
}

pub(super) struct Profiles {
    initial_filter: Option<ListState>,
    pub book: ProfileBook,
    pub editor: Editor,
    pub search: Entity<Field>,
    pub collapsed: HashSet<String>,
    pub highlighted: Option<ProfileId>,
    pub selected: HashSet<ProfileId>,
    pub scroll: gpui::ListState,
    pub reveal: std::cell::Cell<Option<usize>>,
    pub pending: Option<Navigation>,
    pub decision: crate::ui::DecisionFocus,
    return_focus: Option<FocusHandle>,
    pub busy: bool,
    pub(super) choosing_identity: bool,
    #[cfg(feature = "ui-smoke")]
    pub(super) test_identity: Option<tokio::sync::oneshot::Receiver<Option<PathBuf>>>,
    pub load_error: Option<String>,
    pub error: Option<Issue>,
    pub controls: Controls,
    pub notice: Option<String>,
}

impl Profiles {
    pub fn new(window: &mut Window, cx: &mut Context<Workspace>) -> Self {
        let search = Field::search(cx, "搜索会话");
        cx.observe(&search, |_, _, cx| cx.notify()).detach();
        cx.subscribe(&search, |ui, _, _: &Edited, _| ui.profiles.reset_results())
            .detach();
        let profiles = Self {
            controls: Controls::new(cx),
            book: ProfileBook::default(),
            initial_filter: None,
            editor: Editor::new(cx),
            search,
            collapsed: HashSet::new(),
            highlighted: None,
            selected: HashSet::new(),
            scroll: gpui::ListState::new(0, ListAlignment::Top, px(64.)),
            reveal: Default::default(),
            pending: None,
            decision: Default::default(),
            return_focus: None,
            busy: false,
            choosing_identity: false,
            #[cfg(feature = "ui-smoke")]
            test_identity: None,
            load_error: None,
            error: None,
            notice: None,
        };
        profiles.observe_controls(window, cx);
        profiles
    }

    pub fn modified(&self, cx: &App) -> bool {
        let editor = &self.editor;
        if let Some(saved) = self.book.get(editor.id) {
            return editor.draft(cx).as_ref().ok() != Some(saved);
        }
        [&editor.name, &editor.group, &editor.host, &editor.user]
            .into_iter()
            .any(|field| !field.read(cx).text().is_empty())
            || editor.port.read(cx).text() != "22"
            || editor.method != Method::Password
    }

    pub fn reset_results(&mut self) {
        self.highlighted = None;
        self.reveal_result(0);
    }

    pub fn clear_search(&mut self, cx: &mut App) {
        self.reset_results();
        self.search.update(cx, |f, cx| f.set("", cx));
    }

    /// Navigation and rendering must agree on which entries are visible.
    pub fn rows(&self, cx: &App) -> (usize, Vec<ProfileRow>) {
        let search = self.search.read(cx).text().trim();
        let matches = self.book.filtered(search);
        let mut rows = Vec::new();
        let mut headers = std::collections::HashMap::<&str, usize>::new();
        for group in matches.chunk_by(|a, b| a.group == b.group) {
            let name = &group[0].group;
            // Groups are sorted by path components. A collapsed ancestor hides
            // all its descendants. Searching temporarily reveals all matches.
            let mut hidden = false;
            for end in name
                .match_indices('/')
                .map(|(i, _)| i)
                .filter(|i| *i > 0)
                .chain([name.len()])
            {
                let path = &name[..end];
                let ordinal = headers.len();
                let idx = *headers.entry(path).or_insert_with(|| {
                    let index = rows.len();
                    let collapsed = search.is_empty() && self.collapsed.contains(path);
                    rows.push(ProfileRow::Group {
                        name: path.to_owned(),
                        ordinal,
                        count: 0,
                        collapsed,
                    });
                    index
                });
                if let ProfileRow::Group {
                    count, collapsed, ..
                } = &mut rows[idx]
                {
                    *count += group.len();
                    if *collapsed {
                        hidden = true;
                        break;
                    }
                }
            }
            if !hidden {
                rows.extend(group.iter().map(|entry| ProfileRow::Entry(entry.id)));
            }
        }
        (matches.len(), rows)
    }

    pub fn move_highlight(&mut self, direction: isize, cx: &App) -> Option<ProfileId> {
        let (_, rows) = self.rows(cx);
        let entries: Vec<_> = rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| match row {
                ProfileRow::Entry(id) => Some((index, *id)),
                ProfileRow::Group { .. } => None,
            })
            .collect();
        let count = entries.len();
        if count == 0 {
            self.highlighted = None;
            return None;
        }
        let current = entries
            .iter()
            .position(|(_, id)| Some(*id) == self.highlighted);
        let next = match current {
            Some(i) => (i as isize + direction).rem_euclid(count as isize) as usize,
            None if direction < 0 => count - 1,
            None => 0,
        };
        let (row, id) = entries[next];
        self.reveal_result(row);
        self.highlighted = Some(id);
        Some(id)
    }

    fn reveal_result(&self, index: usize) {
        self.reveal.set(Some(index));
    }

    fn clear_feedback(&mut self) {
        self.error = None;
        self.notice = None;
        self.pending = None;
    }
}

impl Workspace {
    // Only save the final filter when the window closes. The worker is
    // drained during runtime shutdown, independent of the GPUI window.
    pub(crate) fn save_filter(&self, cx: &App) {
        if crate::launch::safe_mode() {
            return;
        }
        let (Some(directory), Some(initial)) =
            (self.directory.clone(), self.profiles.initial_filter.clone())
        else {
            return;
        };
        let current = ListState {
            query: self.profiles.search.read(cx).text().to_owned(),
            collapsed: self.profiles.collapsed.iter().cloned().collect(),
        };
        if current != initial {
            self.runtime.spawn_blocking(move || {
                if current.save(&directory, &initial).is_err() {
                    eprintln!("{}", i18n::t("本次会话筛选条件未保存，原文件保持不变"));
                }
            });
        }
    }

    pub(super) fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = &self.profiles.editor;
        let field = if editor.host.read(cx).text().trim().is_empty() {
            &editor.host
        } else if editor.user.read(cx).text().trim().is_empty() || !editor.method.accepts_secret() {
            &editor.user
        } else {
            &editor.secret
        };
        field.read(cx).clone_focus().focus(window, cx);
    }

    pub(super) fn navigate(
        &mut self,
        action: Navigation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let profiles = &mut self.profiles;
        if profiles.busy {
            return;
        }
        profiles.highlighted = None;
        if action == Navigation::Select(profiles.editor.id) {
            profiles.pending = None;
            self.focus_editor(window, cx);
        } else if action == Navigation::Delete
            || (action != Navigation::Duplicate && profiles.modified(cx))
        {
            profiles.pending = Some(action);
            profiles.decision = Default::default();
            profiles.return_focus = window.focused(cx);
            self.focus_root(window, cx);
        } else {
            profiles.pending = Some(action);
            self.confirm_navigation(window, cx);
        }
        cx.notify();
    }

    pub(super) fn cancel_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.profiles.pending = None;
        if let Some(previous) = self.profiles.return_focus.take() {
            previous.focus(window, cx);
        } else {
            self.focus_editor(window, cx);
        }
        cx.notify();
    }

    pub(super) fn confirm_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p = &mut self.profiles;
        p.return_focus = None;
        let Some(action) = p.pending.take() else {
            return;
        };
        if p.busy {
            return;
        }
        p.clear_feedback();
        match action {
            Navigation::Quit => self.quit(window, cx),
            Navigation::Delete => {
                let id = p.editor.id;
                self.sync_profiles(Some(Change::Delete(id)), window, cx);
            }
            Navigation::Reload => self.sync_profiles(None, window, cx),
            Navigation::New => {
                p.editor.install(None, cx);
                p.clear_search(cx);
                self.focus_editor(window, cx);
            }
            Navigation::Select(id) => {
                if let Some(item) = p.book.get(id) {
                    p.editor.install(Some(item), cx);
                    self.focus_editor(window, cx);
                }
            }
            Navigation::Duplicate => {
                if let Some(item) = p.book.get(p.editor.id) {
                    let name = p.editor.name.read(cx).text().trim();
                    let name = i18n::fmt!(
                        "{} 副本",
                        "{} copy",
                        if name.is_empty() { &item.name } else { name }
                    );
                    p.editor.id = ProfileId::new_v4();
                    p.editor.clear_secret(Some("复制会话时未复制凭据"), cx);
                    p.editor.name.update(cx, |field, cx| field.set(&name, cx));
                    p.editor.name.read(cx).clone_focus().focus(window, cx);
                }
            }
        }
        cx.notify();
    }

    fn receive_launch(
        &mut self,
        request: crate::launch::Request,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::launch::{Request, locate};
        let p = &mut self.profiles;
        if self.locked
            || p.load_error.is_some()
            || p.modified(cx)
            || !p.editor.secret.read(cx).text().is_empty()
        {
            return;
        }
        match request {
            Request::Safe => {}
            Request::Invalid => p.report(
                Issue::general(i18n::t(
                    "已拒绝启动参数。仅支持会话名称、标识或不含密码和命令的 SSH 地址。",
                )),
                w,
                cx,
            ),
            Request::Locate(key) => {
                let Some(id) = locate(&p.book, &key) else {
                    p.report(
                        Issue::general(i18n::t("未找到唯一匹配的会话，请核对名称或使用会话标识")),
                        w,
                        cx,
                    );
                    return;
                };
                p.clear_search(cx);
                if let Some(item) = p.book.get(id) {
                    p.editor.install(Some(item), cx);
                    p.collapsed
                        .retain(|g| g != &item.group && !item.group.starts_with(&format!("{g}/")));
                }
                if let Some(i) = p
                    .rows(cx)
                    .1
                    .iter()
                    .position(|r| matches!(r,ProfileRow::Entry(entry) if *entry==id))
                {
                    p.reveal_result(i);
                }
                self.focus_editor(w, cx);
            }
            Request::Prefill { host, port, user } => {
                // Never match an external link to saved credentials or a startup action.
                p.editor.install(None, cx);
                for (field, value) in [
                    (&p.editor.host, host),
                    (&p.editor.port, port.to_string()),
                    (&p.editor.user, user),
                ] {
                    field.update(cx, |f, cx| f.set(&value, cx));
                }
                p.editor.external = true;
                p.editor.host.read(cx).clone_focus().focus(w, cx);
            }
        }
    }

    pub(super) fn save_profile(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.profiles.busy || self.profiles.pending.is_some() {
            return;
        }
        match self.profiles.editor.profile(cx) {
            Ok(profile) => self.sync_profiles(Some(Change::Save(profile)), window, cx),
            Err(issue) => self.profiles.report(issue, window, cx),
        }
        cx.notify();
    }

    pub(super) fn sync_profiles(
        &mut self,
        change: Option<Change>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(directory) = self.directory.clone() else {
            self.profiles.load_error = Some(i18n::t("找不到用户配置目录").to_string());
            return;
        };
        let p = &mut self.profiles;
        if p.busy || (change.is_some() && p.load_error.is_some()) {
            return;
        }
        p.busy = true;
        p.clear_feedback();
        let original = p.book.clone();
        let id = p.editor.id;
        let reload = change.is_none();
        let production_revision = reload.then(|| Self::production_revision(cx));
        let bulk = matches!(
            change,
            Some(
                Change::Network(_) | Change::Batch(_) | Change::Move { .. } | Change::Details(_, _)
            )
        );
        let delete = matches!(change, Some(Change::Delete(_)));
        let replace_editor = reload && (original.get(id).is_some() || p.modified(cx));
        let load_filter = reload && p.initial_filter.is_none();
        let job = self.runtime.spawn_blocking(move || {
            let safe = crate::launch::safe_mode();
            let filter = load_filter.then(|| if safe {ListState::default()} else {ListState::load(&directory).unwrap_or_default()});
            (
                filter,
                (load_filter && !safe).then(|| nexterm_session::settings::Store::<Recent>::load(&directory)),
                (reload && !safe).then(|| nexterm_session::settings::Store::<nexterm_session::settings::Preferences>::load(&directory)),
                reload.then(|| nexterm_session::settings::Store::<crate::workspace::layout::Layouts>::load(&directory)),
                match change {
                    None => ProfileBook::load(&directory),
                    Some(edit) => original.commit(&directory, edit),
                },
            )
        });
        cx.spawn_in(window, async move |view, cx| {
            let (filter, recent, preferences, layouts, result) = job
                .await
                .context(i18n::t("配置任务未完成"))
                .unwrap_or_else(|err| (None, None, None, None, Err(err)));
            let _ = view.update_in(cx, |ui, window, cx| {
                if let Some(Ok(history)) = recent
                    && !cx.has_global::<Recent>()
                {
                    cx.set_global(history.data);
                }
                if let Some(result) = layouts {
                    match result {
                        Ok(store) => {
                            ui.layouts = store;
                            ui.layout_error = None;
                            ui.track_layout(window, cx);
                        }
                        Err(err) => {
                            nexterm_session::recovery::record(
                                nexterm_session::recovery::Code::LayoutUnavailable,
                            );
                            ui.layout_error = Some(err.to_string());
                        }
                    }
                }
                if let Some(result) = preferences {
                    match result {
                        Ok(store) => {
                            ui.preferences = store;
                            ui.preference_error = None;
                            ui.apply_preferences(cx);
                        }
                        Err(err) => {
                            nexterm_session::recovery::record(
                                nexterm_session::recovery::Code::PreferencesUnavailable,
                            );
                            ui.preference_error = Some(err.to_string());
                        }
                    }
                }
                let loaded = result.is_ok();
                let p = &mut ui.profiles;
                p.busy = false;
                if let Some(state) = filter {
                    if p.search.read(cx).text().is_empty() {
                        p.search.update(cx, |f, cx| f.set(&state.query, cx));
                    }
                    p.collapsed = state.collapsed.iter().cloned().collect();
                    p.initial_filter = Some(state);
                }
                match result {
                    Ok(book) => {
                        p.load_error = None;
                        p.book = book;
                        p.selected.retain(|id| p.book.get(*id).is_some());
                        p.highlighted = None;
                        if delete {
                            p.editor.install(None, cx);
                            p.notice = Some(i18n::t("会话已删除").into());
                            if ui.in_profiles() {
                                ui.focus_editor(window, cx);
                            }
                        } else if bulk {
                            if let Some(profile) = p.book.get(id) {
                                p.editor.install(Some(profile), cx);
                            }
                            p.selected.clear();
                            p.notice = Some(i18n::t("会话设置已保存").into());
                        } else if reload {
                            if replace_editor {
                                p.editor.install(p.book.get(id), cx);
                            }
                        } else if let Some(saved) = p.book.get(id) {
                            // Saving metadata must not consume an in-progress login password.
                            if p.editor.name.read(cx).text().trim().is_empty() {
                                p.editor.name.update(cx, |f, cx| f.set(&saved.name, cx));
                            }
                            p.collapsed.retain(|group| {
                                &saved.group != group
                                    && !saved.group.starts_with(&format!("{group}/"))
                            });
                            if p.book
                                .filtered(p.search.read(cx).text())
                                .iter()
                                .all(|entry| entry.id != id)
                            {
                                p.clear_search(cx);
                            }
                            if let Some(index) = p.rows(cx).1.iter().position(
                                |row| matches!(row, ProfileRow::Entry(item) if *item == id),
                            ) {
                                p.reveal_result(index);
                            }
                            p.editor.external = false;
                            p.notice = Some(i18n::t("会话已保存").into());
                        }
                    }
                    Err(err) if reload => {
                        nexterm_session::recovery::record(
                            nexterm_session::recovery::Code::ProfilesUnavailable,
                        );
                        p.load_error = Some(format!("{err:#}"));
                    }
                    Err(err) => p.error = Some(Issue::general(format!("{err:#}"))),
                }
                if loaded {
                    ui.publish_production(production_revision, cx);
                    ui.mark_production(cx);
                }
                if load_filter && ui.primary && crate::launch::safe_mode() {
                    ui.launch = None;
                    ui.open_recovery(window, cx);
                } else if load_filter && let Some(request) = ui.launch.take() {
                    ui.receive_launch(request, window, cx);
                } else if load_filter && let Some(layout) = ui.take_pending_layout() {
                    ui.restore_layout(layout, window, cx);
                } else if load_filter
                    && ui.primary
                    && ui.layouts.data.restore_on_start
                    && ui.tabs.is_empty()
                    && ui.profiles.load_error.is_none()
                    && let Some(layout) = ui.layouts.data.last.clone()
                {
                    ui.restore_layout(layout, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn choose_identity(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked()
            || !self.in_profiles()
            || self.profiles.busy
            || self.profiles.choosing_identity
            || self.profiles.pending.is_some()
            || self.profiles.editor.method != Method::Key
        {
            return;
        }
        let Some(epoch) = lock::unlocked_epoch(cx) else {
            return;
        };
        #[cfg(feature = "ui-smoke")]
        if let Some(pick) = self.profiles.test_identity.take() {
            self.wait_for_identity(window, cx, epoch, async move {
                pick.await.context("test key picker closed")
            });
            return;
        }
        let pick = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(i18n::t("选择私钥").into()),
        });
        self.wait_for_identity(window, cx, epoch, async move {
            Ok(pick
                .await
                .context(i18n::t("未能打开选择器"))??
                .and_then(|paths| paths.into_iter().next()))
        });
    }

    fn wait_for_identity(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        epoch: u64,
        pick: impl Future<Output = Result<Option<PathBuf>>> + 'static,
    ) {
        let id = self.profiles.editor.id;
        let generation = self.navigation_id;
        let focus = self.profiles.controls.handle(Area::Identity).clone();
        focus.focus(window, cx);
        self.profiles.choosing_identity = true;
        cx.spawn_in(window, async move |this, cx| {
            let result = pick.await;
            let _ = this.update_in(cx, |ui, w, cx| {
                ui.profiles.choosing_identity = false;
                if ui.navigation_id != generation
                    || ui.blocked()
                    || lock::unlocked_epoch(cx) != Some(epoch)
                    || !ui.in_profiles()
                    || ui.profiles.pending.is_some()
                    || ui.profiles.busy
                    || ui.profiles.editor.id != id
                    || ui.profiles.editor.method != Method::Key
                {
                    return;
                }
                // A native dialog can take keyboard focus. Restore the trigger
                // on cancel too, but never displace a different focused field.
                if w.focused(cx).is_none() {
                    focus.focus(w, cx);
                }
                match result {
                    Ok(Some(path)) => {
                        ui.profiles.editor.identity = Some(path);
                        ui.profiles.reveal(Slot::Identity);
                        ui.profiles
                            .editor
                            .clear_secret(Some("私钥文件已更改，口令已清空"), cx);
                        ui.profiles.clear_feedback();
                    }
                    Err(err) => ui.profiles.error = Some(Issue::at(Slot::Identity, err)),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Method, Profile, ProfileId, Slot, invalid_field};

    #[test]
    fn show_the_first_validation_issue_without_parsing_error_messages() {
        let mut form = Profile {
            id: ProfileId::new_v4(),
            name: "dev".into(),
            group: "east".into(),
            host: "server:22".into(),
            port: 0,
            user: String::new(),
            auth: Method::Key,
            key_path: None,
        };
        let error = |p: &Profile| {
            assert!(p.validate().is_err());
            invalid_field(p)
        };
        assert_eq!(error(&form), Slot::Host);
        form.host = "2001:db8::1".into();
        assert_eq!(error(&form), Slot::Port);
        form.port = 22;
        assert_eq!(error(&form), Slot::User);
        form.user = "dev".into();
        form.group = "ops\u{7}".into();
        assert_eq!(error(&form), Slot::Group);
        form.group.clear();
        assert_eq!(error(&form), Slot::Identity);
    }
}
