//! The global view is indexed by tab identity, connection generation and
//! job ID. Labels, file paths and list positions never route an action.
mod controls;
mod view;

use super::{Pane, Workspace};
use crate::tab::Tab;
use crate::{
    files::{self, JobId, Row, Stage, Status},
    tab::{Page, Phase, TabId},
    ui::*,
};
use controls::Focus;
pub(super) use controls::QueueView;
use gpui::{prelude::*, *};
use nexterm_session::Operation;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Key {
    pub tab: TabId,
    pub generation: u64,
    pub job: JobId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Action {
    Cancel,
    Retry,
    Visit,
    Details,
}

#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Active,
    Waiting,
    Attention,
    Finished,
}

fn category(r: &Row<'_>) -> Filter {
    if r.attention() || r.stage == Stage::Done(Status::Failed) {
        Filter::Attention
    } else if r.stage == Stage::Waiting {
        Filter::Waiting
    } else if r.finished() {
        Filter::Finished
    } else {
        Filter::Active
    }
}

const FILTERS: [(Filter, &str); 5] = [
    (Filter::All, "全部"),
    (Filter::Active, "传输中"),
    (Filter::Waiting, "等待中"),
    (Filter::Attention, "待处理"),
    (Filter::Finished, "已结束"),
];

#[derive(Clone, Copy)]
struct Entry {
    key: Key,
    filter: Filter,
    action: Option<Action>,
}

#[derive(Default)]
struct Projection {
    entries: Vec<Entry>,
    counts: [usize; 5],
    // Independent of the current filter. Failed records can be both
    // actionable and clearable. Unresolved commits and cleanup never are.
    clear: Vec<Key>,
}

fn primary_action(tab: &Tab, r: &Row<'_>) -> Option<Action> {
    if tab.blocked() {
        return None;
    }
    match r.stage {
        Stage::Waiting | Stage::Running => Some(Action::Cancel),
        _ if r.retryable() && tab.can_queue_retry() => Some(Action::Retry),
        _ if r.attention() || (r.retryable() && tab.phase == Phase::Closed) => Some(Action::Visit),
        _ => None,
    }
}

impl Projection {
    fn read(ui: &Workspace, cx: &App) -> Self {
        let mut result = Self::default();
        for tab in &ui.tabs {
            let t = tab.read(cx);
            for r in t.files.rows() {
                let filter = category(&r);
                let key = Key {
                    tab: t.id,
                    generation: t.generation,
                    job: r.id,
                };
                result.counts[Filter::All as usize] += 1;
                result.counts[filter as usize] += 1;
                if r.finished() {
                    result.clear.push(key);
                }
                if ui.queue.filter == Filter::All || ui.queue.filter == filter {
                    result.entries.push(Entry {
                        key,
                        filter,
                        action: primary_action(t, &r),
                    });
                }
            }
        }
        result.entries.sort_unstable_by_key(|entry| {
            let id = entry.key.job.0;
            match entry.filter {
                Filter::Attention => (0, id),
                Filter::Active => (1, id),
                Filter::Waiting => (2, id),
                _ => (3, u64::MAX - id),
            }
        });
        result
    }

    fn index(&self, key: Key) -> Option<usize> {
        self.entries.iter().position(|item| item.key == key)
    }
}

impl Workspace {
    fn queue_lookup<'a>(&'a self, key: Key, cx: &'a App) -> Option<(&'a Tab, Row<'a>)> {
        let t = self.tab(key.tab, cx)?.read(cx);
        if t.generation != key.generation {
            return None;
        }
        t.files.rows().find(|row| row.id == key.job).map(|r| (t, r))
    }

    pub(crate) fn queue_action(
        &mut self,
        key: Key,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pane != Pane::Queue || self.blocked() || self.queue.details.is_some() {
            return;
        }
        let Some((t, r)) = self.queue_lookup(key, cx) else {
            return;
        };
        if t.blocked()
            || (self.queue.filter != Filter::All && self.queue.filter != category(&r))
            || (matches!(action, Action::Cancel | Action::Retry)
                && primary_action(t, &r) != Some(action))
        {
            return;
        }
        let tab = self.tab(key.tab, cx).unwrap().clone();
        self.queue.select(key);
        match action {
            Action::Visit => {
                self.select_tab(key.tab, w, cx);
                tab.update(cx, |t, cx| {
                    if t.page == Page::Reconnect {
                        t.show_terminal(w, cx)
                    }
                    t.files.hidden = false;
                    cx.notify();
                });
            }
            Action::Details => {
                // Closing details returns to the same operation, even if
                // progress updates move its row while the dialog is open.
                self.queue.focus = Focus::Command(Action::Details);
                self.queue.details = Some((key, DecisionFocus::default()));
            }
            Action::Cancel => tab.update(cx, |t, cx| {
                t.files.cancel_job(key.job);
                cx.notify();
            }),
            Action::Retry => tab.update(cx, |t, cx| {
                t.retry_job(key.job);
                cx.notify();
            }),
        }
        cx.notify();
    }

    fn clear_queue(&mut self, expected: &[Key], cx: &mut Context<Self>) {
        if self.pane != Pane::Queue
            || self.blocked()
            || self.queue.details.is_some()
            || expected.is_empty()
            || Projection::read(self, cx).clear != expected
        {
            return;
        }
        for tab in &self.tabs {
            tab.update(cx, |t, cx| {
                t.files.clear_finished();
                cx.notify();
            });
        }
        self.queue.reset_focus();
        cx.notify();
    }

    pub(super) fn queue_details(&self, cx: &Context<Self>) -> Div {
        let Some((key, focus)) = &self.queue.details else {
            return div();
        };
        let mut details = focus.body("queue-details");
        let Some((tab, row)) = self.queue_lookup(*key, cx) else {
            return div();
        };
        let state = row
            .stage
            .present(row.operation, row.total, row.cleanup.is_some());
        details = details
            .child(endpoint::target(key.tab, &tab.target.profile))
            .child(row.details());
        let expected = *key;
        decision::overlay(CLOSE_SCRIM).child(
            decision::panel(
                "queue-details-title",
                520.,
                "file",
                state.color,
                state.title,
            )
            .child(details)
            .child(decision::help())
            .child(
                decision::actions()
                    .child(
                        Button::new("queue-details-close", i18n::t("返回"))
                            .focused(focus.selected(false))
                            .on_click(cx.listener(move |d, _, _, cx| {
                                d.answer_queue_details(expected, false, cx)
                            })),
                    )
                    .child(
                        Button::new("queue-copy", i18n::t("复制路径"))
                            .glyph("copy")
                            .focused(focus.selected(true))
                            .on_click(cx.listener(move |d, _, _, cx| {
                                d.answer_queue_details(expected, true, cx)
                            })),
                    ),
            ),
        )
    }

    fn answer_queue_details(&mut self, key: Key, copy: bool, cx: &mut Context<Self>) {
        if self.pane != Pane::Queue
            || self.blocked()
            || self.queue.details.as_ref().is_none_or(|(k, _)| *k != key)
        {
            return;
        }
        if copy
            && let Some((_, row)) = self.queue_lookup(key, cx)
            && let Some(owner) = self.tab(key.tab, cx).cloned()
        {
            let paths = row.paths();
            owner.update(cx, |tab, cx| tab.write_clipboard(paths, cx));
            self.queue.copied = Some(key);
        }
        self.queue.details = None;
        cx.notify();
    }
}
