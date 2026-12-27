//! The remote browser and the transfer card have independent lifetimes.
//! A transfer keeps its original endpoints even if the user navigates away.
mod controls;
pub(crate) use controls::Tool;
mod detail;
mod editor;
mod navigation;
mod presentation;
mod queue;
mod transfer;
pub(crate) use detail::Detail;
pub(crate) use queue::{Row, Stage};
pub(crate) use transfer::{JobId, destination, name, readable};
mod view;

use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

use anyhow::{Context as _, Result, ensure};
use directories::UserDirs;
use gpui::{prelude::*, *};
use nexterm_session::{
    Collision, Directory, Event, FailureKind, FileFailure, Operation, remote_child,
    validate_local_name,
};

use crate::{
    tab::{Page, Phase, Tab},
    workspace::lock,
};
use editor::Editor;
use navigation::{History, Route};
pub(crate) use transfer::Status;
use transfer::{Job, Report, remote_dir};

#[derive(Default)]
pub struct Explorer {
    pub hidden: bool,
    pub(crate) managed: usize,
    pub(crate) draft: bool,
    pub(crate) batch_note: Option<String>,
    dialog: Option<detail::Dialog>,
    controls: Option<controls::Controls>,
    pub directory: Option<Directory>,
    history: History,
    scroll: UniformListScrollHandle,
    review_scroll: ScrollHandle,
    locate: Option<(u64, String)>,
    refresh_after_listing: Option<String>,
    review_after: u64,
    active: Option<Job>,
    pub(crate) checked: bool,
    checkpoint: Option<nexterm_session::FileTicket>,
    queue: queue::Queue,
    pub(crate) report: Option<Report>,
    editor: Option<Editor>,
    pub(crate) picking: bool,
    #[cfg(feature = "ui-smoke")]
    pub(crate) test_picker: Option<Option<Vec<PathBuf>>>,
    #[cfg(feature = "ui-smoke")]
    pub(crate) test_picker_wait: Option<tokio::sync::oneshot::Receiver<()>>,
    pub error: Option<String>,
}

impl Explorer {
    pub(crate) fn editor_focus(&self, cx: &App) -> Option<FocusHandle> {
        self.editor.as_ref().map(|e| e.field.read(cx).clone_focus())
    }
    pub fn transferring(&self) -> bool {
        self.active.is_some()
    }

    pub fn committing(&self) -> bool {
        self.active.as_ref().is_some_and(Job::committing)
    }

    fn path(&self) -> &str {
        self.directory.as_ref().map_or(".", |d| d.path.as_str())
    }

    #[cfg(feature = "ui-smoke")]
    pub fn progress(&self) -> Option<(u64, u64)> {
        let job = self.active.as_ref()?;
        (job.bytes > 0).then_some((job.bytes, job.total?))
    }

