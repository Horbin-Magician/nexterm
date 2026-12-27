//! Local command palette. A live terminal is identified by both the pane id
//! and the connection generation. Form keystrokes never enter a PTY.
mod dispatch;
mod options;
mod view;
use super::{Pane, Tool, Workspace};
use crate::{
    field::{Edited, Field},
    profiles::Navigation,
    tab::{Phase, Tab, TabId},
    ui::*,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use nexterm_session::{
    Mode,
    commands::{Expansion, Launch, Library, Snippet, Template},
    profile::{Profile, ProfileId},
    settings::Store,
};
use zeroize::Zeroizing;

type F = Entity<Field>;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Search,
    Write,
    Values,
    Preview,
    Production,
    Targets,
    History,
    Startup,
    Enable,
    Log,
    Remove,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Delivery {
    Insert,
    Execute,
    Broadcast,
    Startup,
}
#[derive(Clone)]
enum Choice {
    New,
    Hide,
    Exit,
    Recovery,
    Updates,
    Language,
    Backup,
    Operations,
    Shortcuts,
    Log,
    History,
    Startup,
    Targets,
    Profiles,
    Files,
    Toolbar,
    Layout,
    Network,
    Settings,
    Local,
    Queue,
    Profile(ProfileId),
    Snippet(ProfileId),
    Pane(TabId),
    Recall(std::rc::Weak<Zeroizing<String>>),
}
struct Suggestion {
    choice: Choice,
    kind: &'static str,
    title: String,
    extra: String,
}
impl Suggestion {
    fn matches(&self, q: &str) -> bool {
        q.is_empty()
            || [self.title.as_str(), self.extra.as_str(), self.kind]
                .iter()
                .any(|s| s.to_lowercase().contains(q))
    }
}
#[derive(Clone)]
struct Target {
    id: TabId,
    generation: u64,
    label: String,
    production: bool,
    mode: Mode,
    accepts_posix: bool,
}
impl Target {
    fn current(t: &Tab) -> Option<Self> {
        let frame = t.frame.as_ref()?;
        (t.phase == Phase::Live
            && !t.blocked()
            && t.session.is_some()
            && !frame.mode.alternate
            && t.challenge.is_none()
            && t.pending_host.is_none())
        .then(|| Self {
            id: t.id,
            generation: t.generation,
            mode: frame.mode,
            // The active shell of an SSH or WSL session is not known in
            // advance. For local programs reject incompatible executables
            // even if the Bash / zsh switch was left on.
            accepts_posix: t.local.as_ref().is_none_or(|shell| {
                shell.program.distribution.is_some()
                    || shell.program.path.file_stem().is_some_and(|exe| {
                        exe.eq_ignore_ascii_case("bash") || exe.eq_ignore_ascii_case("zsh")
                    })
            }),
            production: t.production,
            label: format!(
                "#{}   {}   {}",
                t.id.0,
                t.target.profile.name,
                endpoint::full(&t.target.profile)
            ),
        })
    }
    fn valid(&self, t: &Tab) -> bool {
        Self::current(t).is_some_and(|now| {
            now.id == self.id
                && now.generation == self.generation
                && now.production == self.production
                && now.mode.same_paste_mode(self.mode)
        })
    }
}
struct Startup {
    profile: Profile,
    cwd: F,
    environment: F,
    command: F,
    review: Option<Launch>,
}
struct LogForm {
    dir: F,
    mib: F,
    days: F,
    time: bool,
}
pub(in crate::workspace) struct Editor {
    page: Page,
    search: F,
    cursor: usize,
    offset: UniformListScrollHandle,
    rows: Vec<Suggestion>,
    library: Store<Library>,
    name: F,
    group: F,
    body: F,
    id: Option<ProfileId>,
    favorite: bool,
    posix: bool,
    targets: Vec<Target>,
    sending: Delivery,
    arguments: Vec<(nexterm_session::commands::Parameter, F)>,
    expanded: Option<Expansion>,
    startup: Option<Startup>,
    log: Option<LogForm>,
    note: Option<String>,
    original: Option<Target>,
    broadcast: bool,
}
fn field(cx: &mut App, i: isize, hint: &'static str, value: &str) -> F {
    Field::new(cx, i, hint, value, false)
}
fn string(f: &F, cx: &App) -> String {
    f.read(cx).text().to_owned()
}
fn focus(f: &F, w: &mut Window, cx: &mut App) {
    f.read(cx).clone_focus().focus(w, cx);
}
impl Editor {
    fn new(d: &Workspace, cx: &mut App) -> Self {
        let library = d
            .directory
            .as_deref()
            .context(i18n::t("配置目录不可用"))
            .and_then(Store::<Library>::load);
        let note = library.as_ref().err().map(ToString::to_string);
        let original = d
            .active(cx)
            .filter(|_| d.pane == Pane::Terminal)
            .and_then(|t| Target::current(t.read(cx)));
        let posix = d
            .active(cx)
            .is_some_and(|t| t.read(cx).integration.is_some() && t.read(cx).signal.is_some());
        Self {
            page: Page::Search,
            search: Field::search(cx, "搜索操作、会话、片段"),
            cursor: 0,
            offset: Default::default(),
            rows: vec![],
            library: library.unwrap_or_default(),
            name: field(cx, 1, i18n::t("片段名称"), ""),
            group: field(cx, 2, i18n::t("分组"), ""),
            body: Field::multiline(cx, 3, ""),
            id: None,
            favorite: false,
            posix,
            targets: vec![],
            sending: Delivery::Insert,
            arguments: vec![],
            expanded: None,
            startup: None,
            log: None,
            note,
            original,
            broadcast: false,
        }
    }
    fn suggestions(&mut self, d: &Workspace, cx: &App) {
        let query = self.search.read(cx).text().trim().to_lowercase();
        let mut rows = vec![];
        if self.page == Page::History {
            if let Some(target) = self.original.as_ref()
                && let Some(tab) = d.tab(target.id, cx)
                && tab.read(cx).generation == target.generation
                && let Some(history) = &tab.read(cx).history
            {
                for body in history {
                    if query.is_empty() || body.to_lowercase().contains(&query) {
                        rows.push(Suggestion {
                            choice: Choice::Recall(std::rc::Rc::downgrade(body)),
                            kind: i18n::t("面板"),
                            title: body
                                .lines()
                                .next()
                                .unwrap_or_default()
                                .chars()
                                .take(180)
                                .collect(),
                            extra: if body.contains('\n') {
                                i18n::t("多行").into()
                            } else {
                                String::new()
                            },
                        });
                    }
                }
            }
            self.rows = rows;
            self.cursor = 0;
            self.offset = Default::default();
            return;
        }
        let mut add = |choice, kind, title: String, extra: String| {
            let item = Suggestion {
                choice,
                kind,
                title,
                extra,
            };
            if item.matches(&query) {
                rows.push(item);
            }
        };
        for (choice, text, keys) in [
            (
                Choice::New,
                i18n::t("新建命令或脚本"),
                i18n::t("插入 · 模板"),
            ),
            (
                Choice::Targets,
                i18n::t("选择广播目标"),
                i18n::t("逐次确认发送"),
            ),
            (
                Choice::History,
                i18n::t("本窗格命令历史"),
                i18n::t("仅主动执行的命令"),
            ),
            (
                Choice::Log,
                i18n::t("终端输出日志"),
                i18n::t("记录 / 暂停 / 定位"),
            ),
            (
                Choice::Startup,
                i18n::t("登录动作"),
                i18n::t("目录与环境变量"),
            ),
            (
                Choice::Operations,
                i18n::t("运维中心"),
                i18n::t("监控 进程 隧道 批量执行 审计"),
            ),
            (Choice::Files, i18n::t("双栏文件管理"), ""),
            (Choice::Toolbar, i18n::t("聚焦工作区工具栏"), ""),
            (Choice::Local, i18n::t("本地 Shell"), ""),
            (Choice::Network, i18n::t("连接与安全"), ""),
            (Choice::Layout, i18n::t("窗口与分屏"), ""),
            (Choice::Queue, i18n::t("传输队列"), ""),
            (Choice::Profiles, i18n::t("会话管理"), ""),
            (
                Choice::Shortcuts,
                i18n::t("自定义快捷键"),
                i18n::t("冲突检测 · 还原"),
            ),
            (Choice::Settings, i18n::t("终端设置"), ","),
            (
                Choice::Recovery,
                i18n::t("恢复与诊断"),
                i18n::t("安全启动 · 离线布局 · 诊断报告"),
            ),
            (
                Choice::Updates,
                i18n::t("检查更新"),
                i18n::t("GitHub Releases · 新版本 · 推迟安装"),
            ),
            (
                Choice::Hide,
                i18n::t("隐藏窗口"),
                i18n::t("保持连接 · 托盘 · 菜单栏"),
            ),
            (
                Choice::Exit,
                i18n::t("退出 Nexterm"),
                i18n::t("关闭窗口与会话"),
            ),
            (Choice::Language, "语言 / Language", "简体中文 English"),
            (
                Choice::Backup,
                i18n::t("备份与恢复"),
                i18n::t("加密导出 · 导入 · 本机回退"),
            ),
        ] {
            if matches!(choice, Choice::Hide)
                && !crate::desktop::available(cx)
                && !cfg!(target_os = "macos")
            {
                continue;
            }
            if matches!(choice, Choice::Toolbar)
                && (d.pane != Pane::Terminal
                    || !d.active(cx).is_some_and(|tab| {
                        let t = tab.read(cx);
                        t.can_focus_tools()
                            && (t.files.hidden || t.files.editor_focus(cx).is_none())
                    }))
            {
                continue;
            }
            if self.original.is_none()
                && matches!(choice, Choice::History | Choice::Log | Choice::Files)
            {
                continue;
            }
            if d.tabs.is_empty() && matches!(choice, Choice::Queue | Choice::Targets) {
                continue;
            }
            let action = match choice {
                Choice::Files => Some("files"),
                Choice::Network => Some("connections"),
                Choice::Local => Some("local"),
                Choice::Queue => Some("queue"),
                Choice::Profiles => Some("organize"),
                Choice::Layout => Some("layout"),
                _ => None,
            };
            let hint = action
                .map(|key| crate::workspace::bindings::label(key, cx))
                .unwrap_or_else(|| keys.to_owned());
            add(choice, i18n::t("操作"), text.into(), hint);
        }
        for s in &self.library.data.snippets {
            let matched = s.body.to_lowercase().contains(&query);
            let item = Suggestion {
                choice: Choice::Snippet(s.id),
                kind: if s.favorite {
                    i18n::t("收藏")
                } else {
                    i18n::t("片段")
                },
                title: s.name.clone(),
                extra: s.group.clone(),
            };
            if matched || item.matches(&query) {
                rows.push(item);
            }
        }
        for t in &d.tabs {
            let t = t.read(cx);
            let item = Suggestion {
                choice: Choice::Pane(t.id),
                kind: i18n::t("窗格"),
                title: format!(
                    "#{}   {}{}",
                    t.id.0,
                    if t.production {
                        i18n::t("生产   ")
                    } else {
                        ""
                    },
                    t.target.profile.name
                ),
                extra: endpoint::full(&t.target.profile),
            };
            if item.matches(&query) {
                rows.push(item);
            }
        }
        for p in d.profiles.book.entries() {
            let detail = d.profiles.book.details(p.id);
            let item = Suggestion {
                choice: Choice::Profile(p.id),
                kind: i18n::t("会话"),
                title: format!(
                    "{}{}",
                    if d.profiles.is_production(p.id, cx) {
                        i18n::t("生产   ")
                    } else {
                        ""
                    },
                    p.name
                ),
                extra: format!("{}   {}", p.group, endpoint::full(p)),
            };
            if item.matches(&query)
                || detail
                    .tags
                    .iter()
                    .any(|t| t.to_lowercase().contains(&query))
                || detail.notes.to_lowercase().contains(&query)
            {
                rows.push(item);
            }
        }
        self.rows = rows;
        self.cursor = 0;
        self.offset = Default::default();
    }
    fn load(&mut self, source: Option<&Snippet>, value: &str, w: &mut Window, cx: &mut App) {
        let (id, name, group, body, favorite) = match source {
            Some(v) => (
                Some(v.id),
                v.name.as_str(),
                v.group.as_str(),
                v.body.as_str(),
                v.favorite,
            ),
            None => (None, "", "", value, false),
        };
        self.id = id;
        self.favorite = favorite;
        self.name.update(cx, |f, cx| f.set(name, cx));
        self.group.update(cx, |f, cx| f.set(group, cx));
        self.body.update(cx, |f, cx| f.set(body, cx));
        self.expanded = None;
        self.arguments.clear();
        self.note = None;
        self.page = Page::Write;
        focus(&self.body, w, cx);
    }
}

impl Workspace {
    pub(crate) fn command_button(&self, focused: bool, cx: &Context<Self>) -> Stateful<Div> {
        Button::icon(
            if self.in_profiles() {
                "profile-palette"
            } else {
                "tab-palette"
            },
            "palette",
        )
        .focused(focused)
        .on_click(cx.listener(|d, _, w, cx| d.open_commands(w, cx)))
        .tooltip(hint(i18n::fmt!(
            "命令面板   {}",
            "Command palette   {}",
            crate::workspace::bindings::label("palette", cx)
        )))
    }
    #[cfg(feature = "ui-smoke")]
    pub(crate) fn palette_status(&self) -> (bool, bool, bool) {
        self.editor().map_or((false, false, false), |e| {
            (true, e.broadcast, e.page == Page::Production)
        })
    }
    #[cfg(feature = "ui-smoke")]
    pub(crate) fn palette_text(&self, cx: &App) -> Option<String> {
        let e = self.editor()?;
        match e.page {
            Page::Write => Some(string(&e.body, cx)),
            Page::Preview => e.expanded.as_ref().map(|v| v.preview.clone()),
            _ => None,
        }
    }
    fn editor(&self) -> Option<&Editor> {
        if let Some(Tool::Commands(e)) = &self.tool {
            Some(e)
        } else {
            None
        }
    }
    fn palette(&mut self) -> Option<&mut Editor> {
        if let Some(Tool::Commands(e)) = &mut self.tool {
            Some(e)
        } else {
            None
        }
    }
    pub(crate) fn open_commands(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() || self.profiles.busy || self.profiles.pending.is_some() {
            return;
        }
        let mut editor = Editor::new(self, cx);
        editor.suggestions(self, cx);
        let focus = editor.search.read(cx).clone_focus();
        cx.subscribe(&editor.search, |d, _, _: &Edited, cx| {
            d.refresh_suggestions(cx)
        })
        .detach();
        self.open_tool(Tool::Commands(Box::new(editor)), Some(focus), w, cx);
    }
    fn refresh_suggestions(&mut self, cx: &mut Context<Self>) {
        if let Some(Tool::Commands(mut e)) = self.tool.take_if(|t| matches!(t, Tool::Commands(_))) {
            e.suggestions(self, cx);
            self.tool = Some(Tool::Commands(e));
            cx.notify();
        }
    }
    fn choose(&mut self, choice: Choice, w: &mut Window, cx: &mut Context<Self>) {
        self.tool_error = None;
        let Some(e) = self.palette() else { return };
        match choice {
            Choice::New => e.load(None, "", w, cx),
            Choice::Recall(weak) => {
                // A delayed acknowledgement can prepend a command between
                // paint and click. Never look up by a moving row index.
                if let Some(value) = weak.upgrade() {
                    e.load(None, &value, w, cx);
                    e.rows.clear();
                } else {
                    self.refresh_suggestions(cx);
                }
            }
            Choice::Snippet(id) => {
                let saved = e.library.data.snippets.iter().find(|s| s.id == id).cloned();
                e.load(saved.as_ref(), "", w, cx);
            }
            Choice::Targets => {
                e.targets.clear();
                e.broadcast = true;
                e.page = Page::Targets;
                self.tool_focus.focus(w, cx);
            }
            Choice::Startup => self.configure_login(w, cx),
            Choice::Log => self.log_options(w, cx),
            Choice::History => {
                e.page = Page::History;
                e.search.update(cx, |f, cx| {
                    f.set_hint(i18n::t("搜索当前窗格的命令历史"), cx);
                    f.set("", cx);
                });
                focus(&e.search, w, cx);
                self.refresh_suggestions(cx);
            }
            _ => {
                self.close_tool(w, cx);
                match choice {
                    Choice::Pane(id) => self.select_tab(id, w, cx),
                    Choice::Profile(id) => {
                        self.show_profiles(w, cx);
                        self.navigate(Navigation::Select(id), w, cx);
                    }
                    Choice::Profiles => {
                        self.show_profiles(w, cx);
                        self.open_organize(w, cx);
                    }
                    Choice::Network => self.open_network(w, cx),
                    Choice::Local => self.open_local(w, cx),
                    Choice::Operations => self.open_ops(w, cx),
                    Choice::Files => self.open_manager(w, cx),
                    Choice::Toolbar => self.focus_workspace_tools(w, cx),
                    Choice::Layout => self.open_layout_tools(w, cx),
                    Choice::Queue => self.toggle_queue(w, cx),
                    Choice::Shortcuts => self.open_bindings(w, cx),
                    Choice::Settings => self.open_settings(w, cx),
                    Choice::Recovery => self.open_recovery(w, cx),
                    Choice::Updates => self.open_updates(w, cx),
                    Choice::Hide => crate::desktop::request(crate::desktop::Command::Hide, cx),
                    Choice::Exit => crate::desktop::request(crate::desktop::Command::Quit, cx),
                    Choice::Language => self.open_language(w, cx),
                    Choice::Backup => self.open_backup(w, cx),
                    _ => {}
                }
            }
        }
        cx.notify();
    }
    fn command_back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.tool_error = None;
        let Some(e) = self.palette() else { return };
        e.note = None;
        match e.page {
            Page::Search => {
                self.close_tool(w, cx);
                return;
            }
            Page::Production => {
                e.page = Page::Preview;
            }
            Page::Enable => {
                e.page = Page::Startup;
            }
            Page::Preview if e.sending == Delivery::Startup => {
                self.close_tool(w, cx);
                return;
            }
            Page::Preview | Page::Values | Page::Remove => {
                e.page = Page::Write;
                e.arguments.clear();
                e.expanded = None;
                focus(&e.body, w, cx);
            }
            Page::Write if e.broadcast => {
                e.page = Page::Targets;
            }
            _ => {
                e.targets.clear();
                e.broadcast = false;
                e.page = Page::Search;
                e.search.update(cx, |f, cx| {
                    f.set_hint(i18n::t("搜索操作、会话、片段"), cx);
                    f.set("", cx);
                });
                e.log = None;
                e.startup = None;
                focus(&e.search, w, cx);
                self.refresh_suggestions(cx);
            }
        }
        cx.notify();
    }
    pub(in crate::workspace) fn command_key(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = event.keystroke.key.as_str();
        let mods = event.keystroke.modifiers;
        if self.tool_busy || event.prefer_character_input {
            return false;
        }
        let Some(e) = self.palette() else {
            return false;
        };
        if key == "escape" {
            if !event.is_held {
                self.command_back(w, cx);
            }
            return true;
        }
        if matches!(e.page, Page::Search | Page::History)
            && !e.search.read(cx).composing()
            && !Button::has_focus(w, cx)
        {
            match key {
                "up" | "down" if !e.rows.is_empty() => {
                    e.cursor = if key == "up" {
                        e.cursor.checked_sub(1).unwrap_or(e.rows.len() - 1)
                    } else {
                        (e.cursor + 1) % e.rows.len()
                    };
                    e.offset.scroll_to_item(e.cursor, ScrollStrategy::Center);
                    cx.notify();
                    return true;
                }
                "enter" if !event.is_held => {
                    if let Some(row) = e.rows.get(e.cursor) {
                        let choice = row.choice.clone();
                        self.choose(choice, w, cx);
                    }
                    return true;
                }
                _ => {}
            }
        }
        if (mods.control || mods.platform) && !event.is_held {
            match (e.page, key) {
                (Page::Write, "s") => self.save_snippet(false, w, cx),
                (Page::Write, "enter") => {
                    let kind = if e.broadcast {
                        Delivery::Broadcast
                    } else {
                        Delivery::Insert
                    };
                    self.prepare_command(kind, w, cx);
                }
                (Page::Values, "enter") => self.expand_values(w, cx),
                (Page::Targets, "enter") => self.broadcast_write(w, cx),
                (Page::Preview | Page::Production, "enter") => self.deliver(w, cx),
                _ => return false,
            }
            return true;
        }
        false
    }
}
