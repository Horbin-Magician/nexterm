use std::{sync::Arc, time::Duration};

use crate::terminal_io::{Reader, TerminalIo, Writer};
use anyhow::{Context, Result, bail, ensure};
use nexterm_terminal::Terminal;
use russh::{
    Channel, ChannelMsg, Disconnect, client,
    keys::{self, PrivateKeyWithHashAlg},
};
use tokio::{sync::mpsc, time::timeout};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::{
    Auth, Connection, Event, Size, Worker,
    network::{Hop, Proxy, Route},
    sftp,
    trust::Verifier,
};

pub(super) type Client = client::Handle<Verifier>;
type Shell = Channel<client::Msg>;
const OPEN_TIMEOUT: Duration = Duration::from_secs(15);

enum Credential {
    Agent(Option<crate::Agent>),
    Interactive,
    Password(Zeroizing<String>),
    Key(Arc<keys::PrivateKey>),
}

// A saved key can move or be replaced by an encrypted one. Prompt for a
// missing passphrase without opening a transport or touching known_hosts.
async fn prepare(auth: Auth) -> Result<Credential> {
    match auth {
        Auth::Agent(agent) => Ok(Credential::Agent(agent)),
        Auth::Interactive => Ok(Credential::Interactive),
        Auth::Password(password) => Ok(Credential::Password(password)),
        Auth::Key { path, passphrase } => {
            tokio::task::spawn_blocking(move || {
                crate::profile::check_key_file(&path)?;
                match keys::load_secret_key(&path, passphrase.as_ref().map(|p| p.as_str())) {
                    Ok(key) => Ok(Credential::Key(Arc::new(key))),
                    Err(keys::Error::KeyIsEncrypted) => {
                        bail!(i18n::t("此私钥已加密，请输入私钥口令"))
                    }
                    Err(_) => bail!(i18n::t("无法读取私钥，请检查路径、格式和口令")),
                }
            })
            .await?
        }
    }
}

/// The UI retries only transport failures explicitly classified here, never
/// a login rejection, changed host key or an intentionally closed shell.
#[derive(Debug)]
pub(super) struct Interrupted;
impl std::error::Error for Interrupted {}
impl std::fmt::Display for Interrupted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(i18n::t("网络连接中断"))
    }
}
pub fn retryable(error: &anyhow::Error) -> bool {
    error.is::<Interrupted>()
}
fn transport_error(error: anyhow::Error) -> anyhow::Error {
    if error.downcast_ref::<std::io::Error>().is_some_and(|io| {
        matches!(
            io.kind(),
            std::io::ErrorKind::ConnectionAborted
                | std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::ConnectionReset
                | std::io::ErrorKind::TimedOut
                | std::io::ErrorKind::NotConnected
                | std::io::ErrorKind::BrokenPipe
                | std::io::ErrorKind::HostUnreachable
                | std::io::ErrorKind::NetworkUnreachable
                | std::io::ErrorKind::UnexpectedEof
        )
    }) || matches!(
        error.downcast_ref::<russh::Error>(),
        Some(
            russh::Error::IO(_)
                | russh::Error::Disconnect
                | russh::Error::ConnectionTimeout
                | russh::Error::KeepaliveTimeout
                | russh::Error::InactivityTimeout
        )
    ) {
        error.context(Interrupted)
    } else {
        error
    }
}

trait Stream: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin {}
impl<T: tokio::io::AsyncRead + tokio::io::AsyncWrite + Send + Unpin> Stream for T {}

async fn prompt_secret(
    config: &mut Connection,
    events: &mpsc::Sender<Event>,
    missing: bool,
) -> Result<Zeroizing<String>> {
    let (reply, rx) = tokio::sync::oneshot::channel();
    events
        .send(Event::Challenge(crate::Challenge {
            host: config.host.clone(),
            port: config.port,
            user: config.user.clone(),
            name: i18n::t("仅用于本次认证").into(),
            instructions: if missing {
                i18n::t("暂时无法使用系统凭据，请当次输入。").into()
            } else {
                String::new()
            },
            prompts: vec![crate::Prompt {
                text: if matches!(config.auth, Auth::Key { .. }) {
                    i18n::t("私钥口令")
                } else {
                    i18n::t("SSH 密码")
                }
                .into(),
                echo: false,
            }],
            reply,
        }))
        .await
        .map_err(|_| anyhow::anyhow!(i18n::t("窗口已关闭")))?;
    let mut answers = timeout(Duration::from_secs(120), rx)
        .await
        .context(i18n::t("等待凭据超时"))?
        .context(i18n::t("用户已取消认证"))?;
    ensure!(
        answers.len() == 1 && !answers[0].is_empty(),
        i18n::t("请填写密码或口令")
    );
    Ok(answers.remove(0))
}

