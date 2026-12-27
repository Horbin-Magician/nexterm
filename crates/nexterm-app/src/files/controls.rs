//! Explicit local navigation. The terminal retains Tab, function keys and
//! arrows until the user selects the toolbar in a menu or visits a queue job.
use super::{
    Detail, Explorer, JobId, Stage, Status,
    editor::Edit,
    navigation::{Route, parent},
    transfer::{destination, remote_dir},
};
use crate::tab::{Page, Phase, Tab};
use gpui::{prelude::*, *};
use nexterm_session::{Collision, EntryKind, Operation, remote_child};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tool {
    Endpoint,
    Toggle,
    Reconnect,
    Disconnect,
    Upload,
    Checked,
    Back,
    Forward,
    Parent,
    Home,
    Refresh,
    EditPath,
    Directory,
    BrowseError,
    RetryBrowse,
    DismissError,
    Entry(usize),
    Inspect,
    Pause,
    Resume,
    Cancel,
    Dismiss,
    CopyDestination,
    CopyCleanup,
    Locate,
    Resolve,
    Rename,
    KeepBoth,
    Retry,
    Reveal,
}

use Tool::*;

const HEADER: &[Tool] = &[Endpoint, Toggle, Reconnect, Disconnect];
const NAV: &[Tool] = &[
    Upload,
    Checked,
    Back,
    Forward,
    Parent,
    Home,
    Refresh,
    EditPath,
    Directory,
    BrowseError,
    RetryBrowse,
    DismissError,
];
const CARD: &[Tool] = &[
    Inspect,
    Pause,
    Resume,
    Cancel,
    Dismiss,
    CopyDestination,
    CopyCleanup,
    Locate,
    Resolve,
    Rename,
    KeepBoth,
    Retry,
    Reveal,
];

#[derive(Clone, Copy, PartialEq, Eq)]
struct Target {
    tool: Tool,
    generation: u64,
    directory: Option<u64>,
    // Never turn a read-only click into a download when availability changes.
    entry_action: Option<EntryKind>,
    job: Option<JobId>,
    observation: Option<bool>,
}

pub(super) struct Controls {
    current: Target,
    pressed: Option<Target>,
}

impl Explorer {
    pub(crate) fn navigating(&self) -> bool {
        self.controls.is_some()
    }
    pub(crate) fn leave_tools(&mut self) {
        self.controls = None;
    }
    pub(crate) fn disarm(&mut self) {
        if let Some(control) = &mut self.controls {
            control.pressed = None;
        }
    }

    pub(crate) fn tool_focused(&self, tool: Tool) -> bool {
        !self.in_dialog()
            && self
                .controls
                .as_ref()
                .is_some_and(|keys| keys.current.tool == tool)
    }

    fn front_id(&self) -> Option<JobId> {
        self.active
            .as_ref()
            .map(|job| job.id)
            .or_else(|| self.report.as_ref().map(|report| report.id))
    }

    fn route(&self, tool: Tool) -> Option<Route> {
        match tool {
            Back => self.history.offset(-1),
            Forward => self.history.offset(1),
            Parent if !matches!(self.path(), "." | "/") => Some(Route::visit(parent(self.path()))),
            Home => Some(Route::visit(".")),
            Refresh => Some(Route::visit(self.path())),
            RetryBrowse => self.history.failed.clone(),
            _ => None,
        }
    }

