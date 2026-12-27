//! Opt-in, read-only Linux samples. The basic sampler does not enumerate
//! processes. No terminal text, credentials or command lines are collected.
mod parse;

use super::{
    Outcome, Remote,
    audit::{self, Action, Record},
};
use crate::{CancellationToken, profile::ProfileId};
use anyhow::{Result, bail, ensure};
use std::{
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{runtime::Handle, sync::watch};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub used: u64,
    pub total: u64,
}
#[derive(Clone, Debug)]
pub struct Process {
    pid: u32,
    name: String,
    birth: u64,
    name_hex: String,
    ticks: u64,
    cpu: Option<f64>,
    memory: Option<u64>,
}
impl Process {
    pub fn pid(&self) -> u32 {
        self.pid
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn cpu(&self) -> Option<f64> {
        self.cpu
    }
    pub fn memory(&self) -> Option<u64> {
        self.memory
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sort {
    Pid,
    Name,
    Cpu,
    Memory,
}

#[derive(Debug)]
pub struct Sample {
    pub timestamp: String,
    pub instant: Instant,
    pub latency: Duration,
    pub cpu: Option<f64>,
    pub memory: Option<Usage>,
    pub swap: Option<Usage>,
    pub root: Option<Usage>,
    pub temporary: Option<Usage>,
    /// Bytes/second over all non-loopback interfaces.
    pub network: Option<(f64, f64)>,
    pub load: Option<[f64; 3]>,
    pub uptime: Option<Duration>,
    pub os: Option<String>,
    pub kernel: Option<String>,
    pub partial: bool,
    processes: Vec<Process>,
    boot: Option<Uuid>,
    basis: parse::Counters,
}
impl Sample {
    pub fn stale(&self, interval: Duration) -> bool {
        self.instant.elapsed() > interval * 2 + Duration::from_secs(2)
    }
    pub fn processes(&self) -> &[Process] {
        &self.processes
    }
    pub fn matching(&self, query: &str, sort: Sort, reverse: bool) -> Vec<&Process> {
        let query = query.trim().to_lowercase();
        let mut list = self
            .processes
            .iter()
            .filter(|p| {
                if query.is_empty() {
                    return true;
                }
                if let Some(v) = query.strip_prefix("cpu>") {
                    return threshold(p.cpu, v);
                }
                if let Some(v) = query.strip_prefix("mem>") {
                    return threshold(p.memory.map(|m| m as f64 / 1048576.), v);
                }
                p.pid.to_string().contains(&query) || p.name.to_lowercase().contains(&query)
            })
            .collect::<Vec<_>>();
        list.sort_by(|a, b| {
            let ord = match sort {
                Sort::Pid => a.pid.cmp(&b.pid),
                Sort::Name => a.name.cmp(&b.name),
                Sort::Cpu => a
                    .cpu
                    .partial_cmp(&b.cpu)
                    .unwrap_or(std::cmp::Ordering::Equal),
                Sort::Memory => a.memory.cmp(&b.memory),
            };
            (if reverse { ord.reverse() } else { ord }).then_with(|| a.pid.cmp(&b.pid))
        });
        list
    }
}
fn threshold(value: Option<f64>, raw: &str) -> bool {
    value.is_some_and(|v| raw.trim().parse::<f64>().is_ok_and(|n| v > n))
}

#[derive(Clone, Default)]
pub struct Status {
    pub sample: Option<Arc<Sample>>,
    pub error: Option<&'static str>,
}

pub struct Monitor {
    stop: CancellationToken,
    original: Remote,
    pub updates: watch::Receiver<Status>,
    pub interval: Duration,
    pub processes: bool,
}
impl Drop for Monitor {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

impl Monitor {
    /// A stop can be requested only against an identity from the latest sample
    /// of this exact SSH connection. A refresh during review cannot retarget it.
    pub fn select_displayed(&self, displayed: &Sample, pid: u32) -> Result<Selection> {
        let selection = self.select(pid)?;
        ensure!(
            Some(selection.boot) == displayed.boot
                && displayed.processes.iter().any(|shown| shown.pid == pid
                    && shown.birth == selection.process.birth
                    && shown.name_hex == selection.process.name_hex),
            i18n::t("进程身份已变化，请刷新")
        );
        Ok(selection)
    }
    pub fn select(&self, pid: u32) -> Result<Selection> {
        let current = self.updates.borrow();
        let Some(s) = current.sample.as_ref() else {
            bail!(i18n::t("尚未采集进程"))
        };
        ensure!(
            self.processes
                && self.original.live()
                && !s.stale(self.interval)
                && current.error.is_none(),
            i18n::t("请先刷新有效进程列表")
        );
        let Some(boot) = s.boot else {
            bail!(i18n::t("无法读取启动标识，禁止发送信号"))
        };
        let Some(process) = s
            .processes
            .iter()
            .find(|p| p.pid == pid && p.pid > 1 && p.birth > 0)
        else {
            bail!(i18n::t("进程已退出或受保护"))
        };
        Ok(Selection {
            process: process.clone(),
            boot,
            original: self.original.clone(),
            observed: s.instant,
        })
    }
}

pub struct Selection {
    process: Process,
    original: Remote,
    boot: Uuid,
    observed: Instant,
}
pub struct SignalResult {
    pub outcome: Outcome,
    pub note: &'static str,
    pub audit_failed: bool,
}
impl Selection {
    pub fn process(&self) -> &Process {
        &self.process
    }
    pub fn same(&self, remote: &Remote) -> bool {
        self.original.same_connection(remote)
    }
    pub async fn confirm(
        self,
        dir: &Path,
        id: ProfileId,
        cancel: &CancellationToken,
    ) -> Result<SignalResult> {
        ensure!(
            !id.is_nil()
                && self.original.live()
                && self.observed.elapsed() < Duration::from_secs(90),
            i18n::t("选择已过期，请重新核对")
        );
        let p = &self.process;
        let mut record = Record::begin(Uuid::new_v4(), id, Action::Terminate);
        audit::write(dir, vec![record.clone()], true).await?;
        // Only decimal numbers, canonical UUID and hex-encoded bytes cross
        // the shell boundary, never an unquoted process or host name.
        let command = format!(
            "python3 -I - {} {} {} {} <<'NEXTERM_PIDFD'\n{}\nNEXTERM_PIDFD",
            p.pid,
            p.birth,
            self.boot.simple(),
            p.name_hex,
            include_str!("metrics/terminate.py")
        );
        let r = self
            .original
            .exec(&command, Duration::from_secs(8), cancel, 1024)
            .await;
        let note = match r.code {
            Some(0) => i18n::t("已发送 SIGTERM，请刷新进程核对"),
            Some(65) => i18n::t("进程身份已变化，未发送"),
            Some(66) => i18n::t("进程已退出"),
            Some(69 | 126 | 127) => i18n::t("需要支持 pidfd 的 Linux 与 Python 3.9+，未发送"),
            Some(77) => i18n::t("权限不足，未发送"),
            Some(_) => i18n::t("终止请求失败，请核对进程"),
            None => r.note,
        };
        record.outcome = r.outcome;
        let audit_failed = audit::write(dir, vec![record], false).await.is_err();
        Ok(SignalResult {
            outcome: r.outcome,
            note,
            audit_failed,
        })
    }
}

impl Remote {
    pub fn monitor(&self, rt: &Handle, seconds: u32, processes: bool) -> Result<Monitor> {
        ensure!(self.live(), i18n::t("SSH 连接已关闭"));
        ensure!(
            (1..=3600).contains(&seconds),
            i18n::t("采集间隔需在 1–3600 秒之间")
        );
        let interval = Duration::from_secs(seconds.into());
        let (tx, updates) = watch::channel(Status::default());
        let stop = self.stop.child_token();
        let signal = stop.clone();
        let remote = self.clone();
        rt.spawn(async move {
            let command = format!(
                "sh -s -- {} <<'NEXTERM_LINUX'\n{}\nNEXTERM_LINUX",
                if processes { "processes" } else { "basic" },
                include_str!("metrics/sample.sh")
            );
            let mut ticker = tokio::time::interval(interval);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    biased;
                    _=signal.cancelled()=>break,
                    _=ticker.tick()=>()
                }
                let r = remote
                    .exec(&command, Duration::from_secs(12), &signal, 3 * 1024 * 1024)
                    .await;
                if signal.is_cancelled() {
                    break;
                }
                let old = tx.borrow().sample.clone();
                let data = if r.truncated {
                    Err(i18n::t("采样过大，已丢弃"))
                } else if r.outcome != Outcome::Success {
                    Err(match r.code {
                        Some(69) => i18n::t("主机未提供 Linux /proc，已停止"),
                        Some(_) => i18n::t("主机拒绝采集或缺少工具"),
                        None => r.note,
                    })
                } else {
                    parse::snapshot(&r.output, old.as_deref(), r.latency)
                };
                match data {
                    Ok(s) => tx.send_replace(Status {
                        sample: Some(Arc::new(s)),
                        error: None,
                    }),
                    Err(e) => tx.send_replace(Status {
                        sample: old,
                        error: Some(e),
                    }),
                };
                if r.code == Some(69) || !remote.live() {
                    break;
                }
            }
        });
        Ok(Monitor {
            updates,
            stop,
            interval,
            processes,
            original: self.clone(),
        })
    }
}
