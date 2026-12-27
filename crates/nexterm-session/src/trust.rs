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
    pub host: String,
    pub port: u16,
    pub trust: Trust,
    pub events: mpsc::Sender<Event>,
    pub stop: CancellationToken,
}

impl client::Handler for Verifier {
    type Error = anyhow::Error;

    async fn check_server_key(&mut self, presented: &PublicKeyOrCertificate) -> Result<bool> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = presented else {
            bail!("当前版本不支持主机证书");
        };
        let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
        match &self.trust {
            Trust::Pinned(expected) => {
                ensure!(&fingerprint == expected, "SSH 主机指纹不匹配，已停止连接");
            }
            Trust::KnownHosts(path) => {
                let id = if self.port == 22 {
                    self.host.clone()
                } else {
                    format!("[{}]:{}", self.host, self.port)
                };
                if verify_file(path.clone(), id.clone(), key.clone(), false).await? {
                    return Ok(true);
                }
                let (reply, rx) = oneshot::channel();
                self.events
                    .send(Event::HostKey {
                        host: self.host.clone(),
                        port: self.port,
                        algorithm: key.algorithm().to_string(),
                        fingerprint,
                        reply,
                    })
                    .await
                    .map_err(|_| anyhow::anyhow!("确认窗口已关闭"))?;
                let approved = tokio::select! {
                    _ = self.stop.cancelled() => false,
                    answer = rx => answer.unwrap_or(false),
                };
                ensure!(approved, "未信任此主机，已取消连接");
                verify_file(path.clone(), id, key.clone(), true).await?;
            }
        }
        Ok(true)
    }
}

async fn verify_file(path: PathBuf, id: String, key: PublicKey, save: bool) -> Result<bool> {
    tokio::task::spawn_blocking(move || check(&path, &id, &key, save)).await?
}

/// Our private file contains one OpenSSH public key per host:port, without
/// wildcards. Recheck under a file lock after the user finishes comparing.
fn check(path: &Path, id: &str, key: &PublicKey, save: bool) -> Result<bool> {
    if save && let Some(parent) = path.parent() {
        fs::create_dir_all(parent).context("无法创建主机记录目录")?;
    }
    let mut file = match OpenOptions::new()
        .read(true)
        .append(save)
        .create(save)
        .open(path)
    {
        Err(e) if !save && e.kind() == ErrorKind::NotFound => return Ok(false),
        other => other.context("无法打开主机记录文件")?,
    };
    if save {
        file.try_lock().context("主机记录正被使用，请稍后重试")?;
    }
    let mut records = String::new();
    file.read_to_string(&mut records)?;
    let mut found = false;
    for line in records
        .lines()
        .filter(|s| !s.trim().is_empty() && !s.starts_with('#'))
    {
        let (name, raw) = line.split_once(' ').context("主机记录格式异常")?;
        if name != id {
            continue;
        }
        let known = PublicKey::from_openssh(raw).context("主机公钥记录损坏")?;
        ensure!(
            known.key_data() == key.key_data(),
            "主机密钥已变更。请先通过可信渠道核对，原记录已保留"
        );
        found = true;
    }
    if save && !found {
        if !records.is_empty() && !records.ends_with('\n') {
            writeln!(file)?;
        }
        writeln!(file, "{id} {}", key.to_openssh()?)?;
        file.sync_all()?;
        found = true;
    }
    Ok(found)
}
