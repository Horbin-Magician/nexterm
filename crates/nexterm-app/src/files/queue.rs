//! One FIFO per SSH connection. The global queue is a projection of these
//! records; it never owns a spare SSH handle, ticket or copy of a password.
use super::{Explorer, Job, JobId, Phase, Report, Status, Tab};
use anyhow::{Context as _, Result, ensure};
use nexterm_session::{Collision, Operation};
use std::{borrow::Cow, collections::VecDeque};

const MAX_WAITING: usize = 64;
const MAX_HISTORY: usize = 128;

struct Pending {
    id: JobId,
    operation: Operation,
}

impl Pending {
    fn new(operation: Operation) -> Self {
        Self {
            id: JobId::next(),
            operation,
        }
    }
    fn finish(self, status: Status, message: String) -> Report {
        Report {
            id: self.id,
            operation: self.operation,
            bytes: 0,
            status,
            message,
            cleanup: None,
        }
    }
}

#[derive(Default)]
pub(super) struct Queue {
    waiting: VecDeque<Pending>,
    history: VecDeque<Report>,
}

impl Queue {
    fn add_batch(&mut self, operations: Vec<Operation>) -> Result<()> {
        let free = MAX_WAITING - self.waiting.len();
        ensure!(
            operations.len() <= free,
            i18n::fmt!(
                "队列还可加入 {free} 个文件，本次选择未入队",
                "Only {free} more files fit in the queue. Nothing was added."
            )
        );
        self.waiting
            .extend(operations.into_iter().map(Pending::new));
        Ok(())
    }

    fn archive(&mut self, report: Report) {
        debug_assert!(!report.needs_decision());
        self.history.push_front(report);
        self.history.truncate(MAX_HISTORY);
    }

    fn cancel(&mut self, id: JobId) -> bool {
        let Some(i) = self.waiting.iter().position(|p| p.id == id) else {
            return false;
        };
        let pending = self.waiting.remove(i).unwrap();
        self.archive(pending.finish(Status::Cancelled, i18n::t("已从队列中取消").into()));
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Running,
    Cancelling,
    Committing,
    Waiting,
    Done(Status),
}

pub(crate) struct Row<'a> {
    pub id: JobId,
    pub operation: &'a Operation,
    pub stage: Stage,
    pub percent: Option<u8>,
    pub bytes: u64,
    pub total: Option<u64>,
    pub cleanup: Option<&'a str>,
    pub detail: Cow<'a, str>,
}

impl Row<'_> {
    pub fn attention(&self) -> bool {
        self.cleanup.is_some()
            || matches!(
                self.stage,
                Stage::Done(Status::Conflict | Status::Review | Status::Paused)
            )
    }
    pub fn finished(&self) -> bool {
        matches!(self.stage, Stage::Done(_)) && !self.attention()
    }
    pub fn retryable(&self) -> bool {
        self.cleanup.is_none()
            && matches!(self.stage, Stage::Done(Status::Failed | Status::Cancelled))
    }
}

impl Explorer {
    pub fn percent(&self) -> Option<u8> {
        self.active.as_ref().and_then(Job::percent)
    }
    pub fn waiting_count(&self) -> usize {
        self.queue.waiting.len()
    }
    pub fn outstanding(&self) -> usize {
        self.waiting_count()
            + usize::from(self.transferring())
            + self.managed
            + usize::from(self.draft)
    }
    pub fn busy(&self) -> bool {
        self.outstanding() != 0
    }
    pub fn needs_decision(&self) -> bool {
        self.report.as_ref().is_some_and(Report::needs_decision)
    }
    pub fn attention(&self) -> bool {
        self.needs_decision()
            || self
                .report
                .iter()
                .chain(&self.queue.history)
                .any(|r| r.status == Status::Failed)
    }
    pub(super) fn has_capacity(&self) -> bool {
        self.waiting_count() < MAX_WAITING
    }

    pub(super) fn archive_report(&mut self) {
        if let Some(report) = self.report.take() {
            self.queue.archive(report);
        }
    }

    pub fn cancel_waiting(&mut self) {
        while let Some(p) = self.queue.waiting.pop_front() {
            self.queue
                .archive(p.finish(Status::Cancelled, i18n::t("连接已结束，未执行").into()));
        }
    }

