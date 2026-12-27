//! Auxiliary channels on a single verified SSH transport. A handle never
//! follows a reconnect, writes to the PTY, or keeps an idle transport alive.
pub mod audit;
pub mod batch;
pub mod metrics;

use crate::{CancellationToken, Session, ssh::Client};
use russh::{ChannelMsg, Sig};
use serde::{Deserialize, Serialize};
use std::{
    sync::{Arc, OnceLock, Weak},
    time::{Duration, Instant},
};
use tokio::{sync::Semaphore, time::timeout};
use zeroize::Zeroizing;

#[derive(Clone, Default)]
pub(super) struct Slot(Arc<OnceLock<Remote>>);
impl Slot {
    pub(super) fn attach(&self, handle: &Arc<Client>, stop: CancellationToken) {
        let _ = self.0.set(Remote {
            handle: Arc::downgrade(handle),
            stop,
            slots: Arc::new(Semaphore::new(6)),
        });
    }
    pub(super) fn end(&self) {
        if let Some(r) = self.0.get() {
            r.stop.cancel();
        }
    }
}

#[derive(Clone)]
pub struct Remote {
    handle: Weak<Client>,
    stop: CancellationToken,
    slots: Arc<Semaphore>,
}

impl Session {
    pub fn operations(&self) -> Option<Remote> {
        self.operations.0.get().filter(|r| r.live()).cloned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Success,
    Failure,
    Cancelled,
    TimedOut,
    Unknown,
}
impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Success => i18n::t("成功"),
            Self::Failure => i18n::t("失败"),
            Self::Cancelled => i18n::t("已取消"),
            Self::TimedOut => i18n::t("超时"),
            Self::Unknown => i18n::t("结果未知"),
        }
    }
}

struct Execution {
    outcome: Outcome,
    code: Option<u32>,
    note: &'static str,
    elapsed: Duration,
    latency: Duration,
    output: Zeroizing<Vec<u8>>,
    error: Zeroizing<Vec<u8>>,
    truncated: bool,
}

impl Execution {
    fn pending() -> Self {
        Self {
            outcome: Outcome::Failure,
            code: None,
            note: i18n::t("未连接，未发送"),
            elapsed: Duration::ZERO,
            latency: Duration::ZERO,
            output: Zeroizing::default(),
            error: Zeroizing::default(),
            truncated: false,
        }
    }
    fn push(&mut self, data: &[u8], limit: usize, stderr: bool) {
        let dst = if stderr {
            &mut self.error
        } else {
            &mut self.output
        };
        let n = data.len().min(limit.saturating_sub(dst.len()));
        dst.extend_from_slice(&data[..n]);
        self.truncated |= n != data.len();
    }
    fn set(&mut self, outcome: Outcome, description: &'static str) {
        self.outcome = outcome;
        self.note = description;
    }
}

impl Remote {
    pub fn live(&self) -> bool {
        !self.stop.is_cancelled() && self.handle.upgrade().is_some_and(|h| !h.is_closed())
    }
    pub fn same_connection(&self, other: &Remote) -> bool {
        self.handle.ptr_eq(&other.handle)
    }
    async fn exec(
        &self,
        command: &str,
        limit: Duration,
        cancel: &CancellationToken,
        bytes: usize,
    ) -> Execution {
        use Outcome::*;
        let mut report = Execution::pending();
        let started = Instant::now();
        let Some(handle) = self.handle.upgrade() else {
            return report;
        };
        let mut channel = None;
        let mut submitted = false;
        let mut finished = false;
        let work = async {
            let Ok(_permit) = self.slots.acquire().await else {
                return;
            };
            let sent = Instant::now();
            let Ok(open) = handle.channel_open_session().await else {
                report.note = i18n::t("无法打开独立通道，未发送");
                return;
            };
            report.latency = sent.elapsed();
            let ch = channel.insert(open);
            if cancel.is_cancelled() || self.stop.is_cancelled() {
                report.set(Cancelled, i18n::t("已取消，未发送"));
                return;
            }
            submitted = true;
            report.set(Unknown, i18n::t("未收到退出状态，请在主机核对"));
            if ch.exec(true, command.as_bytes()).await.is_err() {
                return;
            }
            // There is no stdin in a batch or a sampler.
            let _ = ch.eof().await;
            while let Some(message) = ch.wait().await {
                match message {
                    ChannelMsg::Failure if !finished => {
                        report.set(Failure, i18n::t("服务端拒绝执行"));
                        return;
                    }
                    ChannelMsg::Data { data } => report.push(&data, bytes, false),
                    ChannelMsg::ExtendedData { data, .. } => report.push(&data, bytes, true),
                    ChannelMsg::ExitStatus { exit_status } if !finished => {
                        report.code = Some(exit_status);
                        report.set(
                            if exit_status == 0 { Success } else { Failure },
                            i18n::t("已收到退出码"),
                        );
                        finished = true;
                    }
                    ChannelMsg::ExitSignal { .. } if !finished => {
                        report.set(Failure, i18n::t("进程因信号退出"));
                        finished = true;
                    }
                    ChannelMsg::Close => return,
                    _ => (),
                }
            }
        };
        let interruption = tokio::select! {
            biased;
            _=cancel.cancelled()=>Some(Cancelled),
            _=self.stop.cancelled()=>Some(Unknown),
            _=tokio::time::sleep(limit)=>Some(TimedOut),
            _=work=>None,
        };
        if let Some(kind) = interruption
            && !finished
        {
            if submitted {
                report.set(
                    if kind == TimedOut { TimedOut } else { Unknown },
                    i18n::t("未收到退出状态，远程进程可能仍在运行"),
                );
                if kind != Unknown
                    && let Some(ch) = &channel
                {
                    let _ = timeout(Duration::from_millis(300), ch.signal(Sig::TERM)).await;
                }
            } else {
                report.set(
                    if kind == Unknown { Failure } else { kind },
                    i18n::t("未发送"),
                );
            }
        }
        if let Some(ch) = channel {
            let _ = timeout(Duration::from_millis(300), ch.close()).await;
        }
        report.elapsed = started.elapsed();
        report
    }
}

/// Remote text is data. These views do not interpret terminal sequences or
/// allow bidirectional overrides to rearrange nearby application labels.
pub(super) fn printable(input: &[u8]) -> String {
    String::from_utf8_lossy(input).chars().filter(|&c| matches!(c,'\n'|'\t') || !c.is_control() && !matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')).collect()
}
