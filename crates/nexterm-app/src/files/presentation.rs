//! Interpret existing job state once for the panel, queue and tab strip.
//! No retry, cancellation or reconciliation decisions are made here.
use super::{Stage, Status, transfer::Job};
use crate::ui::{ACCENT, AMBER, RED, SUBTLE};
use nexterm_session::Operation;

#[derive(Debug, PartialEq)]
pub(crate) struct Presentation {
    pub title: &'static str,
    pub color: u32,
    /// A second risk or the original outcome when cleanup takes precedence.
    pub note: Option<&'static str>,
}

impl Job {
    pub(super) fn stage(&self) -> Stage {
        if self.committing() {
            Stage::Committing
        } else if self.ticket.is_cancelled() {
            Stage::Cancelling
        } else {
            Stage::Running
        }
    }
}

impl Stage {
    pub fn present(self, op: &Operation, total: Option<u64>, cleanup: bool) -> Presentation {
        let upload = matches!(op, Operation::Upload { .. });
        let (title, color) = match self {
            Self::Running if total.is_none() => ("正在检查", ACCENT),
            Self::Running if upload => ("上传中", ACCENT),
            Self::Running => ("下载中", ACCENT),
            Self::Cancelling => ("正在取消", AMBER),
            Self::Committing => ("正在提交", ACCENT),
            Self::Waiting => ("等待中", SUBTLE),
            Self::Done(status) => match status {
                Status::Review => {
                    return Presentation {
                        title: "提交结果待核对",
                        color: AMBER,
                        note: cleanup.then_some("临时文件也需核对"),
                    };
                }
                Status::Success => (if upload { "已上传" } else { "已下载" }, ACCENT),
                Status::Conflict => ("同名冲突", AMBER),
                Status::Cancelled => ("已取消", SUBTLE),
                Status::Skipped => ("已跳过", SUBTLE),
                Status::Failed => ("传输失败", RED),
            },
        };
        if cleanup {
            Presentation {
                title: "临时文件待核对",
                color: AMBER,
                note: Some(title),
            }
        } else {
            Presentation {
                title,
                color,
                note: None,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserve_commit_uncertainty_even_with_a_cleanup_problem() {
        let upload = Operation::Upload {
            local: "in".into(),
            remote: "/out".into(),
        };
        for cleanup in [false, true] {
            let review = Stage::Done(Status::Review).present(&upload, None, cleanup);
            assert_eq!(review.title, "提交结果待核对");
            assert_eq!(review.note.is_some(), cleanup);
        }
        for (status, result) in [
            (Status::Success, "已上传"),
            (Status::Cancelled, "已取消"),
            (Status::Failed, "传输失败"),
            (Status::Conflict, "同名冲突"),
        ] {
            let p = Stage::Done(status).present(&upload, None, true);
            assert_eq!(p.title, "临时文件待核对");
            assert_eq!(p.note, Some(result));
            assert_eq!(
                Stage::Done(status).present(&upload, None, false).title,
                result
            );
        }
    }

    #[test]
    fn checking_is_distinct_from_an_empty_file_and_commit() {
        let download = Operation::Download {
            local: "out".into(),
            remote: "/in".into(),
        };
        assert_eq!(
            Stage::Running.present(&download, None, false).title,
            "正在检查"
        );
        assert_eq!(
            Stage::Running.present(&download, Some(0), false).title,
            "下载中"
        );
        assert_eq!(
            Stage::Committing.present(&download, Some(0), false).title,
            "正在提交"
        );
        assert_eq!(
            Stage::Done(Status::Success)
                .present(&download, None, false)
                .title,
            "已下载"
        );
    }
}
