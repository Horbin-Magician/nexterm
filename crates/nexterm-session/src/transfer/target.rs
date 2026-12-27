use std::{io::ErrorKind, path::Path};

use anyhow::{Context, Result, bail, ensure};
use russh_sftp::{
    client::{SftpSession, error::Error},
    protocol::StatusCode,
};
use tokio::fs;

use crate::{Collision, FailureKind, FileTicket, Operation, remote_child, validate_local_name};

const MAX_COPIES: usize = 100;

pub(super) fn parts(remote: &str) -> Result<(&str, &str)> {
    let (dir, name) = remote
        .rsplit_once('/')
        .context(i18n::t("需要远程绝对路径"))?;
    let dir = if dir.is_empty() { "/" } else { dir };
    ensure!(remote_child(dir, name)? == remote, i18n::t("远程路径无效"));
    Ok((dir, name))
}

pub(super) async fn remote_exists(sftp: &SftpSession, path: &str) -> Result<bool> {
    match sftp.symlink_metadata(path).await {
        Err(Error::Status(s)) if s.status_code == StatusCode::NoSuchFile => Ok(false),
        Ok(_) => Ok(true), // Includes directories and dangling links.
        Err(e) => Err(e).context(i18n::t("无法检查远程目标")),
    }
}

async fn local_exists(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path).await {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(false),
        Ok(_) => Ok(true),
        Err(e) => Err(e).context(i18n::t("无法检查本地目标")),
    }
}

fn numbered(name: &str, n: usize) -> String {
    let (base, extension) = match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => name.split_at(i),
        _ => (name, ""),
    };
    let suffix = format!(" ({n})");
    // Keep the extension when possible, including the case of a long CJK
    // filename. Never slice inside a UTF-8 sequence or drop the number.
    let extension = if extension.len() + suffix.len() + 4 > 255 {
        ""
    } else {
        extension
    };
    let limit = 255 - extension.len() - suffix.len();
    let base = &base[..base.floor_char_boundary(limit.min(base.len()))];
    format!("{base}{suffix}{extension}")
}

pub(super) async fn resolve(
    sftp: &SftpSession,
    operation: &mut Operation,
    collision: Collision,
    ticket: &FileTicket,
) -> Result<()> {
    match operation {
        Operation::Upload { remote, .. } => {
            let (dir, name) = parts(remote)?;
            if collision == Collision::Ask {
                ensure!(!remote_exists(sftp, remote).await?, FailureKind::Conflict);
                return Ok(());
            }
            for i in 1..=MAX_COPIES {
                ticket.check()?;
                let candidate = remote_child(dir, &numbered(name, i))?;
                if !remote_exists(sftp, &candidate).await? {
                    *remote = candidate;
                    return Ok(());
                }
            }
        }
        Operation::Download { local, remote } => {
            parts(remote)?;
            let name = local
                .file_name()
                .and_then(|v| v.to_str())
                .context(i18n::t("本地文件名无效"))?;
            validate_local_name(name)?;
            if collision == Collision::Ask {
                ensure!(!local_exists(local).await?, FailureKind::Conflict);
                return Ok(());
            }
            for i in 1..=MAX_COPIES {
                ticket.check()?;
                let candidate = local.with_file_name(numbered(name, i));
                if !local_exists(&candidate).await? {
                    *local = candidate;
                    return Ok(());
                }
            }
        }
        Operation::List(_) => bail!(i18n::t("需要传输目标")),
    }
    Err(anyhow::Error::new(FailureKind::Conflict))
        .context(i18n::t("副本编号已用完，请另存为其他名称"))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numbered_names_preserve_extension_and_bound_utf8_components() {
        assert_eq!(numbered("账单 1.csv", 3), "账单 1 (3).csv");
        assert_eq!(numbered("a.tar.gz", 2), "a.tar (2).gz");
        assert_eq!(numbered(".env", 1), ".env (1)");
        let result = numbered(&format!("{}.log", "账".repeat(83)), 99);
        assert!(result.len() <= 255 && result.ends_with(" (99).log"));
    }
}
