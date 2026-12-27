//! A directory lookup and a transfer may share an SFTP session. Their results
//! are routed by request id, never by the directory the user is viewing now.
use std::{
    fmt,
    path::PathBuf,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU8, AtomicU64, Ordering},
    },
};

use anyhow::{Result, ensure};
use tokio_util::sync::CancellationToken;

use crate::Session;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    List(String),
    Upload { local: PathBuf, remote: String },
    Download { remote: String, local: PathBuf },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Collision {
    #[default]
    Ask,
    /// Only selected explicitly. Both preflight and commit still protect
    /// the original and any other writer's copy.
    KeepBoth,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailureKind {
    Failed,
    Cancelled,
    Conflict,
    Unconfirmed,
}

impl fmt::Display for FailureKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Failed => i18n::t("文件操作失败"),
            Self::Cancelled => i18n::t("传输已取消"),
            Self::Conflict => i18n::t("目标已存在"),
            Self::Unconfirmed => i18n::t("提交结果未确认，请刷新目录核对"),
        })
    }
}
impl std::error::Error for FailureKind {}

#[derive(Debug, Clone)]
pub struct FileFailure {
    pub id: u64,
    pub kind: FailureKind,
    pub message: String,
    /// Only the temporary path created by this request can appear here.
    pub cleanup: Option<String>,
}
impl fmt::Display for FileFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        if let Some(path) = &self.cleanup {
            write!(
                f,
                "{}",
                i18n::fmt!("。请核对临时文件 {path}", ". Check temporary file {path}")
            )?;
        }
        Ok(())
    }
}

const OPEN: u8 = 0;
const CANCEL: u8 = 1;
const COMMIT: u8 = 2;
const FINISHED: u8 = 3;
const PAUSE: u8 = 4;
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone)]
pub struct FileTicket {
    pub id: u64,
    pub(super) token: CancellationToken,
    state: Arc<AtomicU8>,
    temporary: Arc<OnceLock<String>>,
    pub(crate) checked: Option<Arc<crate::transfer::resume::Checked>>,
}

impl FileTicket {
    pub(crate) fn new(token: CancellationToken) -> Self {
        Self {
            id: NEXT_REQUEST.fetch_add(1, Ordering::Relaxed),
            token,
            state: Arc::new(AtomicU8::new(OPEN)),
            temporary: Arc::default(),
            checked: None,
        }
    }

    /// Cancellation and final publication compete for the same transition.
    /// If publication won, wait for its actual result instead of claiming
    /// a cancellation that cannot be guaranteed.
    pub fn cancel(&self) -> bool {
        if self
            .state
            .compare_exchange(OPEN, CANCEL, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        {
            self.token.cancel();
            true
        } else {
            false
        }
    }

    pub fn pause(&self) -> bool {
        self.checked.is_some()
            && self
                .state
                .compare_exchange(OPEN, PAUSE, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
    }
    pub fn pausing(&self) -> bool {
        self.state.load(Ordering::Acquire) == PAUSE
    }
    pub(crate) fn was_cancelled(&self) -> bool {
        self.state.load(Ordering::Acquire) == CANCEL
    }
    pub(crate) fn finished(&self) -> bool {
        self.state.load(Ordering::Acquire) == FINISHED
    }
    pub fn is_cancelled(&self) -> bool {
        self.state.load(Ordering::Acquire) == CANCEL || self.token.is_cancelled()
    }

    pub fn is_committing(&self) -> bool {
        self.state.load(Ordering::Acquire) == COMMIT
    }

    /// A shutdown timeout may interrupt cleanup before FileError is delivered.
    /// This is a path to inspect, never an instruction to remove it on reconnect.
    pub fn temporary_path(&self) -> Option<&str> {
        self.temporary.get().map(String::as_str)
    }

    pub(super) fn track_temporary(&self, path: String) {
        let _ = self.temporary.set(path);
    }

    pub(super) fn check(&self) -> Result<()> {
        ensure!(!self.is_cancelled(), FailureKind::Cancelled);
        Ok(())
    }

    pub(super) fn begin_commit(&self) -> Result<()> {
        self.check()?;
        match self
            .state
            .compare_exchange(OPEN, COMMIT, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => {}
            Err(PAUSE) => anyhow::bail!(crate::transfer::resume::Paused),
            Err(_) => anyhow::bail!(FailureKind::Cancelled),
        }
        Ok(())
    }

    /// True only if an explicit cancel won before this result. Not inferred
    /// from parent shutdown, which may coincide with a lost RENAME reply.
    pub(super) fn finish(&self) -> bool {
        self.state.swap(FINISHED, Ordering::AcqRel) == CANCEL
    }
}

#[derive(Clone)]
pub(super) struct FileRequest {
    pub operation: Operation,
    pub collision: Collision,
    pub ticket: FileTicket,
}

impl Session {
    pub fn request(&self, operation: Operation) -> Result<FileTicket> {
        self.request_with_collision(operation, Collision::Ask)
    }

    pub fn request_with_collision(
        &self,
        operation: Operation,
        collision: Collision,
    ) -> Result<FileTicket> {
        ensure!(!self.local, i18n::t("本地终端不提供 SFTP"));
        ensure!(!self.stop.is_cancelled(), i18n::t("文件服务已关闭"));
        let ticket = FileTicket::new(self.stop.child_token());
        let request = FileRequest {
            operation,
            collision,
            ticket: ticket.clone(),
        };
        if matches!(request.operation, Operation::List(_)) {
            // A burst of navigation keeps at most the active and latest requests.
            self.browsing
                .send(Some(request))
                .map_err(|_| anyhow::anyhow!(i18n::t("目录服务已关闭")))?;
        } else {
            self.files
                .try_send(request)
                .map_err(|_| anyhow::anyhow!(i18n::t("传输服务已关闭或队列已满")))?;
        }
        Ok(ticket)
    }
}

/// Also used for save-dialog suggestions and manual conflict resolution.
/// Filenames are a single component on both supported desktop platforms.
pub fn validate_local_name(name: &str) -> Result<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let numbered = stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|i| {
            matches!(
                i,
                "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    ensure!(
        !name.is_empty()
            && !name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
            && !name.contains(char::is_control)
            && !name.ends_with(['.', ' '])
            && !numbered
            && !matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            ),
        i18n::t("请使用有效的本地文件名，不能包含路径或保留名称")
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_and_commit_are_mutually_exclusive() {
        let ticket = FileTicket::new(CancellationToken::new());
        let gui = ticket.clone();
        assert!(gui.cancel());
        assert!(ticket.begin_commit().is_err());
        assert!(ticket.is_cancelled());
        assert!(ticket.finish());

        let ticket = FileTicket::new(CancellationToken::new());
        let gui = ticket.clone();
        ticket.begin_commit().unwrap();
        assert!(!gui.cancel());
        assert!(gui.is_committing());
        assert!(!ticket.finish());
        assert!(!gui.cancel());
    }

    #[test]
    fn validate_download_filenames_on_all_platforms() {
        for name in [
            "",
            ".",
            "..",
            "../item",
            r"folder\item",
            "NUL.txt",
            "AUX .txt",
            "COM².txt",
            "CONOUT$",
            "Lpt3",
            "x:y",
            "name.",
            "name ",
            "a\u{7}",
        ] {
            assert!(validate_local_name(name).is_err(), "{name}");
        }
        for name in ["中文 笔记.txt", ".gitignore", "company-2", "lpt19"] {
            assert!(validate_local_name(name).is_ok());
        }
    }
}
