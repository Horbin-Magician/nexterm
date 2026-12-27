//! Operations use independent SSH channels and never enter the PTY input path.
//! Live monitors follow their pane. A batch and its tunnels belong to the
//! window so they can remain visible after closing the source tab.
mod batches;
mod forwards;
mod journal;
mod monitor;

use super::{Workspace, lock, tools::Tool};
use crate::{
    challenge::Round,
    field::{Edited, Field},
    tab::{Phase, TabId},
    ui::*,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{prelude::*, *};
use nexterm_session::{
    CancellationToken, Trust,
    network::Plan,
    ops::{Outcome, audit::Journal, batch, metrics as health},
    profile::{Profile, ProfileId},
    settings::Store,
    tunnel,
};
use std::time::Duration;
use zeroize::Zeroizing;

#[derive(Clone)]
struct Host {
    id: TabId,
    profile: Profile,
    target: batch::Target,
}
impl Host {
    fn label(&self) -> String {
        format!(
            "#{}   {}   {}",
            self.id.0,
            self.profile.name,
            endpoint::full(&self.profile)
        )
    }
    fn same(&self, now: &Host) -> bool {
        self.id == now.id
            && self.profile == now.profile
            && self.target.production == now.target.production
            && self
                .target
                .connection
                .same_connection(&now.target.connection)
    }
}
struct Job {
    control: batch::Control,
    hosts: Vec<Host>,
    command: Zeroizing<String>,
    parallel: usize,
    seconds: u32,
    stop_on_failure: bool,
}
struct Forward {
    key: ProfileId,
    owner: String,
    nodes: Vec<String>,
    spec: tunnel::Spec,
    control: tunnel::Tunnel,
}

#[derive(Default)]
pub(super) struct State {
    job: Option<Job>,
    forwards: Vec<Forward>,
    signal: Option<CancellationToken>,
}
impl State {
    pub(super) fn busy(&self) -> bool {
        self.risk(None)
    }
    pub(super) fn risk(&self, panes: Option<&[TabId]>) -> bool {
        (panes.is_none()
            && (self.signal.is_some() || self.forwards.iter().any(|f| f.control.live())))
            || self.job.as_ref().is_some_and(|j| {
                !j.control.updates.borrow().done
                    && panes.is_none_or(|ids| j.hosts.iter().any(|h| ids.contains(&h.id)))
            })
    }
    pub(super) fn stop(&self) {
        if let Some(c) = &self.signal {
            c.cancel();
        }
        if let Some(j) = &self.job {
            j.control.cancel();
        }
        for f in &self.forwards {
            f.control.stop();
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Health,
    Processes,
    Forwards,
    Batch,
    Audit,
}
const VIEWS: &[(View, &str, &str)] = &[
    (View::Health, "ops-health", "资源"),
    (View::Processes, "ops-processes", "进程"),
    (View::Forwards, "ops-forwards", "隧道"),
    (View::Batch, "ops-batch", "批量执行"),
    (View::Audit, "ops-audit", "审计"),
];
enum Step {
    Home,
    Kill(Host, health::Selection),
    DraftTunnel,
    ReviewTunnel(Box<forwards::Request>, bool),
    Challenge(ProfileId, Round),
    ReviewBatch(Vec<Host>, batch::Review, bool),
    Details(usize),
    ClearAudit,
}
pub(super) struct Editor {
    token: ProfileId,
    view: View,
    step: Step,
    note: Option<String>,
    host: Option<TabId>,
    seconds: Entity<Field>,
    filter: Entity<Field>,
    sort: health::Sort,
    reverse: bool,
    page: usize,
    tunnel: forwards::Form,
    selection: Vec<TabId>,
    parallel: Entity<Field>,
    deadline: Entity<Field>,
    stop_early: bool,
    body: Entity<Field>,
    journal: Option<Store<Journal>>,
}
fn field(cx: &mut App, n: isize, hint: &'static str, v: &str) -> Entity<Field> {
    Field::new(cx, n, hint, v, false)
}
fn string(f: &Entity<Field>, cx: &App) -> String {
    f.read(cx).text().trim().to_owned()
}
fn muted(value: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(SUBTLE))
        .child(value.into())
}
fn risk(value: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(AMBER))
        .child(value.into())
}
fn btn(id: &'static str, text: &'static str) -> Button {
    Button::action(id, text).compact()
}
fn block() -> Div {
    col()
        .gap_2()
        .flex_shrink_0()
        .rounded_md()
        .bg(rgb(BG))
        .border_1()
        .border_color(rgb(RULE))
        .p_3()
}
fn host_row(h: &Host) -> Div {
    row()
        .gap_2()
        .min_w_0()
        .when(h.target.production, |s| s.child(production_label()))
        .child(div().flex_1().min_w_0().child(h.label()))
}
fn outcome_color(r: Outcome) -> u32 {
    match r {
        Outcome::Success => SUCCESS,
        Outcome::Failure => RED,
        Outcome::Cancelled => SUBTLE,
        _ => AMBER,
    }
}

impl Workspace {
    pub(super) fn finish_when_idle(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.quitting && self.tabs.is_empty() && !self.ops.busy() {
            self.save_filter(cx);
            w.remove_window();
        }
    }
    fn ops_editor(&self) -> Option<&Editor> {
        if let Some(Tool::Operations(e)) = &self.tool {
            Some(e)
        } else {
            None
        }
    }
    fn ops_mut(&mut self) -> Option<&mut Editor> {
        if let Some(Tool::Operations(e)) = &mut self.tool {
            Some(e)
        } else {
            None
        }
    }
    fn ops_error(&mut self, err: impl std::fmt::Display, cx: &mut Context<Self>) {
        self.tool_error = Some(err.to_string());
        cx.notify();
    }
    fn ops_host(&self, id: TabId, cx: &App) -> Option<Host> {
        let t = self.tab(id, cx)?.read(cx);
        if t.phase != Phase::Live
            || t.blocked()
            || t.challenge.is_some()
            || t.pending_host.is_some()
        {
            return None;
        }
        let profile = t.target.profile.clone();
        let target = batch::Target {
            connection: t.session.as_ref()?.operations()?,
            profile: profile.id,
            production: t.production || self.profiles.book.details(profile.id).production,
        };
        Some(Host {
            id,
            profile,
            target,
        })
    }
    fn online(&self, cx: &App) -> Vec<Host> {
        self.tabs
            .iter()
            .filter_map(|t| self.ops_host(t.read(cx).id, cx))
            .collect()
    }
    fn ops_current(&self, e: &Editor, cx: &App) -> Option<Host> {
        self.ops_host(e.host?, cx)
    }
    pub(super) fn open_ops(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.blocked() {
            return;
        }
        let token = ProfileId::new_v4();
        let host = self
            .selected
            .and_then(|id| self.ops_host(id, cx))
            .or_else(|| self.online(cx).into_iter().next());
        let monitoring = host
            .as_ref()
            .and_then(|h| self.tab(h.id, cx))
            .and_then(|t| t.read(cx).monitor.as_ref());
        let seconds = monitoring.map_or(5, |m| m.interval.as_secs());
        let view = if host.is_none() && !self.ops.forwards.is_empty() {
            View::Forwards
        } else {
            View::Health
        };
        let filter = field(cx, 1, i18n::t("输入筛选条件"), "");
        cx.subscribe(&filter, |d, _, _: &Edited, cx| {
            if let Some(e) = d.ops_mut() {
                e.page = 0;
                cx.notify();
            }
        })
        .detach();
        let editor = Editor {
            token,
            host: host.map(|h| h.id),
            view,
            step: Step::Home,
            note: None,
            seconds: field(cx, 2, i18n::t("秒"), &seconds.to_string()),
            filter,
            sort: health::Sort::Cpu,
            reverse: true,
            page: 0,
            tunnel: forwards::Form::new(cx),
            selection: vec![],
            parallel: field(cx, 1, i18n::t("并发"), "3"),
            deadline: field(cx, 2, i18n::t("秒"), "30"),
            stop_early: true,
            body: Field::multiline(cx, 3, ""),
            journal: None,
        };
        self.open_tool(Tool::Operations(Box::new(editor)), None, w, cx);
        // Paint current age and live byte counters while the panel is open.
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if !weak
                    .update(cx, |d, cx| {
                        let Some(e) = d.ops_editor().filter(|e| e.token == token) else {
                            return false;
                        };
                        if matches!(e.view, View::Health | View::Processes | View::Forwards)
                            && matches!(e.step, Step::Home)
                        {
                            cx.notify();
                        }
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
    fn ops_switch(&mut self, view: View, w: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.ops_mut() else {
            return;
        };
        if !matches!(e.step, Step::Home) {
            return;
        }
        e.view = view;
        e.note = None;
        e.page = 0;
        e.filter.update(cx, |v, cx| v.set("", cx));
        self.tool_error = None;
        self.tool_focus.focus(w, cx);
        if view == View::Audit {
            self.fetch_audit(cx);
        }
        cx.notify();
    }
    pub(super) fn back_ops(&mut self, w: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(e) = self.ops_mut() else {
            return false;
        };
        e.step = match std::mem::replace(&mut e.step, Step::Home) {
            Step::Home => return false,
            Step::ReviewTunnel(v, true) => Step::ReviewTunnel(v, false),
            Step::ReviewTunnel(_, false) => Step::DraftTunnel,
            Step::ReviewBatch(h, r, true) => Step::ReviewBatch(h, r, false),
            Step::Challenge(_, round) => {
                round.clear(cx);
                Step::Home
            }
            _ => Step::Home,
        };
        self.tool_error = None;
        self.tool_focus.focus(w, cx);
        cx.notify();
        true
    }
    pub(super) fn ops_view(&self, e: &Editor, _w: &Window, cx: &Context<Self>) -> Div {
        let home = matches!(e.step, Step::Home);
        decision::panel("ops-title", 860., "activity", ACCENT, i18n::t("运维中心"))
            .h(relative(0.9))
            .gap_2()
            .child(
                row()
                    .gap_1()
                    .flex_wrap()
                    .children(VIEWS.iter().map(|&(view, id, title)| {
                        btn(id, i18n::t(title))
                            .selected(view == e.view)
                            .disabled_when(!home, i18n::t("请先完成或返回当前操作"))
                            .on_click(cx.listener(move |d, _, w, cx| d.ops_switch(view, w, cx)))
                    })),
            )
            .child(match e.view {
                View::Health | View::Processes => self.health_view(e, cx),
                View::Batch => self.batch_view(e, cx),
                View::Forwards => self.forwards_view(e, cx),
                View::Audit => self.audit_view(e, cx),
            })
            .when_some(e.note.clone(), |s, n| s.child(muted(n)))
            .child(
                row()
                    .flex_shrink_0()
                    .gap_2()
                    .child(
                        muted(if home {
                            i18n::t("关闭面板后，已启动的任务继续运行。")
                        } else {
                            i18n::t("Esc 返回，未确认的操作不会执行。")
                        })
                        .min_w_0()
                        .flex_1(),
                    )
                    .child(
                        btn(
                            "ops-back",
                            if home {
                                i18n::t("关闭")
                            } else {
                                i18n::t("返回")
                            },
                        )
                        .on_click(cx.listener(|d, _, w, cx| {
                            if !d.back_ops(w, cx) {
                                d.close_tool(w, cx);
                            }
                        })),
                    ),
            )
    }
    fn pages(&self, e: &Editor, total: usize, cx: &Context<Self>) -> Div {
        let last = total.saturating_sub(1) / 40;
        let page = e.page.min(last);
        row()
            .gap_2()
            .flex_shrink_0()
            .child(muted(i18n::fmt!(
                "共 {total} 项   {}/{}",
                "{total} items   {}/{}",
                page + 1,
                last + 1
            )))
            .child(
                btn("ops-prev", i18n::t("上一页"))
                    .disabled_when(page == 0, i18n::t("已经是第一页"))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        if let Some(e) = d.ops_mut() {
                            e.page = page.saturating_sub(1);
                            cx.notify();
                        }
                    })),
            )
            .child(
                btn("ops-next", i18n::t("下一页"))
                    .disabled_when(page == last, i18n::t("已经是最后一页"))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        if let Some(e) = d.ops_mut() {
                            e.page = (page + 1).min(last);
                            cx.notify();
                        }
                    })),
            )
    }
}

#[cfg(feature = "ui-smoke")]
impl Workspace {
    pub(crate) fn ops_report(&self) -> Option<batch::Snapshot> {
        self.ops
            .job
            .as_ref()
            .map(|j| j.control.updates.borrow().clone())
    }
    pub(crate) fn ops_tunnel(&self) -> Option<tunnel::Stage> {
        self.ops
            .forwards
            .first()
            .map(|f| f.control.status.borrow().stage)
    }
    pub(crate) fn ops_audit_count(&self) -> Option<usize> {
        self.ops_editor()
            .and_then(|e| e.journal.as_ref())
            .map(|s| s.data.records.len())
    }
}
