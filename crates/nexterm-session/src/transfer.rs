//! Streaming transfers publish only after a successful close and length check.
//! A lost acknowledgement after RENAME is never treated as a safe retry.
mod local;
pub(crate) mod resume;
pub(crate) mod target;

use std::{
    path::Path,
    time::{Duration, Instant},
};

use anyhow::{Context, Result, bail, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error},
    protocol::{FileAttributes, OpenFlags, StatusCode},
};
use tokio::{
    fs::{self, File},
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    sync::mpsc,
};
use uuid::Uuid;

use crate::{Collision, Event, FailureKind, FileTicket, Operation, remote_child};

pub(crate) fn definitive_status(error: &Error) -> bool {
    matches!(error, Error::Status(s)
        if !matches!(s.status_code, StatusCode::NoConnection | StatusCode::ConnectionLost))
}

// SFTP v3 has no inode identifier. Compare the open handle's attributes
// against the temporary pathname after CLOSE. Never follow a replacement link.
// An absent path needs no cleanup. A changed or unreadable path needs review.
pub(crate) async fn still_staged(
    sftp: &SftpSession,
    path: &str,
    opened: &FileAttributes,
) -> Result<bool> {
    let entry = match sftp.symlink_metadata(path).await {
        Ok(entry) => entry,
        Err(Error::Status(s)) if s.status_code == StatusCode::NoSuchFile => return Ok(false),
        Err(err) => return Err(err).context(i18n::t("无法检查远程临时文件")),
    };
    ensure!(
        entry.is_regular()
            && opened.is_regular()
            && entry.size.is_some()
            && entry.size == opened.size
            && entry.uid == opened.uid
            && entry.gid == opened.gid
            && entry.permissions == opened.permissions,
        i18n::t("远端临时文件属性已变化，已停止提交和清理")
    );
    Ok(true)
}

pub(crate) async fn cleanup_remote(
    sftp: &SftpSession,
    path: &str,
    opened: Option<&FileAttributes>,
) -> Result<()> {
    if still_staged(sftp, path, opened.context(i18n::t("无法确认临时文件归属"))?).await? {
        sftp.remove_file(path).await?;
    }
    Ok(())
}

pub(super) struct Progress<'a> {
    pub events: &'a mpsc::Sender<Event>,
    pub ticket: &'a FileTicket,
    pub cleanup: &'a mut Option<String>,
}