    pub(crate) fn attention_label(&self) -> Option<&'static str> {
        if let Some(r) = &self.report
            && r.needs_decision()
        {
            return Some(
                Stage::Done(r.status)
                    .present(&r.operation, None, r.cleanup.is_some())
                    .title,
            );
        }
        self.attention().then_some(i18n::t("传输失败"))
    }

    pub fn badge(&self) -> Option<String> {
        if !self.hidden {
            return None;
        }
        if self.attention() {
            return Some("!".to_owned());
        }
        self.active.as_ref().map(|job| {
            let stage = job.stage();
            match (stage, job.percent()) {
                (Stage::Running, Some(n)) => format!("{n}%"),
                _ => stage
                    .present(&job.operation, job.total, false)
                    .title
                    .to_owned(),
            }
        })
    }

    pub fn dismiss_editor(&mut self) {
        self.editor = None;
    }

    pub fn stop(&mut self, intentional: bool) {
        self.history = History::default();
        self.picking = false;
        self.cancel_waiting();
        self.dismiss_editor();
        if let Some(job) = self.active.take() {
            let committing = job.committing();
            let cleanup = job.ticket.temporary_path().map(str::to_owned);
            let id = job.ticket.id;
            self.report = Some(job.failure(FileFailure {
                id,
                kind: if committing {
                    FailureKind::Unconfirmed
                } else {
                    FailureKind::Failed
                },
                message: if committing {
                    i18n::t("连接中断，请先核对目标文件").into()
                } else {
                    i18n::t("传输中断，重连后可从头重试").into()
                },
                cleanup,
            }));
        }
        if intentional && !self.needs_decision() {
            self.archive_report();
        }
        if self.report.as_ref().is_some_and(Report::needs_decision) {
            self.hidden = false;
        }
    }

    pub fn connected(&mut self, same_target: bool) {
        // Keep a recoverable error only on reconnect to the identical profile
        // and trust policy. Never replay an operation on connection.
        self.cancel_waiting();
        if self
            .report
            .as_ref()
            .is_some_and(|r| !r.needs_decision() && r.status != Status::Failed)
        {
            self.archive_report();
        }
        let report = self.report.take().filter(|_| same_target);
        let queue = if same_target {
            std::mem::take(&mut self.queue)
        } else {
            queue::Queue::default()
        };
        *self = Self {
            checkpoint: if same_target {
                self.checkpoint.take()
            } else {
                None
            },
            managed: self.managed,
            draft: self.draft,
            batch_note: self.batch_note.take(),
            checked: self.checked,
            report,
            queue,
            ..Self::default()
        };
    }

    fn job(&mut self, id: u64) -> Option<&mut Job> {
        self.active.as_mut().filter(|j| j.ticket.id == id)
    }

    #[cfg(feature = "ui-smoke")]
    pub(crate) fn scroll_y(&self) -> Pixels {
        self.scroll.0.borrow().base_handle.offset().y
    }

    fn listed(&mut self, mut dir: Directory) -> bool {
        let scroll = self.scroll.0.borrow().base_handle.clone();
        self.history.remember_scroll(scroll.offset().y.into());
        if !self.history.confirm(dir.id, &dir.path) {
            return false;
        }
        // Only conceal this active job's exact temporary path. Other .part
        // files, including any orphans from disconnected jobs, stay visible.
        if let Some(job) = &self.active
            && matches!(job.operation, Operation::Upload { .. })
            && let Some(path) = job.ticket.temporary_path()
            && navigation::parent(path) == dir.path
            && let Some(name) = path.rsplit('/').next()
        {
            dir.entries.retain(|entry| entry.name != name);
        }
        let y = if dir.entries.is_empty() {
            0.
        } else {
            self.history.scroll()
        };
        scroll.set_offset(point(px(0.), px(y)));
        if let Some((id, name)) = self.locate.take()
            && id == dir.id
            && let Some(index) = dir.entries.iter().position(|e| e.name == name)
        {
            self.scroll.scroll_to_item(index, ScrollStrategy::Center);
        }
        self.directory = Some(dir);
        self.error = None;
        true
    }

    fn failure(&mut self, error: FileFailure) {
        if self.history.reject(error.id) {
            self.refresh_after_listing = None;
            self.error = Some(error.message);
        } else if self.job(error.id).is_some() {
            self.review_after = self.history.latest_request;
            let job = self.active.take().unwrap();
            let token = job.ticket.clone();
            let mut report = job.failure(error);
            if let Some((operation, offset, _)) = token.checkpoint() {
                report.operation = operation;
                report.status = Status::Paused;
                report.bytes = offset;
                report.cleanup = token.temporary_path().map(str::to_owned).or(report.cleanup);
                self.checkpoint = Some(token);
            }
            self.report = Some(report);
        }
    }

    /// Only a lookup requested after the loss can inform reconciliation.
    /// Even a matching name and length do not prove the contents.
    fn observed_target(&self) -> Option<bool> {
        let report = self.report.as_ref()?;
        let dir = self.directory.as_ref()?;
        if report.status != Status::Review
            || !matches!(report.operation, Operation::Upload { .. })
            || dir.path != remote_dir(&report.operation)
            || self.history.loading()
            || self.error.is_some()
            || dir.id <= self.review_after
        {
            return None;
        }
        Some(
            dir.entries
                .iter()
                .any(|e| e.name == transfer::name(&report.operation)),
        )
    }
}

