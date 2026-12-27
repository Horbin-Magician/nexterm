//! Version-checked UTF-8 text edits over SFTP v3, which has no atomic
//! compare-and-swap. Use an exclusive stage and retain the previous file.
//! No speculative retries or deletes after ambiguous replies.
use super::*;
use crate::{FailureKind, transfer};
use russh_sftp::protocol::{FileAttributes, OpenFlags};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

pub const MAX_TEXT: usize = 512 * 1024;

#[derive(Clone)]
pub struct Document {
    peer: Peer,
    item: Item,
    hash: [u8; 32],
    content: Zeroizing<String>,
    backup: Option<String>,
}
impl Document {
    pub fn item(&self) -> &Item {
        &self.item
    }
    pub fn text(&self) -> &str {
        &self.content
    }
    pub fn backup(&self) -> Option<&str> {
        self.backup.as_deref()
    }
}

fn text(value: &str) -> Result<()> {
    ensure!(
        value.len() <= MAX_TEXT,
        i18n::t("仅编辑 512 KiB 以内的文本，请下载后操作")
    );
    ensure!(
        !value
            .chars()
            .any(|ch| ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')),
        i18n::t("文件含二进制或控制字符，请下载后操作")
    );
    Ok(())
}
fn remote(path: &Location) -> Result<&str> {
    let Location::Remote(path) = path else {
        bail!(i18n::t("编辑器仅支持远端文件"))
    };
    Ok(path)
}

impl Work<'_> {
    async fn document(&self, item: &Item) -> Result<Document> {
        let path = remote(&item.path)?;
        ensure!(
            item.kind == EntryKind::File && item.size.is_some_and(|n| n <= MAX_TEXT as u64),
            i18n::t("仅编辑 512 KiB 以内的普通文件")
        );
        ensure!(
            self.stat(&item.path).await?.as_ref() == Some(item),
            i18n::t("文件属性已变化，请重新打开")
        );
        let mut reader = self.sftp.open(path).await?;
        let mut bytes = Zeroizing::new(Vec::new());
        let read = (&mut reader)
            .take(MAX_TEXT as u64 + 1)
            .read_to_end(&mut bytes)
            .await;
        let close = reader.close().await;
        let n = read?;
        close?;
        ensure!(
            Some(n as u64) == item.size && self.stat(&item.path).await?.as_ref() == Some(item),
            i18n::t("读取时文件已变化，请重新打开")
        );
        let content =
            std::str::from_utf8(&bytes).context(i18n::t("仅支持 UTF-8 文本，请下载后操作"))?;
        text(content)?;
        Ok(Document {
            peer: self.peer.clone(),
            item: item.clone(),
            hash: Sha256::digest(&bytes).into(),
            content: Zeroizing::new(content.to_owned()),
            backup: None,
        })
    }
    pub(super) async fn read_document(&self, item: &Item) -> Result<Document> {
        self.verify(item).await?;
        self.document(item).await
    }
    async fn compare(&self, original: &Document, path: &Location) -> Result<()> {
        let mut expected = original.item.clone();
        expected.path = path.clone();
        let now = self
            .document(&expected)
            .await
            .context(i18n::t("远端版本已变化或无法核实，请另存草稿"))?;
        ensure!(
            now.hash == original.hash,
            i18n::t("远端内容已变化，请另存草稿")
        );
        Ok(())
    }
    async fn stage_text(
        &self,
        stage: &str,
        content: &str,
        original: Option<&Document>,
    ) -> Result<Item> {
        let mut attrs = FileAttributes::empty();
        attrs.permissions = Some(0o600);
        let mut f = self
            .sftp
            .open_with_flags_and_attributes(
                stage,
                OpenFlags::CREATE | OpenFlags::EXCLUDE | OpenFlags::WRITE,
                attrs,
            )
            .await
            .map_err(node::uncertain)?;
        let mut authorized = false;
        let write = async {
            if let Some(old) = original {
                // SFTP CREATE can inherit the directory's group instead of
                // the original file's. Check the open handle before any bytes
                // are written, then check again before restoring the mode.
                let created = f.metadata().await?;
                let mode = old.item.mode.context(i18n::t("不能保留原权限，请另存"))?;
                // Ignore file-type and owner bits. Reject special bits or
                // additional rights granted to the group or other users.
                const SPECIAL_GROUP_OTHER: u32 = 0o7000 | 0o077;
                ensure!(
                    created.is_regular()
                        && created.size == Some(0)
                        && created.uid.zip(created.gid) == old.item.owner
                        && created
                            .permissions
                            .is_some_and(|p| p & SPECIAL_GROUP_OTHER & !mode == 0),
                    i18n::t("无法保留文件权限或属主，请另存")
                );
            }
            self.check()?;
            authorized = true;
            for chunk in content.as_bytes().chunks(32768) {
                self.check()?;
                f.write_all(chunk).await?;
            }
            f.flush().await?;
            if let Some(old) = original {
                let written = f.metadata().await?;
                ensure!(
                    written.uid.zip(written.gid) == old.item.owner,
                    i18n::t("无法保留文件权限或属主，请另存")
                );
                let mut mode = FileAttributes::empty();
                mode.permissions = old.item.mode;
                f.set_metadata(mode)
                    .await
                    .context(i18n::t("不能保留原权限，请另存"))?;
            }
            Ok::<_, anyhow::Error>(())
        }
        .await;
        if write.is_err() {
            let _ = f.flush().await;
        }
        let handle = f.metadata().await;
        let close = f.close().await;
        let path = Location::Remote(stage.to_owned());
        let result = async {
            write?;
            close?;
            let attrs = handle.as_ref().map_err(|e| {
                anyhow::anyhow!(i18n::fmt!(
                    "无法校验临时文件 {e}",
                    "Cannot verify temporary file {e}"
                ))
            })?;
            ensure!(
                transfer::still_staged(self.sftp, stage, attrs).await?,
                i18n::t("临时文件丢失")
            );
            let item = self.stat(&path).await?.context(i18n::t("临时文件丢失"))?;
            if let Some(old) = original {
                ensure!(
                    old.item.mode == item.mode && old.item.owner == item.owner,
                    i18n::t("无法保留文件权限或属主，请另存")
                );
            }
            ensure!(
                self.document(&item).await?.text() == content,
                i18n::t("临时文件内容校验失败")
            );
            self.check()?;
            Ok(item)
        }
        .await;
        // Clean an untouched empty stage or an incomplete write only.
        // Complete stages which fail revalidation need inspection.
        if result.is_err()
            && handle.as_ref().is_ok_and(|a| {
                if authorized {
                    a.size != Some(content.len() as u64)
                } else {
                    a.size == Some(0)
                }
            })
        {
            transfer::cleanup_remote(self.sftp, stage, handle.as_ref().ok())
                .await
                .with_context(|| {
                    i18n::fmt!("请核对临时文件 {stage}", "Check temporary file {stage}")
                })?;
        }
        result
    }
    async fn publish_text(
        &self,
        path: &Location,
        stage: &Item,
        original: Option<&Document>,
        backup: &Location,
    ) -> Result<()> {
        let dest = remote(path)?;
        let temp = remote(&stage.path)?;
        let saved = remote(backup)?;
        self.check_parent(path).await?;
        if let Some(old) = original {
            self.compare(old, path).await?;
        } else {
            ensure!(
                self.stat(path).await?.is_none(),
                i18n::t("同名文件已存在，未覆盖")
            );
        }
        self.verify(stage).await?;
        self.progress.send_modify(|p| p.committing = true);
        if original.is_some() {
            self.sftp
                .rename(dest, saved)
                .await
                .map_err(node::uncertain)?;
        }
        // From this point finish the commit or best-effort restoration even
        // if the user closes the session. v3 RENAME must refuse a collision.
        let result = async {
            if let Some(old) = original {
                self.compare(old, backup).await?;
            }
            ensure!(
                self.stat(path).await?.is_none(),
                i18n::t("保存期间目标被其他进程创建，未覆盖")
            );
            self.sftp
                .rename(temp, dest)
                .await
                .map_err(node::uncertain)?;
            Ok::<_, anyhow::Error>(())
        }
        .await;
        if let Err(error) = result {
            if error.downcast_ref() != Some(&FailureKind::Unconfirmed) && original.is_some() {
                self.sftp
                    .rename(saved, dest)
                    .await
                    .map_err(node::uncertain)
                    .context(FailureKind::Unconfirmed)
                    .with_context(|| {
                        i18n::fmt!(
                            "原文件保留在 {saved}，请手动检查。{error:#}",
                            "Original retained at {saved}. Inspect manually. {error:#}"
                        )
                    })?;
            }
            return Err(error);
        }
        Ok(())
    }
    pub(super) async fn save_document(
        &self,
        original: Option<Document>,
        path: Location,
        content: Zeroizing<String>,
    ) -> Result<Document> {
        text(&content)?;
        let dest = remote(&path)?;
        self.check_parent(&path).await?;
        if let Some(old) = original.as_ref() {
            ensure!(
                self.peer == old.peer && path == old.item.path,
                i18n::t("连接或文件已变化，请另存")
            );
            ensure!(
                old.item.mode.is_some_and(|m| m <= 0o777 && m & 0o222 != 0),
                i18n::t("特殊权限或只读文件，请另存")
            );
            self.compare(old, &path).await?;
            // Check actual write access, without TRUNCATE or CREATE.
            self.sftp
                .open_with_flags(dest, OpenFlags::WRITE)
                .await
                .context(i18n::t("文件不可写，请另存"))?
                .close()
                .await?;
        } else {
            ensure!(
                self.stat(&path).await?.is_none(),
                i18n::t("同名文件已存在，未覆盖")
            );
        }
        self.check()?;
        let dir = path.parent().context(i18n::t("缺少父目录"))?;
        let id = Uuid::new_v4();
        let stage = dir.child(&format!(".nexterm-{id}.part"))?;
        let backup = dir.child(&format!(".nexterm-{id}.backup"))?;
        let temp = remote(&stage)?;
        let saved = remote(&backup)?;
        let staged = self
            .stage_text(temp, &content, original.as_ref())
            .await
            .with_context(|| {
                i18n::fmt!(
                    "临时写入失败，请核对 {temp}",
                    "Temporary write failed. Check {temp}"
                )
            })?;
        crate::recovery::publish(self.publish_text(&path, &staged, original.as_ref(), &backup))
            .await
            .with_context(|| {
                i18n::fmt!(
                    "请核对目标 {dest}、临时文件 {temp} 和原件备份 {saved}",
                    "Check destination {dest}, temporary file {temp} and backup {saved}"
                )
            })?;
        let mut published = staged;
        published.path = path;
        let mut result = self
            .document(&published)
            .await
            .context(FailureKind::Unconfirmed)?;
        ensure!(result.text() == content.as_str(), FailureKind::Unconfirmed);
        result.backup = original.map(|_| saved.to_owned());
        Ok(result)
    }
}
