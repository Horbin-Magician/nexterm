use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};
use russh::{
    client,
    keys::{HashAlg, PublicKey, PublicKeyOrCertificate},
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::{Event, Trust};

pub(super) struct Verifier {
    pub forwarded: Option<mpsc::Sender<crate::tunnel::Forward>>,
    pub user: String,
    pub host: String,
    pub port: u16,
    pub trust: Trust,
    pub events: mpsc::Sender<Event>,
    pub stop: CancellationToken,
    pub verifying: Option<oneshot::Sender<()>>,
    pub peer: std::sync::Arc<std::sync::OnceLock<crate::transfer::resume::Peer>>,
}

impl client::Handler for Verifier {
    type Error = anyhow::Error;

    async fn server_channel_open_forwarded_tcpip(
        &mut self,
        channel: russh::Channel<client::Msg>,
        connected_address: &str,
        connected_port: u32,
        originator_address: &str,
        _originator_port: u32,
        reply: client::ChannelOpenHandle,
        _session: &mut client::Session,
    ) -> Result<()> {
        // Dropping a reply explicitly rejects unrequested, malformed or
        // excess channels. A jump host never receives this capability.
        if let Some(queue) = &self.forwarded
            && let (Ok(address), Ok(port), Ok(origin)) = (
                connected_address.parse(),
                u16::try_from(connected_port),
                originator_address.parse(),
            )
        {
            let _ = queue.try_send(crate::tunnel::Forward {
                channel,
                listener: std::net::SocketAddr::new(address, port),
                origin,
                reply,
            });
        }
        Ok(())
    }

    async fn check_server_key(&mut self, presented: &PublicKeyOrCertificate) -> Result<bool> {
        if let Some(signal) = self.verifying.take() {
            let _ = signal.send(());
        }
        let PublicKeyOrCertificate::PublicKey { key, .. } = presented else {
            bail!(i18n::t("当前版本不支持主机证书"));
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        let endpoint = crate::transfer::resume::Peer {
            host: self.host.clone(),
            port: self.port,
            user: self.user.clone(),
            fingerprint: fingerprint.clone(),
        };
        ensure!(
            self.peer.get_or_init(|| endpoint.clone()) == &endpoint,
            i18n::t("主机身份在连接期间改变")
        );
        match &self.trust {
            Trust::Pinned(expected) => {
                ensure!(
                    &fingerprint == expected,
                    i18n::t("SSH 主机指纹不匹配，已停止连接")
                );
            }
            Trust::KnownHosts(path) | Trust::Imported(path, _) => {
                let scope = match self.trust {
                    Trust::Imported(_, id) => Some(id),
                    _ => None,
                };
                let id = if self.port == 22 {
                    self.host.clone()
                } else {
                    format!("[{}]:{}", self.host, self.port)
                };
                if verify_file(path.clone(), id.clone(), key.clone(), false, scope).await? {
                    return Ok(true);
                }
                let (reply, rx) = oneshot::channel();
                self.events
                    .send(Event::HostKey {
                        user: self.user.clone(),
                        host: self.host.clone(),
                        port: self.port,
                        algorithm: key.algorithm().to_string(),
                        fingerprint,
                        reply,
                    })
                    .await
                    .map_err(|_| anyhow::anyhow!(i18n::t("确认窗口已关闭")))?;
                let approved = tokio::select! {
                    _ = self.stop.cancelled() => false,
                    answer = rx => answer.unwrap_or(false),
                };
                ensure!(approved, i18n::t("未信任此主机，已取消连接"));
                verify_file(path.clone(), id, key.clone(), true, scope).await?;
            }
        }
        Ok(true)
    }
}

async fn verify_file(
    path: PathBuf,
    id: String,
    key: PublicKey,
    save: bool,
    scope: Option<crate::profile::ProfileId>,
) -> Result<bool> {
    tokio::task::spawn_blocking(move || check(&path, &id, &key, save, scope)).await?
}

/// A comparison snapshot. Public key material is needed only in the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub address: String,
    pub algorithm: String,
    pub fingerprint: String,
}
fn record(address: &str, key: &PublicKey) -> Record {
    Record {
        address: address.into(),
        algorithm: key.algorithm().to_string(),
        fingerprint: key.fingerprint(HashAlg::Sha256).to_string(),
    }
}

fn read(path: &Path) -> Result<String> {
    let mut records = String::new();
    match fs::File::open(path) {
        Ok(file) => {
            file.take(4 * 1024 * 1024 + 1)
                .read_to_string(&mut records)
                .context(i18n::t("无法读取主机记录"))?;
        }
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(String::new()),
        Err(e) => return Err(e).context(i18n::t("无法打开主机记录文件")),
    }
    ensure!(
        records.len() <= 4 * 1024 * 1024,
        i18n::t("主机记录文件超过 4 MiB")
    );
    Ok(records)
}
fn parse(line: &str) -> Result<Option<Record>> {
    if line.trim().is_empty() || line.starts_with('#') {
        return Ok(None);
    }
    let (id, raw) = line.split_once(' ').context(i18n::t("主机记录格式异常"))?;
    ensure!(
        id.chars()
            .all(|c| c.is_alphanumeric() || ".:-_[]".contains(c))
            && !id.is_empty(),
        i18n::t("主机记录地址异常")
    );
    let key = PublicKey::from_openssh(raw).context(i18n::t("主机公钥记录损坏"))?;
    Ok(Some(record(id, &key)))
}
pub fn records(path: &Path) -> Result<Vec<Record>> {
    read(path)?
        .lines()
        .filter_map(|line| parse(line).transpose())
        .collect()
}

fn edit<T>(path: &Path, update: impl FnOnce(&mut String) -> Result<T>) -> Result<T> {
    let parent = path.parent().context(i18n::t("主机记录路径无效"))?;
    fs::create_dir_all(parent).context(i18n::t("无法创建主机记录目录"))?;
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path.with_extension("lock"))?;
    lock.try_lock()
        .context(i18n::t("主机记录正被使用，请稍后重试"))?;
    ensure!(
        !path.is_symlink(),
        i18n::t("不能替换符号链接指向的主机记录")
    );
    let before = read(path)?;
    let mut text = before.clone();
    let result = update(&mut text)?;
    if before != text {
        ensure!(
            text.len() <= 4 * 1024 * 1024,
            i18n::t("主机记录文件超过 4 MiB")
        );
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        temp.write_all(text.as_bytes())?;
        temp.as_file().sync_all()?;
        ensure!(read(path)? == before, i18n::t("主机记录已被其他程序修改"));
        temp.persist(path).context(i18n::t("主机记录保存失败"))?;
    }
    Ok(result)
}

