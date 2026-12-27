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

use crate::{Auth, Connection, Event, Size, Worker, sftp, trust::Verifier};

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
                    Err(keys::Error::KeyIsEncrypted) => bail!("此私钥已加密，请输入私钥口令"),
                    Err(_) => bail!("无法读取私钥，请检查路径、格式和口令"),
                }
            })
            .await?
        }
    }
}

async fn login(
    config: Connection,
    events: mpsc::Sender<Event>,
    stop: CancellationToken,
) -> Result<Client> {
    let credential = prepare(config.auth).await?;
    let mut options = client::Config::default();
    options.keepalive_interval = Some(Duration::from_secs(20));
    options.keepalive_max = 3;
    options.nodelay = true;
    let verifier = Verifier {
        host: config.host.to_ascii_lowercase(),
        port: config.port,
        trust: config.trust,
        events: events.clone(),
        stop,
    };
    let socket = timeout(
        OPEN_TIMEOUT,
        tokio::net::TcpStream::connect((config.host.as_str(), config.port)),
    )
    .await
    .context("连接超时")?
    .context("无法连接到主机")?;
    socket.set_nodelay(true)?;
    // The host-key callback runs before user authentication. Leave enough time
    // for a person to compare the fingerprint on first use.
    let mut client = timeout(
        Duration::from_secs(120),
        client::connect_stream(Arc::new(options), socket, verifier),
    )
    .await
    .context("SSH 握手或主机确认超时")??;
    let auth = match credential {
        Credential::Agent(agent) => {
            timeout(
                Duration::from_secs(120),
                crate::challenge::agent(&mut client, &config.user, agent),
            )
            .await
            .context("等待 SSH Agent 超时")??;
            return Ok(client);
        }
        Credential::Interactive => {
            crate::challenge::interactive(
                &mut client,
                &events,
                &config.user,
                &config.host,
                config.port,
                OPEN_TIMEOUT,
            )
            .await?;
            return Ok(client);
        }
        Credential::Password(password) => timeout(
            OPEN_TIMEOUT,
            client.authenticate_password(config.user, password.as_str()),
        )
        .await
        .context("SSH 密码认证超时")??,
        Credential::Key(key) => {
            // Only RSA needs this extension. Passing None for an RSA key
            // would select the legacy signature algorithm.
            let hash = if key.algorithm().is_rsa() {
                Some(
                    timeout(OPEN_TIMEOUT, client.best_supported_rsa_hash())
                        .await
                        .context("SSH 签名算法协商超时")??
                        .flatten()
                        .unwrap_or(keys::HashAlg::Sha256),
                )
            } else {
                None
            };
            let key = PrivateKeyWithHashAlg::new(key, hash);
            timeout(
                OPEN_TIMEOUT,
                client.authenticate_publickey(config.user, key),
            )
            .await
            .context("SSH 私钥认证超时")??
        }
    };
    ensure!(auth.success(), "SSH 认证失败，请检查用户名及认证方式");
    Ok(client)
}

// Request methods enqueue a request. Only SSH_MSG_CHANNEL_SUCCESS means
// the peer accepted it. Some servers send a banner before the shell reply.
pub(super) async fn acknowledged(channel: &mut Shell, what: &str) -> Result<Vec<u8>> {
    let mut prefix = Vec::new();
    loop {
        match channel.wait().await {
            Some(ChannelMsg::Success) => return Ok(prefix),
            Some(ChannelMsg::Failure | ChannelMsg::OpenFailure(_)) => bail!("服务器拒绝 {what}"),
            Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                ensure!(prefix.len() + data.len() <= 1024 * 1024, "通道启动数据过大");
                prefix.extend_from_slice(&data);
            }
            Some(ChannelMsg::Eof | ChannelMsg::Close) | None => bail!("{what} 通道提前关闭"),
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

pub(super) async fn run(config: Connection, mut worker: Worker) -> Result<()> {
    let stop = worker.stop.clone();
    let init = async {
        let client = login(config, worker.events.clone(), stop.clone()).await?;
        let size = *worker.size.borrow_and_update();
        let (channel, prefix) = timeout(OPEN_TIMEOUT, open_shell(&client, size))
            .await
            .context("打开 Shell 超时")??;
        Ok::<_, anyhow::Error>((client, channel, prefix, size))
    };
    let (client, channel, prefix, size) = tokio::select! {
        value = init => value?,
        _ = stop.cancelled() => return Ok(()),
    };
    let result = drive(&client, worker, channel, prefix, size).await;
    // Wait for the transport to flush SSH_MSG_DISCONNECT before dropping the runtime.
    let _ = timeout(Duration::from_secs(2), async {
        let _ = client.disconnect(Disconnect::ByApplication, "", "en").await;
        let _ = client.await;
    })
    .await;
    result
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
        .map_err(|_| anyhow::anyhow!("窗口已关闭"))?;
    let io = TerminalIo {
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