    pub fn cancel_job(&mut self, id: JobId) -> bool {
        if let Some(job) = self.active.as_ref().filter(|j| j.id == id) {
            job.ticket.cancel()
        } else {
            self.queue.cancel(id)
        }
    }

    #[cfg(feature = "ui-smoke")]
    pub(crate) fn fill_history(&mut self, root: &std::path::Path) {
        assert!(!self.busy() && self.report.is_none() && self.queue.history.is_empty());
        for i in 0..MAX_HISTORY {
            let filename = format!("构建日志-{i:03}.txt");
            let pending = Pending::new(Operation::Upload {
                remote: format!("/docs/{filename}"),
                local: root.join(filename),
            });
            let status = [
                Status::Success,
                Status::Failed,
                Status::Cancelled,
                Status::Skipped,
            ][i % 4];
            self.queue
                .archive(pending.finish(status, "回归夹具".into()));
        }
    }

    pub fn clear_finished(&mut self) {
        self.queue.history.clear();
        if !self.needs_decision() {
            self.report = None;
        }
    }

    pub fn rows(&self) -> impl Iterator<Item = Row<'_>> {
        let active = self.active.iter().map(|job| {
            let stage = job.stage();
            Row {
                id: job.id,
                operation: &job.operation,
                stage,
                bytes: job.bytes,
                total: job.total,
                percent: job.percent(),
                cleanup: None,
                detail: job.speed().into(),
            }
        });
        let waiting = self.queue.waiting.iter().map(|p| Row {
            id: p.id,
            operation: &p.operation,
            stage: Stage::Waiting,
            bytes: 0,
            total: None,
            percent: None,
            cleanup: None,
            detail: if self.needs_decision() {
                i18n::t("等待处理前一项").into()
            } else {
                i18n::t("等待同一标签的前序任务").into()
            },
        });
        let results = self.report.iter().chain(&self.queue.history).map(|r| Row {
            id: r.id,
            operation: &r.operation,
            stage: Stage::Done(r.status),
            bytes: r.bytes,
            total: None,
            percent: (r.status == Status::Success).then_some(100),
            cleanup: r.cleanup.as_deref(),
            detail: r.message.as_str().into(),
        });
        active.chain(waiting).chain(results)
    }
}

impl Tab {
    // A retry made from a queue row must target this exact report. Opening
    // another record or a new attempt makes callbacks for stale rows inert.
    pub fn retry_job(&mut self, id: JobId) -> bool {
        if !self.can_queue_retry() {
            return false;
        }
        if self
            .files
            .report
            .as_ref()
            .is_some_and(|r| r.id == id && r.can_retry())
        {
            self.retry_file(Collision::Ask);
            return !self.files.report.as_ref().is_some_and(|r| r.id == id);
        }
        let Some(i) = self
            .files
            .queue
            .history
            .iter()
            .position(|r| r.id == id && r.can_retry())
        else {
            return false;
        };
        let r = self.files.queue.history.remove(i).unwrap();
        self.files
            .queue
            .waiting
            .push_back(Pending::new(r.operation));
        self.pump_queue();
        true
    }

    pub fn can_queue_retry(&self) -> bool {
        self.browse_available() && self.files.has_capacity() && !self.files.needs_decision()
    }

    pub(super) fn enqueue(&mut self, operations: Vec<Operation>) -> Result<()> {
        ensure!(self.can_queue_retry(), i18n::t("当前标签的队列不可用"));
        self.files.queue.add_batch(operations)?;
        self.pump_queue();
        Ok(())
    }

    fn send_file(&self, id: JobId, operation: &Operation, collision: Collision) -> Result<Job> {
        let session = self.session.as_ref().context(i18n::t("SSH 未连接"))?;
        let ticket = if self.files.checked {
            session.request_checked(operation.clone(), collision)?
        } else {
            session.request_with_collision(operation.clone(), collision)?
        };
        Ok(Job::new(id, ticket, operation.clone()))
    }

    /// Resolve or retry the front item before any later work on this tab.
    pub(super) fn start_transfer(
        &mut self,
        operation: Operation,
        collision: Collision,
    ) -> Result<()> {
        ensure!(
            self.browse_available() && !self.files.transferring(),
            i18n::t("文件服务暂不可用")
        );
        let job = self.send_file(JobId::next(), &operation, collision)?;
        self.files.report = None;
        self.files.active = Some(job);
        Ok(())
    }

