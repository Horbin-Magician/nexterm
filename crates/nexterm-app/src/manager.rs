//! A tab-owned file manager. Closing its window overlay does not discard
//! an edited document or cancel running work. No worker owns a Tab entity.
mod interaction;
mod shell;
mod view;
use crate::{
    field::{Edited, Field},
    files::readable,
    tab::{Phase, Tab},
    ui::*,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use nexterm_session::{
    CancellationToken, EntryKind,
    manager::{
        Action as Request, Document, Item, Listing, Location, Outcome, Plan, Progress, Report,
        Response, Sort,
    },
    scheduler::TRANSFERS,
    settings::{Settings, Store},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    time::Instant,
};

pub(crate) struct Close;
impl EventEmitter<Close> for Manager {}

#[derive(Serialize, Deserialize, Clone)]
#[serde(deny_unknown_fields)]
struct Favorites {
    paths: BTreeMap<String, Vec<String>>,
    parallel: usize,
}
impl Default for Favorites {
    fn default() -> Self {
        Self {
            paths: Default::default(),
            parallel: 3,
        }
    }
}
impl Settings for Favorites {
    const FILE: &'static str = "files.toml";
    fn validate(&self) -> Result<()> {
        ensure!(
            (1..=16).contains(&self.parallel)
                && self.paths.values().all(|v| v.len() <= 100
                    && v.iter()
                        .all(|s| !s.is_empty() && !s.contains(char::is_control))),
            i18n::t("文件设置无效")
        );
        Ok(())
    }
}
pub(crate) fn load_settings(dir: &std::path::Path) {
    if let Ok(s) = Store::<Favorites>::load(dir) {
        let _ = TRANSFERS.set_limit(s.data.parallel);
    }
}

pub(crate) struct Side {
    pub address: Entity<Field>,
    pub filter: Entity<Field>,
    pub data: Option<Listing>,
    pub rows: Vec<usize>,
    pub selected: BTreeSet<usize>,
    anchor: usize,
    scroll: UniformListScrollHandle,
    hidden: bool,
    sort: Sort,
    descending: bool,
    revision: usize,
    error: Option<String>,
}
impl Side {
    fn new(path: &str, cx: &mut App) -> Self {
        Self {
            address: Field::new(cx, 1, "绝对路径", path, false),
            filter: Field::new(cx, 2, "过滤名称 · 回车递归搜索", "", false),
            data: None,
            rows: vec![],
            selected: BTreeSet::new(),
            anchor: 0,
            scroll: Default::default(),
            hidden: false,
            sort: Sort::Name,
            descending: false,
            revision: 0,
            error: None,
        }
    }
    fn location(&self) -> Option<Location> {
        Some(self.data.as_ref()?.directory.clone())
    }
    fn selected_items(&self) -> Vec<Item> {
        let Some(data) = self.data.as_ref() else {
            return vec![];
        };
        self.selected
            .iter()
            .filter_map(|i| data.items.get(*i).cloned())
            .collect()
    }
    fn reorder(&mut self, cx: &App) {
        self.rows = self
            .data
            .as_ref()
            .map(|d| {
                d.filtered(
                    self.filter.read(cx).text(),
                    self.hidden,
                    self.sort,
                    self.descending,
                )
            })
            .unwrap_or_default();
        self.selected.clear();
        self.anchor = 0;
        self.scroll = Default::default();
        self.revision = self.revision.wrapping_add(1);
    }
}

struct Busy {
    label: &'static str,
    cancel: CancellationToken,
    progress: Progress,
    since: Instant,
    mutation: bool,
}
pub(crate) struct Draft {
    pub document: Document,
    pub input: Entity<Field>,
    _events: Subscription,
}
impl Draft {
    fn changed(&self, cx: &App) -> bool {
        self.document.text() != self.input.read(cx).text()
    }
}
#[derive(Clone)]
pub(crate) enum Command {
    Create(bool),
    Rename(Item),
    Delete(Vec<Item>),
    Mode(Item),
    Copy(Plan),
    Save,
    SaveAs,
    Discard,
    Link(shell::Link),
    Limit,
    Bookmarks,
}
struct Dialog {
    command: Command,
    field: Option<Entity<Field>>,
}
pub(crate) struct Manager {
    tab: WeakEntity<Tab>,
    pub(crate) focus: FocusHandle,
    folder: Option<PathBuf>,
    peer: String,
    production: bool,
    epoch: u64,
    pub(crate) sides: [Side; 2],
    pub(crate) side: usize,
    pub(crate) report: Option<Report>,
    status: Option<String>,
    error: Option<String>,
    prefs: Store<Favorites>,
    busy: Option<Busy>,
    dialog: Option<Dialog>,
    pub(crate) draft: Option<Draft>,
    report_open: bool,

    reload: Vec<Location>,
    follow: Option<String>,
    serial: u64,
}
impl Manager {
    pub(crate) fn mark_production(&mut self, cx: &mut Context<Self>) {
        self.production = true;
        cx.notify();
    }

    pub(crate) fn open(tab: &Entity<Tab>, folder: Option<PathBuf>, cx: &mut App) -> Entity<Self> {
        if let Some(panel) = tab.read(cx).manager.clone() {
            panel.update(cx, |p, cx| {
                p.reload_settings(cx);
                if p.busy.is_none() && p.draft.is_none() {
                    p.dialog = None;
                    p.report_open = false;
                    p.epoch = tab.read(cx).generation;
                    p.refresh_both(cx);
                }
            });
            return panel;
        }
        let t = tab.read(cx);
        let peer = endpoint::full(&t.target.profile);
        let production = t.production;
        let epoch = t.generation;
        let remote = t
            .files
            .directory
            .as_ref()
            .map_or_else(|| ".".into(), |d| d.path.clone());
        let local = directories::UserDirs::new()
            .map(|d| {
                d.download_dir()
                    .unwrap_or(d.home_dir())
                    .display()
                    .to_string()
            })
            .unwrap_or_default();
        #[cfg(feature = "ui-smoke")]
        let local = crate::smoke::test_directory()
            .map(|dir| dir.join("source").display().to_string())
            .unwrap_or(local);
        let panel = cx.new(|cx| {
            let sides = [Side::new(&local, cx), Side::new(&remote, cx)];
            for (i, side) in sides.iter().enumerate() {
                cx.subscribe(&side.filter, move |p: &mut Manager, _, _: &Edited, cx| {
                    p.sides[i].reorder(cx);
                    p.side = i;
                    cx.notify();
                })
                .detach();
            }
            Self {
                tab: tab.downgrade(),
                focus: cx.focus_handle(),
                folder,
                peer,
                production,
                epoch,
                sides,
                side: 1,
                report: None,
                status: None,
                error: None,
                prefs: Default::default(),
                busy: None,
                dialog: None,
                draft: None,
                report_open: false,
                reload: vec![],
                follow: None,
                serial: 0,
            }
        });
        tab.update(cx, |t, _| t.manager = Some(panel.clone()));
        panel.update(cx, |p, cx| {
            p.reload_settings(cx);
            p.refresh_both(cx)
        });
        panel
    }
    fn reload_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(folder) = &self.folder {
            match Store::load(folder) {
                Ok(prefs) => self.prefs = prefs,
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        cx.notify();
    }
    fn update_tab(&self, cx: &mut Context<Self>) {
        let draft = self.draft.as_ref().is_some_and(|d| d.changed(cx));
        let _ = self.tab.update(cx, |t, cx| {
            t.files.managed = self.busy.as_ref().filter(|b| b.mutation).map_or(0, |b| {
                b.progress.total.saturating_sub(b.progress.items).max(1)
            });
            t.files.draft = draft;
            t.files.batch_note = self
                .busy
                .as_ref()
                .map(|b| format!("{}   {}/{}", b.label, b.progress.items, b.progress.total))
                .or_else(|| self.report.as_ref().map(Report::summary));
            cx.notify();
        });
    }
    fn fail(&mut self, reason: impl Into<String>, cx: &mut Context<Self>) {
        self.error = Some(reason.into());
        cx.notify();
    }
    #[cfg(feature = "ui-smoke")]
    pub(crate) fn test_preview(&self) -> bool {
        matches!(
            self.dialog.as_ref().map(|d| &d.command),
            Some(Command::Copy(_))
        )
    }
    #[cfg(feature = "ui-smoke")]
    pub(crate) fn test_error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    fn refresh_both(&mut self, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.reload = (0..2)
            .rev()
            .map(|i| {
                self.sides[i]
                    .location()
                    .unwrap_or_else(|| self.entered(i, cx))
            })
            .collect();
        self.next(cx);
    }
    fn next(&mut self, cx: &mut Context<Self>) {
        if let Some(path) = self.reload.pop() {
            self.start(Request::List(path), cx);
        }
    }
    pub(crate) fn ready(&self) -> bool {
        self.busy.is_none() && self.reload.is_empty()
    }
    pub(crate) fn start(&mut self, request: Request, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let Some(tab) = self.tab.upgrade() else {
            return;
        };
        let t = tab.read(cx);
        let generation = t.generation;
        let Some(session) = t.session.as_ref().filter(|_| t.phase == Phase::Live) else {
            self.reload.clear();
            self.fail(
                i18n::t("SSH 已断开。草稿仅保存在当前窗格，请复制后再关闭。"),
                cx,
            );
            return;
        };
        let copying = matches!(request, Request::Copy(_));
        let (label, mutation) = match &request {
            Request::List(_) => (i18n::t("读取目录"), false),
            Request::Search { .. } => (i18n::t("搜索"), false),
            Request::Scan { .. } => (i18n::t("扫描"), false),
            Request::Copy(_) => (i18n::t("批量传输"), true),
            Request::Read(_) => (i18n::t("读取文本"), false),
            Request::Save { .. } => (i18n::t("保存文本"), true),
            _ => (i18n::t("应用更改"), true),
        };
        if self.epoch != generation && mutation {
            self.dialog = None;

            self.fail(
                i18n::t("连接已更换，请刷新目录并重新确认。草稿仍可复制。"),
                cx,
            );
            return;
        }
        let side = if let Request::List(path) | Request::Search { root: path, .. } = &request {
            Some(usize::from(path.remote()))
        } else {
            None
        };
        let total = match &request {
            Request::Copy(p) => p.steps().len(),
            Request::Delete(v) => v.len(),
            _ => 0,
        };
        // SFTP errors can be as brief as "permission denied". Retain the
        // operation's own name even if the selection changes while waiting.
        // Never carry a draft, file contents or a full local path into this label.
        let item = match &request {
            Request::Create { path, .. } | Request::Save { path, .. } => Some(path),
            Request::Rename { item, .. } | Request::Mode { item, .. } | Request::Read(item) => {
                Some(&item.path)
            }
            _ => None,
        }
        .filter(|p| !p.name().is_empty() && !p.name().contains(char::is_control))
        .map(|p| (p.remote(), p.name().to_owned()));
        let describe_error = move |e: &anyhow::Error| match &item {
            Some((remote, name)) => {
                let side = if *remote {
                    i18n::t("远程")
                } else {
                    i18n::t("本地")
                };
                format!("{side} · {name} · {e:#}")
            }
            None => format!("{e:#}"),
        };
        let job = match session.manage(request) {
            Ok(job) => job,
            Err(e) => {
                self.reload.clear();
                self.fail(describe_error(&e), cx);
                return;
            }
        };
        self.serial += 1;
        let serial = self.serial;
        if side.is_none() {
            self.error = None;
        }
        self.busy = Some(Busy {
            label,
            cancel: job.cancel,
            since: Instant::now(),
            progress: Progress {
                total,
                ..Default::default()
            },
            mutation,
        });
        self.update_tab(cx);
        cx.notify();
        cx.spawn(async move |this, cx| {
            let mut result = job.result;
            let mut progress = job.progress;
            let result = loop {
                tokio::select! {
                    biased;
                    r=&mut result=>break r,
                    changed=progress.changed()=>{
                        if changed.is_err(){break result.await;}
                        let next=progress.borrow_and_update().clone();
                        let _=this.update(cx,|m,cx|{
                            if let Some(busy)=&mut m.busy&&m.serial==serial{
                                let changed=busy.progress.items!=next.items;
                                busy.progress=next;
                                if changed{m.update_tab(cx);}
                                cx.notify();
                            }
                        });
                    }
                }
            };
            let _ = this.update(cx, |m, cx| {
                if m.serial != serial {
                    return;
                }
                m.busy = None;
                let current = m
                    .tab
                    .upgrade()
                    .is_some_and(|t| t.read(cx).generation == generation);
                if !current {
                    m.reload.clear();
                    m.dialog = None;
                    m.fail(
                        if mutation {
                            i18n::t("连接已更换，操作结果待核对。请勿直接重试。")
                        } else {
                            i18n::t("连接已更换，请刷新")
                        },
                        cx,
                    );
                } else {
                    match result
                        .context(i18n::t("文件通道已关闭，请核对操作结果"))
                        .and_then(|r| r)
                    {
                        Ok(response) => {
                            if copying
                                && let Response::Report(report) = &response
                                && let Some(t) = m.tab.upgrade()
                            {
                                use crate::workspace::notifications::{Notice, post};
                                if report.count(Outcome::Cancelled) == 0 {
                                    let good = report.count(Outcome::Success)
                                        == report.records.len()
                                        && report
                                            .records
                                            .iter()
                                            .all(|r| r.bytes == 0 || r.message.is_empty());
                                    post(
                                        t.read(cx).id,
                                        generation,
                                        if good {
                                            Notice::Complete
                                        } else {
                                            Notice::Check
                                        },
                                        cx,
                                    );
                                }
                            }
                            m.complete(response, cx);
                        }
                        Err(e) => {
                            let msg = describe_error(&e);
                            if let Some(side) = side {
                                m.sides[side].error = Some(msg);
                            } else {
                                m.error = Some(msg);
                            }
                        }
                    }
                }
                m.update_tab(cx);
                m.next(cx);
                m.follow_if_ready(cx);
                cx.notify();
            });
        })
        .detach();
    }
    fn complete(&mut self, result: Response, cx: &mut Context<Self>) {
        match result {
            Response::Listing(listing) => {
                let i = usize::from(listing.directory.remote());
                let s = &mut self.sides[i];
                s.address
                    .update(cx, |f, cx| f.set(&listing.directory.display(), cx));
                if !listing.recursive {
                    s.filter.update(cx, |f, cx| f.set("", cx));
                }
                s.error = None;
                s.data = Some(listing);
                s.reorder(cx);
            }
            Response::Plan(plan) => {
                self.dialog = Some(Dialog {
                    command: Command::Copy(plan),
                    field: None,
                });
            }
            Response::Report(report) => {
                self.report_open = report.records.len() > 1
                    || report.count(Outcome::Success) != report.records.len();
                self.status = Some(report.summary());
                self.report = Some(report);

                self.reload = self.sides.iter().rev().filter_map(Side::location).collect();
                let _ = self.tab.update(cx, |t, cx| {
                    if let Some(path) = t.files.directory.as_ref().map(|d| d.path.clone()) {
                        t.list_directory(path);
                        cx.notify();
                    }
                });
            }
            Response::Text(document) => {
                if let Some(draft) = &mut self.draft {
                    draft.document = document;
                    self.status = Some(draft.document.backup().map_or_else(
                        || i18n::t("已另存，当前编辑目标已更新").to_owned(),
                        |p| i18n::fmt!("已保存。原件保留在 {p}", "Saved. Original kept at {p}"),
                    ));
                } else {
                    let input = Field::multiline(cx, 4, document.text());
                    let events = cx.subscribe(&input, |m, _, _: &Edited, cx| {
                        m.update_tab(cx);
                        cx.notify();
                    });
                    self.draft = Some(Draft {
                        input,
                        document,
                        _events: events,
                    });
                    self.status = None;
                }
            }
        }
    }
}
