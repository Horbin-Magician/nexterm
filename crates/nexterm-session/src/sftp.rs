use std::{sync::Arc, time::Duration};

use anyhow::{Context, Result, ensure};
use russh_sftp::client::{SftpSession, error::Error as SftpError};
use russh_sftp::protocol::StatusCode;
use tokio::{
    sync::{Mutex, mpsc, watch},
    time::timeout,
};
use tokio_util::sync::CancellationToken;

use crate::{Event, FailureKind, FileFailure, FileRequest, Operation, ssh, transfer};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntryKind {
    Folder,
    File,
    Other,
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub kind: EntryKind,
    pub size: Option<u64>,
}

#[derive(Clone, Debug)]
pub struct Directory {
    pub id: u64,
    pub path: String,
    pub entries: Vec<Entry>,
    pub skipped: usize,
}

/// SFTP paths are always POSIX paths, including on Windows clients.
pub fn remote_child(parent: &str, name: &str) -> Result<String> {
    ensure!(
        parent.starts_with('/') && !parent.contains(char::is_control),
        i18n::t("远程目录无效")
    );
    ensure!(
        !matches!(name, "" | "." | "..")
            && !name.contains(['/', '\\'])
            && !name.contains(char::is_control),
        i18n::t("无效的远程文件名")
    );
    Ok(format!("{}/{name}", parent.trim_end_matches('/')))
}

async fn open(client: &ssh::Client) -> Result<SftpSession> {
    let mut channel = client
        .channel_open_session()
        .await
        .context(i18n::t("服务器未允许第二个会话通道"))?;
    channel.request_subsystem(true, "sftp").await?;
    let prefix = ssh::acknowledged(&mut channel, "SFTP").await?;
    ensure!(prefix.is_empty(), i18n::t("SFTP 握手前收到意外数据"));
    SftpSession::new(channel.into_stream())
        .await
        .context(i18n::t("无法初始化 SFTP"))
}

async fn list(sftp: &SftpSession, id: u64, path: &str) -> Result<Directory> {
    let path = sftp
        .canonicalize(path)
        .await?
        .into_string()
        .map_err(|_| anyhow::anyhow!(i18n::t("远程目录名不是 UTF-8")))?;
    ensure!(
        path.starts_with('/') && !path.contains(char::is_control),
        i18n::t("服务器返回了无效目录")
    );
    let mut entries = Vec::new();
    let mut skipped = 0;
    for item in sftp.read_dir(&path).await? {
        let name = match item.file_name().into_string() {
            Ok(value) if remote_child(&path, &value).is_ok() => value,
            _ => {
                skipped += 1;
                continue;
            }
        };
        let kind = if item.file_type().is_dir() {
            EntryKind::Folder
        } else if item.file_type().is_file() {
            EntryKind::File
        } else {
            EntryKind::Other
        };
        entries.push(Entry {
            name,
            kind,
            size: item.metadata().size,
        });
    }
    entries.sort_unstable_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    Ok(Directory {
        id,
        path,
        entries,
        skipped,
    })
}

/// Neither the per-directory worker nor the transfer worker holds this
/// mutex during file I/O. Only opening or invalidating a subsystem is serialized.
struct Channel<'a> {
    client: &'a ssh::Client,
    current: Mutex<Option<Arc<SftpSession>>>,
}

