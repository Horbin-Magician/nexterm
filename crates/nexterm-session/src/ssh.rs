use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use nexterm_terminal::{Codec, Terminal};
use russh::{
    Channel, ChannelMsg, Disconnect, client,
    keys::{self, PrivateKeyWithHashAlg},
};
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, sleep_until, timeout},
};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use crate::{
    Auth, Connection, Event, Frame, Input, Key, Size, ViewAction, Worker, sftp, trust::Verifier,
};

pub(super) type Client = client::Handle<Verifier>;
type Shell = Channel<client::Msg>;
const OPEN_TIMEOUT: Duration = Duration::from_secs(15);

enum Credential {
    Password(Zeroizing<String>),
    Key(Arc<keys::PrivateKey>),
}

// A saved key can move or be replaced by an encrypted one. Prompt for a
// missing passphrase without opening a transport or touching known_hosts.
async fn prepare(auth: Auth) -> Result<Credential> {
    match auth {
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
        events,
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
    let result = tokio::select! {
        result = io.run(channel, prefix, &mut terminal) => Some(result),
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

struct TerminalIo {
    encoding: crate::Encoding,
    input: mpsc::Receiver<Input>,
    sizes: watch::Receiver<Size>,
    visible: watch::Receiver<bool>,
    frames: watch::Sender<Option<Arc<Frame>>>,
    events: mpsc::Sender<Event>,
}

impl TerminalIo {
    async fn run(mut self, channel: Shell, prefix: Vec<u8>, term: &mut Terminal) -> Result<()> {
        let (mut read, write) = channel.split();
        let (tx, mut rx) = mpsc::channel::<Vec<u8>>(32);
        let writer = async {
            while let Some(bytes) = rx.recv().await {
                write.data_bytes(bytes).await?;
            }
            Ok::<_, anyhow::Error>(())
        };
        tokio::pin!(writer);

        let mut codec = Codec::new(self.encoding);
        let initial = term.feed(&codec.decode(&prefix, false));
        if !initial.is_empty() {
            tx.send(initial).await?;
        }
        let mut dirty = true;
        let mut next_paint = Instant::now();
        loop {
            let visible = *self.visible.borrow_and_update();
            if dirty && visible && Instant::now() >= next_paint {
                self.frames.send_replace(Some(Arc::new(term.frame())));
                dirty = false;
                // A key echo and its command result can arrive in separate
                // packets. Let both fit inside a 60 Hz display interval.
                next_paint = Instant::now() + Duration::from_millis(8);
            }
            let sync = term.sync_deadline().map(Instant::from_std);
            let bytes = tokio::select! {
                status = &mut writer => return status,
                _ = sleep_until(next_paint), if dirty && visible => continue,
                changed = self.visible.changed() => {
                    if changed.is_err() { return Ok(()); }
                    continue;
                }
                _ = sleep_until(sync.unwrap_or(next_paint)), if sync.is_some() => {
                    dirty = true;
                    term.finish_sync()
                }
                msg = read.wait() => match msg {
                    Some(ChannelMsg::Data { data } | ChannelMsg::ExtendedData { data, .. }) => {
                        dirty = true;
                        term.feed(&codec.decode(&data, false))
                    }
                    Some(ChannelMsg::Eof | ChannelMsg::Close) => {
                        term.feed(&codec.decode(&[], true));
                        term.finish_sync();
                        self.frames.send_replace(Some(Arc::new(term.frame())));
                        return Ok(());
                    }
                    None => bail!("SSH 连接意外中断"),
                    _ => continue,
                },
                changed = self.sizes.changed() => {
                    if changed.is_err() { return Ok(()); }
                    let new_size = *self.sizes.borrow_and_update();
                    term.resize(new_size);
                    write.window_change(new_size.cols().into(), new_size.rows().into(), 0, 0).await?;
                    dirty = true;
                    continue;
                }
                command = self.input.recv() => {
                    let Some(input) = command else { return Ok(()); };
                    // The PTY owns echo. Painting the unchanged grid for
                    // every key would delay the actual reply by a frame.
                    // The worker can be ahead of the last drawn frame. Check the
                    // live VT state again immediately before encoding the paste.
                    if let Input::Paste { expected, .. } = &input
                        && !term.mode().same_paste_mode(*expected)
                    {
                        let _ = self.events.try_send(Event::PasteCancelled);
                        continue;
                    }
                    if matches!(input, Input::Text(_) | Input::Key { .. } | Input::Paste { .. }) {
                        dirty |= term.bottom();
                        dirty |= term.view(ViewAction::Clear);
                    }
                    match input {
                        Input::View(action) => {
                            dirty |= term.view(action);
                            continue;
                        }
                        Input::Snapshot(reply) => {
                            let doc = term.snapshot(|| reply.is_closed());
                            let _ = reply.send(doc);
                            continue;
                        }
                        Input::Copy(reply) => {
                            let _ = reply.send(term.selected_text());
                            continue;
                        }
                        Input::Focus(active) if term.mode().focus_reporting => {
                            if active { b"\x1b[I".to_vec() } else { b"\x1b[O".to_vec() }
                        }
                        Input::Focus(_) => continue,
                        Input::Mouse(event) => term.mode().mouse_bytes(event),
                        Input::Text(text) => {
                            let Some(data) = self.encoding.encode(&text) else {
                                let _ = self.events.send(Event::Unrepresentable(self.encoding)).await;
                                continue;
                            };
                            data
                        }
                        Input::Paste { text, .. } => {
                            let bytes = term.mode().paste(&text);
                            let Some(data) = self.encoding.encode(std::str::from_utf8(&bytes)?) else {
                                let _ = self.events.send(Event::Unrepresentable(self.encoding)).await;
                                continue;
                            };
                            data
                        }
                        Input::Key { name, ctrl, alt, shift } => {
                            term.mode().encode(Key { name:&name, ctrl, alt, shift }).unwrap_or_default()
                        }
                    }
                }
            };
            if !bytes.is_empty() {
                // Keep the writer polled even when the bounded queue is full.
                tokio::select! {
                    sent = tx.send(bytes) => sent?,
                    status = &mut writer => return status,
                }
            }
        }
    }
}