// Construct the complete batch before submitting any request so an unsafe
// filename or a full queue cannot silently produce a partial selection.
fn plan_files(
    dir: &str,
    mut paths: Vec<PathBuf>,
    download: Option<String>,
) -> Result<Vec<Operation>> {
    if let Some(name) = download {
        ensure!(paths.len() == 1, i18n::t("请选择一个保存位置"));
        return Ok(vec![Operation::Download {
            remote: remote_child(dir, &name)?,
            local: paths.remove(0),
        }]);
    }
    paths
        .into_iter()
        .map(|local| {
            let name = local
                .file_name()
                .and_then(|s| s.to_str())
                .context(i18n::t("需要 UTF-8 文件名"))?;
            Ok(Operation::Upload {
                remote: remote_child(dir, name)?,
                local,
            })
        })
        .collect()
}

fn suggestion(name: &str) -> &str {
    if validate_local_name(name).is_ok() {
        name
    } else {
        "download.bin"
    }
}

impl Tab {
    fn browse_available(&self) -> bool {
        self.local.is_none() && self.phase == Phase::Live && !self.blocked() && !self.files.picking
    }

    fn files_available(&self) -> bool {
        self.browse_available()
            && !self.files.history.loading()
            && self.files.has_capacity()
            && self.files.editor.is_none()
            && !self
                .files
                .report
                .as_ref()
                .is_some_and(Report::needs_decision)
    }

    pub fn list_directory(&mut self, path: String) {
        self.browse_route(Route::visit(path));
    }

    pub(crate) fn can_locate_remote(&self) -> bool {
        self.browse_available() && self.files.editor.is_none() && self.files.directory.is_some()
    }

    pub(crate) fn locate_remote_path(&mut self, path: &str) {
        if !self.can_locate_remote() || !path.starts_with('/') {
            return;
        }
        self.files.hidden = false;
        let (parent, name) = path.rsplit_once('/').unwrap_or(("/", ""));
        self.list_directory(if parent.is_empty() {
            "/".to_owned()
        } else {
            parent.to_owned()
        });
        if !name.is_empty() {
            self.files.locate = Some((self.files.history.latest_request, name.into()));
        }
    }

    fn locate_upload(&mut self) {
        let Some(report) = &self.files.report else {
            return;
        };
        let name = transfer::name(&report.operation).to_owned();
        self.list_directory(remote_dir(&report.operation).to_owned());
        self.files.locate = Some((self.files.history.latest_request, name));
    }

    fn browse_route(&mut self, route: Route) {
        if !self.browse_available() {
            return;
        }
        if let Some(session) = &self.session {
            match session.request(Operation::List(route.path.clone())) {
                Ok(ticket) => {
                    self.files.history.begin(ticket.id, route);
                    self.files.error = None;
                }
                Err(e) => {
                    self.files.history.unavailable(route);
                    self.files.error = Some(e.to_string());
                }
            }
        }
    }

