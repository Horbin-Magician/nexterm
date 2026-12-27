//! A bounded, on-demand control queue beside the normal browser and transfer
//! queue. Paths are typed so a remote name can never become a local path.
mod batch;
mod node;
mod text;
pub use batch::{Plan, Step, Transfer};
pub use node::{Item, Listing, Location, Sort};
pub use text::{Document, MAX_TEXT};

use crate::{CancellationToken, EntryKind, Session, transfer::resume::Peer};
use anyhow::{Context, Result, bail, ensure};
use russh_sftp::client::SftpSession;
use std::sync::Arc;
use tokio::sync::{mpsc, oneshot, watch};
use zeroize::Zeroizing;

const MAX_NODES: usize = 16_384;
const MAX_DEPTH: usize = 48;

pub enum Action {
    List(Location),
    Search {
        root: Location,
        query: String,
    },
    Create {
        path: Location,
        folder: bool,
    },
    Rename {
        item: Item,
        name: String,
    },
    Delete(Vec<Item>),
    Mode {
        item: Item,
        bits: u32,
    },
    Scan {
        selection: Vec<Item>,
        destination: Location,
    },
    Copy(Plan),
    Read(Item),
    Save {
        original: Option<Document>,
        path: Location,
        content: Zeroizing<String>,
    },
}
pub enum Response {
    Listing(Listing),
    Report(Report),
    Plan(Plan),
    Text(Document),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    Success,
    Skipped,
    Failed,
    Cancelled,
    Unconfirmed,
}
impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Success => i18n::t("完成"),
            Self::Skipped => i18n::t("跳过"),
            Self::Failed => i18n::t("失败"),
            Self::Cancelled => i18n::t("已取消"),
            Self::Unconfirmed => i18n::t("请核对"),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Record {
    pub path: Location,
    pub status: Outcome,
    pub message: String,
    pub bytes: u64,
}
#[derive(Clone, Default)]
pub struct Report {
    pub records: Vec<Record>,
}
impl Report {
    pub fn count(&self, status: Outcome) -> usize {
        self.records.iter().filter(|r| r.status == status).count()
    }
    pub fn summary(&self) -> String {
        use Outcome::*;
        [Success, Skipped, Failed, Cancelled, Unconfirmed]
            .into_iter()
            .map(|s| format!("{} {}", s.label(), self.count(s)))
            .collect::<Vec<_>>()
            .join("   ")
    }
}
#[derive(Clone, Debug, Default)]
pub struct Progress {
    pub items: usize,
    pub total: usize,
    pub bytes: u64,
    pub size: u64,
    pub current: String,
    pub committing: bool,
}
pub struct Job {
    pub cancel: CancellationToken,
    pub progress: watch::Receiver<Progress>,
    pub result: oneshot::Receiver<Result<Response>>,
}
pub(crate) struct Request {
    peer: Peer,
    action: Action,
    pub cancel: CancellationToken,
    progress: watch::Sender<Progress>,
    answer: oneshot::Sender<Result<Response>>,
}
impl Session {
    pub fn manage(&self, action: Action) -> Result<Job> {
        ensure!(
            !self.local && !self.stop.is_cancelled(),
            i18n::t("请先连接 SSH 会话")
        );
        let peer = self.peer.get().context(i18n::t("尚未验证主机"))?.clone();
        let cancel = self.stop.child_token();
        let (answer, result) = oneshot::channel();
        let (progress, updates) = watch::channel(Progress::default());
        self.management
            .try_send(Request {
                peer,
                action,
                cancel: cancel.clone(),
                progress,
                answer,
            })
            .map_err(|_| anyhow::anyhow!(i18n::t("文件管理队列已满或已关闭")))?;
        Ok(Job {
            cancel,
            progress: updates,
            result,
        })
    }
}

struct Work<'a> {
    peer: Peer,
    sftp: &'a SftpSession,
    stop: CancellationToken,
    progress: watch::Sender<Progress>,
}
impl Request {
    pub async fn run(self, channel: Result<Arc<SftpSession>>) {
        let Self {
            answer,
            peer,
            action,
            cancel,
            progress,
        } = self;
        let result = async {
            let session = channel?;
            let worker = Work {
                peer,
                sftp: &session,
                stop: cancel,
                progress,
            };
            worker.process(action).await
        }
        .await;
        let _ = answer.send(result);
    }
}

impl Work<'_> {
    fn check(&self) -> Result<()> {
        ensure!(!self.stop.is_cancelled(), crate::FailureKind::Cancelled);
        Ok(())
    }
    async fn process(&self, action: Action) -> Result<Response> {
        use Action::*;
        if !matches!(action, Copy(_) | Delete(_)) {
            self.check()?;
        }
        match action {
            List(path) => Ok(Response::Listing(self.list(path).await?)),
            Search { root, query } => Ok(Response::Listing(self.search(root, query).await?)),
            Scan {
                selection,
                destination,
            } => Ok(Response::Plan(self.scan(selection, destination).await?)),
            Copy(plan) => Ok(Response::Report(self.copy(plan).await?)),
            Read(item) => Ok(Response::Text(self.read_document(&item).await?)),
            Save {
                original,
                path,
                content,
            } => Ok(Response::Text(
                self.save_document(original, path, content).await?,
            )),
            Create { path, folder } => {
                self.create(&path, folder).await?;
                Ok(success(path))
            }
            Rename { item, name } => {
                let target = self.rename(&item, &name).await?;
                Ok(success(target))
            }
            Delete(items) => {
                ensure!(
                    !items.is_empty() && items.len() <= MAX_NODES,
                    i18n::t("选择数量无效")
                );
                let mut records = Vec::with_capacity(items.len());
                for item in items {
                    let (status, message) = if self.stop.is_cancelled() {
                        (Outcome::Cancelled, String::new())
                    } else {
                        match self.delete(&item).await {
                            Ok(()) => (Outcome::Success, String::new()),
                            Err(e) => (
                                if e.downcast_ref() == Some(&crate::FailureKind::Unconfirmed) {
                                    Outcome::Unconfirmed
                                } else {
                                    Outcome::Failed
                                },
                                format!("{e:#}"),
                            ),
                        }
                    };
                    records.push(Record {
                        path: item.path,
                        status,
                        message,
                        bytes: 0,
                    });
                }
                Ok(Response::Report(Report { records }))
            }
            Mode { item, bits } => {
                self.change_mode(&item, bits).await?;
                Ok(success(item.path))
            }
        }
    }
}
fn success(path: Location) -> Response {
    Response::Report(Report {
        records: vec![Record {
            path,
            status: Outcome::Success,
            message: String::new(),
            bytes: 0,
        }],
    })
}