    pub(crate) fn pump_queue(&mut self) {
        if self.phase != Phase::Live
            || self.blocked()
            || self.files.transferring()
            || self.files.needs_decision()
        {
            return;
        }
        while let Some(p) = self.files.queue.waiting.pop_front() {
            self.files.archive_report();
            match self.send_file(p.id, &p.operation, Collision::Ask) {
                Ok(job) => {
                    self.files.active = Some(job);
                    break;
                }
                Err(e) => self.files.report = Some(p.finish(Status::Failed, e.to_string())),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pending(name: &str) -> Pending {
        Pending::new(Operation::Upload {
            remote: format!("/a/{name}"),
            local: name.into(),
        })
    }

    #[test]
    fn cancellation_is_addressed_not_positional_and_keeps_fifo() {
        let mut x = Explorer::default();
        let mut y = Explorer::default();
        let a = pending("same");
        let b = pending("same");
        let c = pending("same");
        let ids = [a.id, b.id, c.id];
        x.queue.waiting.extend([a, b, c]);
        y.queue.waiting.push_back(pending("same"));
        assert!(!y.cancel_job(ids[1]));
        assert!(x.cancel_job(ids[1]));
        assert!(!x.cancel_job(ids[1]));
        assert_eq!(x.waiting_count(), 2);
        assert_eq!(
            x.rows().map(|r| r.id).collect::<Vec<_>>(),
            [ids[0], ids[2], ids[1]]
        );
        assert!(x.rows().nth(2).unwrap().retryable());
        x.cancel_waiting();
        assert!(!x.busy());
        assert_eq!(y.outstanding(), 1);
        assert_eq!(x.rows().count(), 3);
    }

    #[test]
    fn failures_remain_visible_after_the_next_job_finishes() {
        let mut x = Explorer::default();
        x.queue
            .archive(pending("first").finish(Status::Failed, "failed".into()));
        x.report = Some(pending("second").finish(Status::Success, String::new()));
        assert!(x.attention() && !x.needs_decision());
        assert!(x.rows().nth(1).unwrap().retryable());
        x.archive_report();
        assert!(x.attention() && x.rows().count() == 2);
        x.clear_finished();
        assert!(!x.attention() && x.rows().next().is_none());
    }

    #[test]
    fn clear_never_loses_conflicts_or_uncertain_cleanup() {
        for status in [
            Status::Conflict,
            Status::Review,
            Status::Success,
            Status::Cancelled,
        ] {
            let mut x = Explorer::default();
            let mut report = pending("dest").finish(status, String::new());
            if matches!(status, Status::Success | Status::Cancelled) {
                report.cleanup = Some("/temp".into());
            }
            x.report = Some(report);
            x.queue.waiting.push_back(pending("second"));
            x.clear_finished();
            assert_eq!(x.rows().count(), 2);
            assert!(x.rows().nth(1).unwrap().attention() && !x.rows().nth(1).unwrap().retryable());
            x.stop(false);
            x.connected(true);
            assert!(!x.busy() && x.needs_decision());
            assert_eq!(
                x.rows().nth(1).unwrap().stage,
                Stage::Done(Status::Cancelled)
            );
            x.connected(false);
            assert!(x.rows().next().is_none());
        }
    }

    #[test]
    fn batch_admission_rejects_all_if_only_some_fit() {
        let mut q = Queue::default();
        q.waiting.push_back(pending("existing"));
        let first = q.waiting[0].id;
        let operation = pending("next").operation;
        assert!(q.add_batch(vec![operation.clone(); MAX_WAITING]).is_err());
        assert_eq!(q.waiting.len(), 1);
        assert_eq!(q.waiting[0].id, first);
        q.add_batch(vec![operation; MAX_WAITING - 1]).unwrap();
        assert_eq!(q.waiting.len(), MAX_WAITING);
    }

    #[test]
    fn waiting_and_history_are_bounded_and_disconnect_never_replays() {
        let mut x = Explorer::default();
        for _ in 0..3 {
            for _ in 0..MAX_WAITING {
                x.queue.waiting.push_back(pending("x"));
            }
            assert!(!x.has_capacity());
            x.stop(true);
            x.connected(true);
            assert!(x.has_capacity() && !x.busy());
        }
        assert_eq!(x.rows().count(), MAX_HISTORY);
        assert!(x.rows().all(|r| r.retryable()));
    }
}