async fn resolve(
    mut config: Connection,
    reference: Option<crate::network::Grant>,
    events: &mpsc::Sender<Event>,
) -> Result<Credential> {
    if let Auth::Key {
        path,
        passphrase: None,
    } = &config.auth
        && reference.is_none()
    {
        // A jump key without a passphrase should not cause an unnecessary prompt.
        let path = path.clone();
        if let Some(key) = tokio::task::spawn_blocking(move || {
            crate::profile::check_key_file(&path)?;
            match keys::load_secret_key(&path, None) {
                Ok(k) => Ok(Some(k)),
                Err(keys::Error::KeyIsEncrypted) => Ok(None),
                Err(_) => bail!(i18n::t("无法读取私钥，请检查文件格式")),
            }
        })
        .await??
        {
            return Ok(Credential::Key(Arc::new(key)));
        }
    }
    let stored = if let Some(grant) = reference {
        let (returned, stored) = tokio::task::spawn_blocking(move || {
            let value = grant.read(&config).ok();
            (config, value)
        })
        .await?;
        config = returned;
        stored
    } else {
        None
    };
    let secret = match stored {
        Some(value) => value,
        None => prompt_secret(&mut config, events, reference.is_some()).await?,
    };
    match &mut config.auth {
        Auth::Key { passphrase, .. } => *passphrase = Some(secret),
        Auth::Password(password) => *password = secret,
        _ => bail!(i18n::t("当前认证方式不能使用凭据")),
    }
    prepare(config.auth).await
}

pub(super) type Pin = Arc<std::sync::OnceLock<crate::transfer::resume::Peer>>;
pub(super) struct PathOptions<'a> {
    pub peers: &'a [Pin],
    pub forwarded: Option<mpsc::Sender<crate::tunnel::Forward>>,
    pub authenticated: Option<&'a (dyn Fn(usize) + Send + Sync)>,
}