    pub(super) fn resolve_label(&self) -> &'static str {
        match &self.report {
            Some(r) if r.status == Status::Paused => i18n::t("放弃续传"),
            Some(r) if r.status == Status::Review && self.observed_target().is_none() => {
                i18n::t("放弃任务")
            }
            Some(r) if r.status == Status::Review || r.cleanup.is_some() => i18n::t("已核对"),
            _ => i18n::t("跳过"),
        }
    }

    pub(crate) fn tool_hint(&self) -> Option<String> {
        let target = self.controls.as_ref()?.current;
        let label = match target.tool {
            Endpoint => i18n::t("连接详情"),
            Toggle if self.hidden => i18n::t("显示文件"),
            Toggle => i18n::t("收起文件"),
            Reconnect => i18n::t("重连"),
            Disconnect => i18n::t("断开"),
            Upload if self.busy() => i18n::t("加入队列"),
            Upload => i18n::t("上传"),
            Checked => i18n::t("可续传模式"),
            Back => i18n::t("后退"),
            Forward => i18n::t("前进"),
            Parent => i18n::t("上一级"),
            Home => i18n::t("主目录"),
            Refresh => i18n::t("刷新"),
            EditPath => i18n::t("编辑路径"),
            Directory => i18n::t("目录详情"),
            BrowseError => i18n::t("错误详情"),
            RetryBrowse => i18n::t("重试目录"),
            DismissError => i18n::t("关闭错误"),
            Entry(_) => {
                let action = match target.entry_action {
                    Some(EntryKind::Folder) => i18n::t("Enter 打开    → 详情"),
                    Some(EntryKind::File) => i18n::t("Enter 下载    → 详情"),
                    _ => i18n::t("Enter 查看详情"),
                };
                return Some(i18n::fmt!(
                    "↑ ↓ 选择条目    {action}    Tab 切组    Esc 返回终端",
                    "↑ ↓ Select    {action}    Tab Next group    Esc Terminal"
                ));
            }
            Inspect => i18n::t("传输详情"),
            Pause => i18n::t("暂停"),
            Resume => i18n::t("校验并续传"),
            Cancel => i18n::t("取消传输"),
            Dismiss => i18n::t("关闭提示"),
            CopyDestination => i18n::t("复制目标"),
            CopyCleanup => i18n::t("复制临时路径"),
            Locate if self.report.as_ref().is_some_and(|r| r.needs_decision()) => {
                i18n::t("刷新核对")
            }
            Locate => i18n::t("查看目录"),
            Resolve => self.resolve_label(),
            Rename => i18n::t("另存为"),
            KeepBoth => i18n::t("保留两份"),
            Retry => i18n::t("重试"),
            Reveal => i18n::t("在文件夹中显示"),
        };
        Some(i18n::fmt!(
            "{label}    ← → 选择    Tab 切组    空格 执行    Esc 返回终端",
            "{label}    ← → Select    Tab Next group    Space Activate    Esc Terminal"
        ))
    }
}

impl Tab {
    pub(crate) fn has_files_toggle(&self) -> bool {
        if self.local.is_some() {
            return false;
        }
        self.phase == Phase::Live
            || (self.phase == Phase::Closed
                && (self.files.directory.is_some() || self.files.report.is_some()))
    }

    // The view and both input methods share the same eligibility checks.
    pub(super) fn tool_enabled(&self, tool: Tool) -> bool {
        let f = &self.files;
        if f.hidden && !HEADER.contains(&tool) {
            return false;
        }
        match tool {
            Endpoint => true,
            Toggle => self.has_files_toggle(),
            Reconnect => matches!(self.phase, Phase::Live | Phase::Closed),
            Disconnect => self.phase != Phase::Closed,
            Checked => self.browse_available() && !f.busy() && !f.needs_decision(),
            Upload => self.files_available() && f.directory.is_some(),
            Back | Forward | Parent | Home | Refresh | RetryBrowse => {
                self.browse_available() && f.route(tool).is_some()
            }
            EditPath => self.browse_available(),
            Directory => {
                f.directory.is_some()
                    && f.editor.as_ref().is_none_or(|edit| edit.kind != Edit::Path)
            }
            BrowseError | DismissError => f.error.is_some(),
            Entry(i) => f.directory.as_ref().is_some_and(|d| i < d.entries.len()),
            Inspect => f.front_id().is_some(),
            Pause => f.active.as_ref().is_some_and(|j| {
                j.ticket.resumable() && j.stage() == Stage::Running && !j.ticket.pausing()
            }),
            Resume => {
                self.browse_available()
                    && f.report
                        .as_ref()
                        .is_some_and(|r| r.status == Status::Paused)
                    && f.checkpoint.is_some()
            }
            Cancel => f
                .active
                .as_ref()
                .is_some_and(|j| j.stage() == Stage::Running && !j.ticket.pausing()),
            _ => {
                let Some(r) = &f.report else { return false };
                if f.active.is_some() {
                    return false;
                }
                let check = r.status == Status::Review || r.cleanup.is_some();
                let conflict = r.status == Status::Conflict && !check;
                let upload = matches!(r.operation, Operation::Upload { .. });
                match tool {
                    Dismiss => !r.needs_decision(),
                    CopyCleanup => r.cleanup.is_some(),
                    CopyDestination => check,
                    Reveal => !upload && r.status == Status::Success && !check,
                    _ if !self.browse_available()
                        || f.editor.as_ref().is_some_and(|e| e.kind == Edit::Rename) =>
                    {
                        false
                    }
                    Locate => {
                        upload && !conflict && (check || f.path() != remote_dir(&r.operation))
                    }
                    Resolve => check || conflict,
                    Rename | KeepBoth => conflict,
                    Retry => r.can_retry(),
                    _ => false,
                }
            }
        }
    }

