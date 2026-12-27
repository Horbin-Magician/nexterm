//! Opt-in resumable copies. There is no persistent job database or automatic
//! continuation. A checkpoint can move to exactly one subsequent ticket.
use super::*;
use crate::{Session, request::FileRequest};
use russh_sftp::client::fs::File as RemoteFile;
use sha2::{Digest, Sha256};
use std::{
    io::SeekFrom,
    sync::{Arc, Mutex},
};
use tokio::io::{AsyncSeek, AsyncSeekExt};

const BLOCK: usize = 256 * 1024;
type Hash = [u8; 32];
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Peer {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub fingerprint: String,
}

enum Stage {
    Remote { path: String, stamp: FileAttributes },
    Local(Option<local::StagedFile>),
}
impl Stage {
    fn name(&self) -> Option<String> {
        match self {
            Self::Remote { path, .. } => Some(path.clone()),
            Self::Local(file) => file.as_ref().map(|v| v.path().display().to_string()),
        }
    }
}
struct Checkpoint {
    op: Operation,
    total: u64,
    source: Hash,
    prefix: Hash,
    bytes: u64,
    stage: Stage,
}
pub(crate) struct Checked {
    peer: Peer,
    saved: Mutex<Option<Checkpoint>>,
}
impl std::fmt::Debug for Checked {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Checked").finish_non_exhaustive()
    }
}
impl Checked {
    fn new(peer: Peer, saved: Option<Checkpoint>) -> Self {
        Self {
            peer,
            saved: Mutex::new(saved),
        }
    }
    fn take(&self) -> Option<Checkpoint> {
        self.saved.lock().ok()?.take()
    }
    fn save(&self, c: Checkpoint) {
        *self.saved.lock().unwrap_or_else(|e| e.into_inner()) = Some(c);
    }
}
impl FileTicket {
    pub fn resumable(&self) -> bool {
        self.checked.is_some()
    }
    pub fn checkpoint(&self) -> Option<(Operation, u64, u64)> {
        if !self.finished() {
            return None;
        }
        let saved = self.checked.as_ref()?.saved.lock().ok()?;
        let cp = saved.as_ref()?;
        Some((cp.op.clone(), cp.bytes, cp.total))
    }
}
impl Session {
    /// Pre-hash the full source, and preserve verified progress in this
    /// process for explicit resumption. This costs one extra source read.
    pub fn request_checked(
        &self,
        operation: Operation,
        collision: Collision,
    ) -> Result<FileTicket> {
        ensure!(
            !matches!(operation, Operation::List(_)),
            i18n::t("请选择文件")
        );
        let peer = self
            .peer
            .get()
            .context(i18n::t("SSH 主机尚未验证"))?
            .clone();
        self.enqueue_checked(operation, collision, Checked::new(peer, None))
    }
    pub fn resume_transfer(&self, previous: &FileTicket) -> Result<FileTicket> {
        ensure!(previous.finished(), i18n::t("请等待暂停完成"));
        let checked = previous
            .checked
            .as_ref()
            .context(i18n::t("此任务不支持续传"))?;
        ensure!(
            Some(&checked.peer) == self.peer.get(),
            i18n::t("连接主机、账号或主机密钥已变化，不能续传")
        );
        ensure!(!self.stop.is_cancelled(), i18n::t("文件服务已关闭"));
        // Reserve before consuming the single-use checkpoint.
        let permit = self.files.try_reserve().context(i18n::t("传输队列繁忙"))?;
        let cp = checked.take().context(i18n::t("没有可用的续传记录"))?;
        let op = cp.op.clone();
        let mut ticket = FileTicket::new(self.stop.child_token());
        if let Some(path) = cp.stage.name() {
            ticket.track_temporary(path);
        }
        ticket.checked = Some(Arc::new(Checked::new(checked.peer.clone(), Some(cp))));
        permit.send(FileRequest {
            operation: op,
            collision: Collision::Ask,
            ticket: ticket.clone(),
        });
        Ok(ticket)
    }
    fn enqueue_checked(
        &self,
        operation: Operation,
        collision: Collision,
        checked: Checked,
    ) -> Result<FileTicket> {
        ensure!(!self.stop.is_cancelled(), i18n::t("文件服务已关闭"));
        let mut ticket = FileTicket::new(self.stop.child_token());
        ticket.checked = Some(Arc::new(checked));
        self.files
            .try_send(FileRequest {
                operation,
                collision,
                ticket: ticket.clone(),
            })
            .map_err(|_| anyhow::anyhow!(i18n::t("传输服务已关闭或队列已满")))?;
        Ok(ticket)
    }
}
#[derive(Debug)]
pub(crate) struct Paused;
impl std::fmt::Display for Paused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(i18n::t("已暂停，请核对后继续传输"))
    }
}
impl std::error::Error for Paused {}