impl Progress<'_> {
    pub async fn run(
        &mut self,
        sftp: &SftpSession,
        operation: &mut Operation,
        collision: Collision,
    ) -> Result<u64> {
        let _permit = crate::scheduler::TRANSFERS
            .acquire(&self.ticket.token)
            .await?;
        target::resolve(sftp, operation, collision, self.ticket).await?;
        self.ticket.check()?;
        if self.ticket.resumable() {
            return self.checked(sftp, operation).await;
        }
        match operation {
            Operation::Upload { local, remote } => self.upload(sftp, local, remote).await,
            Operation::Download { remote, local } => self.download(sftp, remote, local).await,
            Operation::List(_) => bail!(i18n::t("需要传输目标")),
        }
    }

    async fn started(&self, operation: Operation, total: u64) -> Result<()> {
        self.events
            .send(Event::TransferStarted {
                id: self.ticket.id,
                operation,
                total,
            })
            .await
            .map_err(|_| anyhow::anyhow!(i18n::t("窗口已关闭")))?;
        self.ticket.check()
    }

    fn finalizing(&self, bytes: u64) -> Result<()> {
        self.ticket.begin_commit()?;
        // Never wait for the GUI between the last destination check and rename.
        let _ = self.events.try_send(Event::Finalizing {
            id: self.ticket.id,
            bytes,
        });
        Ok(())
    }

    async fn copy(
        &self,
        reader: &mut (impl AsyncRead + Unpin),
        writer: &mut (impl AsyncWrite + Unpin),
        total: u64,
    ) -> Result<()> {
        let mut buf = vec![0u8; 64 * 1024];
        let mut bytes: u64 = 0;
        let mut next = Instant::now();
        loop {
            let count = tokio::select! {
                biased;
                _ = self.ticket.token.cancelled() => bail!(FailureKind::Cancelled),
                read = reader.read(&mut buf) => read.context(i18n::t("读取失败"))?,
            };
            if count == 0 {
                break;
            }
            bytes = bytes
                .checked_add(count as u64)
                .context(i18n::t("源文件过大"))?;
            ensure!(bytes <= total, i18n::t("源文件在传输时变长，已停止"));
            tokio::select! {
                biased;
                _ = self.ticket.token.cancelled() => bail!(FailureKind::Cancelled),
                write = writer.write_all(&buf[..count]) => write.context(i18n::t("写入失败"))?,
            }
            if Instant::now() >= next {
                let _ = self.events.try_send(Event::Progress {
                    id: self.ticket.id,
                    bytes,
                    total,
                });
                next = Instant::now() + Duration::from_millis(100);
            }
        }
        tokio::select! {
            biased;
            _ = self.ticket.token.cancelled() => bail!(FailureKind::Cancelled),
            flushed = writer.flush() => flushed.context(i18n::t("写入确认失败"))?,
        }
        ensure!(bytes == total, i18n::t("传输长度不符，已停止"));
        Ok(())
    }

    async fn upload(&mut self, sftp: &SftpSession, local: &Path, remote: &str) -> Result<u64> {
        let (dir, _) = target::parts(remote)?;
        ensure!(
            fs::symlink_metadata(local)
                .await
                .context(i18n::t("找不到本地文件"))?
                .is_file(),
            i18n::t("仅支持上传普通文件")
        );
        let mut source = File::open(local)
            .await
            .context(i18n::t("打开本地文件失败"))?;
        let meta = source.metadata().await?;
        ensure!(meta.is_file(), i18n::t("仅支持上传普通文件"));
        let total = meta.len();
        self.started(
            Operation::Upload {
                local: local.into(),
                remote: remote.into(),
            },
            total,
        )
        .await?;
        let staging = remote_child(dir, &format!(".nexterm-{}.part", Uuid::new_v4()))?;
        self.ticket.track_temporary(staging.clone());
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(0o600);
        let mut destination = sftp
            .open_with_flags_and_attributes(
                &staging,
                OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
                attrs,
            )
            .await
            .inspect_err(|e| {
                // A lost OPEN acknowledgement can leave a file on the server.
                // Without an acknowledged handle, never attempt to remove it.
                if !definitive_status(e) {
                    *self.cleanup = Some(staging.clone());
                }
            })
            .context(i18n::t("无法在此目录创建临时文件"))?;
        let wrote = self.copy(&mut source, &mut destination, total).await;
        if wrote.is_err() {
            // A cancelled write may still have outstanding acknowledgements.
            let _ = destination.flush().await;
        }
        let opened = destination.metadata().await;
        let closed = destination.close().await;
        let result = async {
            wrote?;
            closed.context(i18n::t("远程文件关闭失败"))?;
            crate::recovery::publish(async {
                self.ticket.check()?;
                let current = source.metadata().await?;
                ensure!(
                    current.len() == total && current.modified().ok() == meta.modified().ok(),
                    i18n::t("本地源文件在传输期间发生变化")
                );
                let handle = opened.as_ref().map_err(|e| {
                    anyhow::anyhow!(i18n::fmt!(
                        "无法核对远端临时文件 {e}",
                        "Cannot verify remote temporary file {e}"
                    ))
                })?;
                ensure!(
                    handle.size == Some(total) && still_staged(sftp, &staging, handle).await?,
                    i18n::t("远端临时文件缺失或长度不符")
                );
                ensure!(
                    !target::remote_exists(sftp, remote).await?,
                    FailureKind::Conflict
                );
                self.finalizing(total)?;
                // v3 RENAME must reject an existing destination. The POSIX rename
                // extension would clobber it, so it is never used here.
                match sftp.rename(&staging, remote).await {
                    Ok(()) => Ok(total),
                    Err(e) if definitive_status(&e) => {
                        if target::remote_exists(sftp, remote).await.unwrap_or(false) {
                            bail!(FailureKind::Conflict);
                        }
                        Err(e).context(i18n::t("服务器拒绝提交文件"))
                    }
                    Err(e) => Err(e).context(FailureKind::Unconfirmed),
                }
            })
            .await
        }
        .await;
        if let Err(e) = result {
            // No cleanup on lost commit acknowledgement: the path may no
            // longer refer to the file we created. Never remove the target.
            let uncertain = e.downcast_ref::<FailureKind>() == Some(&FailureKind::Unconfirmed);
            if uncertain
                || cleanup_remote(sftp, &staging, opened.as_ref().ok())
                    .await
                    .is_err()
            {
                *self.cleanup = Some(staging);
            }
            return Err(e);
        }
        result
    }

    async fn download(&mut self, sftp: &SftpSession, remote: &str, local: &Path) -> Result<u64> {
        let dir = local
            .parent()
            .context(i18n::t("本地目标路径无效"))?
            .to_owned();
        let meta = sftp
            .symlink_metadata(remote)
            .await
            .context(i18n::t("无法检查远端文件"))?;
        ensure!(meta.is_regular(), i18n::t("仅支持下载普通文件"));
        let total = meta.size.context(i18n::t("无法获取远端文件长度"))?;
        self.started(
            Operation::Download {
                remote: remote.into(),
                local: local.into(),
            },
            total,
        )
        .await?;
        let mut source = sftp
            .open(remote)
            .await
            .context(i18n::t("打开远程文件失败"))?;
        let (file, temp) = tokio::task::spawn_blocking(move || local::StagedFile::create(&dir))
            .await?
            .context(i18n::t("无法在本地创建临时文件"))?;
        self.ticket
            .track_temporary(temp.path().display().to_string());
        let mut destination = File::from_std(file);
        let wrote = self.copy(&mut source, &mut destination, total).await;
        let closed = source.close().await;
        let prepared = async {
            wrote?;
            closed.context(i18n::t("远程文件关闭失败"))?;
            self.ticket.check()?;
            let current = sftp.symlink_metadata(remote).await?;
            ensure!(
                current.is_regular() && current.size == Some(total) && current.mtime == meta.mtime,
                i18n::t("远端源文件在传输期间发生变化")
            );
            destination
                .sync_all()
                .await
                .context(i18n::t("写入本地磁盘失败"))?;
            ensure!(
                destination.metadata().await?.len() == total,
                i18n::t("本地文件长度不符")
            );
            self.finalizing(total)
        }
        .await;
        drop(destination);
        let target = local.to_owned();
        let (result, cleanup) =
            tokio::task::spawn_blocking(move || temp.finish(&target, prepared.map(|()| total)))
                .await
                .context(i18n::t("本地文件提交任务中断"))?;
        *self.cleanup = cleanup;
        result
    }
}
