use super::{
    Arc, Client, Counters, Destination, Duration, Forward, Kind, Ordering, Result, Service,
    SocketAddr, Stage, mpsc, socks, ssh, timeout,
};
use anyhow::{Context, bail, ensure};
use russh::{Channel, client};
use std::{
    io,
    pin::Pin,
    task::{Context as Cx, Poll},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf, copy_bidirectional},
    net::{TcpListener, TcpStream},
    task::JoinSet,
};

const OPEN_TIMEOUT: Duration = Duration::from_secs(12);
const CAP: usize = 64;

enum Listener {
    Local(TcpListener),
    Remote(mpsc::Receiver<Forward>),
}
enum Flow {
    Local(TcpStream, SocketAddr),
    Remote(Forward),
}

impl Listener {
    async fn next(&mut self) -> Result<Flow> {
        match self {
            Self::Local(listener) => {
                let (stream, peer) = listener
                    .accept()
                    .await
                    .context(i18n::t("接受本地连接失败"))?;
                Ok(Flow::Local(stream, peer))
            }
            Self::Remote(queue) => queue
                .recv()
                .await
                .map(Flow::Remote)
                .context(ssh::Interrupted),
        }
    }
}

pub(super) async fn serve(
    service: &Service,
    client: Arc<Client>,
    queue: mpsc::Receiver<Forward>,
) -> Result<()> {
    let spec = &service.spec;
    let mut address = spec.listen;
    let mut listener = match spec.kind {
        Kind::Remote(_) => {
            let assigned = timeout(
                OPEN_TIMEOUT,
                client.tcpip_forward(address.ip().to_string(), address.port().into()),
            )
            .await
            .context(i18n::t("申请远程监听超时"))?
            .context(i18n::t("SSH 服务端拒绝远程转发或端口被占用"))?;
            if address.port() == 0 {
                address.set_port(assigned.try_into().context(i18n::t("无效远程端口"))?);
                ensure!(address.port() != 0, i18n::t("服务器未分配远程端口"));
            } else {
                ensure!(
                    assigned == 0 || assigned == u32::from(address.port()),
                    i18n::t("远程监听端口已变化")
                );
            }
            Listener::Remote(queue)
        }
        _ => {
            let socket = TcpListener::bind(address)
                .await
                .context(i18n::t("本地地址不可用或端口已被占用"))?;
            address = socket.local_addr()?;
            Listener::Local(socket)
        }
    };
    service
        .tx
        .send_modify(|s| s.stage = Stage::Listening(address));
    let mut check = tokio::time::interval(Duration::from_millis(250));
    let mut tasks = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            _=check.tick()=>if client.is_closed(){return Err(ssh::Interrupted.into());},
            Some(result)=tasks.join_next(),if !tasks.is_empty()=>{
                if !matches!(result,Ok(Ok(()))){
                    service.stats.failed.fetch_add(1,Ordering::Relaxed);
                    // No untrusted client-supplied destination or payload
                    // belongs in a window status or an audit record.
                    let msg=result.map_or(i18n::t("连接任务已中止"),|r:Result<(),&'static str>|r.unwrap_err());
                    service.tx.send_modify(|s|s.warning=Some(msg.into()));
                }
            }
            flow=listener.next(),if tasks.len()<CAP=>{
                let flow=flow?;
                service.stats.accepted.fetch_add(1,Ordering::Relaxed);
                let kind=spec.kind.clone();
                let client=client.clone();
                let stats=service.stats.clone();
                tasks.spawn(async move{
                    let (tcp,channel)=timeout(OPEN_TIMEOUT,open(flow,&client,&kind,address)).await.map_err(|_|i18n::t("打开转发连接超时"))?
                        .map_err(|_|match kind{
                            Kind::Local(_)=>i18n::t("SSH 转发被拒绝或远程目标不可达"),
                            Kind::Remote(_)=>i18n::t("来源不符或本地目标不可达"),
                            Kind::Dynamic=>i18n::t("SOCKS5 请求无效或目标不可达"),
                        })?;
                    let mut track=Counted{tcp,stats};
                    let mut stream=channel.into_stream();
                    copy_bidirectional(&mut track,&mut stream).await.map_err(|_|i18n::t("转发流已中断"))?;
                    Ok(())
                });
            }
        }
        service
            .stats
            .active
            .store(tasks.len() as u64, Ordering::Relaxed);
    }
}

fn matches_listener(request: SocketAddr, actual: SocketAddr, origin: std::net::IpAddr) -> bool {
    actual.port() == request.port()
        && actual.is_ipv4() == request.is_ipv4()
        && (request.ip().is_unspecified() || actual.ip() == request.ip())
        && (!request.ip().is_loopback() || origin.is_loopback())
}

async fn open(
    flow: Flow,
    client: &Client,
    kind: &Kind,
    address: SocketAddr,
) -> Result<(TcpStream, Channel<client::Msg>)> {
    match flow {
        Flow::Remote(incoming) => {
            let Kind::Remote(Destination { host, port }) = kind else {
                bail!(i18n::t("未申请远程转发"))
            };
            ensure!(
                matches_listener(address, incoming.listener, incoming.origin),
                i18n::t("远程监听来源不符")
            );
            // The request never supplies or overrides the local destination.
            let socket = TcpStream::connect((host.as_str(), *port)).await?;
            incoming.reply.accept().await;
            Ok((socket, incoming.channel))
        }
        Flow::Local(mut socket, peer) => {
            let dst = match kind {
                Kind::Local(d) => d.clone(),
                Kind::Dynamic => socks::request(&mut socket).await?,
                Kind::Remote(_) => bail!(i18n::t("未申请本地转发")),
            };
            let result = client
                .channel_open_direct_tcpip(
                    dst.host,
                    dst.port.into(),
                    peer.ip().to_string(),
                    peer.port().into(),
                )
                .await;
            if matches!(kind, Kind::Dynamic) {
                socks::reply(&mut socket, if result.is_ok() { 0 } else { 5 }).await?;
            }
            Ok((socket, result?))
        }
    }
}

struct Counted {
    tcp: TcpStream,
    stats: Arc<Counters>,
}
impl AsyncRead for Counted {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Cx<'_>,
        b: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = b.filled().len();
        let result = Pin::new(&mut self.tcp).poll_read(cx, b);
        if let Poll::Ready(Ok(())) = result {
            self.stats
                .sent
                .fetch_add((b.filled().len() - before) as u64, Ordering::Relaxed);
        }
        result
    }
}
impl AsyncWrite for Counted {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Cx<'_>, b: &[u8]) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.tcp).poll_write(cx, b);
        if let Poll::Ready(Ok(n)) = result {
            self.stats.received.fetch_add(n as u64, Ordering::Relaxed);
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Cx<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Cx<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.tcp).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wildcard_matching_and_loopback_origin_are_enforced() {
        let addr = |s: &str| s.parse::<SocketAddr>().unwrap();
        let local = addr("127.0.0.1:3301");
        let external = addr("192.0.2.1:3301");
        assert!(matches_listener(local, local, local.ip()));
        assert!(!matches_listener(local, local, external.ip()));
        assert!(!matches_listener(local, external, local.ip()));
        assert!(!matches_listener(local, addr("127.0.0.1:3302"), local.ip()));
        assert!(matches_listener(
            addr("0.0.0.0:3301"),
            external,
            external.ip()
        ));
        assert!(!matches_listener(
            addr("[::]:3301"),
            external,
            external.ip()
        ));
    }
}