impl Channel<'_> {
    async fn acquire(&self) -> Result<Arc<SftpSession>> {
        let mut slot = self.current.lock().await;
        if let Some(session) = &*slot {
            return Ok(session.clone());
        }
        let session = Arc::new(
            timeout(Duration::from_secs(15), open(self.client))
                .await
                .context(i18n::t("SFTP 连接超时"))??,
        );
        *slot = Some(session.clone());
        Ok(session)
    }

    async fn run(&self, request: FileRequest, events: &mpsc::Sender<Event>) -> Event {
        let FileRequest {
            mut operation,
            collision,
            ticket,
        } = request;
        let mut channel = None;
        let mut cleanup = None;
        let id = ticket.id;
        let result: Result<Event> = async {
            ticket.check()?;
            channel = Some(self.acquire().await?);
            let sftp = channel.as_ref().unwrap();
            ticket.check()?;
            if let Operation::List(path) = operation {
                return Ok(Event::Directory(
                    list(sftp, id, &path)
                        .await
                        .context(i18n::t("读取目录失败"))?,
                ));
            }
            let mut progress = transfer::Progress {
                ticket: &ticket,
                events,
                cleanup: &mut cleanup,
            };
            let bytes = progress.run(sftp, &mut operation, collision).await?;
            Ok(Event::Transferred {
                id,
                bytes,
                cleanup: cleanup.take(),
            })
        }
        .await;
        let cancelled = ticket.finish();
        match result {
            Ok(event) => event,
            Err(error) => {
                let mut kind = error
                    .downcast_ref::<FailureKind>()
                    .copied()
                    .unwrap_or(FailureKind::Failed);
                let broken = error.chain().any(|cause| {
                    let detail = cause.downcast_ref::<SftpError>().or_else(|| {
                        cause
                            .downcast_ref::<std::io::Error>()?
                            .get_ref()?
                            .downcast_ref::<SftpError>()
                    });
                    matches!(
                        detail,
                        Some(
                            SftpError::IO(_)
                                | SftpError::Timeout
                                | SftpError::UnexpectedBehavior(_)
                                | SftpError::UnexpectedPacket
                        )
                    ) || matches!(detail, Some(SftpError::Status(s))
                        if matches!(s.status_code, StatusCode::NoConnection | StatusCode::ConnectionLost))
                });
                let mut message = format!("{error:#}");
                if cancelled {
                    kind = FailureKind::Cancelled;
                    message = kind.to_string();
                }
                if let Some(expired) = channel.filter(|_| broken) {
                    // A late error must not invalidate a replacement subsystem.
                    let mut slot = self.current.lock().await;
                    if slot.as_ref().is_some_and(|s| Arc::ptr_eq(s, &expired)) {
                        slot.take();
                    }
                    if kind != FailureKind::Unconfirmed {
                        message = i18n::fmt!(
                            "SFTP 通道已中断，请刷新目录核对。{message}",
                            "SFTP interrupted. Refresh and check. {message}"
                        );
                    }
                }
                Event::FileError(FileFailure {
                    id,
                    kind,
                    message,
                    cleanup,
                })
            }
        }
    }
}

pub(super) async fn serve(
    client: &ssh::Client,
    mut browsing: watch::Receiver<Option<FileRequest>>,
    mut management: mpsc::Receiver<crate::manager::Request>,
    mut transfers: mpsc::Receiver<FileRequest>,
    events: &mpsc::Sender<Event>,
    stop: &CancellationToken,
    shell_done: &CancellationToken,
) {
    let channel = Channel {
        client,
        current: Mutex::new(None),
    };
    let browse = async {
        loop {
            if browsing.changed().await.is_err() {
                break;
            }
            let Some(request) = browsing.borrow_and_update().clone() else {
                continue;
            };
            // Finish READDIR (including CLOSE) even when a newer destination
            // arrives. Superseded results cannot replace the visible listing.
            let reply = channel.run(request, events).await;
            if !browsing.has_changed().unwrap_or(true) && events.send(reply).await.is_err() {
                break;
            }
        }
    };
    let browse = async {
        tokio::select! {
            _ = stop.cancelled() => {},
            _ = shell_done.cancelled() => {},
            _ = browse => {},
        }
    };
    let transfer = async {
        loop {
            let request = tokio::select! {
                biased;
                _ = stop.cancelled() => break,
                _ = shell_done.cancelled() => break,
                next = transfers.recv() => match next { Some(r) => r, None => break },
            };
            // Shell exit still permits an active transfer to finish. Explicit
            // shutdown signals its child token, allowing cleanup before close.
            let reply = channel.run(request, events).await;
            if events.send(reply).await.is_err() {
                break;
            }
        }
    };
    let tools = async {
        loop {
            let request = tokio::select! {
                biased;
                _=stop.cancelled()=>break,
                _=shell_done.cancelled()=>break,
                req=management.recv()=>match req{Some(req)=>req,None=>break},
            };
            if request.cancel.is_cancelled() {
                request.run(Err(FailureKind::Cancelled.into())).await;
                continue;
            }
            let result = channel.acquire().await;
            request.run(result).await;
        }
    };
    tokio::join!(browse, transfer, tools);
    if let Some(sftp) = channel.current.into_inner() {
        let _ = timeout(Duration::from_secs(1), sftp.close()).await;
    }
}

#[test]
fn remote_names_cannot_escape_parent() {
    assert_eq!(remote_child("/", "中文 123").unwrap(), "/中文 123");
    for name in ["", ".", "..", "dir/x", "/tmp", "..\\x", "a\nb", "bad\0"] {
        assert!(remote_child("/home/demo", name).is_err());
    }
}
