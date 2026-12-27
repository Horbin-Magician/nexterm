//! Interpret existing job state once for the panel, queue and tab strip.
//! No retry, cancellation or reconciliation decisions are made here.
use super::{Row, Stage, Status, destination, transfer::Job};
use crate::ui::*;
use gpui::{prelude::*, *};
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
            Self::Running if total.is_none() => (i18n::t("正在检查"), INFO),
            Self::Running if upload => (i18n::t("上传中"), INFO),
            Self::Running => (i18n::t("下载中"), INFO),
            Self::Cancelling => (i18n::t("正在取消"), AMBER),
            Self::Committing => (i18n::t("正在提交"), INFO),
            Self::Waiting => (i18n::t("等待中"), SUBTLE),
            Self::Done(status) => match status {
                Status::Paused => {
                    return Presentation {
                        title: i18n::t("等待续传"),
                        color: AMBER,
                        note: Some(i18n::t("需手动校验")),
                    };
                }
                Status::Review => {
                    return Presentation {
                        title: i18n::t("提交结果待核对"),
                        color: AMBER,
                        note: cleanup.then_some(i18n::t("临时文件也需核对")),
                    };
                }
                Status::Success => (
                    if upload {
                        i18n::t("已上传")
                    } else {
                        i18n::t("已下载")
                    },
                    SUCCESS,
                ),
                Status::Conflict => (i18n::t("同名冲突"), AMBER),
                Status::Cancelled => (i18n::t("已取消"), SUBTLE),
                Status::Skipped => (i18n::t("已跳过"), SUBTLE),
                Status::Failed => (i18n::t("传输失败"), RED),
            },
        };
        if cleanup {
            Presentation {
                title: i18n::t("临时文件待核对"),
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

impl Row<'_> {
    pub fn source(&self) -> String {
        match self.operation {
            Operation::Upload { local, .. } => local.display().to_string(),
            Operation::Download { remote, .. } | Operation::List(remote) => remote.clone(),
        }
    }

    pub fn paths(&self) -> String {
        let mut paths = format!("{}\n{}", self.source(), destination(self.operation));
        if let Some(path) = self.cleanup {
            paths.push('\n');
            paths.push_str(path);
        }
        paths
    }

    pub fn details(&self) -> Div {
        let upload = matches!(self.operation, Operation::Upload { .. });
        let state = self
            .stage
            .present(self.operation, self.total, self.cleanup.is_some());
        let field = |label: &'static str, path: String, color| {
            col()
                .flex_shrink_0()
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(metrics::META))
                        .text_color(rgb(color))
                        .child(label),
                )
                .child(div().font_family(MONO).child(path))
        };
        col()
            .gap(px(10.))
            .flex_shrink_0()
            .when_some(state.note, |s, note| {
                s.child(div().text_color(rgb(AMBER)).child(note))
            })
            .when(!self.detail.is_empty(), |s| {
                s.child(div().text_color(rgb(SUBTLE)).child(self.detail.to_string()))
            })
            .child(field(
                if upload {
                    i18n::t("本地来源")
                } else {
                    i18n::t("远程来源")
                },
                self.source(),
                SUBTLE,
            ))
            .child(field(
                if upload {
                    i18n::t("远程目标")
                } else {
                    i18n::t("本地目标")
                },
                destination(self.operation),
                SUBTLE,
            ))
            .when_some(self.cleanup, |s, path| {
                s.child(field(
                    if upload {
                        i18n::t("远程临时文件")
                    } else {
                        i18n::t("本地临时文件")
                    },
                    path.to_string(),
                    AMBER,
                ))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Operation, Stage, Status};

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