    pub(super) fn file_event(&mut self, event: Event, cx: &mut Context<Self>) {
        let files = &mut self.files;
        match event {
            Event::Directory(dir) => {
                if files.listed(dir)
                    && let Some(path) = files.refresh_after_listing.take()
                    && files.path() == path
                {
                    self.list_directory(path);
                }
            }
            Event::FileError(err) => {
                let transfer = files.job(err.id).is_some();
                files.failure(err);
                if transfer
                    && files.report.as_ref().is_some_and(|r| {
                        matches!(r.status, Status::Failed | Status::Review | Status::Conflict)
                    })
                {
                    crate::workspace::notifications::post(
                        self.id,
                        self.generation,
                        crate::workspace::notifications::Notice::Check,
                        cx,
                    );
                }
            }
            Event::TransferStarted {
                id,
                operation,
                total,
            } => {
                if let Some(job) = files.job(id) {
                    // Keep-both resolution may have selected a numbered name.
                    job.operation = operation;
                    job.total = Some(total);
                    job.started = Instant::now();
                    job.last_progress = job.started;
                    job.timer = Some(Self::watch_file_progress(id, cx));
                }
            }
            Event::Progress { id, bytes, total } => {
                if let Some(job) = files.job(id)
                    && job.total == Some(total)
                {
                    job.bytes = job.bytes.max(bytes.min(total));
                    job.last_progress = Instant::now();
                }
            }
            Event::Finalizing { id, bytes } => {
                if let Some(job) = files.job(id) {
                    job.bytes = bytes;
                    job.finalizing = true;
                }
            }
            Event::Transferred { id, bytes, cleanup } if files.job(id).is_some() => {
                let Some(job) = files.active.take() else {
                    return;
                };
                use crate::workspace::notifications::{Notice, post};
                post(
                    self.id,
                    self.generation,
                    if cleanup.is_some() {
                        Notice::Check
                    } else {
                        Notice::Complete
                    },
                    cx,
                );
                let upload = matches!(job.operation, Operation::Upload { .. });
                let dir = remote_dir(&job.operation).to_owned();
                files.report = Some(Report {
                    id: job.id,
                    operation: job.operation,
                    bytes,
                    status: Status::Success,
                    message: String::new(),
                    cleanup,
                });
                if upload && (files.history.loading() || files.picking) {
                    // A pending listing may have been read before RENAME.
                    files.refresh_after_listing = Some(dir);
                } else if upload && files.path() == dir && files.error.is_none() {
                    self.list_directory(dir);
                }
            }
            _ => {}
        }
        self.pump_queue();
    }