async fn login(
    hop: Hop,
    previous: Option<&Client>,
    proxy: Option<&Proxy>,
    events: mpsc::Sender<Event>,
    stop: CancellationToken,
    peer: Pin,
    forwarded: Option<mpsc::Sender<crate::tunnel::Forward>>,
) -> Result<Client> {
    let Hop {
        connection: mut config,
        policy,
        reference,
        prompt,
    } = hop;
    let limit = policy.limit();
    // Local key parsing happens before networking. A keychain lookup or a
    // deferred password prompt must follow verification of this exact hop.
    let prepared = if !prompt && reference.is_none() {
        let auth = std::mem::replace(&mut config.auth, Auth::Interactive);
        Some(prepare(auth).await?)
    } else {
        None
    };
    let mut options = client::Config::default();
    options.keepalive_interval = match policy.keepalive.unwrap_or(20) {
        0 => None,
        v => Some(Duration::from_secs(v.into())),
    };
    options.keepalive_max = policy.max_misses.unwrap_or(3).into();
    options.nodelay = true;
    let (verifying, wait) = tokio::sync::oneshot::channel();
    let verifier = Verifier {
        forwarded,
        peer,
        user: config.user.clone(),
        host: config.host.to_ascii_lowercase(),
        port: config.port,
        trust: config.trust.clone(),
        events: events.clone(),
        stop,
        verifying: Some(verifying),
    };
    let socket: Box<dyn Stream> = if let Some(parent) = previous {
        let channel = timeout(
            limit,
            parent.channel_open_direct_tcpip(&config.host, config.port.into(), "127.0.0.1", 0),
        )
        .await
        .context(i18n::t("等待跳板转发超时"))
        .context(Interrupted)?
        .map_err(|e| transport_error(e.into()))
        .context(i18n::t("跳板拒绝转发或目标不可达"))?;
        Box::new(channel.into_stream())
    } else {
        Box::new(
            timeout(
                limit,
                crate::proxy::connect(&config.host, config.port, proxy),
            )
            .await
            .context(i18n::t("连接超时"))
            .context(Interrupted)?
            .map_err(transport_error)?,
        )
    };
    let handshake = client::connect_stream(Arc::new(options), socket, verifier);
    tokio::pin!(handshake);
    let mut client = tokio::select! {
        result=&mut handshake=>result.map_err(transport_error)?,
        _=wait=>timeout(Duration::from_secs(120),&mut handshake).await.context(i18n::t("等待主机确认超时"))?.map_err(transport_error)?,
        _=tokio::time::sleep(limit)=>return Err(anyhow::anyhow!(i18n::t("SSH 握手超时")).context(Interrupted)),
    };
    let user = config.user.clone();
    let host = config.host.clone();
    let port = config.port;
    let credential = match prepared {
        Some(v) => v,
        None => resolve(config, reference, &events).await?,
    };
    let auth = match credential {
        Credential::Agent(agent) => {
            timeout(
                Duration::from_secs(120),
                crate::challenge::agent(&mut client, &user, agent),
            )
            .await
            .context(i18n::t("等待 SSH Agent 超时"))??;
            return Ok(client);
        }
        Credential::Interactive => {
            crate::challenge::interactive(&mut client, &events, &user, &host, port, limit).await?;
            return Ok(client);
        }
        Credential::Password(password) => {
            timeout(limit, client.authenticate_password(user, password.as_str()))
                .await
                .context(i18n::t("SSH 密码认证超时"))??
        }
        Credential::Key(key) => {
            // Only RSA needs this extension. Passing None for an RSA key
            // would select the legacy signature algorithm.
            let hash = if key.algorithm().is_rsa() {
                Some(
                    timeout(limit, client.best_supported_rsa_hash())
                        .await
                        .context(i18n::t("SSH 签名算法协商超时"))??
                        .flatten()
                        .unwrap_or(keys::HashAlg::Sha256),
                )
            } else {
                None
            };
            let key = PrivateKeyWithHashAlg::new(key, hash);
            timeout(limit, client.authenticate_publickey(user, key))
                .await
                .context(i18n::t("SSH 私钥认证超时"))??
        }
    };
    ensure!(
        auth.success(),
        i18n::t("SSH 认证失败，请检查用户名及认证方式")
    );
    Ok(client)
}

// Request methods enqueue a request. Only SSH_MSG_CHANNEL_SUCCESS means
// the peer accepted it. Some servers send a banner before the shell reply.
pub(super) async fn acknowledged(channel: &mut Shell, what: &str) -> Result<Vec<u8>> {
    let mut prefix = Vec::new();
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => return Ok(prefix),
            Some(ChannelMsg::Failure | ChannelMsg::OpenFailure(_)) => {
                bail!(i18n::fmt!("服务器拒绝 {what}", "Server denied {what}"))
            }
            Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                ensure!(
                    prefix.len() + data.len() <= 1024 * 1024,
                    i18n::t("通道启动数据过大")
                );
                prefix.extend_from_slice(&data);
            }
            Some(ChannelMsg::Eof | ChannelMsg::Close) | None => bail!(i18n::fmt!(
                "{what} 通道提前关闭",
                "{what} channel closed early"
            )),
            _ => {}
        }
    }
}

async fn open_shell(client: &Client, size: Size) -> Result<(Shell, Vec<u8>)> {
    let mut channel = client.channel_open_session().await?;
    channel
        .request_pty(
            true,
            "xterm-256color",
            size.cols().into(),
            size.rows().into(),
            0,
            0,
            &[],
        )
        .await?;
    let mut prefix = acknowledged(&mut channel, "PTY").await?;
    channel.request_shell(true).await?;
    prefix.extend(acknowledged(&mut channel, "Shell").await?);
    Ok((channel, prefix))
}

pub(super) async fn connect(
    route: Route,
    events: mpsc::Sender<Event>,
    stop: CancellationToken,
    path: PathOptions<'_>,
) -> Result<Vec<Client>> {
    let multi = route.hops.len() > 1;
    let mut clients = Vec::new();
    let count = route.hops.len();
    for (index, hop) in route.hops.into_iter().enumerate() {
        let name = crate::proxy::address(&hop.connection.host, hop.connection.port);
        let client = login(
            hop,
            clients.last(),
            route.proxy.as_ref(),
            events.clone(),
            stop.clone(),
            path.peers
                .get(index)
                .context(i18n::t("缺失路径验证信息"))?
                .clone(),
            if index + 1 == count {
                path.forwarded.clone()
            } else {
                None
            },
        )
        .await
        .map_err(|error| {
            if multi {
                error.context(format!("SSH {name}"))
            } else {
                error
            }
        })?;
        clients.push(client);
        if let Some(done) = path.authenticated {
            done(index + 1);
        }
    }
    Ok(clients)
}