    pub(super) fn entry_action(&self, kind: EntryKind) -> Option<EntryKind> {
        match kind {
            EntryKind::Folder if self.browse_available() => Some(kind),
            EntryKind::File if self.files_available() => Some(kind),
            _ => None,
        }
    }

    fn bind_tool(&self, tool: Tool) -> Target {
        let files = &self.files;
        Target {
            tool,
            generation: self.generation,
            directory: match tool {
                Entry(_) | Upload => files.directory.as_ref().map(|dir| dir.id),
                _ if NAV.contains(&tool) => Some(files.history.latest_request),
                _ => None,
            },
            entry_action: if let Entry(i) = tool {
                files
                    .directory
                    .as_ref()
                    .and_then(|d| d.entries.get(i))
                    .and_then(|e| self.entry_action(e.kind))
            } else {
                None
            },
            job: if CARD.contains(&tool) {
                files.front_id()
            } else {
                None
            },
            observation: if tool == Resolve {
                files.observed_target()
            } else {
                None
            },
        }
    }

    fn choose_tool(&mut self, tool: Tool) {
        self.files.controls = Some(Controls {
            current: self.bind_tool(tool),
            pressed: None,
        });
        match tool {
            Entry(index) => self
                .files
                .scroll
                .scroll_to_item(index, ScrollStrategy::Nearest),
            CopyDestination => self.files.review_scroll.scroll_to_top_of_item(0),
            CopyCleanup => self.files.review_scroll.scroll_to_top_of_item(1),
            _ => {}
        }
    }

    pub(crate) fn can_focus_tools(&self) -> bool {
        !self.blocked()
            && self.page == Page::Terminal
            && matches!(self.phase, Phase::Live | Phase::Closed)
            && !self.files.in_dialog()
            && self.pending_host.is_none()
            && !self.surface.has_local_input()
    }

    pub(crate) fn focus_tools(
        &mut self,
        job: Option<JobId>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.foreground
            || !self.can_focus_tools()
            || self.files.editor_focus(cx).is_some_and(|f| f.is_focused(w))
        {
            return;
        }
        self.surface.reset_input();
        let first = if job.is_some() && !self.files.hidden && self.files.front_id() == job {
            Inspect
        } else if job.is_some() && !self.files.hidden && self.tool_enabled(Entry(0)) {
            Entry(0)
        } else {
            Endpoint
        };
        self.choose_tool(first);
        self.focus.focus(w, cx);
        self.terminal_activity(w, cx);
        cx.notify();
    }

    pub(crate) fn exit_tools(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.files.controls.take().is_some() {
            self.terminal_activity(w, cx);
            cx.notify();
        }
    }