    // Refresh the time-based labels during a stalled read/write. Regular byte
    // events already repaint the panel, so don't redraw during normal progress.
    fn watch_file_progress(id: u64, cx: &mut Context<Self>) -> Task<()> {
        cx.spawn(async move |ui, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let active = ui.update(cx, |ui, cx| {
                    let Some(job) = ui.files.job(id) else {
                        return false;
                    };
                    let stalled = job.last_progress.elapsed() >= Duration::from_millis(650);
                    if stalled && ui.foreground && !ui.files.hidden && ui.page == Page::Terminal {
                        cx.notify();
                    }
                    true
                });
                if !matches!(active, Ok(true)) {
                    break;
                }
            }
        })
    }

    #[cfg(feature = "ui-smoke")]
    pub fn transfer(&mut self, local: PathBuf, download: Option<String>) -> Result<()> {
        self.transfer_selection(vec![local], download)
    }

    fn transfer_selection(&mut self, paths: Vec<PathBuf>, download: Option<String>) -> Result<()> {
        ensure!(
            self.files_available(),
            i18n::t("本次选择未入队，请先处理文件任务或等待队列空位")
        );
        let dir = &self
            .files
            .directory
            .as_ref()
            .context(i18n::t("尚未读取目录"))?
            .path;
        let operations = plan_files(dir, paths, download)?;
        self.enqueue(operations)
    }

    pub(crate) fn cancel_transfer(&mut self) {
        if let Some(active) = &self.files.active {
            active.ticket.cancel();
        }
    }

    pub(crate) fn resume_file(&mut self) -> Result<()> {
        ensure!(
            self.browse_available() && !self.files.transferring(),
            i18n::t("文件服务不可用")
        );
        let last = self
            .files
            .checkpoint
            .as_ref()
            .context(i18n::t("续传记录已过期"))?;
        let (op, offset, total) = last.checkpoint().context(i18n::t("没有可用的校验记录"))?;
        let id = self
            .files
            .report
            .as_ref()
            .filter(|r| r.status == Status::Paused && r.operation == op)
            .context(i18n::t("任务已变化"))?
            .id;
        let ticket = self
            .session
            .as_ref()
            .context(i18n::t("请先重连"))?
            .resume_transfer(last)?;
        let mut job = Job::new(id, ticket, op);
        job.offset = offset;
        job.bytes = offset;
        job.total = Some(total);
        self.files.report = None;
        self.files.checkpoint = None;
        self.files.active = Some(job);
        Ok(())
    }
    pub(crate) fn retry_file(&mut self, collision: Collision) {
        let Some(report) = &self.files.report else {
            return;
        };
        let allowed = match collision {
            Collision::Ask => report.can_retry(),
            Collision::KeepBoth => report.status == Status::Conflict && report.cleanup.is_none(),
        };
        if allowed && let Err(e) = self.start_transfer(report.operation.clone(), collision) {
            self.files.error = Some(e.to_string());
        }
    }

    fn dismiss_report(&mut self) {
        let observed = self.files.observed_target();
        if let Some(report) = &mut self.files.report {
            if report.status == Status::Paused {
                report.status = Status::Failed;
                report.message = i18n::t("已放弃续传，可从头重试").into();
                report.cleanup = None;
                self.files.checkpoint = None;
            } else if report.status == Status::Review && observed == Some(false) {
                report.status = Status::Failed;
                report.message = i18n::t("已核对，未发现同名目标。可从头重试").to_owned();
                report.cleanup = None;
            } else if report.status == Status::Review {
                self.files.report = None;
            } else if report.cleanup.is_some() {
                report.cleanup = None;
            } else if report.status == Status::Conflict {
                report.status = Status::Skipped;
            } else {
                // Dismissing the card should leave a retriable queue record.
                self.files.archive_report();
            }
        }
        self.pump_queue();
    }

    fn pick_file(&mut self, download: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if !self.files_available() {
            return;
        }
        let Some(epoch) = lock::unlocked_epoch(cx) else {
            return;
        };
        let generation = self.generation;
        let Some(from_dir) = self.files.directory.as_ref().map(|d| d.id) else {
            return;
        };
        self.files.picking = true;
        cx.notify();
        #[cfg(feature = "ui-smoke")]
        let preset = self.files.test_picker.take();
        #[cfg(feature = "ui-smoke")]
        let wait = self.files.test_picker_wait.take();
        #[cfg(not(feature = "ui-smoke"))]
        let preset: Option<Option<Vec<PathBuf>>> = None;
        let open = (preset.is_none() && download.is_none()).then(|| {
            cx.prompt_for_paths(PathPromptOptions {
                files: true,
                directories: false,
                multiple: true,
                prompt: Some(i18n::t("上传").into()),
            })
        });
        let save = download.as_ref().filter(|_| preset.is_none()).map(|name| {
            let dir = UserDirs::new()
                .map(|d| d.download_dir().unwrap_or_else(|| d.home_dir()).to_owned())
                .unwrap_or_default();
            cx.prompt_for_new_path(&dir, Some(suggestion(name)))
        });
        cx.spawn_in(window, async move |this, cx| {
            let path = if let Some(path) = preset {
                #[cfg(feature = "ui-smoke")]
                if let Some(wait) = wait {
                    let _ = wait.await;
                }
                Ok(path)
            } else if let Some(open) = open {
                open.await
                    .context(i18n::t("未能打开文件选择器"))
                    .and_then(|r| r)
            } else if let Some(save) = save {
                save.await
                    .context(i18n::t("未能选择保存位置"))
                    .and_then(|r| r)
                    .map(|path| path.map(|p| vec![p]))
            } else {
                return;
            };
            let _ = this.update_in(cx, |ui, window, cx| {
                if ui.generation != generation || !ui.files.picking {
                    return;
                }
                ui.files.picking = false;
                cx.notify();
                if ui.page != Page::Terminal
                    || !ui.browse_available()
                    || ui.files.directory.as_ref().map(|d| d.id) != Some(from_dir)
                {
                    return;
                }
                let current = lock::unlocked_epoch(cx) == Some(epoch);
                let result = match path {
                    Ok(None) => Ok(()),
                    _ if !current => Err(anyhow::anyhow!(i18n::t("锁定后需重新选择文件"))),
                    Ok(Some(local)) => ui.transfer_selection(local, download),
                    Err(e) => Err(e),
                };
                if let Some(dir) = ui.files.refresh_after_listing.take()
                    && ui.files.path() == dir
                {
                    ui.list_directory(dir);
                }
                if let Err(e) = result {
                    ui.files.error = Some(e.to_string());
                }
                if current && ui.foreground {
                    ui.focus.focus(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Explorer, Report, Route, Status, suggestion};
    use nexterm_session::{Directory, FailureKind, FileFailure, Operation};

    #[test]
    fn uncertain_result_needs_a_fresh_matching_listing_and_never_follows_another_profile() {
        let mut files = Explorer {
            review_after: 8,
            report: Some(Report {
                id: super::JobId::next(),
                operation: Operation::Upload {
                    local: "x".into(),
                    remote: "/dest/x".into(),
                },
                status: Status::Review,
                bytes: 8,
                message: String::new(),
                cleanup: None,
            }),
            ..Explorer::default()
        };
        for (id, dir, expected) in [
            (8, "/dest", None),
            (9, "/another", None),
            (10, "/dest", Some(false)),
        ] {
            files.history.begin(id, Route::visit(dir));
            assert!(files.listed(Directory {
                id,
                path: dir.into(),
                entries: vec![],
                skipped: 0
            }));
            assert_eq!(files.observed_target(), expected);
        }
        files.connected(true);
        assert!(!files.report.as_ref().unwrap().can_retry());
        assert!(files.directory.is_none() && files.observed_target().is_none());
        files.connected(false);
        assert!(files.report.is_none() && !files.transferring());
    }

    #[test]
    fn a_superseded_directory_error_does_not_discard_a_pending_visit() {
        let mut files = Explorer::default();
        files.history.begin(10, Route::visit("/foo"));
        files.history.begin(11, Route::visit("/bar"));
        files.failure(FileFailure {
            id: 10,
            kind: FailureKind::Failed,
            message: "obsolete".to_owned(),
            cleanup: None,
        });
        assert!(files.error.is_none() && files.history.loading());
        assert!(files.listed(Directory {
            id: 11,
            path: "/bar".into(),
            entries: vec![],
            skipped: 0
        }));
        assert_eq!(files.path(), "/bar");
    }

    #[test]
    fn multi_select_preserves_order_and_freezes_destinations() {
        let picks = vec!["bin/new".into(), "notes/版本.txt".into(), "docs/new".into()];
        let plan = super::plan_files("/旧目录", picks, None).unwrap();
        assert_eq!(
            plan.iter().map(super::destination).collect::<Vec<_>>(),
            ["/旧目录/new", "/旧目录/版本.txt", "/旧目录/new"]
        );
        assert!(super::plan_files("/tmp", vec!["a".into(), "..".into()], None).is_err());
        assert!(super::plan_files("/", vec!["a".into(), "b".into()], Some("c".into())).is_err());
    }

    #[test]
    fn local_names_never_trust_remote_paths() {
        for name in [
            "..",
            "C:\\temp",
            "x:y",
            "LPT1.log",
            "nul",
            "bad\0name",
            "/etc/profile",
        ] {
            assert_eq!(suggestion(name), "download.bin");
        }
        assert_eq!(suggestion("中文 (1).log"), "中文 (1).log");
    }
}
