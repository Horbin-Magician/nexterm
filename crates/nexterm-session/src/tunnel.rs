//! A forward owns an SSH connection, never a terminal or PTY. Each retry
//! revalidates every hop and must also match the first verified identities.
mod relay;
mod socks;

use crate::{
    CancellationToken, Challenge, Event, Trust,
    network::Plan,
    ssh::{self, Client, PathOptions, Pin},
};
use anyhow::{Context, Result, bail, ensure};
use russh::{Channel, client};
use std::{
    net::{IpAddr, SocketAddr},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    runtime::Handle,
    sync::{mpsc, watch},
    time::timeout,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    pub host: String,
    pub port: u16,
}
impl Destination {
    pub fn address(&self) -> String {
        crate::proxy::address(&self.host, self.port)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    Local(Destination),
    Remote(Destination),
    Dynamic,
}
impl Kind {
    pub fn destination(&self) -> String {
        match self {
            Self::Local(d) | Self::Remote(d) => d.address(),
            Self::Dynamic => "SOCKS5 · CONNECT".into(),
        }
    }
    pub fn label(&self) -> &'static str {
        match self {
            Self::Local(_) => i18n::t("本地 -L"),
            Self::Remote(_) => i18n::t("远程 -R"),
            Self::Dynamic => i18n::t("动态 -D"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    pub name: String,
    pub listen: SocketAddr,
    pub kind: Kind,
    pub restore: bool,
}
impl Spec {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.name.trim().is_empty()
                && self.name.len() <= 128
                && crate::ops::printable(self.name.as_bytes()) == self.name
                && !self.name.contains(char::is_control),
            i18n::t("隧道名称须在 1–128 字节内")
        );
        ensure!(
            !self.listen.ip().is_multicast(),
            i18n::t("不能使用组播监听地址")
        );
        if let Kind::Local(d) | Kind::Remote(d) = &self.kind {
            crate::validate_target(&d.host, d.port, "destination")?;
        }
        Ok(())
    }
    pub fn exposed(&self) -> bool {
        !self.listen.ip().is_loopback()
    }