    pub(crate) fn reconcile_tools(&mut self) {
        let Some(keys) = &self.files.controls else {
            return;
        };
        if self.page != Page::Terminal || self.phase == Phase::Connecting {
            self.files.leave_tools();
            return;
        }
        let current = keys.current;
        let now = self.bind_tool(current.tool);
        let valid = self.tool_enabled(current.tool);
        if now != current || !valid {
            // A completed transfer can enable download without changing the
            // listing. Disarm a held action, but keep the selected filename.
            self.choose_tool(
                if valid
                    && matches!(current.tool, Entry(_))
                    && now.directory == current.directory
                    && now.generation == current.generation
                {
                    current.tool
                } else if matches!(current.tool, Entry(_)) && self.tool_enabled(Entry(0)) {
                    Entry(0)
                } else if current.job.is_some() && self.tool_enabled(Inspect) {
                    Inspect
                } else {
                    Endpoint
                },
            );
        }
    }

    fn move_tool(&mut self, tool: Tool, key: &str, backwards: bool) {
        if let Entry(i) = tool
            && key != "tab"
        {
            let Some(directory) = &self.files.directory else {
                return;
            };
            let last = directory.entries.len().saturating_sub(1);
            let index = match key {
                "up" => i.saturating_sub(1),
                "down" => (i + 1).min(last),
                "home" => 0,
                "end" => last,
                "pageup" => i.saturating_sub(6),
                "pagedown" => (i + 6).min(last),
                _ => return,
            };
            self.choose_tool(Entry(index));
            return;
        }
        let groups = [HEADER, NAV, &[Entry(0)], CARD];
        let current = if matches!(tool, Entry(_)) {
            2
        } else {
            groups.iter().position(|g| g.contains(&tool)).unwrap_or(0)
        };
        if key == "tab" {
            for step in 1..=groups.len() {
                let index = if backwards {
                    (current + groups.len() - step) % groups.len()
                } else {
                    (current + step) % groups.len()
                };
                if let Some(first) = groups[index].iter().find(|t| self.tool_enabled(**t)) {
                    self.choose_tool(*first);
                    return;
                }
            }
        } else if matches!(key, "left" | "right" | "up" | "down") {
            let group = groups[current];
            let at = group.iter().position(|i| *i == tool).unwrap_or(0);
            for step in 1..=group.len() {
                let index = if matches!(key, "left" | "up") {
                    (at + group.len() - step) % group.len()
                } else {
                    (at + step) % group.len()
                };
                if self.tool_enabled(group[index]) {
                    self.choose_tool(group[index]);
                    return;
                }
            }
        }
    }
}

impl Tab {
    pub(crate) fn tool_down(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(previous) = self.files.controls.as_ref().map(|c| c.current) else {
            return false;
        };
        self.reconcile_tools();
        let blocked = self.blocked();
        let Some(keys) = &mut self.files.controls else {
            return false;
        };
        keys.pressed = None;
        let current = keys.current;
        let m = event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if previous == current
            && !blocked
            && !event.prefer_character_input
            && !m.control
            && !m.alt
            && !m.platform
        {
            match key {
                "escape" => self.exit_tools(w, cx),
                "right" if matches!(current.tool, Entry(_)) && !event.is_held => {
                    if let Entry(index) = current.tool
                        && let Some(id) = current.directory
                    {
                        self.open_detail(Detail::Entry(id, index), w, cx);
                    }
                }
                "left" if matches!(current.tool, Entry(_)) && !event.is_held => {
                    if self.tool_enabled(Parent) {
                        self.run_tool(self.bind_tool(Parent), w, cx)
                    }
                }
                "tab" | "left" | "right" | "up" | "down" | "home" | "end" | "pageup"
                | "pagedown" => self.move_tool(current.tool, key, m.shift),
                "enter" if !event.is_held && !m.shift && matches!(current.tool, Entry(_)) => {
                    self.run_tool(current, w, cx)
                }
                "space" if !event.is_held && !m.shift => keys.pressed = Some(current),
                _ => {}
            }
            cx.notify();
        }
        w.prevent_default();
        cx.stop_propagation();
        true
    }

