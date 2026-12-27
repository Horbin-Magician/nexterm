//! SSH connection, shell and SFTP workers shared by GUI and integration tests.

mod challenge;
pub mod commands;
pub use challenge::{Agent, Challenge, Prompt};
mod local;
pub use local::{LocalProgram, LocalShell};
pub mod import;
pub mod manager;
pub mod network;
pub mod ops;
pub mod profile;
mod proxy;
pub mod recording;
pub mod recovery;
mod request;
pub mod scheduler;
pub mod settings;
mod sftp;
pub mod shell;
mod ssh;
pub mod vault;
pub use ssh::retryable;
mod terminal_io;
mod transfer;
pub mod trust;
pub mod tunnel;
pub mod updates;

use std::{path::PathBuf, sync::Arc};

use anyhow::{Result, ensure};
pub use nexterm_terminal::{
    BACKGROUND, Button, CellPoint, CursorShape, DEFAULT_HISTORY, Encoding, Frame, Hit, Key,
    MAX_HISTORY, Match, Mode, Mouse, MouseAction, Pattern, Run, Scrollback, SearchResult, Size,
    Snapshot, Style, Tracking, ViewAction, clean_paste,
};
use request::FileRequest;
pub use request::{
    Collision, FailureKind, FileFailure, FileTicket, Operation, validate_local_name,
};
pub use sftp::{Directory, Entry, EntryKind, remote_child};
use tokio::{
    runtime::Handle,
    sync::{mpsc, oneshot, watch},
};
pub use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

pub enum Auth {
    Agent(Option<Agent>),
    Interactive,
    Password(Zeroizing<String>),
    Key {
        path: PathBuf,
        passphrase: Option<Zeroizing<String>>,
    },
}

#[derive(Clone, PartialEq, Eq)]
pub enum Trust {
    /// An exact SHA-256 fingerprint supplied by the caller over a trusted channel.
    Pinned(String),
    /// Ask once via Event::HostKey. Changed keys fail closed.
    KnownHosts(PathBuf),
    /// An imported profile needs its own explicit confirmation even when
    /// another local profile already trusts this address and key.
    Imported(PathBuf, profile::ProfileId),
}

pub struct Connection {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: Auth,
    pub trust: Trust,
}

impl Connection {
    pub fn validate(&self) -> Result<()> {
        validate_target(&self.host, self.port, &self.user)
    }
}

fn validate_target(host: &str, port: u16, user: &str) -> Result<()> {
    ensure!(
        !host.is_empty()
            && host.len() <= 255
            && host
                .chars()
                .all(|c| c.is_alphanumeric() || ".:-_".contains(c))
            && host.chars().any(char::is_alphanumeric)
            && (!host.contains(':') || host.parse::<std::net::Ipv6Addr>().is_ok()),
        i18n::t("请输入主机名或 IP 地址，端口请单独填写")
    );
    ensure!(port > 0, i18n::t("端口范围为 1–65535"));
    ensure!(
        !user.trim().is_empty() && !user.contains(char::is_control),
        i18n::t("请输入有效用户名")
    );
    Ok(())
}

#[derive(Clone, Copy, Debug)]
pub struct TerminalOptions {
    pub encoding: Encoding,
    pub history: usize,
}

impl Default for TerminalOptions {
    fn default() -> Self {
        Self {
            encoding: Encoding::Utf8,
            history: DEFAULT_HISTORY,
        }
    }
}

pub enum Event {
    Challenge(Challenge),
    HostKey {
        user: String,
        host: String,
        port: u16,
        algorithm: String,
        fingerprint: String,
        reply: oneshot::Sender<bool>,
    },
    Ready,
    /// No further input is accepted. A running SFTP job may still finish.
    ShellExited,
    Integration(shell::Signal),
    PasteCancelled,
    Unrepresentable(Encoding),
    Frame(Arc<Frame>),
    /// No more PTY writes are possible. Move the grid to the reader for local review.
    Scrollback(Box<Scrollback>),
    Directory(Directory),
    TransferStarted {
        id: u64,
        operation: Operation,
        total: u64,
    },
    Progress {
        id: u64,
        bytes: u64,
        total: u64,
    },
    Finalizing {
        id: u64,
        bytes: u64,
    },
    Transferred {
        id: u64,
        bytes: u64,
        cleanup: Option<String>,
    },
    FileError(FileFailure),
    Closed(Result<()>),
}