    /// Expanded listeners require the *exact* address shown at confirmation.
    /// Host keys must already be trusted. A fresh manual challenge is allowed
    /// on first use only. No password or MFA response is kept for a retry.
    pub fn start(
        &self,
        runtime: &Handle,
        plan: Plan,
        trust: Trust,
        approved: Option<SocketAddr>,
    ) -> Result<(Tunnel, mpsc::Receiver<Challenge>)> {
        self.validate()?;
        ensure!(
            !self.exposed() || approved == Some(self.listen),
            i18n::t("扩大监听范围需要再次核对地址及端口")
        );
        let route = plan.route(Default::default(), trust.clone(), true)?;
        route.validate()?;
        let (tx, status) = watch::channel(Status::default());
        let (prompt, questions) = mpsc::channel(1);
        let stop = CancellationToken::new();
        let stats = Arc::new(Counters::default());
        let task = Service {
            spec: self.clone(),
            plan,
            trust,
            stop: stop.clone(),
            tx,
            prompt,
            stats: stats.clone(),
        };
        runtime.spawn(task.run());
        Ok((
            Tunnel {
                stop,
                status,
                stats,
            },
            questions,
        ))
    }
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Stage {
    #[default]
    Connecting,
    Listening(SocketAddr),
    Backoff(u64),
    Stopped,
    Failed,
}
impl Stage {
    pub fn ended(self) -> bool {
        matches!(self, Self::Stopped | Self::Failed)
    }
}
#[derive(Debug, Clone, Default)]
pub struct Status {
    pub stage: Stage,
    pub verified: usize,
    pub retries: u8,
    pub warning: Option<String>,
}
#[derive(Default)]
struct Counters {
    active: AtomicU64,
    accepted: AtomicU64,
    failed: AtomicU64,
    sent: AtomicU64,
    received: AtomicU64,
}
#[derive(Debug, Default, Clone, Copy)]
pub struct Traffic {
    pub active: u64,
    pub accepted: u64,
    pub failed: u64,
    pub sent: u64,
    pub received: u64,
}

pub struct Tunnel {
    pub status: watch::Receiver<Status>,
    stop: CancellationToken,
    stats: Arc<Counters>,
}
impl Drop for Tunnel {
    fn drop(&mut self) {
        self.stop();
    }
}
impl Tunnel {
    pub fn stop(&self) {
        self.stop.cancel();
    }
    pub fn live(&self) -> bool {
        !self.status.borrow().stage.ended()
    }
    pub fn traffic(&self) -> Traffic {
        let get = |v: &AtomicU64| v.load(Ordering::Relaxed);
        let s = &self.stats;
        Traffic {
            active: get(&s.active),
            accepted: get(&s.accepted),
            failed: get(&s.failed),
            sent: get(&s.sent),
            received: get(&s.received),
        }
    }
}

pub(super) struct Forward {
    pub channel: Channel<client::Msg>,
    pub listener: SocketAddr,
    pub origin: IpAddr,
    pub reply: client::ChannelOpenHandle,
}

struct Service {
    spec: Spec,
    plan: Plan,
    trust: Trust,
    tx: watch::Sender<Status>,
    stop: CancellationToken,
    stats: Arc<Counters>,
    prompt: mpsc::Sender<Challenge>,
}
impl Service {
    async fn run(self) {
        let mut policy = self.plan.policy();
        if policy.retries.unwrap_or(0) == 0 {
            policy.retries = Some(3);
        }
        let pins = self
            .plan
            .hops
            .iter()
            .map(|_| Pin::default())
            .collect::<Vec<_>>();
        let mut count = 0;
        loop {
            self.tx.send_replace(Status {
                retries: count,
                ..Default::default()
            });
            let result = self.attempt(&pins, count == 0).await;
            if self.stop.is_cancelled() || result.is_ok() {
                break;
            }
            let err = result.unwrap_err();
            let warning = Some(format!("{err:#}"));
            if self.spec.restore
                && crate::retryable(&err)
                && let Some(delay) = policy.delay(count)
            {
                self.tx.send_modify(|s| {
                    s.stage = Stage::Backoff(delay.as_secs());
                    s.warning = warning;
                });
                tokio::select! {
                    _=self.stop.cancelled()=>break,
                    _=tokio::time::sleep(delay)=>count+=1
                }
            } else {
                self.tx.send_modify(|s| {
                    s.stage = Stage::Failed;
                    s.warning = warning;
                });
                return;
            }
        }
        self.tx.send_modify(|s| {
            s.stage = Stage::Stopped;
            s.warning = None;
        });
    }
    async fn attempt(&self, pins: &[Pin], manual: bool) -> Result<()> {
        let route = self
            .plan
            .route(Default::default(), self.trust.clone(), true)?;
        route.validate()?;
        let authenticated = |n| self.tx.send_modify(|s| s.verified = n);
        let (forward, queue) = mpsc::channel(16);
        let path = PathOptions {
            peers: pins,
            forwarded: matches!(self.spec.kind, Kind::Remote(_)).then_some(forward),
            authenticated: Some(&authenticated),
        };
        let (tx, mut rx) = mpsc::channel(4);
        let connect = ssh::connect(route, tx, self.stop.clone(), path);
        tokio::pin!(connect);
        let mut clients = loop {
            tokio::select! {
                biased;
                _=self.stop.cancelled()=>return Ok(()),
                result=&mut connect=>break result?,
                Some(event)=rx.recv()=>match event{
                    Event::HostKey{..}=>bail!(i18n::t("主机尚未受信任，请先在 SSH 会话核验指纹")),
                    Event::Challenge(request) if manual=>{
                        self.prompt.try_send(request).map_err(|_|anyhow::anyhow!(i18n::t("认证窗口已关闭")))?;
                    },
                    Event::Challenge(_)=>bail!(i18n::t("需要重新认证，已停止自动恢复")),
                    _=>()
                }
            }
        };
        let client = Arc::new(clients.pop().context(i18n::t("缺少目标连接"))?);
        let result = tokio::select! {
            biased;
            _=self.stop.cancelled()=>Ok(()),
            result=relay::serve(self,client.clone(),queue)=>result
        };
        let stage = self.tx.borrow().stage;
        if let Stage::Listening(address) = stage
            && matches!(self.spec.kind, Kind::Remote(_))
            && !client.is_closed()
        {
            let _ = timeout(
                Duration::from_secs(1),
                client.cancel_tcpip_forward(address.ip().to_string(), address.port().into()),
            )
            .await;
        }
        ssh::finish_shared(client, clients).await;
        self.stats.active.store(0, Ordering::Relaxed);
        result
    }
}