    pub(crate) fn tool_up(
        &mut self,
        e: &KeyUpEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(control) = &mut self.files.controls else {
            return false;
        };
        if let Some(pressed) = control.pressed.take()
            && pressed == control.current
            && e.keystroke.key == "space"
            && e.keystroke.modifiers == Modifiers::default()
        {
            self.run_tool(pressed, w, cx);
        }
        true
    }

    pub(crate) fn tool_click(
        &self,
        tool: Tool,
        cx: &Context<Self>,
    ) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let target = self.bind_tool(tool);
        cx.listener(move |ui, _, w, cx| ui.run_tool(target, w, cx))
    }

    fn run_tool(&mut self, target: Target, w: &mut Window, cx: &mut Context<Self>) {
        let tool = target.tool;
        if self.blocked()
            || !self.foreground
            || self.page != Page::Terminal
            || (self.pending_host.is_some() && !matches!(tool, Endpoint | Disconnect))
            || self.files.in_dialog()
            || target != self.bind_tool(tool)
            || !self.tool_enabled(tool)
        {
            return;
        }
        match tool {
            Endpoint => self.open_detail(Detail::Connection, w, cx),
            Toggle => self.toggle_files(w, cx),
            Reconnect => self.reconnect(w, cx),
            Disconnect => self.disconnect(w, cx),
            Upload => self.pick_file(None, w, cx),
            Checked => self.files.checked = !self.files.checked,
            Pause => {
                if let Some(job) = &self.files.active {
                    job.ticket.pause();
                }
            }
            Resume => {
                if let Err(e) = self.resume_file() {
                    self.files.error = Some(e.to_string());
                }
            }
            Back | Forward | Parent | Home | Refresh | RetryBrowse => {
                if let Some(route) = self.files.route(tool) {
                    self.browse_route(route);
                }
            }
            EditPath => self.open_editor(Edit::Path, w, cx),
            Directory | BrowseError => {
                self.open_detail(self.files.directory_detail(tool == BrowseError), w, cx)
            }
            DismissError => {
                self.files.error = None;
                self.files.history.failed = None;
            }
            Entry(i) => {
                let Some(dir) = &self.files.directory else {
                    return;
                };
                let Some(entry) = dir.entries.get(i) else {
                    return;
                };
                match target.entry_action {
                    Some(EntryKind::Folder) => {
                        if let Ok(path) = remote_child(&dir.path, &entry.name) {
                            self.list_directory(path);
                        }
                    }
                    Some(EntryKind::File) => self.pick_file(Some(entry.name.clone()), w, cx),
                    _ => self.open_detail(Detail::Entry(dir.id, i), w, cx),
                }
            }
            Inspect => {
                if let Some(id) = target.job {
                    self.open_detail(Detail::Transfer(id), w, cx)
                }
            }
            Cancel => {
                if let Some(id) = target.job {
                    self.files.cancel_job(id);
                }
            }
            Dismiss => self.dismiss_report(),
            Locate => self.locate_upload(),
            Resolve => {
                if let Some(id) = target.job {
                    self.resolve_report(id, target.generation, target.observation, w, cx)
                }
            }
            Rename => self.open_editor(Edit::Rename, w, cx),
            KeepBoth => self.retry_file(Collision::KeepBoth),
            Retry => self.retry_file(Collision::Ask),
            Reveal => {
                if let Some(report) = &self.files.report
                    && let Operation::Download { local, .. } = &report.operation
                {
                    cx.reveal_path(local)
                }
            }
            CopyDestination | CopyCleanup => {
                if let Some(r) = &self.files.report {
                    let value = if tool == CopyDestination {
                        Some(destination(&r.operation))
                    } else {
                        r.cleanup.clone()
                    };
                    if let Some(path) = value {
                        self.copy_local(path, i18n::t("已复制路径"), cx);
                    }
                }
            }
        }
        cx.notify();
    }
}
