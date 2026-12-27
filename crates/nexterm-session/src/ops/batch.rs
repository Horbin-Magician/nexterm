//! Each approved row gets a new SSH session channel and a separate exit
//! status. No stdin, authentication, fallback connection or retry is implied.
use super::{
    Outcome, Remote,
    audit::{self, Action, Record},
    printable,
};
use crate::{CancellationToken, profile::ProfileId};
use anyhow::{Result, ensure};
use std::{collections::VecDeque, path::PathBuf, sync::Arc, time::Duration};
use tokio::{runtime::Handle, sync::watch, task::JoinSet};
use uuid::Uuid;
use zeroize::Zeroizing;

#[derive(Clone)]
pub struct Target {
    pub profile: ProfileId,
    pub production: bool,
    pub connection: Remote,
}

pub struct Review {
    pub targets: Vec<Target>,
    pub command: Zeroizing<String>,
    pub parallel: usize,
    pub seconds: u32,
    pub stop_on_failure: bool,
}
impl Review {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=64).contains(&self.targets.len()),
            i18n::t("一次可选择 1–64 台在线主机")
        );
        ensure!(
            (1..=16).contains(&self.parallel),
            i18n::t("并发数需在 1–16 之间")
        );
        ensure!(
            (1..=86_400).contains(&self.seconds),
            i18n::t("超时需在 1–86400 秒之间")
        );
        ensure!(
            !self.command.trim().is_empty()
                && self.command.len() <= 64 * 1024
                && printable(self.command.as_bytes()) == *self.command,
            i18n::t("请输入不含控制序列的命令，最长 64 KiB")
        );
        for (i, t) in self.targets.iter().enumerate() {
            ensure!(
                !t.profile.is_nil() && t.connection.live(),
                i18n::t("连接已变化，请重新选择在线主机")
            );
            ensure!(
                !self.targets[..i]
                    .iter()
                    .any(|a| a.connection.same_connection(&t.connection) || a.profile == t.profile),
                i18n::t("同一会话配置只能选择一次")
            );
        }
        Ok(())
    }
    pub fn production(&self) -> bool {
        self.targets.iter().any(|t| t.production)
    }
    pub fn start(
        self,
        runtime: &Handle,
        dir: PathBuf,
        production_confirmed: bool,
    ) -> Result<Control> {
        self.validate()?;
        ensure!(
            !self.production() || production_confirmed,
            i18n::t("需要单独确认生产主机清单")
        );
        let job = Uuid::new_v4();
        let stop = CancellationToken::new();
        let individual = self
            .targets
            .iter()
            .map(|_| stop.child_token())
            .collect::<Vec<_>>();
        let tasks = self
            .targets
            .iter()
            .map(|t| Task {
                record: Record::begin(job, t.profile, Action::Batch),
                state: State::Queued,
                code: None,
                note: i18n::t("排队中"),
                elapsed: Duration::ZERO,
                output: Arc::default(),
                truncated: false,
            })
            .collect();
        let (tx, updates) = watch::channel(Snapshot {
            job,
            tasks,
            warning: None,
            done: false,
        });
        runtime.spawn(execute(self, dir, individual.clone(), tx));
        Ok(Control {
            updates,
            stop,
            individual,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Queued,
    Running,
    Complete(Outcome),
}

#[derive(Clone)]
pub struct Task {
    pub record: Record,
    pub state: State,
    pub code: Option<u32>,
    pub note: &'static str,
    pub elapsed: Duration,
    pub output: Arc<Zeroizing<String>>,
    pub truncated: bool,
}
impl Task {
    fn finish(&mut self, outcome: Outcome, note: &'static str) {
        self.state = State::Complete(outcome);
        self.record.outcome = outcome;
        self.note = note;
    }
}

#[derive(Clone)]
pub struct Snapshot {
    pub job: Uuid,
    pub tasks: Vec<Task>,
    pub warning: Option<String>,
    pub done: bool,
}
impl Snapshot {
    pub fn count(&self, outcome: Outcome) -> usize {
        self.tasks
            .iter()
            .filter(|t| t.state == State::Complete(outcome))
            .count()
    }
    fn records(&self) -> Vec<Record> {
        self.tasks.iter().map(|t| t.record.clone()).collect()
    }
}

/// Keep this handle while the results sheet is open or minimized. Dropping
/// it prevents queued work from starting, even if a view is destroyed.
pub struct Control {
    pub updates: watch::Receiver<Snapshot>,
    stop: CancellationToken,
    individual: Vec<CancellationToken>,
}
impl Drop for Control {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
impl Control {
    pub fn cancel(&self) {
        self.stop.cancel();
    }
    pub fn cancel_one(&self, index: usize) {
        if let Some(t) = self.individual.get(index) {
            t.cancel();
        }
    }
    pub fn stopping(&self, index: usize) -> bool {
        self.individual
            .get(index)
            .is_some_and(CancellationToken::is_cancelled)
    }
}

async fn execute(
    review: Review,
    dir: PathBuf,
    stops: Vec<CancellationToken>,
    tx: watch::Sender<Snapshot>,
) {
    let records = tx.borrow().records();
    if let Err(err) = audit::write(&dir, records, true).await {
        tx.send_modify(|s| {
            s.warning = Some(i18n::fmt!(
                "无法写入审计，已阻止发送。{err}",
                "Audit write failed. Send blocked. {err}"
            ));
            s.done = true;
            for t in &mut s.tasks {
                t.finish(Outcome::Failure, i18n::t("审计失败，未发送"));
            }
        });
        return;
    }
    let mut pending = review
        .targets
        .into_iter()
        .enumerate()
        .zip(stops)
        .collect::<VecDeque<_>>();
    let mut running = JoinSet::new();
    let command = Arc::new(review.command);
    let mut cancel_remaining = false;
    loop {
        while running.len() < review.parallel
            && let Some(((i, t), stop)) = pending.pop_front()
        {
            if stop.is_cancelled() || cancel_remaining {
                tx.send_modify(|s| {
                    s.tasks[i].finish(Outcome::Cancelled, i18n::t("排队取消，未发送"))
                });
                continue;
            }
            tx.send_modify(|s| {
                s.tasks[i].state = State::Running;
                s.tasks[i].note = i18n::t("等待独立通道返回退出状态");
            });
            let command = command.clone();
            let limit = Duration::from_secs(review.seconds.into());
            running.spawn(async move {
                let report = t.connection.exec(&command, limit, &stop, 32 * 1024).await;
                (i, report)
            });
        }
        let Some(result) = running.join_next().await else {
            break;
        };
        match result {
            Ok((i, r)) => {
                if review.stop_on_failure && r.outcome != Outcome::Success {
                    cancel_remaining = true;
                }
                let mut text = Zeroizing::new(printable(&r.output));
                if !r.error.is_empty() {
                    text.push_str("\n[stderr]\n");
                    text.push_str(&printable(&r.error));
                }
                tx.send_modify(move |s| {
                    let t = &mut s.tasks[i];
                    t.finish(r.outcome, r.note);
                    t.code = r.code;
                    t.elapsed = r.elapsed;
                    t.output = Arc::new(text);
                    t.truncated = r.truncated;
                });
            }
            Err(_) => cancel_remaining = true,
        }
    }
    tx.send_modify(|s| {
        for t in &mut s.tasks {
            if t.state == State::Running {
                t.finish(Outcome::Unknown, i18n::t("执行任务中断，请核对远端"));
            }
        }
    });
    let records = tx.borrow().records();
    let err = audit::write(&dir, records, false).await.err();
    tx.send_modify(|s| {
        if let Some(err) = err {
            s.warning = Some(i18n::fmt!(
                "审计更新失败，结果已保留在本窗口。{err}",
                "Audit update failed. Result retained in this window. {err}"
            ));
        }
        s.done = true;
    });
}