async fn digest<R: AsyncRead + AsyncSeek + Unpin>(
    src: &mut R,
    bytes: u64,
    token: &FileTicket,
) -> Result<Sha256> {
    src.rewind().await?;
    let mut hasher = Sha256::new();
    let mut data = vec![0u8; BLOCK];
    let mut left = bytes;
    while left > 0 {
        let n = left.min(data.len() as u64) as usize;
        tokio::select! {
            biased;
            _=token.token.cancelled()=>bail!(FailureKind::Cancelled),
            result=src.read_exact(&mut data[..n])=>{result.context(i18n::t("无法核实文件内容"))?;}
        }
        hasher.update(&data[..n]);
        left -= n as u64;
    }
    Ok(hasher)
}

fn hash(state: &Sha256) -> Hash {
    state.clone().finalize().into()
}
fn same_attributes(a: &FileAttributes, b: &FileAttributes) -> bool {
    a.is_regular()
        && b.is_regular()
        && a.uid == b.uid
        && a.gid == b.gid
        && a.permissions == b.permissions
}
impl Progress<'_> {
    pub(super) async fn checked(&mut self, sftp: &SftpSession, op: &Operation) -> Result<u64> {
        let saved = self
            .ticket
            .checked
            .as_ref()
            .context(i18n::t("缺少续传参数"))?;
        let mut cp = saved.take();
        let result = match op {
            Operation::List(_) => bail!(i18n::t("请选择文件")),
            Operation::Upload { local, remote } => {
                self.checked_upload(sftp, op, local, remote, &mut cp).await
            }
            Operation::Download { local, remote } => {
                self.checked_download(sftp, op, local, remote, &mut cp)
                    .await
            }
        };
        if let Err(err) = &result
            && let Some(cp) = cp
        {
            if let Some(path) = cp.stage.name() {
                *self.cleanup = Some(path);
            }
            // Never restart after an unconfirmed publication. Preserve the
            // exact path without retaining a usable continuation token.
            if !self.ticket.is_committing()
                && self.cleanup.is_some()
                && err.downcast_ref::<FailureKind>() != Some(&FailureKind::Unconfirmed)
            {
                saved.save(cp);
            }
        }
        result
    }
    async fn copy_checked<
        R: AsyncRead + AsyncSeek + Unpin,
        W: AsyncRead + AsyncWrite + AsyncSeek + Unpin,
    >(
        &self,
        src: &mut R,
        dst: &mut W,
        cp: &mut Checkpoint,
        present: u64,
    ) -> Result<()> {
        // Losing an acknowledgement can leave at most one extra block.
        // Validate even that unconfirmed suffix before overwriting it.
        ensure!(
            present >= cp.bytes
                && present <= cp.total
                && present <= cp.bytes.saturating_add(BLOCK as u64),
            i18n::t("临时文件长度已变更，已拒绝续写")
        );
        let mut source = digest(src, cp.bytes, self.ticket).await?;
        ensure!(
            hash(&source) == cp.prefix
                && hash(&digest(dst, cp.bytes, self.ticket).await?) == cp.prefix,
            i18n::t("已传部分校验失败，已拒绝续写")
        );
        if present > cp.bytes {
            ensure!(
                hash(&digest(dst, present, self.ticket).await?)
                    == hash(&digest(src, present, self.ticket).await?),
                i18n::t("未确认的数据块已变化，已拒绝续写")
            );
        }
        src.seek(SeekFrom::Start(cp.bytes)).await?;
        dst.seek(SeekFrom::Start(cp.bytes)).await?;
        let mut buf = vec![0u8; BLOCK];
        let mut next = Instant::now();
        let mut last_mark = 0;
        loop {
            self.ticket.check()?;
            ensure!(!self.ticket.pausing(), Paused);
            if cp.bytes == cp.total {
                break;
            }
            let n = (cp.total - cp.bytes).min(buf.len() as u64) as usize;
            tokio::select! {
                biased;
                _=self.ticket.token.cancelled()=>bail!(FailureKind::Cancelled),
                result=src.read_exact(&mut buf[..n])=>{result.context(i18n::t("源文件在传输期间变短"))?;}
            }
            dst.write_all(&buf[..n])
                .await
                .context(i18n::t("无法写入临时文件"))?;
            // russh-sftp may queue writes. An offset is committed only once
            // the server has acknowledged every write in this block.
            dst.flush().await.context(i18n::t("等待写入确认失败"))?;
            source.update(&buf[..n]);
            cp.prefix = hash(&source);
            cp.bytes += n as u64;
            let mark = (cp.bytes as u128 * 20) / cp.total as u128;
            if next <= Instant::now() || mark != last_mark || cp.bytes == cp.total {
                last_mark = mark;
                let _ = self.events.try_send(Event::Progress {
                    id: self.ticket.id,
                    bytes: cp.bytes,
                    total: cp.total,
                });
                next = Instant::now() + Duration::from_millis(75);
            }
        }
        ensure!(cp.prefix == cp.source, i18n::t("源文件内容已变化，未提交"));
        ensure!(
            hash(&digest(dst, cp.total, self.ticket).await?) == cp.source,
            i18n::t("临时文件校验失败，未提交")
        );
        Ok(())
    }

    async fn checked_upload(
        &mut self,
        sftp: &SftpSession,
        op: &Operation,
        local: &Path,
        remote: &str,
        checkpoint: &mut Option<Checkpoint>,
    ) -> Result<u64> {
        let (dir, _) = target::parts(remote)?;
        ensure!(
            fs::symlink_metadata(local).await?.is_file(),
            i18n::t("仅可上传普通文件")
        );
        let mut src = File::open(local).await?;
        let meta = src.metadata().await?;
        let total = meta.len();
        ensure!(meta.is_file(), i18n::t("仅可上传普通文件"));
        self.started(op.clone(), total).await?;
        let source = hash(&digest(&mut src, total, self.ticket).await?);
        let mut dst: RemoteFile;
        let name;
        let mode = OpenFlags::READ | OpenFlags::WRITE;
        if let Some(cp) = checkpoint.as_ref() {
            ensure!(
                cp.op == *op && cp.total == total && cp.source == source,
                i18n::t("源文件已变化，不能续传")
            );
            let Stage::Remote { path, stamp } = &cp.stage else {
                bail!(i18n::t("续传方向不匹配"))
            };
            name = path.clone();
            self.ticket.track_temporary(name.clone());
            let before = sftp.symlink_metadata(&name).await?;
            ensure!(
                same_attributes(stamp, &before),
                i18n::t("远端临时文件属性已变更")
            );
            dst = sftp.open_with_flags(&name, mode).await?;
            let opened = dst.metadata().await?;
            ensure!(
                same_attributes(&before, &opened) && before.size == opened.size,
                i18n::t("临时文件在打开时被替换")
            );
        } else {
            name = remote_child(dir, &format!(".nexterm-{}.part", Uuid::new_v4()))?;
            self.ticket.track_temporary(name.clone());
            let mut attrs = FileAttributes::empty();
            attrs.permissions = Some(0o600);
            *self.cleanup = Some(name.clone());
            dst = sftp
                .open_with_flags_and_attributes(
                    &name,
                    mode | OpenFlags::CREATE | OpenFlags::EXCLUDE,
                    attrs,
                )
                .await?;
            let stamp = dst.metadata().await?;
            *checkpoint = Some(Checkpoint {
                op: op.clone(),
                total,
                bytes: 0,
                source,
                prefix: hash(&Sha256::new()),
                stage: Stage::Remote {
                    path: name.clone(),
                    stamp,
                },
            });
            *self.cleanup = None;
        }
        let cp = checkpoint.as_mut().unwrap();
        let present = dst
            .metadata()
            .await?
            .size
            .context(i18n::t("临时文件长度未知"))?;
        let copied = self.copy_checked(&mut src, &mut dst, cp, present).await;
        let opened = dst.metadata().await;
        let closed = dst.close().await;
        if self.ticket.was_cancelled() {
            // A cancel is not authority to remove someone else's pathname.
            if let Ok(info) = opened
                && closed.is_ok()
                && info.size == Some(cp.bytes)
                && still_staged(sftp, &name, &info).await?
            {
                let mut handle = sftp.open(&name).await?;
                let owned = hash(
                    &digest(&mut handle, cp.bytes, &FileTicket::new(Default::default())).await?,
                ) == cp.prefix;
                handle.close().await?;
                if owned && still_staged(sftp, &name, &info).await? {
                    sftp.remove_file(&name).await?;
                    checkpoint.take();
                }
            }
            bail!(FailureKind::Cancelled)
        }
        copied?;
        closed.context(i18n::t("关闭远端临时文件失败"))?;
        let info = opened?;
        let current = src.metadata().await?;
        ensure!(
            current.len() == total && current.modified().ok() == meta.modified().ok(),
            i18n::t("源文件在传输中发生变化")
        );
        ensure!(
            info.size == Some(total) && still_staged(sftp, &name, &info).await?,
            i18n::t("远端临时文件已变化")
        );
        let mut verify = sftp.open(&name).await?;
        ensure!(
            hash(&digest(&mut verify, total, self.ticket).await?) == source,
            i18n::t("临时路径内容不一致，已拒绝提交")
        );
        verify.close().await?;
        crate::recovery::publish(async {
            ensure!(
                still_staged(sftp, &name, &info).await?
                    && !target::remote_exists(sftp, remote).await?,
                FailureKind::Conflict
            );
            self.finalizing(total)?;
            match sftp.rename(&name, remote).await {
                Ok(()) => Ok(total),
                Err(e) if definitive_status(&e) => {
                    Err(e).context(i18n::t("服务器拒绝提交，请检查临时文件"))
                }
                Err(e) => Err(e).context(FailureKind::Unconfirmed),
            }
        })
        .await
    }

    async fn checked_download(
        &mut self,
        sftp: &SftpSession,
        op: &Operation,
        local: &Path,
        remote: &str,
        checkpoint: &mut Option<Checkpoint>,
    ) -> Result<u64> {
        let info = sftp.symlink_metadata(remote).await?;
        ensure!(info.is_regular(), i18n::t("仅可下载普通文件"));
        let total = info.size.context(i18n::t("远端源文件大小未知"))?;
        self.started(op.clone(), total).await?;
        let mut src = sftp.open(remote).await?;
        let source = hash(&digest(&mut src, total, self.ticket).await?);
        let mut dst;
        if let Some(cp) = checkpoint.as_ref() {
            ensure!(
                cp.op == *op && cp.total == total && cp.source == source,
                i18n::t("远端源文件已变化，不能续传")
            );
            let Stage::Local(Some(stage)) = &cp.stage else {
                bail!(i18n::t("续传方向不匹配"))
            };
            self.ticket
                .track_temporary(stage.path().display().to_string());
            dst = File::from_std(stage.reopen()?);
        } else {
            let dir = local.parent().context(i18n::t("本地路径无效"))?.to_owned();
            let (file, stage) =
                tokio::task::spawn_blocking(move || local::StagedFile::create(&dir)).await??;
            self.ticket
                .track_temporary(stage.path().display().to_string());
            dst = File::from_std(file);
            *checkpoint = Some(Checkpoint {
                op: op.clone(),
                total,
                bytes: 0,
                source,
                prefix: hash(&Sha256::new()),
                stage: Stage::Local(Some(stage)),
            });
        }
        let cp = checkpoint.as_mut().unwrap();
        let present = dst.metadata().await?.len();
        let copied = self.copy_checked(&mut src, &mut dst, cp, present).await;
        let closed = src.close().await;
        if self.ticket.was_cancelled() {
            drop(dst);
            checkpoint.take();
            bail!(FailureKind::Cancelled)
        }
        copied?;
        closed?;
        let current = sftp.symlink_metadata(remote).await?;
        ensure!(
            same_attributes(&current, &info)
                && current.size == info.size
                && current.mtime == info.mtime,
            i18n::t("远端源文件在传输中发生变化")
        );
        dst.sync_all().await?;
        ensure!(
            dst.metadata().await?.len() == total,
            i18n::t("本地临时文件大小不匹配")
        );
        drop(dst);
        self.finalizing(total)?;
        let Stage::Local(file) = &mut cp.stage else {
            bail!(i18n::t("续传方向不匹配"))
        };
        let stage = file.take().context(i18n::t("临时文件已释放"))?;
        let target = local.to_owned();
        let (result, cleanup) =
            tokio::task::spawn_blocking(move || stage.finish(&target, Ok(total))).await?;
        *self.cleanup = cleanup;
        result
    }
}