pub enum Input {
    Log(recording::Sink),
    Submit(shell::Submission),
    Text(String),
    Paste {
        text: Zeroizing<String>,
        expected: Mode,
    },
    Key {
        name: String,
        ctrl: bool,
        alt: bool,
        shift: bool,
    },
    View(ViewAction),
    Mouse(Mouse),
    Focus(bool),
    Copy(oneshot::Sender<Option<String>>),
    Snapshot(oneshot::Sender<Result<Snapshot, &'static str>>),
}

/// Each handle owns one connection. A new connection gets fresh queues and
/// a new Updates object, so late frames cannot leak into another session.
pub struct Session {
    operations: ops::Slot,
    management: mpsc::Sender<manager::Request>,
    peer: Arc<std::sync::OnceLock<transfer::resume::Peer>>,
    input: mpsc::Sender<Input>,
    size: watch::Sender<Size>,
    visible: watch::Sender<bool>,
    browsing: watch::Sender<Option<FileRequest>>,
    files: mpsc::Sender<FileRequest>,
    stop: CancellationToken,
    local: bool,
}

pub struct Updates {
    events: mpsc::Receiver<Event>,
    frames: watch::Receiver<Option<Arc<Frame>>>,
    frames_open: bool,
    integration: watch::Receiver<Option<shell::Signal>>,
    shell_open: bool,
}

impl Updates {
    pub async fn next(&mut self) -> Option<Event> {
        loop {
            tokio::select! {
                biased;
                changed = self.frames.changed(), if self.frames_open => {
                    self.frames_open = changed.is_ok();
                    if self.frames_open && let Some(frame) = self.frames.borrow_and_update().clone() {
                        return Some(Event::Frame(frame));
                    }
                }
                event = self.events.recv() => return event,
                changed=self.integration.changed(),if self.shell_open=>{
                    self.shell_open=changed.is_ok();
                    if self.shell_open && let Some(status)=self.integration.borrow_and_update().clone(){return Some(Event::Integration(status));}
                }
            }
        }
    }
}

enum Backend {
    Remote(network::Route),
    Local(LocalShell),
}

struct Worker {
    operations: ops::Slot,
    integration: watch::Sender<Option<shell::Signal>>,
    management: mpsc::Receiver<manager::Request>,
    peer: Arc<std::sync::OnceLock<transfer::resume::Peer>>,
    terminal: TerminalOptions,
    input: mpsc::Receiver<Input>,
    size: watch::Receiver<Size>,
    visible: watch::Receiver<bool>,
    browsing: watch::Receiver<Option<FileRequest>>,
    files: mpsc::Receiver<FileRequest>,
    frames: watch::Sender<Option<Arc<Frame>>>,
    events: mpsc::Sender<Event>,
    stop: CancellationToken,
}

impl Session {
    pub fn start(runtime: &Handle, config: Connection, size: Size) -> Result<(Self, Updates)> {
        Self::start_with(runtime, config, size, TerminalOptions::default())
    }

    pub fn start_with(
        runtime: &Handle,
        config: Connection,
        size: Size,
        terminal: TerminalOptions,
    ) -> Result<(Self, Updates)> {
        Self::start_route(runtime, network::Route::direct(config), size, terminal)
    }

    pub fn start_route(
        runtime: &Handle,
        config: network::Route,
        size: Size,
        terminal: TerminalOptions,
    ) -> Result<(Self, Updates)> {
        config.validate()?;
        Ok(Self::spawn(
            runtime,
            Backend::Remote(config),
            size,
            terminal,
        ))
    }

    pub fn start_local(
        runtime: &Handle,
        shell: LocalShell,
        size: Size,
        mut terminal: TerminalOptions,
    ) -> (Self, Updates) {
        // ConPTY emits UTF-8 even when a console application uses another code page.
        terminal.encoding = Encoding::Utf8;
        Self::spawn(runtime, Backend::Local(shell), size, terminal)
    }

    fn spawn(
        runtime: &Handle,
        backend: Backend,
        size: Size,
        terminal: TerminalOptions,
    ) -> (Self, Updates) {
        let local = matches!(backend, Backend::Local(_));
        let (input, keys) = mpsc::channel(256);
        let (size, dimensions) = watch::channel(size);
        let (visible, visibility) = watch::channel(true);
        let (browsing, lookups) = watch::channel(None);
        let (files, requests) = mpsc::channel(1);
        let (management, actions) = mpsc::channel(8);
        let (events, event_rx) = mpsc::channel(32);
        let (frames, frame_rx) = watch::channel(None);
        let stop = CancellationToken::new();
        let peer = Arc::default();
        let (integration, signals) = watch::channel(None);
        let operations = ops::Slot::default();
        let worker = Worker {
            operations: operations.clone(),
            integration,
            management: actions,
            peer: Arc::clone(&peer),
            terminal,
            input: keys,
            size: dimensions,
            visible: visibility,
            browsing: lookups,
            files: requests,
            events: events.clone(),
            frames,
            stop: stop.clone(),
        };
        runtime.spawn(async move {
            let result = match backend {
                Backend::Remote(config) => ssh::run(config, worker).await,
                Backend::Local(shell) => local::run(shell, worker).await,
            };
            let _ = events.send(Event::Closed(result)).await;
        });
        (
            Self {
                operations,
                peer,
                management,
                local,
                input,
                size,
                visible,
                browsing,
                files,
                stop,
            },
            Updates {
                events: event_rx,
                frames: frame_rx,
                frames_open: true,
                integration: signals,
                shell_open: true,
            },
        )
    }

    pub fn send(&self, input: Input) -> Result<()> {
        self.input
            .try_send(input)
            .map_err(|_| anyhow::anyhow!(i18n::t("终端已关闭或输入缓冲区已满")))
    }

    pub fn resize(&self, size: Size) {
        self.size.send_if_modified(|current| {
            let changed = *current != size;
            *current = size;
            changed
        });
    }

    /// Keep parsing and replying to the PTY, but skip allocating snapshots
    /// when the terminal is behind a different workspace page.
    pub fn set_visible(&self, visible: bool) {
        self.visible.send_if_modified(|current| {
            let changed = *current != visible;
            *current = visible;
            changed
        });
    }

    pub fn close(&self) {
        self.stop.cancel();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}