/// Parse and display a replacement *public* key before accepting a change.
pub fn preview_key(key: &str) -> Result<Record> {
    ensure!(
        key.len() <= 16384 && !key.trim().contains(['\r', '\n']),
        i18n::t("请输入单行 OpenSSH 公钥")
    );
    Ok(record(
        "",
        &PublicKey::from_openssh(key.trim())
            .map_err(|_| anyhow::anyhow!(i18n::t("请输入管理员提供的 OpenSSH 公钥")))?,
    ))
}

pub fn update_record(path: &Path, old: &Record, replacement: Option<(&str, &str)>) -> Result<()> {
    let new = if let Some((raw, verified)) = replacement {
        let proposed = preview_key(raw)?;
        ensure!(
            proposed.fingerprint == verified && proposed.fingerprint != old.fingerprint,
            i18n::t("请核对新指纹")
        );
        let mut key = PublicKey::from_openssh(raw.trim())?;
        key.set_comment("");
        Some(key.to_openssh()?)
    } else {
        None
    };
    edit(path, |content| {
        let mut out = String::new();
        let mut matched = false;
        for line in content.split_inclusive('\n') {
            // Revoking or rotating a host also revokes import approvals.
            if let Some(marker) = line.strip_prefix("# Nexterm/import ")
                && marker.split_ascii_whitespace().nth(1) == Some(&old.address)
            {
                continue;
            }
            if let Some(current) = parse(line.trim_end_matches(['\r', '\n']))?
                && current.address == old.address
            {
                ensure!(
                    !matched && current == *old,
                    i18n::t("原记录已变化或重复，请刷新后核对")
                );
                matched = true;
                if let Some(key) = &new {
                    out.push_str(&format!("{} {key}\n", old.address));
                }
            } else {
                out.push_str(line);
            }
        }
        ensure!(matched, i18n::t("主机记录已移除，请刷新后重试"));
        *content = out;
        Ok(())
    })
}

/// Read only the public part embedded in the selected OpenSSH identity,
/// including encrypted containers. Never send private contents to the UI.
pub fn identity(path: &Path) -> Result<Record> {
    crate::profile::check_key_file(path)?;
    let mut raw = zeroize::Zeroizing::new(Vec::new());
    fs::File::open(path)?
        .take(1024 * 1024 + 1)
        .read_to_end(&mut raw)?;
    ensure!(raw.len() <= 1024 * 1024, i18n::t("私钥文件过大"));
    let key = russh::keys::PrivateKey::from_openssh(raw.as_slice())
        .map_err(|_| anyhow::anyhow!(i18n::t("无法读取 OpenSSH 公钥指纹")))?;
    Ok(record("", key.public_key()))
}

fn compare(content: &str, id: &str, expected: &Record) -> Result<bool> {
    let mut found = false;
    for line in content.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let (name, _) = line.split_once(' ').context(i18n::t("主机记录格式异常"))?;
        if name != id {
            continue;
        }
        let known = parse(line)?.context(i18n::t("主机公钥记录损坏"))?;
        ensure!(
            !found && &known == expected,
            i18n::fmt!(
                "主机密钥已变更。{id} 旧指纹 {}，本次指纹 {}。请通过可信渠道核对，原记录已保留",
                "Host key changed for {id}. Previous fingerprint {}. Received {}. Verify through a trusted source. Original retained.",
                known.fingerprint,
                expected.fingerprint
            )
        );
        found = true;
    }
    Ok(found)
}
/// This private file has exactly one public key per host and port. Check
/// again under the writer lock after a human finishes comparing fingerprints.
fn check(
    path: &Path,
    id: &str,
    key: &PublicKey,
    save: bool,
    scope: Option<crate::profile::ProfileId>,
) -> Result<bool> {
    let expected = record(id, key);
    // The scope comment never establishes trust on its own. A matching
    // ordinary key record is still mandatory and changed keys still fail.
    let marker =
        scope.map(|profile| format!("# Nexterm/import {profile} {id} {}", expected.fingerprint));
    if !save {
        let text = read(path)?;
        return Ok(compare(&text, id, &expected)?
            && marker.as_ref().is_none_or(|m| text.lines().any(|s| s == m)));
    }
    edit(path, |text| {
        if !compare(text, id, &expected)? {
            if !text.is_empty() && !text.ends_with('\n') {
                text.push('\n')
            }
            text.push_str(&format!("{id} {}\n", key.to_openssh()?));
        }
        if let Some(comment) = marker
            && !text.lines().any(|line| line == comment)
        {
            if !text.ends_with('\n') {
                text.push('\n');
            }
            text.push_str(&comment);
            text.push('\n');
        }
        Ok(true)
    })
}