pub(super) async fn finish(mut clients: Vec<Client>) {
    let _ = timeout(Duration::from_secs(2), async {
        while let Some(client) = clients.pop() {
            let _ = client.disconnect(Disconnect::ByApplication, "", "en").await;
            let _ = client.await;
        }
    })
    .await;
}

pub(super) async fn run(route: Route, mut worker: Worker) -> Result<()> {
    let stop = worker.stop.clone();
    let init = async {
        let mut peers = Vec::<Pin>::new();
        peers.resize_with(route.hops.len().saturating_sub(1), Default::default);
        peers.push(worker.peer.clone());
        let clients = connect(
            route,
            worker.events.clone(),
            stop.clone(),
            PathOptions {
                peers: &peers,
                forwarded: None,
                authenticated: None,
            },
        )
        .await?;
        let size = *worker.size.borrow_and_update();
        let (channel, prefix) = timeout(
            OPEN_TIMEOUT,
            open_shell(clients.last().context(i18n::t("路径为空"))?, size),
        )
        .await
        .context(i18n::t("打开 Shell 超时"))??;
        Ok::<_, anyhow::Error>((clients, channel, prefix, size))
    };
    let (mut clients, channel, prefix, size) = tokio::select! {
        value = init => value?,
        _ = stop.cancelled() => return Ok(()),
    };
    let client = Arc::new(clients.pop().context(i18n::t("路径为空"))?);
    let lifetime = worker.stop.child_token();
    worker.operations.attach(&client, lifetime.clone());
    let result = drive(&client, worker, channel, prefix, size).await;
    lifetime.cancel();
    finish_shared(client, clients).await;
    result.context(Interrupted)
}

pub(super) async fn finish_shared(client: Arc<Client>, mut clients: Vec<Client>) {
    // An in-flight operation may hold a short-lived reference. Always shut
    // the transport down before releasing the jump chain.
    match Arc::try_unwrap(client) {
        Ok(handle) => clients.push(handle),
        Err(client) => {
            let _ = timeout(
                Duration::from_secs(2),
                client.disconnect(Disconnect::ByApplication, "", "en"),
            )
            .await;
        }
    }
    finish(clients).await;
}

async fn drive(
    client: &Client,
    worker: Worker,
    channel: Shell,
    prefix: Vec<u8>,
    size: Size,
) -> Result<()> {
    let stop = worker.stop;
    worker
        .events
        .send(Event::Ready)
        .await
        .map_err(|_| anyhow::anyhow!(i18n::t("窗口已关闭")))?;
    let io = TerminalIo {
        integration: worker.integration,
        encoding: worker.terminal.encoding,
        input: worker.input,
        sizes: worker.size,
        visible: worker.visible,
        frames: worker.frames,
        events: worker.events.clone(),
    };
    let mut terminal = Terminal::with_history(size, worker.terminal.history);
    let done = CancellationToken::new();
    let files = sftp::serve(
        client,
        worker.browsing,
        worker.management,
        worker.files,
        &worker.events,
        &stop,
        &done,
    );
    tokio::pin!(files);
    let (read, write) = channel.split();
    let result = tokio::select! {
        result = io.run(Reader::Remote(read),Writer::Remote(write), prefix, &mut terminal) => Some(result),
        _ = &mut files => None,
        _ = stop.cancelled() => {
            let _ = timeout(Duration::from_secs(4), &mut files).await;
            None
        }
    };
    done.cancel();
    worker.operations.end();
    let history = Box::new(terminal.into_scrollback());
    let _ = worker.events.send(Event::Scrollback(history)).await;
    let Some(result) = result else { return Ok(()) };
    // A normal shell exit must not truncate an in-flight upload.
    if result.is_ok() {
        let _ = worker.events.send(Event::ShellExited).await;
    }
    tokio::select! {
        _ = &mut files => {},
        _ = stop.cancelled() => {
            let _ = timeout(Duration::from_secs(4), &mut files).await;
        }
    }
    result
}
