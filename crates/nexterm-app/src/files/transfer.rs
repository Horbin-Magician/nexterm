use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Instant,
};

// A job already has an identity while waiting for its turn. A protocol
// FileTicket only exists once submitted and must never be used as a row index.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct JobId(pub u64);

impl JobId {
    pub fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

use anyhow::{Result, bail, ensure};
use nexterm_session::{
    FailureKind, FileFailure, FileTicket, Operation, remote_child, validate_local_name,
};

use super::navigation::parent;

pub(super) struct Job {
    pub timer: Option<gpui::Task<()>>,
    pub id: JobId,
    pub ticket: FileTicket,
    pub operation: Operation,
    pub bytes: u64,
    pub offset: u64,
    pub total: Option<u64>,
    pub started: Instant,
    pub last_progress: Instant,
    pub finalizing: bool,
}

impl Job {
    pub fn new(id: JobId, ticket: FileTicket, operation: Operation) -> Self {
        Self {
            timer: None,
            id,
            ticket,
            operation,
            bytes: 0,
            offset: 0,
            total: None,
            started: Instant::now(),
            last_progress: Instant::now(),
            finalizing: false,
        }
    }

    pub fn committing(&self) -> bool {
        self.finalizing || self.ticket.is_committing()
    }

    pub fn percent(&self) -> Option<u8> {
        self.total
            .filter(|&n| n > 0)
            .map(|n| in_progress(self.bytes, n))
    }

    pub fn speed(&self) -> String {
        if self.ticket.pausing() {
            return i18n::t("正在确认暂停偏移…").into();
        }
        if self.ticket.resumable() && self.bytes == self.offset {
            return i18n::t("正在核对文件…").into();
        }
        let elapsed = self.started.elapsed().as_secs_f64();
        if self.last_progress.elapsed().as_secs() >= 3 {
            return i18n::t("正在等待文件读写…").into();
        }
        if elapsed < 0.25 || self.bytes == 0 || self.total.is_none() {
            return i18n::t("正在计算速度…").into();
        }
        let rate = self.bytes.saturating_sub(self.offset) as f64 / elapsed;
        let seconds =
            (self.total.unwrap_or_default().saturating_sub(self.bytes) as f64 / rate).ceil() as u64;
        let eta = match seconds {
            0 => i18n::t("正在校验").into(),
            1..60 => i18n::fmt!("约 {seconds} 秒", "About {seconds} s"),
            60..3600 => i18n::fmt!("约 {} 分钟", "About {} min", seconds.div_ceil(60)),
            _ => i18n::fmt!("约 {} 小时", "About {} h", seconds.div_ceil(3600)),
        };
        format!("{}/s   ·   {eta}", readable(rate.round() as u64))
    }

    pub fn failure(self, e: FileFailure) -> Report {
        let status = match e.kind {
            FailureKind::Cancelled => Status::Cancelled,
            FailureKind::Conflict => Status::Conflict,
            FailureKind::Failed => Status::Failed,
            FailureKind::Unconfirmed => Status::Review,
        };
        Report {
            id: self.id,
            operation: self.operation,
            bytes: self.bytes,
            status,
            message: e.message,
            cleanup: e.cleanup,
        }
    }
}

// 100% is reserved for an acknowledged RENAME or successful local publish.
fn in_progress(bytes: u64, total: u64) -> u8 {
    ((bytes as u128 * 100)
        .checked_div(total as u128)
        .unwrap_or(0))
    .min(99) as u8
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Success,
    Failed,
    Cancelled,
    Paused,
    Conflict,
    Skipped,
    Review,
}

#[derive(Debug)]
pub(crate) struct Report {
    pub id: JobId,
    pub operation: Operation,
    pub status: Status,
    pub bytes: u64,
    pub message: String,
    pub cleanup: Option<String>,
}

impl Report {
    pub fn needs_decision(&self) -> bool {
        matches!(
            self.status,
            Status::Review | Status::Paused | Status::Conflict
        ) || self.cleanup.is_some()
    }

    pub fn can_retry(&self) -> bool {
        matches!(self.status, Status::Failed | Status::Cancelled) && self.cleanup.is_none()
    }
}

pub(super) fn remote_dir(op: &Operation) -> &str {
    match op {
        Operation::Upload { remote, .. } | Operation::Download { remote, .. } => parent(remote),
        Operation::List(path) => path,
    }
}

pub(crate) fn name(op: &Operation) -> &str {
    match op {
        Operation::Upload { remote, .. } => remote.rsplit('/').next().unwrap_or(remote),
        Operation::Download { local, .. } => local
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(i18n::t("下载文件")),
        Operation::List(path) => path,
    }
}

pub(crate) fn destination(op: &Operation) -> String {
    match op {
        Operation::Upload { remote, .. } => remote.clone(),
        Operation::Download { local, .. } => local.display().to_string(),
        Operation::List(path) => path.clone(),
    }
}

pub(super) fn renamed(op: &Operation, filename: &str) -> Result<Operation> {
    ensure!(name(op) != filename, i18n::t("请输入一个不同的文件名"));
    Ok(match op {
        Operation::Upload { local, .. } => Operation::Upload {
            local: local.clone(),
            remote: remote_child(remote_dir(op), filename)?,
        },
        Operation::Download { remote, local } => {
            validate_local_name(filename)?;
            Operation::Download {
                remote: remote.clone(),
                local: local.with_file_name(filename),
            }
        }
        Operation::List(_) => bail!(i18n::t("请选择一个文件")),
    })
}

pub(crate) fn readable(bytes: u64) -> String {
    let mut size = bytes as f64;
    for unit in ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"] {
        if size < 1024. {
            return if unit == "B" {
                format!("{bytes} B")
            } else {
                format!("{size:.1} {unit}")
            };
        }
        size /= 1024.;
    }
    unreachable!()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_has_no_false_completion_or_overflow() {
        assert_eq!(in_progress(0, 0), 0);
        assert_eq!(in_progress(2, 3), 66);
        assert_eq!(in_progress(u64::MAX, u64::MAX), 99);
        assert_eq!(readable(0), "0 B");
        assert_eq!(readable(2 << 30), "2.0 GiB");
        assert_eq!(readable(u64::MAX), "16.0 EiB");
    }

    #[test]
    fn rename_changes_one_destination_component_only() {
        let remote = "/旧目录/a".to_string();
        let local = std::path::PathBuf::from("dir/a");
        let up = Operation::Upload {
            local: local.clone(),
            remote: remote.clone(),
        };
        let down = Operation::Download {
            local: local.clone(),
            remote: remote.clone(),
        };
        for op in [&up, &down] {
            for bad in ["a", ".", "..", "../a", "bad\\x", ""] {
                assert!(renamed(op, bad).is_err());
            }
        }
        assert!(renamed(&down, "con.txt").is_err());
        assert_eq!(
            renamed(&up, "归档 1").unwrap(),
            Operation::Upload {
                local,
                remote: "/旧目录/归档 1".into()
            }
        );
        assert_eq!(
            renamed(&down, "归档 2").unwrap(),
            Operation::Download {
                remote,
                local: "dir/归档 2".into()
            }
        );
    }
}
